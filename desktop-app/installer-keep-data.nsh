; Preserve $INSTDIR\data and unrelated files across upgrades and uninstall.
; Known application files are staged on the installation volume before upgrade,
; so a TEMP directory on another drive cannot break an atomic rename.

!macro ForEachLauncherFile ACTION BASE
  !insertmacro ${ACTION} "${BASE}" "${APP_EXECUTABLE_FILENAME}" ""
  !insertmacro ${ACTION} "${BASE}" "locales" "\*.*"
  !insertmacro ${ACTION} "${BASE}" "resources" "\*.*"
  !insertmacro ${ACTION} "${BASE}" "chrome_100_percent.pak" ""
  !insertmacro ${ACTION} "${BASE}" "chrome_200_percent.pak" ""
  !insertmacro ${ACTION} "${BASE}" "d3dcompiler_47.dll" ""
  !insertmacro ${ACTION} "${BASE}" "dxcompiler.dll" ""
  !insertmacro ${ACTION} "${BASE}" "dxil.dll" ""
  !insertmacro ${ACTION} "${BASE}" "ffmpeg.dll" ""
  !insertmacro ${ACTION} "${BASE}" "icudtl.dat" ""
  !insertmacro ${ACTION} "${BASE}" "libEGL.dll" ""
  !insertmacro ${ACTION} "${BASE}" "libGLESv2.dll" ""
  !insertmacro ${ACTION} "${BASE}" "LICENSE.electron.txt" ""
  !insertmacro ${ACTION} "${BASE}" "LICENSES.chromium.html" ""
  !insertmacro ${ACTION} "${BASE}" "resources.pak" ""
  !insertmacro ${ACTION} "${BASE}" "snapshot_blob.bin" ""
  !insertmacro ${ACTION} "${BASE}" "v8_context_snapshot.bin" ""
  !insertmacro ${ACTION} "${BASE}" "vk_swiftshader_icd.json" ""
  !insertmacro ${ACTION} "${BASE}" "vk_swiftshader.dll" ""
  !insertmacro ${ACTION} "${BASE}" "vulkan-1.dll" ""
!macroend

!macro RestoreLauncherItem BASE NAME SUFFIX
  ${if} ${FileExists} "${BASE}\${NAME}${SUFFIX}"
    Rename "${BASE}\${NAME}" "$INSTDIR\${NAME}"
  ${endif}
!macroend

!macro BackupLauncherItem BASE NAME SUFFIX
  ${if} ${FileExists} "$INSTDIR\${NAME}${SUFFIX}"
    System::Call 'kernel32::GetFileAttributesW(w "$INSTDIR\${NAME}") i .R8'
    IntOp $R8 $R8 & 0x400
    ${if} $R8 != 0
      Call un.restoreLauncherBackup
      Abort "安装文件包含链接，已停止更新；用户数据未删除。"
    ${endif}
    ClearErrors
    Rename "$INSTDIR\${NAME}" "${BASE}\${NAME}"
    ${if} ${Errors}
      Call un.restoreLauncherBackup
      Abort "安装文件正在使用中，已停止更新；用户数据未删除。"
    ${endif}
  ${endif}
!macroend

!macro DeleteLauncherItem BASE NAME SUFFIX
  ${if} ${FileExists} "${BASE}\${NAME}${SUFFIX}"
    System::Call 'kernel32::GetFileAttributesW(w "${BASE}\${NAME}") i .R8'
    IntOp $R8 $R8 & 0x400
    ${if} $R8 == 0
      !if "${SUFFIX}" == ""
        Delete /REBOOTOK "${BASE}\${NAME}"
      !else
        RMDir /r "${BASE}\${NAME}"
      !endif
    ${endif}
  ${endif}
!macroend

; electron-builder loads custom includes before its LogicLib and filename defines.
; Delay functions until customHeader, after those prerequisites are available.
!macro customHeader
!ifdef BUILD_UNINSTALLER
Function un.restoreLauncherBackup
  !insertmacro ForEachLauncherFile RestoreLauncherItem "$INSTDIR\.launcher-upgrade-backup"
  Delete "$INSTDIR\.launcher-upgrade-backup\owner.marker"
  RMDir "$INSTDIR\.launcher-upgrade-backup"
