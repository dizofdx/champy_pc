!include "MUI2.nsh"

!define APP_NAME "champy_pc"
!define APP_PUBLISHER "dizofdx"
!define APP_VERSION "0.1.0"
!define APP_EXE "champy.exe"
!define SERVICE_EXE "champy-service.exe"
!define SERVICE_NAME "ChampyVpnService"

Name "${APP_NAME} ${APP_VERSION}"
OutFile "..\..\dist\champy_pc-${APP_VERSION}-setup-x64.exe"
InstallDir "$PROGRAMFILES64\${APP_NAME}"
RequestExecutionLevel admin
Unicode True

!define MUI_ABORTWARNING
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "..\..\LICENSE"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Russian"
!insertmacro MUI_LANGUAGE "English"

Section "champy_pc (Core + UI)" SecCore
  SectionIn RO
  SetOutPath "$INSTDIR"
  File "..\..\dist\stage\champy.exe"
  File "..\..\dist\stage\champy-service.exe"
  File "..\..\dist\stage\xray.exe"
  File "..\..\dist\stage\wintun.dll"
  File "..\..\dist\stage\geoip.dat"
  File "..\..\dist\stage\geosite.dat"
  File "..\..\dist\stage\asset-hashes.json"

  SetOutPath "$INSTDIR\licenses"
  File /r "..\..\dist\stage\licenses\*.*"

  CreateDirectory "$SMPROGRAMS\${APP_NAME}"
  CreateShortcut "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}"
  CreateShortcut "$DESKTOP\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}"

  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_NAME}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_NAME}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_NAME}" "Publisher" "${APP_PUBLISHER}"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_NAME}" "UninstallString" "$INSTDIR\uninstall.exe"
  WriteUninstaller "$INSTDIR\uninstall.exe"
SectionEnd

Section "Установить службу ChampyVpnService (TUN без UAC)" SecService
  nsExec::ExecToLog '"$INSTDIR\${SERVICE_EXE}" --install'
SectionEnd

Section "Uninstall"
  nsExec::ExecToLog '"$INSTDIR\${SERVICE_EXE}" --uninstall'
  Delete "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk"
  RMDir "$SMPROGRAMS\${APP_NAME}"
  Delete "$DESKTOP\${APP_NAME}.lnk"
  RMDir /r "$INSTDIR\licenses"
  Delete "$INSTDIR\champy.exe"
  Delete "$INSTDIR\champy-service.exe"
  Delete "$INSTDIR\xray.exe"
  Delete "$INSTDIR\wintun.dll"
  Delete "$INSTDIR\geoip.dat"
  Delete "$INSTDIR\geosite.dat"
  Delete "$INSTDIR\asset-hashes.json"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_NAME}"
SectionEnd
