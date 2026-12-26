; The installer for one user, which needs no administrator rights. Compile it from the root of the repository:
;   ISCC /DVersion=8.0.0 /DArch=x64 packaging\windows\ResourceMon.iss
; It takes the programs from target\release and THIRD-PARTY.html from the root.

#ifndef Version
  #error Give the version with /DVersion=
#endif
#ifndef Arch
  #error Give x64 or arm64 with /DArch=
#endif
#define Root "..\.."
#define Page "https://github.com/galenblakeman/ResourceMon"

[Setup]
AppId={{3B8B3844-60A2-48FA-AEAA-5072743B972D}
AppName=ResourceMon
AppVersion={#Version}
AppPublisher=Galen Blakeman
AppPublisherURL={#Page}
DefaultDirName={localappdata}\Programs\ResourceMon
PrivilegesRequired=lowest
#if Arch == "arm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
#else
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#endif
MinVersion=10.0
; Closes ResourceMon and an MCP server that a client started, so that their files can be replaced.
CloseApplications=yes
RestartApplications=no
ChangesEnvironment=yes
DisableProgramGroupPage=yes
LicenseFile={#Root}\LICENSE
SetupIconFile={#Root}\crates\resourcemon-desktop\assets\icon.ico
UninstallDisplayIcon={app}\resourcemon-desktop.exe
OutputDir={#Root}\target\packages
OutputBaseFilename=ResourceMon-{#Version}-Setup-{#Arch}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
#ifdef Sign
; Signs the installer and its uninstaller with the command that /Ssign= gives.
SignTool=sign
#endif

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
Name: "ja"; MessagesFile: "compiler:Languages\Japanese.isl"
Name: "ko"; MessagesFile: "compiler:Languages\Korean.isl"
Name: "pl"; MessagesFile: "compiler:Languages\Polish.isl"
Name: "ptbr"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"
; Not part of Inno Setup's own languages. From its repository at version 6.7.3, Files/Languages/Unofficial, under InnoSetup-license.txt.
Name: "zhhans"; MessagesFile: "ChineseSimplified.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked
Name: "path"; Description: "Run the command line as ""resourcemon"" in any folder (adds to PATH)"
Name: "service"; Description: "Install the background service. It records history while ResourceMon is closed and shows each program's network and disk use. With the PawnIO driver, it also shows sensor data such as temperatures and fan speeds. Windows will ask for administrator permission. You can remove it later in Preferences."; GroupDescription: "Optional:"; Flags: unchecked; Check: not HasService

[Files]
Source: "{#Root}\target\release\resourcemon-desktop.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\target\release\resourcemon.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\target\release\resourcemon-mcp.exe"; DestDir: "{app}"; Flags: ignoreversion
; Only lies here, until the task above or Preferences installs it as a service.
Source: "{#Root}\target\release\resourcemon-service.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\THIRD-PARTY.html"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\ResourceMon"; Filename: "{app}\resourcemon-desktop.exe"
Name: "{userdesktop}\ResourceMon"; Filename: "{app}\resourcemon-desktop.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}"; Tasks: path; Check: not OnPath
; The app writes this when it is told to start at sign-in.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "ResourceMon"; Flags: dontcreatekey uninsdeletevalue

[Run]
Filename: "{app}\resourcemon-desktop.exe"; Description: "{cm:LaunchProgram,ResourceMon}"; Flags: nowait postinstall skipifsilent
; After an update that the app started.
Filename: "{app}\resourcemon-desktop.exe"; Flags: nowait; Check: Reopen

[Code]
var
  TasksShown: Boolean;

function HasService: Boolean;
begin
  Result := FileExists(ExpandConstant('{commonpf64}\ResourceMon Background\resourcemon-service.exe'));
end;

{ Setup remembers the tasks of the last time. Someone who removed the service since then must choose it again. }
procedure CurPageChanged(CurPageID: Integer);
begin
  if (CurPageID <> wpSelectTasks) or TasksShown then
    Exit;
  TasksShown := True;
  WizardSelectTasks('!service');
end;

{ Not in a silent update, which must not ask for an administrator. }
procedure CurStepChanged(CurStep: TSetupStep);
var
  Code: Integer;
begin
  if (CurStep <> ssPostInstall) or WizardSilent or not WizardIsTaskSelected('service') then
    Exit;
  WizardForm.StatusLabel.Caption := 'Installing the background service...';
  if not Exec(ExpandConstant('{app}\resourcemon-service.exe'), 'ask-install', '', SW_HIDE, ewWaitUntilTerminated, Code) or (Code <> 0) then
    MsgBox('ResourceMon is installed, but the background service is not. You can try again in ResourceMon, in Preferences > Background service.', mbInformation, MB_OK);
end;

function Reopen: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:REOPEN|0}') = '1');
end;

{ The place of the folder in the user's PATH, or 0. Paths gets a semicolon at both ends. }
function Find(var Paths: string): Integer;
begin
  if not RegQueryStringValue(HKCU, 'Environment', 'Path', Paths) then
    Paths := '';
  Paths := ';' + Paths + ';';
  Result := Pos(';' + Lowercase(ExpandConstant('{app}')) + ';', Lowercase(Paths));
end;

function OnPath: Boolean;
var
  Paths: string;
begin
  Result := Find(Paths) > 0;
end;

function InitializeUninstall: Boolean;
begin
  Result := True;
  if HasService then
    Result := SuppressibleMsgBox('The background service of ResourceMon is still installed. To remove it, open ResourceMon and use Preferences > Background service first.' + #13#10#13#10 + 'Uninstall ResourceMon and keep the service?', mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDYES) = IDYES;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Paths: string;
  Start: Integer;
begin
  if CurUninstallStep <> usPostUninstall then
    Exit;
  Start := Find(Paths);
  if Start = 0 then
    Exit;
  Delete(Paths, Start, Length(ExpandConstant('{app}')) + 1);
  RegWriteExpandStringValue(HKCU, 'Environment', 'Path', Copy(Paths, 2, Length(Paths) - 2));
end;
