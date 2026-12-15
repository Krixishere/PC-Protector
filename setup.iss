#ifndef AppVersion
  #error AppVersion must be supplied by build.ps1
#endif

[Setup]
AppId=PCProtector
AppName=PC Protector
AppVersion={#AppVersion}
AppVerName=PC Protector {#AppVersion}
AppPublisher=PC Protector
VersionInfoVersion={#AppVersion}.0
VersionInfoDescription=PC Protector Setup
VersionInfoProductName=PC Protector
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DefaultDirName={localappdata}\Programs\PC Protector
UsePreviousAppDir=no
UsePreviousTasks=no
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableWelcomePage=no
MinVersion=10.0
WizardStyle=modern dark hidebevels
WizardImageFile=target\setup-banner.bmp
WizardSmallImageFile=target\setup-small.bmp
WizardImageAlphaFormat=defined
AppPublisherURL=https://github.com/Krixishere/PC-Protector
AppSupportURL=https://github.com/Krixishere/PC-Protector/issues
AppUpdatesURL=https://github.com/Krixishere/PC-Protector/releases
SetupIconFile=target\protector.ico
UninstallDisplayIcon={app}\PC-Protector.exe
OutputDir=dist
OutputBaseFilename=PC-Protector-Setup
Compression=lzma2/max
SolidCompression=yes
AppMutex=Local\StraznikPC_Instancja
SetupMutex=Local\PCProtectorSetup
CloseApplications=no
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Messages]
WelcomeLabel1=Welcome to PC Protector
WelcomeLabel2=Monitor your PC, review unexpected shutdowns and manage memory from one lightweight dashboard.%n%nSetup installs PC Protector for your Windows account. You can choose whether to start monitoring at sign-in. Your settings and saved reports will be kept.
SetupAppRunningError=PC Protector or an earlier version is running.%n%nOpen the system tray, right-click the monitor icon and choose Quit, then click OK to continue.

[Tasks]
Name: "startup"; Description: "Start PC Protector in the system tray when I sign in"; GroupDescription: "Monitoring"; Check: StartupDefault
Name: "startup"; Description: "Start PC Protector in the system tray when I sign in"; GroupDescription: "Monitoring"; Flags: unchecked; Check: not StartupDefault
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts"; Flags: unchecked; Check: not DesktopDefault
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts"; Check: DesktopDefault

[Files]
Source: "LICENSES.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "dist\PC-Protector.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{localappdata}\StraznikPC\config.json"; DestDir: "{localappdata}\PCProtector"; Flags: external skipifsourcedoesntexist onlyifdoesntexist uninsneveruninstall
Source: "{localappdata}\StraznikPC\zgloszone.json"; DestDir: "{localappdata}\PCProtector"; DestName: "incidents.json"; Flags: external skipifsourcedoesntexist onlyifdoesntexist uninsneveruninstall
Source: "{localappdata}\StraznikPC\heartbeat.json"; DestDir: "{localappdata}\PCProtector"; Flags: external skipifsourcedoesntexist onlyifdoesntexist uninsneveruninstall
Source: "{localappdata}\StraznikPC\raporty\*.html"; DestDir: "{localappdata}\PCProtector\Reports"; Flags: external skipifsourcedoesntexist onlyifdoesntexist uninsneveruninstall

[Icons]
Name: "{userprograms}\PC Protector"; Filename: "{app}\PC-Protector.exe"
Name: "{userdesktop}\PC Protector"; Filename: "{app}\PC-Protector.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "PC Protector"; ValueData: """{app}\PC-Protector.exe"" --autostart"; Flags: uninsdeletevalue; Tasks: startup
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueName: "PC Protector"; Flags: deletevalue uninsdeletevalue; Tasks: not startup

[Run]
Filename: "{app}\PC-Protector.exe"; Description: "Open PC Protector"; Flags: nowait postinstall skipifsilent

[Code]
const
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  ApprovedKey = 'Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run';

function LegacyStartup: Boolean;
var
  Command: String;
begin
  Result := RegQueryStringValue(HKCU, RunKey, 'StraznikPC', Command) and
    (CompareText(Command, ExpandConstant('"{localappdata}\Programs\StraznikPC\straznik-pc.exe" --autostart')) = 0);
end;

function Blocked(Name: String): Boolean;
var
  Data: AnsiString;
begin
  Result := False;
  if RegQueryBinaryValue(HKCU, ApprovedKey, Name, Data) then
    if Length(Data) > 0 then Result := (Ord(Data[1]) and 1) <> 0;
end;

function StartupDefault: Boolean;
begin
  if RegValueExists(HKCU, RunKey, 'PC Protector') then
    Result := not Blocked('PC Protector')
  else if FileExists(ExpandConstant('{app}\PC-Protector.exe')) then
    Result := False
  else if LegacyStartup then
    Result := not Blocked('StraznikPC')
  else
    Result := False;
end;

function DesktopDefault: Boolean;
begin
  Result := FileExists(ExpandConstant('{userdesktop}\PC Protector.lnk')) or
    not FileExists(ExpandConstant('{app}\PC-Protector.exe'));
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
  begin
    if WizardIsTaskSelected('startup') and Blocked('PC Protector') then
      RegDeleteValue(HKCU, ApprovedKey, 'PC Protector');
    if LegacyStartup then
      RegDeleteValue(HKCU, RunKey, 'StraznikPC');
  end;
end;
