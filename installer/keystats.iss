; Installateur KeyStats (Inno Setup 6). Compilation : build-release.ps1 (ou iscc installer\keystats.iss)
#ifndef CoreExe
  #define CoreExe "keystats-core.exe"
#endif
#define AppVer "0.2.0"

[Setup]
AppId={{8D3C2E64-5B7A-4F0E-9C21-6A4F1B7E2D90}
AppName=KeyStats
AppVersion={#AppVer}
AppPublisher=KeyStats
DefaultDirName={autopf}\KeyStats
DefaultGroupName=KeyStats
PrivilegesRequired=lowest
OutputDir=..\dist
OutputBaseFilename=KeyStats-Setup-{#AppVer}
SetupIconFile=..\crates\keystats-ui\assets\icon.ico
UninstallDisplayIcon={app}\keystats-ui.exe
Compression=lzma2
SolidCompression=yes
ArchitecturesInstallIn64BitMode=x64compatible
WizardStyle=modern
DisableProgramGroupPage=yes

[Languages]
Name: "french"; MessagesFile: "compiler:Languages\French.isl"

[Tasks]
Name: "autostart"; Description: "Lancer KeyStats au démarrage de Windows"; GroupDescription: "Options :"
Name: "desktopicon"; Description: "Créer un raccourci sur le Bureau"; GroupDescription: "Options :"; Flags: unchecked

[Files]
Source: "..\dist\keystats-tray.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\keystats-ui.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\{#CoreExe}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\KeyStats"; Filename: "{app}\keystats-ui.exe"
Name: "{autodesktop}\KeyStats"; Filename: "{app}\keystats-ui.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "KeyStats"; ValueData: """{app}\keystats-tray.exe"""; Tasks: autostart

[Run]
Filename: "{app}\keystats-tray.exe"; Description: "Lancer KeyStats maintenant"; Flags: nowait postinstall skipifsilent

[Code]
procedure StopAll;
var rc: Integer;
begin
  { arrêt en douceur d'abord (l'enregistreur écrit toutes les 60 s), forcé ensuite }
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/IM keystats-ui.exe /IM {#CoreExe}', '', SW_HIDE, ewWaitUntilTerminated, rc);
  Sleep(3000);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM keystats-tray.exe /IM keystats-ui.exe /IM {#CoreExe}', '', SW_HIDE, ewWaitUntilTerminated, rc);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopAll;
  Result := '';
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then StopAll;
  if CurUninstallStep = usPostUninstall then
    RegDeleteValue(HKEY_CURRENT_USER, 'Software\Microsoft\Windows\CurrentVersion\Run', 'KeyStats');
end;
