; Der gemeinsame Teil aller Setups. Beim ersten Mal fragt es, für wen es installiert: nur für das eigene Konto oder für alle, dann mit
; Administratorrechten nach C:\Program Files. Dazu der Ordner, danach nur noch eine Seite mit „Installieren“.
; Ohne Fragen: /VERYSILENT /SUPPRESSMSGBOXES mit /CURRENTUSER oder /ALLUSERS, dazu /DIR="…", /LANG=de, /TASKS="desktopicon,…"
; Als Update: /UPDATE=1 mit /CURRENTUSER oder /ALLUSERS. So startet es die Update-Funktion (crates/egui-app-update) und wartet, bis es
; fertig ist. Es übernimmt die Antworten vom letzten Mal und hält nur an, wenn es eine Option gibt, nach der es noch nie gefragt hat.
; Was gerade läuft, wird dabei zu „….alt“ und läuft weiter. Bricht das Setup ab, kommt es zurück.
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
; Eine neue Option in [Tasks] erscheint beim nächsten Update von selbst, einen Namen von dort also nie für etwas anderes wiederverwenden.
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
; vorgeschlagen ist das eigene Konto. Beim nächsten Mal gilt die Antwort weiter
PrivilegesRequired=lowest
#if SetupSetting("PrivilegesRequiredOverridesAllowed") == ""
PrivilegesRequiredOverridesAllowed=dialog
#endif
; immer nur eines, auch wenn zwei Fenster zugleich aktualisieren
SetupMutex=Setup-{#Id}
; daran erkennt die Update-Funktion, dass dieses Setup /UPDATE=1 kennt
VersionInfoProductTextVersion={#Version} (/UPDATE=1)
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

[CustomMessages]
; ohne Sprache davor: gilt auch für die Sprachen, die ein Programm dazunimmt
NewTasks=The options in bold are new in this version. Everything else stays the way you chose it.
de.NewTasks=Die fett gedruckten Optionen sind neu in dieser Version. Alles andere bleibt, wie Sie es gewählt haben.
InTheWay=Another window of the program is in the way. Please close all its windows, start it again and try again.
de.InTheWay=Ein anderes Fenster des Programms ist im Weg. Bitte alle seine Fenster schließen, es neu starten und es noch einmal versuchen.
#ifdef Pfad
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
Type: files; Name: "{app}\*.exe.alt"
Type: files; Name: "{app}\*.dll.alt"
#ifdef Pfad
Type: files; Name: "{app}\{#Pfad}\*.exe.alt"
#endif
Type: files; Name: "{app}\{#Exe}.neu"

[Code]
var
  // was für das Update beiseite ist, ohne „.alt“
  Aside: array of String;
  Installed: Boolean;

function IsUpdate: Boolean;
begin
  Result := ExpandConstant('{param:UPDATE|0}') = '1';
end;

// Als käme der Klick von der Person. Erst nach dem laufenden Ereignis, und auch, wenn das Fenster nicht vorn ist.
procedure ClickNext;
begin
  PostMessage(WizardForm.Handle, $0111 { WM_COMMAND }, 0, WizardForm.NextButton.Handle);
end;

// Gibt es Optionen, nach denen noch kein Setup gefragt hat? Sie werden fett. An den Häkchen ändert sich nichts.
// ponytail: für Listen ohne Gruppen und Unterpunkte, andere hat kein Programm
function HasNewTasks: Boolean;
var
  Key, Yes, No, Name: String;
  Before: array of Boolean;
  List: TNewCheckListBox;
  I: Integer;
begin
  Key := 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{{#Id}}_is1';
  RegQueryStringValue(HKA, Key, 'Inno Setup: Selected Tasks', Yes);
  RegQueryStringValue(HKA, Key, 'Inno Setup: Deselected Tasks', No);
  Result := False;
  List := WizardForm.TasksList;
  SetArrayLength(Before, List.Items.Count);
  for I := 0 to List.Items.Count - 1 do begin
    Before[I] := List.Checked[I];
    List.Checked[I] := False;
  end;
  for I := 0 to List.Items.Count - 1 do begin
    // einzeln angehakt nennt Inno seinen Namen
    List.Checked[I] := True;
    Name := WizardSelectedTasks(False);
    List.Checked[I] := False;
    if Pos(',' + Lowercase(Name) + ',', ',' + Lowercase(Yes) + ',' + Lowercase(No) + ',') = 0 then begin
      List.ItemFontStyle[I] := [fsBold];
      Result := True;
    end;
  end;
  for I := 0 to List.Items.Count - 1 do
    List.Checked[I] := Before[I];
end;

<event('CurPageChanged')>
procedure BasisPageChanged(CurPageID: Integer);
var
  I: Integer;
begin
  // die letzte Seite vor dem Kopieren: „Installieren“ statt „Weiter“
  if CurPageID = wpSelectTasks then
  begin
    WizardForm.NextButton.Caption := SetupMessage(msgButtonInstall);
    WizardForm.SelectTasksLabel.Caption := SetupMessage(msgReadyLabel2b);
  end;
  if not IsUpdate or WizardSilent then
    exit;
  if CurPageID = wpSelectTasks then begin
    if HasNewTasks then
      WizardForm.SelectTasksLabel.Caption := CustomMessage('NewTasks')
    else
      ClickNext;
  end else if CurPageID = wpFinished then begin
    // das Programm startet die neue Version selbst
    for I := 0 to WizardForm.RunList.Items.Count - 1 do
      WizardForm.RunList.Checked[I] := False;
    ClickNext;
  end;
end;

function IsInUse(Path: String): Boolean;
var
  Opened: TFileStream;
begin
  Result := False;
  try
    Opened := TFileStream.Create(Path, fmOpenReadWrite or fmShareDenyNone);
    Opened.Free;
  except
    Result := True;
  end;
end;

// Windows lässt ein laufendes Programm umbenennen, aber nicht überschreiben. So muss für das Update nichts beendet werden.
function MoveAside(Dir: String; Deeper: Boolean): Boolean;
var
  Found: TFindRec;
  Path, Ending: String;
begin
  Result := True;
  if not FindFirst(Dir + '\*', Found) then
    exit;
  try
    repeat
      Path := Dir + '\' + Found.Name;
      Ending := Lowercase(ExtractFileExt(Found.Name));
      if Found.Attributes and FILE_ATTRIBUTE_DIRECTORY <> 0 then begin
        if Deeper and (Found.Name <> '.') and (Found.Name <> '..') then
          Result := MoveAside(Path, False) and Result;
      end else if ((Ending = '.exe') or (Ending = '.dll')) and ((CompareText(Path, ExpandConstant('{app}\{#Exe}')) = 0) or IsInUse(Path)) then begin
        DeleteFile(Path + '.alt');
        if RenameFile(Path, Path + '.alt') then begin
          SetArrayLength(Aside, GetArrayLength(Aside) + 1);
          Aside[GetArrayLength(Aside) - 1] := Path;
        end else begin
          Log('Nicht beiseite: ' + Path);
          Result := False;
        end;
      end;
    until not FindNext(Found);
  finally
    FindClose(Found);
  end;
end;

// Läuft, bevor Inno nach laufenden Programmen sucht, die es sonst beenden würde.
<event('PrepareToInstall')>
function BasisPrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if IsUpdate and not MoveAside(ExpandConstant('{app}'), True) then
    Result := CustomMessage('InTheWay');
end;

<event('CurStepChanged')>
procedure BasisUpdateStepChanged(CurStep: TSetupStep);
var
  I: Integer;
  Old: String;
begin
  if CurStep <> ssPostInstall then
    exit;
  Installed := True;
  for I := 0 to GetArrayLength(Aside) - 1 do begin
    Old := Aside[I] + '.alt';
    // ein fremdes Programm im selben Ordner: Dafür kam nichts Neues
    if not FileExists(Aside[I]) then
      RenameFile(Old, Aside[I])
    // sonst löscht es das Programm beim nächsten Start, falls die neue Version läuft. In C:\Program Files darf es das nicht.
    else if IsAdminInstallMode and not DeleteFile(Old) then
      try
        RestartReplace(Old, '');
      except
        Log(GetExceptionMessage);
      end;
  end;
end;

<event('DeinitializeSetup')>
procedure BasisDeinitializeSetup;
var
  I: Integer;
begin
  if Installed then
    exit;
  for I := 0 to GetArrayLength(Aside) - 1 do begin
    DeleteFile(Aside[I]);
    RenameFile(Aside[I] + '.alt', Aside[I]);
  end;
end;

#ifdef Pfad
// Nimmt einen Ordner in den PATH auf oder wieder heraus: den der Person, bei „für alle“ den des Computers.
procedure ChangePath(Dir: String; Add: Boolean);
var
  Key, Path: String;
  At: Integer;
begin
  Key := 'Environment';
  if IsAdminInstallMode then
    Key := 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment';
  // was sich nicht lesen lässt, darf auch nicht überschrieben werden
  if RegValueExists(HKA, Key, 'Path') and not RegQueryStringValue(HKA, Key, 'Path', Path) then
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
  RegWriteExpandStringValue(HKA, Key, 'Path', Path);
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
