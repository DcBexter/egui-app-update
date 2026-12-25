# pwsh ablauf/test_setup.ps1 auf einem Wegwerf-Rechner mit Windows, Inno Setup 6, Rust und Administratorrechten, sonst macht es die CI.
# Baut Setups eines kleinen Programms mit installer/basis.iss und spielt Updates durch, im eigenen Konto und für alle:
# ohne Fragen, während das Programm läuft, mit einer neuen Option, mit einer Version, die nicht startet, und mit Abbruch.
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot
$work = Join-Path ([IO.Path]::GetTempPath()) "test_setup_$PID"
$iscc = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
$name = 'Kleiner Setup-Test'
$id = '3B0B5E0C-5F0E-4B7E-9A53-6C1D7E1B2F44'
$env:SETUP_PROBE = "$work\gestartet.txt"
$null = New-Item -ItemType Directory "$work\packaging", "$work\target\release", "$work\bilder" -Force

function Assert($ok, $what) { if (!$ok) { throw "Falsch: $what" } else { "  ok: $what" } }

Add-Type -Namespace W -Name U -MemberDefinition @'
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string t);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowExW(IntPtr p, IntPtr a, string c, string t);
[DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr w, uint m, IntPtr a, IntPtr b);
'@
Add-Type -AssemblyName System.Drawing, System.Windows.Forms

function Save-Screen($file) {
  $b = [Windows.Forms.Screen]::PrimaryScreen.Bounds
  $pic = [Drawing.Bitmap]::new($b.Width, $b.Height)
  [Drawing.Graphics]::FromImage($pic).CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size)
  $pic.Save("$work\bilder\$file.png")
}

# Das Programm: „warten“ bleibt offen, sonst schreibt es seine Version auf. Version 3 startet nicht.
Set-Content "$work\main.rs" @'
fn main() {
    if std::env::args().nth(1).as_deref() == Some("warten") {
        std::thread::sleep(std::time::Duration::from_secs(600));
    }
    std::fs::write(std::env::var("SETUP_PROBE").unwrap(), env!("NUMMER")).unwrap();
    if env!("NUMMER") == "3" {
        std::process::exit(1);
    }
}
'@
Set-Content "$work\packaging\windows.iss" -Encoding utf8BOM @"
#define Id "$id"
#define Name "$name"
#define Programm "kleiner-test"
#define Pfad "bin"
#include "$repo\installer\basis.iss"

[Files]
Source: "..\target\release\kleiner-test.exe"; DestDir: "{app}\bin"; Flags: ignoreversion
#if Version == "5.0.0"
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "kaputt.txt"; BeforeInstall: Fail
#endif

#if Version == "4.0.0"
[Tasks]
Name: "neu"; Description: "Neue Option"

[Registry]
Root: HKA; Subkey: "Software\KleinerSetupTest"; ValueType: string; ValueName: "Neu"; ValueData: "ja"; Flags: uninsdeletekey; Tasks: neu
#endif

[Code]
procedure Fail;
begin
  RaiseException('Absichtlich');
end;
"@
[IO.File]::WriteAllText("$work\LICENSE", 'Test')
[IO.File]::WriteAllText("$work\target\LIZENZEN.txt", 'Test')
$icon = [IO.File]::Create("$work\packaging\icon.ico")
[Drawing.SystemIcons]::Application.Save($icon)
$icon.Close()
foreach ($n in 1..5) {
  $env:NUMMER = $n
  rustc -o "$work\target\release\kleiner-test.exe" "$work\main.rs"
  if ($LASTEXITCODE) { throw 'rustc' }
  Copy-Item "$work\target\release\kleiner-test.exe" "$work\$n.exe"
  $log = & $iscc /Qp "/DVersion=$n.0.0" "$work\packaging\windows.iss" 2>&1
  if ($LASTEXITCODE) { $log; throw 'ISCC' }
  Move-Item "$work\dist\Kleiner-Setup-Test-Setup.exe" "$work\Setup$n.exe"
}