FunctionEnd
!else
; Old installers removed their entire installation directory. Stop before invoking
; one if it contains data or an unfamiliar file, including a reparse point.
Function checkLegacyLauncherDirectory
  ${if} $R0 == ""
    Return
  ${endif}
  System::Call 'kernel32::GetFileAttributesW(w "$R0") i .R8'
  ${if} $R8 == -1
    Return
  ${endif}
  IntOp $R8 $R8 & 0x400
  ${if} $R8 != 0
    Goto legacy_unsafe
  ${endif}
  System::Call 'kernel32::GetFileAttributesW(w "$R0\.launcher-safe-uninstall-v1") i .R8'
  ${if} $R8 != -1
    IntOp $R8 $R8 & 0x400
    ${if} $R8 == 0
      ${if} $R0 != $INSTDIR
        System::Call 'kernel32::GetFileAttributesW(w "$R0\data") i .R8'
        ${if} $R8 != -1
          ${IfNot} ${Silent}
            MessageBox MB_OK|MB_ICONSTOP "检测到原安装目录中的用户数据。为保证升级后数据完整，请选择原安装目录；更换目录前请先备份并迁移数据。$\r$\n$\r$\n$R0"
          ${EndIf}
          SetErrorLevel 42
          Abort
        ${endif}
      ${endif}
      Return
    ${endif}
    Goto legacy_unsafe
  ${endif}

  ClearErrors
  FindFirst $R1 $R2 "$R0\*"
  ${if} ${Errors}
    Goto legacy_unsafe
  ${endif}
  legacy_scan:
    StrCmp $R2 "" legacy_done
    StrCmp $R2 "." legacy_next
    StrCmp $R2 ".." legacy_next
    StrCmp $R2 "${APP_EXECUTABLE_FILENAME}" legacy_check_item
    StrCmp $R2 "${UNINSTALL_FILENAME}" legacy_check_item
    StrCmp $R2 "uninstallerIcon.ico" legacy_check_item
    StrCmp $R2 "locales" legacy_check_item
    StrCmp $R2 "resources" legacy_check_item
    StrCmp $R2 "chrome_100_percent.pak" legacy_check_item
    StrCmp $R2 "chrome_200_percent.pak" legacy_check_item
    StrCmp $R2 "d3dcompiler_47.dll" legacy_check_item
    StrCmp $R2 "dxcompiler.dll" legacy_check_item
    StrCmp $R2 "dxil.dll" legacy_check_item
    StrCmp $R2 "ffmpeg.dll" legacy_check_item
    StrCmp $R2 "icudtl.dat" legacy_check_item
    StrCmp $R2 "libEGL.dll" legacy_check_item
    StrCmp $R2 "libGLESv2.dll" legacy_check_item
    StrCmp $R2 "LICENSE.electron.txt" legacy_check_item
    StrCmp $R2 "LICENSES.chromium.html" legacy_check_item
    StrCmp $R2 "resources.pak" legacy_check_item
    StrCmp $R2 "snapshot_blob.bin" legacy_check_item
    StrCmp $R2 "v8_context_snapshot.bin" legacy_check_item
    StrCmp $R2 "vk_swiftshader_icd.json" legacy_check_item
    StrCmp $R2 "vk_swiftshader.dll" legacy_check_item
    StrCmp $R2 "vulkan-1.dll" legacy_check_item
    FindClose $R1
    Goto legacy_unsafe
  legacy_check_item:
    System::Call 'kernel32::GetFileAttributesW(w "$R0\$R2") i .R8'
    IntOp $R8 $R8 & 0x400
    ${if} $R8 != 0
      FindClose $R1
      Goto legacy_unsafe
    ${endif}
  legacy_next:
    ClearErrors
    FindNext $R1 $R2
    ${if} ${Errors}
      Goto legacy_done
    ${endif}
    Goto legacy_scan
  legacy_done:
    FindClose $R1
    Return
  legacy_unsafe:
    ${IfNot} ${Silent}
      MessageBox MB_OK|MB_ICONSTOP "旧安装目录包含用户文件或链接，已停止升级以保护数据。请先将这些文件备份到其他位置，再重新安装。$\r$\n$\r$\n$R0"
    ${EndIf}
    SetErrorLevel 42
    Abort
