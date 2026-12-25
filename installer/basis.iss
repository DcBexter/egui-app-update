; Der gemeinsame Teil aller Setups: ein Konto, ohne Administratorrechte. Beim ersten Mal der Ordner, danach nur eine Seite mit „Installieren“.
; Ohne Fragen: /SILENT oder /VERYSILENT, dazu /DIR="…", /LANG=de, /TASKS="desktopicon,…"
;
; packaging\windows.iss im Programm legt fest und bindet ein:
;   #define Id "9C4E6B0F-…"          die AppId ohne Klammern, nie ändern
;   #define Name "Pixel Panel"       auch Ordner und Verknüpfungen, mit Bindestrichen die Setup-Datei
;   #define Programm "pixel-panel"   Programmdatei in target\release und Repo auf GitHub
;   #include "..\.gemeinsam\installer\basis.iss"
; Wahlweise davor:
;   #define Exe "Pixel-Panel.exe"    Programmdatei nach dem Installieren, sonst der Name mit .exe
;   #define Repo "MeinProgramm"      Repo auf GitHub, sonst wie die Programmdatei
;   #define StartFlags "unchecked"   „Programm starten“ am Ende nicht angehakt
;   #define NurDeutsch
;   #define Modus32                  für Programme, deren früheres Setup ohne ArchitecturesInstallIn64BitMode war.
;                                    Sonst entsteht beim Aktualisieren ein zweites Deinstallationsprogramm.
;   #define OhneLizenz               das Repo hat keine Datei LICENSE
;   #define Pfad "bin"               dieser Ordner im Programmordner kommt in den PATH, abwählbar, und beim Entfernen wieder heraus.
;                                    Darin liegt das Programm fürs Terminal unter dem Namen der Programmdatei.
;   #define Datei "Foto-Pruefer"     Anfang der Setup-Datei, sonst der Name mit Bindestrichen
; Eigene Abschnitte stehen im Programm davor oder dahinter, auch ein zweites [Setup] oder [Code]. Pfade gelten ab packaging.
; Der eigene Code nimmt die Ereignisse unter ihrem Namen (CurPageChanged, CurStepChanged …), die Basis hängt sich mit
; <event('…')> daneben.
#ifndef Version
  #error Version fehlt: ISCC /DVersion=x.y.z
#endif
#ifndef Exe
  #define Exe Name + ".exe"
#endif
#ifndef Datei
  #define Datei StringChange(Name, " ", "-")
#endif
#ifndef Repo
  #define Repo Programm
#endif
#ifndef StartFlags
  #define StartFlags ""
#endif

[Setup]
AppId={{{#Id}}
AppName={#Name}
AppVersion={#Version}
AppPublisher=DcBexter
AppPublisherURL=https://github.com/DcBexter/{#Repo}
DefaultDirName={autopf}\{#Name}
; nur beim ersten Mal nach dem Ordner fragen, danach bleibt der gewählte
DisableDirPage=auto
DisableProgramGroupPage=yes
; die Seite mit den Verknüpfungen bekommt den Knopf „Installieren“, siehe [Code]
DisableReadyPage=yes
; ohne Administratorrechte in das eigene Konto, dort kann sich das Programm selbst aktualisieren
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
#ifndef Modus32
ArchitecturesInstallIn64BitMode=x64compatible
#endif
SetupIconFile=icon.ico
UninstallDisplayName={#Name}
UninstallDisplayIcon={app}\{#Exe}
OutputDir=..\dist
OutputBaseFilename={#Datei}-Setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
#ifdef Pfad
ChangesEnvironment=yes
#endif
; die Sprache des Systems, sonst die erste in der Liste
ShowLanguageDialog=no
UsePreviousLanguage=no

[Languages]
#ifndef NurDeutsch
Name: "en"; MessagesFile: "compiler:Default.isl"
#endif
Name: "de"; MessagesFile: "compiler:Languages\German.isl"

#ifdef Pfad
[CustomMessages]
#ifndef NurDeutsch
en.PathTask=Start it in any terminal with “{#Programm}” (adds a folder to your PATH)
#endif
de.PathTask=Mit „{#Programm}“ in jedem Terminal starten (ergänzt den PATH)
#endif

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"
#ifdef Pfad
Name: "path"; Description: "{cm:PathTask}"
#endif

[Files]
Source: "..\target\release\{#Programm}.exe"; DestDir: "{app}"; DestName: "{#Exe}"; Flags: ignoreversion
#ifndef OhneLizenz
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
#endif
Source: "..\target\LIZENZEN.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#Name}"; Filename: "{app}\{#Exe}"
Name: "{autodesktop}\{#Name}"; Filename: "{app}\{#Exe}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#Exe}"; Description: "{cm:LaunchProgram,{#Name}}"; Flags: nowait postinstall skipifsilent {#StartFlags}

[UninstallDelete]
; Reste eines Updates
Type: files; Name: "{app}\{#Exe}.alt"
Type: files; Name: "{app}\{#Exe}.neu"

[Code]
<event('CurPageChanged')>
procedure BasisPageChanged(CurPageID: Integer);
begin
  // die letzte Seite vor dem Kopieren: „Installieren“ statt „Weiter“
  if CurPageID = wpSelectTasks then
  begin
    WizardForm.NextButton.Caption := SetupMessage(msgButtonInstall);
    WizardForm.SelectTasksLabel.Caption := SetupMessage(msgReadyLabel2b);
  end;
end;

#ifdef Pfad
// Nimmt einen Ordner in den PATH der Person auf oder wieder heraus.
procedure ChangePath(Dir: String; Add: Boolean);
var
  Path: String;
  At: Integer;
begin
  // was sich nicht lesen lässt, darf auch nicht überschrieben werden
  if RegValueExists(HKCU, 'Environment', 'Path') and not RegQueryStringValue(HKCU, 'Environment', 'Path', Path) then
    exit;
  At := Pos(';' + Lowercase(Dir) + ';', ';' + Lowercase(Path) + ';');
  if Add = (At > 0) then
    exit;
  if not Add then begin
    // mit dem Semikolon dahinter, oder mit dem davor, wenn er am Ende steht
    if (At > 1) and (At + Length(Dir) > Length(Path)) then
      At := At - 1;
    Delete(Path, At, Length(Dir) + 1);
  end else if (Path = '') or (Path[Length(Path)] = ';') then
    Path := Path + Dir
  else
    Path := Path + ';' + Dir;
  RegWriteExpandStringValue(HKCU, 'Environment', 'Path', Path);
end;

<event('CurStepChanged')>
procedure BasisStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    ChangePath(ExpandConstant('{app}\{#Pfad}'), WizardIsTaskSelected('path'));
end;

<event('CurUninstallStepChanged')>
procedure BasisUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    ChangePath(ExpandConstant('{app}\{#Pfad}'), False);
end;
#endif
