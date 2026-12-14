#ifndef Version
#error Version is required
#endif
[Setup]
AppId={{2F7D928B-814E-49F3-B14D-B62BD82C56C9}
AppName=Splitter
AppVersion={#Version}
AppPublisher=Splitter
VersionInfoVersion={#Version}.0
VersionInfoDescription=Splitter Setup
DefaultDirName={autopf}\Splitter
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=no
PrivilegesRequired=admin
PrivilegesRequiredOverridesAllowed=commandline
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir=..\release
#ifdef UpdateName
OutputBaseFilename={#UpdateName}
#else
OutputBaseFilename=Splitter-Setup
#endif
SetupIconFile=Splitter.ico
WizardStyle=modern dark
WizardSmallImageFile=Splitter.png
WizardImageFile=Splitter.png
WizardImageStretch=no
WizardImageBackColor=$202020
UninstallDisplayIcon={app}\Splitter.exe
Compression=lzma2/fast
SolidCompression=no
CloseApplications=yes
RestartApplications=no
SetupLogging=yes
Uninstallable=not IsPortable
CreateUninstallRegKey=not IsPortable

[Files]
Source: "Splitter.ico"; DestDir: "{app}"; DestName: "Splitter-Ring.ico"; Flags: ignoreversion
#ifndef UpdateName
Source: "..\target\WebView2.exe"; Flags: dontcopy nocompression
#endif
Source: "..\release\Splitter\Splitter.exe"; DestDir: "{app}"; Flags: ignoreversion
#ifndef AppOnly
Source: "..\release\Splitter\sing-box.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\release\Splitter\libcronet.dll"; DestDir: "{app}"; Flags: ignoreversion
#endif
Source: "..\release\Splitter\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\release\Splitter\LICENSE-Lucide.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\release\Splitter\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Splitter"; Filename: "{app}\Splitter.exe"; WorkingDir: "{app}"; IconFilename: "{app}\Splitter-Ring.ico"; AppUserModelID: "Sajadath.Splitter.Desktop"

[Run]
Filename: "{app}\Splitter.exe"; Parameters: "--handoff"; Flags: nowait; Check: IsUpdate
Filename: "{app}\Splitter.exe"; Description: "Open Splitter"; Flags: postinstall nowait skipifsilent runasoriginaluser

[Messages]
#ifdef UpdateName
WizardInstalling=Updating Splitter
InstallingLabel=Installing Splitter {#Version}. Splitter will reopen when the update finishes.
#endif
WizardReady=Install Splitter
ReadyLabel1=Choose which connection each Windows app uses.
ReadyLabel2a=Select Install to set up Splitter on this computer.
FinishedHeadingLabel=Splitter is ready
FinishedLabel=Find Splitter in the Start menu. Windows requests administrator access at launch.

[Code]
const
  Client = 'Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';

function IsPortable: Boolean;
begin
  Result := ExpandConstant('{param:PORTABLE|0}') = '1';
end;

function IsUpdate: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:SPLITTERUPDATE|0}') = '1');
end;

function HasRuntime: Boolean;
var V: String;
begin
  Result := RegQueryStringValue(HKLM32, Client, 'pv', V) and (V <> '') and (V <> '0.0.0.0');
  if not Result and not IsAdminInstallMode then
    Result := RegQueryStringValue(HKCU, Client, 'pv', V) and (V <> '') and (V <> '0.0.0.0');
end;

function UpdateReadyMemo(Space, NewLine, UserInfo, DirInfo, SetupType, Components, Group, Tasks: String): String;
begin
  Result := 'Splitter  {#Version}    /    Windows x64' + NewLine + NewLine +
    'Install location' + NewLine + Space + WizardDirValue + NewLine + NewLine +
    'Included' + NewLine + Space + 'Splitter and routing engine' + NewLine + Space + 'Start menu shortcut';
  if not HasRuntime then Result := Result + NewLine + Space + 'Microsoft Edge WebView2 Runtime';
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var Status: Integer;
begin
  Result := '';
  if RegKeyExists(HKLM64, 'SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{E05532D1-9B0C-42F9-BED3-B6D57F55C046}') then begin
    Result := 'Uninstall the previous MSI edition of Splitter in Windows Settings before continuing. Saved rules are retained.';
    exit;
  end;
#ifdef UpdateName
  if not FileExists(ExpandConstant('{app}\Splitter.exe')) then
    Result := 'This package requires an existing Splitter installation.';
#else
  if HasRuntime then exit;
  WizardForm.PreparingLabel.Caption := 'Installing Microsoft Edge WebView2 Runtime...';
  ExtractTemporaryFile('WebView2.exe');
  if not Exec(ExpandConstant('{tmp}\WebView2.exe'), '/silent /install', '', SW_HIDE, ewWaitUntilTerminated, Status) or not HasRuntime then
    Result := 'WebView2 could not be installed. Install Microsoft Edge WebView2 Runtime and retry. Code: ' + IntToStr(Status);
#endif
end;