FunctionEnd
!endif
!macroend

!macro customBeforeOldUninstall
  ReadRegStr $R0 SHELL_CONTEXT "${INSTALL_REGISTRY_KEY}" InstallLocation
  ReadRegStr $R6 SHELL_CONTEXT "${UNINSTALL_REGISTRY_KEY}" UninstallString
  ${if} $R0 == ""
  ${andIf} $R6 != ""
    Abort "无法确定旧版安装目录，已停止升级以保护用户数据。"
  ${endif}
  Call checkLegacyLauncherDirectory
  ${if} $installMode == "all"
    ReadRegStr $R0 HKEY_CURRENT_USER "${INSTALL_REGISTRY_KEY}" InstallLocation
    ReadRegStr $R6 HKEY_CURRENT_USER "${UNINSTALL_REGISTRY_KEY}" UninstallString
    ${if} $R0 == ""
    ${andIf} $R6 != ""
      Abort "无法确定旧版安装目录，已停止升级以保护用户数据。"
    ${endif}
    Call checkLegacyLauncherDirectory
  ${endif}
!macroend

!macro customRemoveFiles
  ${if} ${isUpdated}
    System::Call 'kernel32::GetFileAttributesW(w "$INSTDIR\.launcher-upgrade-backup") i .R8'
    ${if} $R8 != -1
      Abort "发现尚未处理的更新备份，已停止更新以保护文件。"
    ${endif}
    CreateDirectory "$INSTDIR\.launcher-upgrade-backup"
    ClearErrors
    FileOpen $R9 "$INSTDIR\.launcher-upgrade-backup\owner.marker" w
    ${if} ${Errors}
      Abort "无法创建更新备份，已停止更新；用户数据未删除。"
    ${endif}
    FileWrite $R9 "lifeafter-upgrade-backup-v1"
    FileClose $R9
    ${if} ${Errors}
      Abort "无法写入更新备份标记，已停止更新；用户数据未删除。"
    ${endif}
    !insertmacro ForEachLauncherFile BackupLauncherItem "$INSTDIR\.launcher-upgrade-backup"
  ${else}
    !insertmacro ForEachLauncherFile DeleteLauncherItem "$INSTDIR"
    Delete "$INSTDIR\.launcher-safe-uninstall-v1"
    Delete /REBOOTOK "$INSTDIR\${UNINSTALL_FILENAME}"
  ${endif}
  SetOutPath $TEMP
!macroend

!macro customInstall
  ${if} ${FileExists} "$INSTDIR\.launcher-upgrade-backup\owner.marker"
    System::Call 'kernel32::GetFileAttributesW(w "$INSTDIR\.launcher-upgrade-backup") i .R8'
    IntOp $R8 $R8 & 0x400
    ${if} $R8 == 0
      FileOpen $R9 "$INSTDIR\.launcher-upgrade-backup\owner.marker" r
      FileRead $R9 $R7
      FileClose $R9
      ${if} $R7 == "lifeafter-upgrade-backup-v1"
        !insertmacro ForEachLauncherFile DeleteLauncherItem "$INSTDIR\.launcher-upgrade-backup"
        Delete "$INSTDIR\.launcher-upgrade-backup\owner.marker"
        RMDir "$INSTDIR\.launcher-upgrade-backup"
      ${endif}
    ${endif}
  ${endif}
  ClearErrors
  FileOpen $R9 "$INSTDIR\.launcher-safe-uninstall-v1" w
  ${if} ${Errors}
    Abort "无法创建数据保护标记，已停止安装。"
  ${endif}
  FileWrite $R9 "lifeafter-safe-uninstall-v1"
  FileClose $R9
  ${if} ${Errors}
    Abort "无法写入数据保护标记，已停止安装。"
  ${endif}
!macroend
