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
; die Sprache des Systems, sonst die erste in der Liste
ShowLanguageDialog=no
UsePreviousLanguage=no

[Languages]
#ifndef NurDeutsch
Name: "en"; MessagesFile: "compiler:Default.isl"
#endif
Name: "de"; MessagesFile: "compiler:Languages\German.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"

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
