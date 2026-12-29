; Inno Setup 6 installer script for champy_pc (Windows x64)
; Build via: iscc /DAppVersion=0.1.0 /DStageDir=..\dist\setup-stage installer\champy_pc.iss

#ifndef AppVersion
  #define AppVersion "0.2.0"
#endif

#ifndef StageDir
  #define StageDir "..\dist\setup-stage"
#endif

#ifndef OutputDir
  #define OutputDir "..\dist"
#endif

#define AppName "champy_pc"
#define AppPublisher "dizofdx"
#define AppURL "https://github.com/dizofdx/champy_pc"
#define AppExeName "champy.exe"
#define ServiceExeName "champy-service.exe"
#define ServiceName "ChampyVpnService"

[Setup]
AppId={{8F9C4E2A-61D3-4B7E-9A51-3E4D2B7C8F10}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL={#AppURL}
AppSupportURL={#AppURL}/issues
AppUpdatesURL={#AppURL}/releases
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin
OutputDir={#OutputDir}
OutputBaseFilename=champy_pc-{#AppVersion}-windows-x64-setup
SetupIconFile=champy_pc.ico
UninstallDisplayIcon={app}\{#AppExeName}
UninstallDisplayName={#AppName}
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
LicenseFile=..\LICENSE
CloseApplications=force
RestartApplications=no
MinVersion=10.0.17763

[Languages]
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
russian.TaskDesktop=Создать ярлык на рабочем столе
english.TaskDesktop=Create a desktop shortcut
russian.TaskAutostart=Запускать вместе с Windows (свёрнутым в трей)
english.TaskAutostart=Start automatically with Windows (minimized to tray)
russian.TaskService=Установить службу ChampyVpnService (Native TUN без запросов UAC)
english.TaskService=Install ChampyVpnService (Native TUN without repeated UAC prompts)
russian.TaskUriSchemes=Ассоциировать ссылки vless://, vmess://, trojan://, hy2:// с champy_pc
english.TaskUriSchemes=Associate vless://, vmess://, trojan://, hy2:// links with champy_pc
russian.RemoveUserData=Удалить локальные настройки, базы подписок и кэш в %LOCALAPPDATA%\dizofdx\champy_pc?
english.RemoveUserData=Delete local settings, subscription databases, and cache in %LOCALAPPDATA%\dizofdx\champy_pc?

[Tasks]
Name: "desktopicon"; Description: "{cm:TaskDesktop}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "autostart"; Description: "{cm:TaskAutostart}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "installservice"; Description: "{cm:TaskService}"; GroupDescription: "Native TUN:"
Name: "urischemes"; Description: "{cm:TaskUriSchemes}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#StageDir}\{#AppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\{#ServiceExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\xray.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\wintun.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\geoip.dat"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\geosite.dat"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\asset-hashes.json"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\THIRD_PARTY_LICENSES.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\licenses\*"; DestDir: "{app}\licenses"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExeName}"; IconFilename: "{app}\{#AppExeName}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; IconFilename: "{app}\{#AppExeName}"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "{#AppName}"; ValueData: """{app}\{#AppExeName}"" --minimized"; Flags: uninsdeletevalue; Tasks: autostart
; Unconditional champy:// URL scheme registration
Root: HKCU; Subkey: "Software\Classes\champy"; ValueType: string; ValueName: ""; ValueData: "URL:champy_pc Protocol"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\champy"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\champy\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExeName}"" ""%1"""
; Optional proxy URI schemes
Root: HKCU; Subkey: "Software\Classes\vless"; ValueType: string; ValueName: ""; ValueData: "URL:VLESS Protocol"; Flags: uninsdeletekey; Tasks: urischemes
Root: HKCU; Subkey: "Software\Classes\vless"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""; Tasks: urischemes
Root: HKCU; Subkey: "Software\Classes\vless\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExeName}"" ""%1"""; Tasks: urischemes
Root: HKCU; Subkey: "Software\Classes\vmess"; ValueType: string; ValueName: ""; ValueData: "URL:VMess Protocol"; Flags: uninsdeletekey; Tasks: urischemes
Root: HKCU; Subkey: "Software\Classes\vmess"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""; Tasks: urischemes
Root: HKCU; Subkey: "Software\Classes\vmess\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExeName}"" ""%1"""; Tasks: urischemes
Root: HKCU; Subkey: "Software\Classes\trojan"; ValueType: string; ValueName: ""; ValueData: "URL:Trojan Protocol"; Flags: uninsdeletekey; Tasks: urischemes
Root: HKCU; Subkey: "Software\Classes\trojan"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""; Tasks: urischemes
Root: HKCU; Subkey: "Software\Classes\trojan\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExeName}"" ""%1"""; Tasks: urischemes
Root: HKCU; Subkey: "Software\Classes\hy2"; ValueType: string; ValueName: ""; ValueData: "URL:Hysteria2 Protocol"; Flags: uninsdeletekey; Tasks: urischemes
Root: HKCU; Subkey: "Software\Classes\hy2"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""; Tasks: urischemes
Root: HKCU; Subkey: "Software\Classes\hy2\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExeName}"" ""%1"""; Tasks: urischemes

[Run]
Filename: "{app}\{#ServiceExeName}"; Parameters: "--install"; Flags: runhidden waituntilterminated; Tasks: installservice
Filename: "{app}\{#AppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(AppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\{#ServiceExeName}"; Parameters: "--uninstall"; Flags: runhidden waituntilterminated; RunOnceId: "UninstallChampyService"

[Code]
procedure StopRunningProcesses();
var
  ResultCode: Integer;
begin
  Exec(ExpandConstant('{sys}\sc.exe'), 'stop {#ServiceName}', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM {#AppExeName}', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM {#ServiceExeName}', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM xray.exe', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Sleep(400);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopRunningProcesses();
  Result := '';
end;

function InitializeUninstall(): Boolean;
begin
  StopRunningProcesses();
  Result := True;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  ResultCode: Integer;
  DataDir: String;
begin
  if CurUninstallStep = usUninstall then
  begin
    Exec(ExpandConstant('{sys}\sc.exe'), 'delete {#ServiceName}', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  end;
  if (CurUninstallStep = usPostUninstall) and (not UninstallSilent) then
  begin
    DataDir := ExpandConstant('{localappdata}\dizofdx\champy_pc');
    if DirExists(DataDir) then
    begin
      if MsgBox(CustomMessage('RemoveUserData'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
      begin
        DelTree(DataDir, True, True, True);
      end;
    end;
  end;
end;