function Test-Updates($mode, $root, $dir, $pathKey) {
  "== $mode"
  $exe = "$dir\$name.exe"
  $entry = "${root}:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{$id}_is1"
  $isVersion = { param($n) (Get-FileHash $exe).Hash -eq (Get-FileHash "$work\$n.exe").Hash }
  $shown = { (Get-ItemProperty $entry).DisplayVersion }
  # wie im Programm: crates/egui-app-update startet das Setup, wartet und startet die neue Version
  $update = {
    param($n, $works)
    Remove-Item $env:SETUP_PROBE -ErrorAction Ignore
    $env:SETUP_EXE = $exe; $env:SETUP_FILE = "$work\Setup$n.exe"; $env:SETUP_WORKS = $works
    $env:SETUP_FOR_ALL = "$([int]($mode -eq '/ALLUSERS'))"
    # ein Setup, das auf jemanden wartet, hielte hier alles auf
    $test = Start-Process cargo 'test --locked -q -p egui-app-update --lib -- --ignored --exact --nocapture core::tests::a_real_setup' `
      -WorkingDirectory $repo -NoNewWindow -PassThru
    $null = $test.Handle
    if (!$test.WaitForExit(90000)) { Save-Screen "haengt$($mode.Trim('/'))$n"; throw "Update auf $n wartet" }
    Assert ($test.ExitCode -eq 0) "Update auf ${n}: gelungen = $works"
  }

  $setup = Start-Process "$work\Setup1.exe" "/VERYSILENT /SUPPRESSMSGBOXES $mode /TASKS=path" -Wait -PassThru
  Assert ($setup.ExitCode -eq 0 -and (& $isVersion 1)) 'Version 1 installiert'
  $running = "$exe", "$dir\bin\kleiner-test.exe" | ForEach-Object { Start-Process $_ warten -PassThru -WindowStyle Hidden }
  Start-Sleep 1

  & $update 2 1
  Assert ((& $isVersion 2) -and (& $shown) -eq '2.0.0') 'Version 2 ist da, auch für Windows'
  Assert ((Get-Content $env:SETUP_PROBE) -eq '2') 'Version 2 wurde gestartet'
  Assert (!($running | Where-Object HasExited)) 'was lief, läuft weiter'
  Assert ((Get-ItemProperty $entry).'Inno Setup: Selected Tasks' -eq 'path') 'die Antworten vom ersten Mal gelten'
  $path = (Get-Item $pathKey).GetValue('Path', '', 'DoNotExpandEnvironmentNames') -split ';'
  Assert (@($path -eq "$dir\bin").Count -eq 1) 'einmal im PATH'

  if ($mode -eq '/CURRENTUSER') {
    & $update 3 0
    Assert (& $isVersion 2) 'ein Fenster von vor dem Update ist im Weg, nichts ändert sich'
  }
  $running | Stop-Process -Force
  Start-Sleep 1
  if ($mode -eq '/CURRENTUSER') {
    & $update 3 0
    Assert ((Get-Content $env:SETUP_PROBE) -eq '3' -and (& $isVersion 2)) 'Version 3 startet nicht, Version 2 kommt zurück'
  }

  $before = (Get-FileHash $exe).Hash
  $setup = Start-Process "$work\Setup5.exe" "/UPDATE=1 $mode /VERYSILENT /SUPPRESSMSGBOXES" -Wait -PassThru
  Assert ($setup.ExitCode -ne 0 -and (Get-FileHash $exe).Hash -eq $before) "abgebrochen mit $($setup.ExitCode), nichts verloren"

  $setup = Start-Process "$work\Setup4.exe" "/UPDATE=1 $mode" -PassThru
  $null = $setup.Handle
  Assert (!$setup.WaitForExit(8000)) 'neue Option: das Setup wartet'
  Save-Screen "neu$($mode.Trim('/'))"
  $window = [W.U]::FindWindowW('TWizardForm', $null)
  $button = [W.U]::FindWindowExW($window, 0, 'TNewButton', '&Install')
  Assert ($button -ne 0) 'mit dem Knopf „Installieren“'
  $null = [W.U]::SendMessageW($button, 0xF5, 0, 0) # BM_CLICK
  Assert ($setup.WaitForExit(60000) -and $setup.ExitCode -eq 0) 'danach läuft es durch'
  Assert ((& $isVersion 4) -and (Get-ItemProperty "${root}:\Software\KleinerSetupTest").Neu -eq 'ja') 'Version 4 mit der neuen Option'
  Assert ((Get-ItemProperty $entry).'Inno Setup: Selected Tasks' -eq 'path,neu') 'die anderen Antworten bleiben'

  Start-Process "$dir\unins000.exe" '/VERYSILENT /SUPPRESSMSGBOXES' -Wait
  for ($i = 0; $i -lt 20 -and (Test-Path $dir); $i++) { Start-Sleep 1 }
  Assert (!(Test-Path $dir) -and !(Test-Path $entry)) 'alles entfernt'
  $path = (Get-Item $pathKey).GetValue('Path', '', 'DoNotExpandEnvironmentNames') -split ';'
  Assert ($path -notcontains "$dir\bin") 'auch aus dem PATH'
}

Push-Location $repo
try {
  cargo test --locked -q -p egui-app-update --lib --no-run
  if ($LASTEXITCODE) { throw 'cargo' }
  Test-Updates '/CURRENTUSER' HKCU "$env:LOCALAPPDATA\Programs\$name" 'HKCU:\Environment'
  Test-Updates '/ALLUSERS' HKLM "$env:ProgramFiles\$name" 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment'
} finally {
  Pop-Location
  if ($env:GITHUB_ENV) { "SETUP_BILDER=$work\bilder" >> $env:GITHUB_ENV }
}
