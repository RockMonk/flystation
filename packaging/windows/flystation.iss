; FlyStation Windows installer (port stage W6, phase B).
;
; Compile with Inno Setup 6 (ISCC.exe) - build-installer.ps1 does this and
; passes /DMyAppVersion from the workspace Cargo.toml (audit P2-10):
;   ISCC /DMyAppVersion=0.3.5-alpha /DStagingDir=..\..\target\package\FlyStation flystation.iss
;
; StagingDir is produced by packaging\windows\package.ps1 (binaries + ViGEmClient.dll
; + licenses + sample profiles). Optional signed driver installers placed in
; StagingDir\drivers are bundled (SHA256-verified by build-installer.ps1) and
; run only when the matching service is absent:
;   drivers\ViGEmBus_1.22.0_x64_x86_arm64.exe   (required for the virtual pad)
;   drivers\HidHide_1.5.230_x64.exe             (optional, physical-pad hiding)
;
; Install/uninstall stop the running UI and daemon first (see [Code]
; StopFlyStation): the daemon shuts down gracefully via the CLI so HidHide
; visibility and virtual pads are restored before the files go away.

; MyAppVersion must be passed via /DMyAppVersion (build-installer.ps1 reads it from Cargo.toml).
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

// Audit 2026-12-18, P2-10: stop FlyStation before files are replaced
// (upgrade install) or removed (uninstall) - running binaries hold file
// locks. Order matters: the UI auto-launches the daemon when it stops
// answering, so kill the UI FIRST, then stop the daemon gracefully via
// the CLI (IPC Shutdown): the daemon's Drop restores HidHide visibility
// and removes the virtual pads. Force-kill is only a fallback - a
// force-killed daemon leaves HidHide leftovers that the next daemon
// start cleans up (see docs/WINDOWS.md). taskkill matches the image name
// across users; the installer is per-machine (admin), so that is intended.
procedure StopFlyStation();
var
  ResultCode: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM flystation-ui.exe /T', '',
       SW_HIDE, ewWaitUntilTerminated, ResultCode);
  if FileExists(ExpandConstant('{app}\flystation-cli.exe')) then
  begin
    // The CLI waits for the daemon to exit (up to ~7 s) and returns 0
    // both on a graceful stop and when no daemon was running.
    if Exec(ExpandConstant('{app}\flystation-cli.exe'), 'stop', '',
            SW_HIDE, ewWaitUntilTerminated, ResultCode) and (ResultCode = 0) then
      Log('FlyStation daemon stopped gracefully (or was not running)')
    else
    begin
      Log('graceful daemon stop failed, force-killing flystationd.exe');
      Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM flystationd.exe /T', '',
           SW_HIDE, ewWaitUntilTerminated, ResultCode);
    end;
  end
  else
    Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM flystationd.exe /T', '',
         SW_HIDE, ewWaitUntilTerminated, ResultCode);
  // Let the OS release file handles before [Files]/uninstall proceeds.
  Sleep(500);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopFlyStation();
  Result := '';
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    StopFlyStation();
end;
