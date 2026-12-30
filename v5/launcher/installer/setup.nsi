Unicode true
!include "LogicLib.nsh"
!include "FileFunc.nsh"
!include "MUI2.nsh"
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\07122ce9-2e69-568a-b86c-28b264da7299"
Name "明日之后画质启动器"
OutFile "${OUTFILE}"
RequestExecutionLevel user
InstallDir "$TEMP\LA5-install-target-unset"
ShowInstDetails show
SetCompressor /SOLID lzma
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "明日之后画质启动器"
VIAddVersionKey "FileDescription" "明日之后画质启动器安装程序"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
!define MUI_ABORTWARNING
!insertmacro MUI_PAGE_LICENSE "${PAYLOAD}\LICENSE.txt"
!ifndef FIXTURE
!define MUI_PAGE_CUSTOMFUNCTION_PRE DirectoryPre
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE DirectoryLeave
!insertmacro MUI_PAGE_DIRECTORY
!endif
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"
Var UpdateFlag
Var UseDefault
Var Registered
Function .onInit
  StrCpy $UpdateFlag "Install"
  StrCpy $UseDefault "0"
  StrCpy $Registered "0"
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "--updated" $R1
  ${IfNot} ${Errors}
    StrCpy $UpdateFlag "Update"
  ${EndIf}
  StrCmp $INSTDIR "$TEMP\LA5-install-target-unset" 0 target_selected
  StrCpy $UseDefault "1"
  ; On the silent legacy command, PowerShell resolves the registered path,
  ; including absent InstallLocation, rather than trusting any default.
  StrCpy $INSTDIR "$LOCALAPPDATA\Programs\lifeafter-graphics-launcher"
  target_selected:
  !ifndef FIXTURE
    ReadRegStr $R2 HKCU "${KEY}" "DisplayIcon"
    ${If} $R2 != ""
      StrCpy $Registered "1"
      ${If} $UseDefault == "1"
        ReadRegStr $R3 HKCU "${KEY}" "InstallLocation"
        ${If} $R3 == ""
          ${GetParent} "$R2" $R3
        ${EndIf}
        StrCpy $INSTDIR $R3
      ${EndIf}
    ${EndIf}
  !endif
FunctionEnd
!ifndef FIXTURE
Function DirectoryPre
  ${If} $Registered == "1"
  ${OrIf} $UpdateFlag == "Update"
    Abort
  ${EndIf}
FunctionEnd
Function DirectoryLeave
  StrCpy $UseDefault "0"
FunctionEnd
!endif
Section "Application"
  InitPluginsDir
  SetOutPath "$PLUGINSDIR\payload"
  File /r "${PAYLOAD}\*"
  WriteUninstaller "$PLUGINSDIR\payload\Uninstall 明日之后画质启动器.exe"
  SetOutPath "$PLUGINSDIR"
  File "${MAINTAIN}"
  ExecWait '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\maintain-v5.ps1" -Target "$INSTDIR" -SetupFile "$EXEPATH" -Payload "$PLUGINSDIR\payload" -Mode "$UpdateFlag" -UseDefault "$UseDefault"' $0
  IfErrors failed
  ${If} $0 != 0
    SetErrorLevel $0
    Goto report_failed
  ${EndIf}
  SetErrorLevel 0
  DetailPrint "Installation committed; existing user data retained."
  Goto done
  failed:
    SetErrorLevel 19
  report_failed:
    DetailPrint "Installation failed; inspect install transaction log."
    IfSilent +2
      MessageBox MB_ICONSTOP|MB_OK "安装未完成，旧版本或其备份与用户数据保留。请检查安装日志。"
    Abort
  done:
SectionEnd
Section "Uninstall"
  StrCpy $R0 "0"
  ${If} ${Silent}
    StrCpy $R0 "1"
  ${EndIf}
  ExecWait '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$INSTDIR\maintain-v5.ps1" -Target "$INSTDIR" -Mode Uninstall -QuietUninstall "$R0"' $0
  IfErrors failed_uninstall
  SetErrorLevel $0
  Goto un_done
  failed_uninstall:
  SetErrorLevel 19
  un_done:
SectionEnd