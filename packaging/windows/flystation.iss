; FlyStation Windows installer (port stage W6, phase B).
;
; Compile with Inno Setup 6 (ISCC.exe):
;   ISCC /DMyAppVersion=0.1.1-alpha /DStagingDir=..\..\target\package\FlyStation flystation.iss
;
; StagingDir is produced by packaging\windows\package.ps1 (binaries + ViGEmClient.dll
; + licenses + profiles). Optional signed driver installers placed in
; StagingDir\drivers are bundled and run only when the matching service is absent:
;   drivers\ViGEmBus_1.22.0_x64_x86_arm64.exe   (required for the virtual pad)
;   drivers\HidHide_1.5.230_x64.exe             (optional, physical-pad hiding)

#ifndef MyAppVersion
#define MyAppVersion "0.1.1-alpha"
#endif
#ifndef StagingDir
#define StagingDir "..\..\target\package\FlyStation"
#endif

[Setup]
AppId={{7E9B4C2A-5D3F-4A61-9C8E-1F2D3A4B5C6D}
AppName=FlyStation
AppVersion={#MyAppVersion}
AppPublisher=RockMonk
AppPublisherURL=https://github.com/RockMonk/flystation
DefaultDirName={autopf}\FlyStation
DefaultGroupName=FlyStation
DisableProgramGroupPage=yes
OutputDir=..\..\target\package
OutputBaseFilename=FlyStation-Setup-x64
Compression=lzma2
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin
WizardStyle=modern
UninstallDisplayIcon={app}\flystation-ui.exe
LicenseFile={#StagingDir}\LICENSE

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "autostart"; Description: "Start FlyStation automatically with Windows"; GroupDescription: "Startup:"

[Files]
Source: "{#StagingDir}\flystationd.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StagingDir}\flystation-ui.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StagingDir}\flystation-cli.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StagingDir}\ViGEmClient.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StagingDir}\ViGEmClient-LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StagingDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StagingDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StagingDir}\README.ru.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StagingDir}\WINDOWS.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StagingDir}\profiles\*"; DestDir: "{app}\profiles"; Flags: ignoreversion recursesubdirs
#if FileExists(StagingDir + "\drivers\ViGEmBus_1.22.0_x64_x86_arm64.exe")
Source: "{#StagingDir}\drivers\ViGEmBus_1.22.0_x64_x86_arm64.exe"; DestDir: "{tmp}"; Flags: deleteafterinstall
#endif
#if FileExists(StagingDir + "\drivers\HidHide_1.5.230_x64.exe")
Source: "{#StagingDir}\drivers\HidHide_1.5.230_x64.exe"; DestDir: "{tmp}"; Flags: deleteafterinstall
#endif

[Icons]
Name: "{group}\FlyStation"; Filename: "{app}\flystation-ui.exe"
Name: "{group}\Uninstall FlyStation"; Filename: "{uninstallexe}"
Name: "{autodesktop}\FlyStation"; Filename: "{app}\flystation-ui.exe"; Tasks: desktopicon

[Registry]
Root: HKLM; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "FlyStation"; ValueData: """{app}\flystation-ui.exe"""; Flags: uninsdeletevalue; Tasks: autostart

[Run]
#if FileExists(StagingDir + "\drivers\ViGEmBus_1.22.0_x64_x86_arm64.exe")
Filename: "{tmp}\ViGEmBus_1.22.0_x64_x86_arm64.exe"; Parameters: "/passive /norestart"; StatusMsg: "Installing ViGEmBus driver..."; Check: not IsViGEmBusInstalled; Flags: skipifsilent
#endif
#if FileExists(StagingDir + "\drivers\HidHide_1.5.230_x64.exe")
Filename: "{tmp}\HidHide_1.5.230_x64.exe"; Parameters: "/passive /norestart"; StatusMsg: "Installing HidHide driver..."; Check: not IsHidHideInstalled; Flags: skipifsilent
#endif
Filename: "{app}\flystation-ui.exe"; Description: "{cm:LaunchProgram,FlyStation}"; Flags: nowait postinstall skipifsilent

[Code]
function IsServiceInstalled(name: String): Boolean;
begin
  Result := RegKeyExists(HKLM, 'SYSTEM\CurrentControlSet\Services\' + name);
end;

function IsViGEmBusInstalled(): Boolean;
begin
  Result := IsServiceInstalled('ViGEmBus');
end;

function IsHidHideInstalled(): Boolean;
begin
  Result := IsServiceInstalled('HidHide');
end;
