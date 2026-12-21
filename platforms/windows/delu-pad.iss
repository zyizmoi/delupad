#ifndef AppVersion
  #define AppVersion "0.2.0-beta.4"
#endif
#ifndef AppSource
  #define AppSource "..\..\target\dist"
#endif

[Setup]
AppId={{59DC98EE-A136-40C9-A7BD-EB0CC50E37C2}
AppName=Delupad
AppVersion={#AppVersion}
AppPublisher=Delupad
AppPublisherURL=https://github.com/delu-pad/delu-pad
AppComments=A writing app with an AI that questions your drafts but never writes a word.
VersionInfoDescription=A writing app with an AI that questions your drafts but never writes a word.
DefaultDirName={localappdata}\Programs\Delupad
DisableDirPage=no
DisableProgramGroupPage=yes
DisableWelcomePage=yes
DisableReadyPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir=..\..\dist\windows
OutputBaseFilename=delu-pad-{#AppVersion}-windows-x64-setup
SetupIconFile=..\..\apps\delu-pad\assets\branding\app-icon.ico
UninstallDisplayIcon={app}\delu-pad.exe
WizardStyle=modern light
WizardSmallImageFile=wizard-logo.bmp
WizardSmallImageBackColor=$FFFFFF
WizardImageStretch=no
WizardSizePercent=105,105
Compression=lzma2
SolidCompression=yes
CloseApplications=yes
RestartApplications=no
ChangesAssociations=yes
; The delu command on the user's PATH (task addtopath): running programs hear of it.
ChangesEnvironment=yes
SetupLogging=yes
#ifdef Signed
SignTool=delupad
SignedUninstaller=yes
SignedUninstallerDir={#AppSource}
#endif

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Messages]
SelectDirLabel3=Choose an install folder. Your notes are stored separately.
SelectTasksLabel2=Make Delupad easier to reach.
FinishedLabel=Delupad is ready.

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked
Name: "addtopath"; Description: "Add the delu command to PATH (for the terminal and AI agents)"

[Files]
Source: "{#AppSource}\delu-pad.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#AppSource}\delu.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#AppSource}\vcruntime140.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"
Source: "..\..\THIRD_PARTY_NOTICES.md"; DestDir: "{app}"
Source: "..\..\THIRD_PARTY.md"; DestDir: "{app}"

; The shortcuts were named Delu Pad before 0.2.1 (Delupad since the rename); both spellings are
; deleted here, the old one because pre-0.2.1 installs still carry it (guard brand allows this file).
[InstallDelete]
Type: files; Name: "{userprograms}\Delu Pad.lnk"
Type: files; Name: "{userdesktop}\Delu Pad.lnk"
Type: files; Name: "{userprograms}\Delupad.lnk"
Type: files; Name: "{userdesktop}\Delupad.lnk"

[Icons]
Name: "{userprograms}\Delupad"; Filename: "{app}\delu-pad.exe"; WorkingDir: "{app}"
Name: "{userdesktop}\Delupad"; Filename: "{app}\delu-pad.exe"; WorkingDir: "{app}"; Tasks: desktopicon

; "Open with" for Markdown files and folders (not the default app): they are edited in place.
[Registry]
Root: HKA; Subkey: "Software\Classes\DeluPad.Markdown"; ValueType: string; ValueName: ""; ValueData: "Markdown"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\DeluPad.Markdown\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\delu-pad.exe,0"
Root: HKA; Subkey: "Software\Classes\DeluPad.Markdown\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\delu-pad.exe"" ""%1"""
Root: HKA; Subkey: "Software\Classes\.md\OpenWithProgids"; ValueType: string; ValueName: "DeluPad.Markdown"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.markdown\OpenWithProgids"; ValueType: string; ValueName: "DeluPad.Markdown"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\Applications\delu-pad.exe\SupportedTypes"; ValueType: string; ValueName: ".md"; ValueData: ""; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Applications\delu-pad.exe\SupportedTypes"; ValueType: string; ValueName: ".markdown"; ValueData: ""
; Folders: "Open with Delupad" in the Explorer's context menu, listed under 本机文件.
Root: HKA; Subkey: "Software\Classes\Directory\shell\DeluPad"; ValueType: string; ValueName: ""; ValueData: "Open with Delupad"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Directory\shell\DeluPad"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\delu-pad.exe,0"
Root: HKA; Subkey: "Software\Classes\Directory\shell\DeluPad\command"; ValueType: string; ValueName: ""; ValueData: """{app}\delu-pad.exe"" ""%1"""
; delu:// links (`delu open`): they only navigate, see crates/delu-doc/src/app_url.rs.
Root: HKA; Subkey: "Software\Classes\delu"; ValueType: string; ValueName: ""; ValueData: "URL:Delupad link"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\delu"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\delu\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\delu-pad.exe,0"
Root: HKA; Subkey: "Software\Classes\delu\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\delu-pad.exe"" ""%1"""

[Run]
Filename: "{app}\delu-pad.exe"; Description: "Launch Delupad"; Flags: nowait postinstall skipifsilent
; The in-app updater installs silently with /UPDATE=1 and expects the app back afterwards.
Filename: "{app}\delu-pad.exe"; Flags: nowait; Check: IsUpdate

[Code]
function IsUpdate: Boolean;
begin
  Result := ExpandConstant('{param:UPDATE|0}') = '1';
end;

// The install folder on the current user's PATH (HKCU\Environment), once however
// often it is installed; taken off again on uninstall, or when the task is unticked.
const EnvKey = 'Environment';

function PathPos(Paths, Dir: String): Integer;
begin
  Result := Pos(';' + Uppercase(Dir) + ';', ';' + Uppercase(Paths) + ';');
end;

procedure AddToPath(Dir: String);
var Paths: String;
begin
  if not RegQueryStringValue(HKCU, EnvKey, 'Path', Paths) then Paths := '';
  if PathPos(Paths, Dir) > 0 then exit;
  if (Paths <> '') and (Paths[Length(Paths)] <> ';') then Paths := Paths + ';';
  RegWriteExpandStringValue(HKCU, EnvKey, 'Path', Paths + Dir);
end;

procedure RemoveFromPath(Dir: String);
var Paths: String; At: Integer;
begin
  if not RegQueryStringValue(HKCU, EnvKey, 'Path', Paths) then exit;
  At := PathPos(Paths, Dir);
  if At = 0 then exit;
  Paths := ';' + Paths + ';';
  Delete(Paths, At, Length(Dir) + 1);
  RegWriteExpandStringValue(HKCU, EnvKey, 'Path', Copy(Paths, 2, Length(Paths) - 2));
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    if WizardIsTaskSelected('addtopath') then AddToPath(ExpandConstant('{app}')) else RemoveFromPath(ExpandConstant('{app}'));
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then RemoveFromPath(ExpandConstant('{app}'));
end;

procedure InitializeWizard;
begin
  WizardForm.Caption := 'Delupad';
end;
