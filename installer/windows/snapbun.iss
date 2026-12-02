; Inno Setup script. Build with installer\windows\build.ps1, which passes the
; version from Cargo.toml. To rename the app, change these defines (and
; src/brand.rs plus Cargo.toml).

#define AppName "Snapbun"
#define AppExe "snapbun.exe"
#define AppPublisher "cynbun"
; Folder with the built exes. Pass /DBinDir=... to package a build from
; another target dir.
#ifndef BinDir
  #define BinDir "..\..\target\release"
#endif
#ifndef AppVersion
  #define AppVersion "1.0.1"
#endif

[Setup]
AppId={{6E7B2C1A-5B1F-4C55-9E0B-5A9B5F0C5B11}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
; Per-user install, no admin prompt.
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
; Always show the install folder page, also on upgrades.
DisableDirPage=no
OutputDir=..\..\dist
OutputBaseFilename=snapbun-{#AppVersion}-setup
SetupIconFile=..\..\assets\icon.ico
UninstallDisplayIcon={app}\{#AppExe}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=yes

[Tasks]
Name: "autostart"; Description: "Start {#AppName} with Windows"; GroupDescription: "Options:"
Name: "freeprintscreen"; Description: "Let {#AppName} use the Print Screen key (turns off Windows' own Print Screen shortcut for the Snipping Tool)"; GroupDescription: "Options:"
Name: "desktopicon"; Description: "Desktop shortcut"; GroupDescription: "Options:"; Flags: unchecked
Name: "addtopath"; Description: "Add {#AppName} to PATH, so ""snapbun"" works in a terminal"; GroupDescription: "Options:"; Flags: unchecked

[Files]
Source: "{#BinDir}\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
; Console companion: typing "snapbun" in a terminal runs this first.
Source: "{#BinDir}\snapbun-cli.exe"; DestDir: "{app}"; DestName: "snapbun.com"; Flags: ignoreversion
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion isreadme
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{group}\{#AppName} settings"; Filename: "{app}\{#AppExe}"; Parameters: "settings"
Name: "{group}\Uninstall {#AppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Registry]
; Same value name the app's own "Start with Windows" toggle uses, so they agree.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "{#AppName}"; ValueData: """{app}\{#AppExe}"""; Tasks: autostart; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Control Panel\Keyboard"; ValueType: dword; ValueName: "PrintScreenKeyForSnippingEnabled"; ValueData: 0; Tasks: freeprintscreen

[Run]
; Store the screenshot folder from the wizard in the settings. Runs on every
; install, whether or not the app is started at the end.
Filename: "{app}\{#AppExe}"; Parameters: "__set-save-folder ""{code:SaveFolderArg}"""; Flags: runhidden waituntilterminated; Check: SaveFolderNeedsWriting; StatusMsg: "Saving the screenshot folder..."
Filename: "{app}\{#AppExe}"; Description: "Start {#AppName} now"; Flags: nowait postinstall skipifsilent
; A silent install is the app updating itself (see src/update.rs). The app
; closed itself to make room, so start the new version.
Filename: "{app}\{#AppExe}"; Flags: nowait; Check: WizardSilent

[UninstallRun]
Filename: "{app}\snapbun.com"; Parameters: "quit"; Flags: runhidden; RunOnceId: "QuitApp"
Filename: "{cmd}"; Parameters: "/C timeout /T 2 /NOBREAK >NUL & taskkill /IM {#AppExe} /F"; Flags: runhidden; RunOnceId: "StopApp"

[UninstallDelete]
Type: dirifempty; Name: "{app}"

[Code]
const
  EnvKey = 'Environment';
  // Inno has no constant for the Pictures folder, so ask the shell.
  CSIDL_MYPICTURES = $0027;

var
  SaveFolderPage: TInputDirWizardPage;
  PreviousSaveFolder: string;

procedure InitializeWizard;
begin
  SaveFolderPage := CreateInputDirPage(wpSelectDir,
    'Where should screenshots be saved?',
    'Pick the folder for saved screenshots.',
    'Screenshots are saved here. Recordings go in a Recordings folder inside it.' + #13#10#13#10 +
    'You can change this later in {#AppName}''s settings.',
    False, '');
  SaveFolderPage.Add('');
  PreviousSaveFolder := GetPreviousData('SaveFolder', '');
  if PreviousSaveFolder <> '' then
    SaveFolderPage.Values[0] := PreviousSaveFolder
  else
    SaveFolderPage.Values[0] := AddBackslash(GetShellFolderByCSIDL(CSIDL_MYPICTURES, False)) + 'Screenshots';
end;

procedure RegisterPreviousData(PreviousDataKey: Integer);
begin
  SetPreviousData(PreviousDataKey, 'SaveFolder', SaveFolderPage.Values[0]);
end;

// On an upgrade where the folder wasn't changed on this page, leave the
// settings alone: the user may have picked another folder in the app since.
function SaveFolderNeedsWriting: Boolean;
begin
  Result := (PreviousSaveFolder = '') or
    (CompareText(PreviousSaveFolder, SaveFolderPage.Values[0]) <> 0);
end;

// A trailing backslash before the closing quote would escape it, so drop it
// ("C:\" becomes "C:\.").
function SaveFolderArg(Param: string): string;
begin
  Result := SaveFolderPage.Values[0];
  if (Result <> '') and (Copy(Result, Length(Result), 1) = '\') then
    Result := Result + '.';
end;

function PathHas(Dir: string): Boolean;
var
  Path: string;
begin
  if not RegQueryStringValue(HKCU, EnvKey, 'Path', Path) then
    Path := '';
  Result := Pos(';' + Uppercase(Dir) + ';', ';' + Uppercase(Path) + ';') > 0;
end;

procedure AddToPath(Dir: string);
var
  Path: string;
begin
  if PathHas(Dir) then exit;
  if not RegQueryStringValue(HKCU, EnvKey, 'Path', Path) then
    Path := '';
  if (Path <> '') and (Copy(Path, Length(Path), 1) <> ';') then
    Path := Path + ';';
  RegWriteExpandStringValue(HKCU, EnvKey, 'Path', Path + Dir);
end;

procedure RemoveFromPath(Dir: string);
var
  Path: string;
  P: Integer;
begin
  if not RegQueryStringValue(HKCU, EnvKey, 'Path', Path) then exit;
  Path := ';' + Path + ';';
  P := Pos(';' + Uppercase(Dir) + ';', Uppercase(Path));
  if P = 0 then exit;
  Delete(Path, P, Length(Dir) + 1);
  Path := Copy(Path, 2, Length(Path) - 2);
  RegWriteExpandStringValue(HKCU, EnvKey, 'Path', Path);
end;

// A running exe can't be opened for writing, so this tells us whether the
// old version is still running.
function AppExeInUse: Boolean;
var
  F: TFileStream;
begin
  Result := False;
  if not FileExists(ExpandConstant('{app}\{#AppExe}')) then exit;
  try
    F := TFileStream.Create(ExpandConstant('{app}\{#AppExe}'), fmOpenReadWrite or fmShareExclusive);
    F.Free;
  except
    Result := True;
  end;
end;

procedure WaitForApp(Tries: Integer);
begin
  while AppExeInUse and (Tries > 0) do
  begin
    Sleep(250);
    Tries := Tries - 1;
  end;
end;

// Ends the copy that runs from the install folder, and no other one (a
// portable copy somewhere else keeps going).
procedure EndInstalledApp;
var
  Wmi, List, Proc: Variant;
  I: Integer;
  Exe: string;
begin
  Exe := ExpandConstant('{app}\{#AppExe}');
  try
    Wmi := CreateOleObject('WbemScripting.SWbemLocator');
    List := Wmi.ConnectServer('.', 'root\cimv2').ExecQuery(
      'SELECT * FROM Win32_Process WHERE Name = "{#AppExe}"');
    for I := 0 to List.Count - 1 do
    begin
      Proc := List.ItemIndex(I);
      if not VarIsNull(Proc.ExecutablePath) then
        if CompareText(Proc.ExecutablePath, Exe) = 0 then
          Proc.Terminate;
    end;
  except
    Log('Could not end the running copy: ' + GetExceptionMessage);
  end;
end;

// The running app has to go before its files can be replaced. On a self-update
// it quits by itself. Otherwise it is asked to, and since versions before
// 1.0.1 don't know "quit", it is ended if it's still there after that.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  Result := '';
  if WizardSilent then WaitForApp(12);
  if AppExeInUse then
  begin
    if FileExists(ExpandConstant('{app}\snapbun.com')) then
      Exec(ExpandConstant('{app}\snapbun.com'), 'quit', '', SW_HIDE, ewNoWait, Code);
    WaitForApp(16);
  end;
  if AppExeInUse then
  begin
    EndInstalledApp;
    WaitForApp(20);
  end;
  if AppExeInUse then
    Result := '{#AppName} is still running. Right-click the bunny in the tray, choose Quit, and try again.';
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and WizardIsTaskSelected('addtopath') then
    AddToPath(ExpandConstant('{app}'));
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    RemoveFromPath(ExpandConstant('{app}'));
end;

[Setup]
ChangesEnvironment=yes

[Messages]
FinishedLabel=Setup has installed [name] on your computer.%n%nPress Print Screen to take a screenshot. The bunny in the tray has the rest.
