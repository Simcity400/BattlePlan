!define BP_CLSID_ShellLink "{00021401-0000-0000-C000-000000000046}"
!define BP_IID_IShellLinkW "{000214F9-0000-0000-C000-000000000046}"
!define BP_IID_IPersistFile "{0000010b-0000-0000-C000-000000000046}"
!define BP_LEGACY_APP_EXE "replay-desktop.exe"
!define BP_LEGACY_APP_NAME "Battle Plan"
!define BP_LEGACY_RECORDER_NAME "the game Recorder"
!define BP_DEFAULT_INSTALL_DIR "$LOCALAPPDATA\Programs\BattlePlan"
!define BP_LEGACY_TAURI_INSTALL_DIR "$LOCALAPPDATA\BattlePlan"
!define BP_LEGACY_TAURI_REG_KEY "Software\BattlePlan\BattlePlan"
!define BP_USERCHOICE_KEY "Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\${BP_FILE_EXT}\UserChoice"

Var BpGuardHandle
Var BpClosing
Var BpMyPid
Var BpMySession
Var BpMySidBuf
Var BpMySid
Var BpRecorderClosed
Var BpReplayClosed
Var BpReplayWasLegacy
Var BpLegacyInstallDir
Var BpBackupDir
Var BpBackedUp
Var BpRestoreFailures
Var BpMigratedProgId
Var BpFoundOwnedProc
Var BpPipeStatus
Var BpPipeReason
Var BpPipeOk
Var BpCheckTarget1
Var BpCheckTarget2
Var BpCheckTarget3
Var BpCheckTarget4
Var BpLinkTarget
Var BpUnMigratedProgId

!macro BP_TAKE_GUARD
  ${If} $BpGuardHandle == ""
    System::Call 'kernel32::CreateMutexW(p 0, i 1, w "${BP_SETUP_MUTEX}") p .r0 ?e'
    Pop $1
    ${If} $0 P= 0
      MessageBox MB_ICONEXCLAMATION|MB_OK "Setup couldn't claim BattlePlan's install (error $1), so it stopped." /SD IDOK
      SetErrorLevel 1603
      Abort
    ${EndIf}
    ${If} $1 = 183
      System::Call 'kernel32::CloseHandle(p r0)'
      MessageBox MB_ICONEXCLAMATION|MB_OK "Another BattlePlan setup is running. Let it finish, then run this one again." /SD IDOK
      SetErrorLevel 1603
      Abort
    ${EndIf}
    StrCpy $BpGuardHandle $0
  ${EndIf}
!macroend

!macro BP_RELEASE_GUARD
  ${If} $BpGuardHandle != ""
    System::Call 'kernel32::CloseHandle(p $BpGuardHandle)'
    StrCpy $BpGuardHandle ""
  ${EndIf}
!macroend

!macro BP_INIT_IDENTITY
  System::Call 'kernel32::GetCurrentProcessId() i .r0'
  StrCpy $BpMyPid $0
  System::Call 'kernel32::ProcessIdToSessionId(i r0, *i .r1) i .r2'
  ${If} $2 = 0
    !insertmacro BP_RELEASE_GUARD
    MessageBox MB_ICONEXCLAMATION|MB_OK "Setup couldn't identify this Windows session, so it stopped." /SD IDOK
    SetErrorLevel 1603
    Abort
  ${EndIf}
  StrCpy $BpMySession $1
  ${If} $BpMySidBuf == ""
    System::Call 'advapi32::OpenProcessToken(p -1, i 0x0008, *p .r0) i .r1'
    ${If} $1 = 0
      !insertmacro BP_RELEASE_GUARD
      MessageBox MB_ICONEXCLAMATION|MB_OK "Setup couldn't verify Windows account ownership, so it stopped." /SD IDOK
      SetErrorLevel 1603
      Abort
    ${EndIf}
    System::Alloc 512
    Pop $2
    System::Call 'advapi32::GetTokenInformation(p r0, i 1, p r2, i 512, *i .r3) i .r4'
    System::Call 'kernel32::CloseHandle(p r0)'
    ${If} $4 = 0
      System::Free $2
      !insertmacro BP_RELEASE_GUARD
      MessageBox MB_ICONEXCLAMATION|MB_OK "Setup couldn't read this Windows account's SID, so it stopped." /SD IDOK
      SetErrorLevel 1603
      Abort
    ${EndIf}
    StrCpy $BpMySidBuf $2
    System::Call '*$2(p .r5)'
    StrCpy $BpMySid $5
  ${EndIf}
!macroend

!macro BP_FREE_IDENTITY
  ${If} $BpMySidBuf != ""
    System::Free $BpMySidBuf
    StrCpy $BpMySidBuf ""
    StrCpy $BpMySid ""
  ${EndIf}
!macroend

!macro BP_DEFINE_COORD_FUNCS un
Function ${un}BpFindOwnedProcess
  Push $0
  Push $1
  Push $2
  Push $3
  Push $4
  Push $5
  Push $6
  Push $7
  Push $8
  Push $9
  StrCpy $BpFoundOwnedProc 0

  System::Call 'kernel32::CreateToolhelp32Snapshot(i 2, i 0) p .r0'
  ${If} $0 P= -1
    StrCpy $BpFoundOwnedProc -1
    Goto bp_find_done
  ${EndIf}

  System::Call '*(i 556, i 0, i 0, p 0, i 0, i 0, i 0, i 0, i 0, &w260 "") p .r1'
  System::Alloc 512
  Pop $8
  System::Alloc 2048
  Pop $9

  System::Call 'kernel32::Process32FirstW(p r0, p r1) i .r2'
  ${DoWhile} $2 <> 0
    System::Call '*$1(i, i, i .r3)'
    ${If} $3 <> 0
    ${AndIf} $3 <> $BpMyPid
      System::Call 'kernel32::ProcessIdToSessionId(i r3, *i .r4) i .r5'
      ${If} $5 <> 0
      ${AndIf} $4 = $BpMySession
        System::Call 'kernel32::OpenProcess(i 0x00101000, i 0, i r3) p .r4'
        ${If} $4 P<> 0
          System::Call 'advapi32::OpenProcessToken(p r4, i 0x0008, *p .r5) i .r6'
          ${If} $6 <> 0
            System::Call 'advapi32::GetTokenInformation(p r5, i 1, p r8, i 512, *i .r7) i .r6'
            System::Call 'kernel32::CloseHandle(p r5)'
            ${If} $6 <> 0
              System::Call '*$8(p .r5)'
              System::Call 'advapi32::EqualSid(p $BpMySid, p r5) i .r6'
              ${If} $6 <> 0
                StrCpy $7 1024
                System::Call 'kernel32::QueryFullProcessImageNameW(p r4, i 0, p r9, *i r7r7) i .r6'
                ${If} $6 <> 0
                  System::Call '*$9(&w1023 .r5)'
                  ${If} $BpCheckTarget1 != ""
                  ${AndIf} $5 == $BpCheckTarget1
                    StrCpy $BpFoundOwnedProc 1
                  ${ElseIf} $BpCheckTarget2 != ""
                  ${AndIf} $5 == $BpCheckTarget2
                    StrCpy $BpFoundOwnedProc 2
                  ${ElseIf} $BpCheckTarget3 != ""
                  ${AndIf} $5 == $BpCheckTarget3
                    StrCpy $BpFoundOwnedProc 3
                  ${ElseIf} $BpCheckTarget4 != ""
                  ${AndIf} $5 == $BpCheckTarget4
                    StrCpy $BpFoundOwnedProc 4
                  ${EndIf}
                  ${If} $BpFoundOwnedProc > 0
                    System::Call 'kernel32::CloseHandle(p r4)'
                    ${ExitDo}
                  ${EndIf}
                ${EndIf}
              ${EndIf}
            ${EndIf}
          ${EndIf}
          System::Call 'kernel32::CloseHandle(p r4)'
        ${EndIf}
      ${EndIf}
    ${EndIf}
    System::Call 'kernel32::Process32NextW(p r0, p r1) i .r2'
  ${Loop}

  System::Free $9
  System::Free $8
  System::Free $1
  System::Call 'kernel32::CloseHandle(p r0)'

  bp_find_done:
  Pop $9
  Pop $8
  Pop $7
  Pop $6
  Pop $5
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Pop $0
FunctionEnd

Function ${un}BpAskClosePipe
  Exch $4
  Push $1
  Push $2
  Push $3
  Push $6
  Push $7
  Push $8
  Push $9
  StrCpy $BpPipeReason ""
  StrCpy $BpPipeStatus 0
  StrCpy $BpPipeOk 0

  System::Call 'kernel32::WaitNamedPipeW(w r4, i 60000) i .r8'
  System::Call 'kernel32::CreateFileW(w r4, i 0xC0000000, i 0, p 0, i 3, i 0, p 0) p .r7'
  ${If} $7 P<> -1
    System::Call 'kernel32::SetNamedPipeHandleState(p r7, *i 2, p 0, p 0) i .r8'
    System::Call 'kernel32::TransactNamedPipe(p r7, *i 67, i 1, *i .r3, i 4, *i .r8, p 0) i .r9'
    IntOp $3 $3 & 0xFF
    StrCpy $BpPipeOk $9
    StrCpy $BpPipeStatus $3
    ${If} $9 <> 0
    ${AndIf} $3 = 78
      System::Alloc 2048
      Pop $1
      System::Call 'kernel32::ReadFile(p r7, p r1, i 2046, *i .r8, p 0) i .r2'
      ${If} $2 <> 0
      ${AndIf} $8 > 0
        System::Call '*$1(&w1023 .r6)'
        StrCpy $BpPipeReason $6
      ${EndIf}
      System::Free $1
    ${EndIf}
    System::Call 'kernel32::CloseHandle(p r7)'
  ${EndIf}

  Pop $9
  Pop $8
  Pop $7
  Pop $6
  Pop $3
  Pop $2
  Pop $1
  Pop $4
FunctionEnd

Function ${un}BpReadShortcutTarget
  Exch $3
  Push $0
  Push $1
  Push $2
  Push $4
  StrCpy $BpLinkTarget ""
  ${If} ${FileExists} "$3"
    System::Call 'ole32::CoCreateInstance(g "${BP_CLSID_ShellLink}", p 0, i 1, g "${BP_IID_IShellLinkW}", *p .r1) i .r0'
    ${If} $0 = 0
      System::Call '$1->0(g "${BP_IID_IPersistFile}", *p .r2) i .r0'
      ${If} $0 = 0
        System::Call '$2->5(w r3, i 0) i .r0'
        ${If} $0 = 0
          System::Call '$1->3(&w260 .r4, i 260, p 0, i 0) i .r0'
          ${If} $0 = 0
            StrCpy $BpLinkTarget $4
          ${EndIf}
        ${EndIf}
        System::Call '$2->2()'
      ${EndIf}
      System::Call '$1->2()'
    ${EndIf}
  ${EndIf}
  Pop $4
  Pop $2
  Pop $1
  Pop $0
  Pop $3
FunctionEnd

Function ${un}BpWaitFileWritable
  Exch $0
  Push $1
  Push $2
  ${If} ${FileExists} "$0"
  ${AndIf} $0 != $EXEPATH
    StrCpy $2 0
    ${Do}
      System::Call 'kernel32::CreateFileW(w r0, i 0x40000000, i 0, p 0, i 3, i 0, p 0) p .r1'
      ${If} $1 P<> -1
        System::Call 'kernel32::CloseHandle(p r1)'
        ${ExitDo}
      ${EndIf}
      Sleep 250
      IntOp $2 $2 + 1
      ${If} $2 > 80
        MessageBox MB_ICONEXCLAMATION|MB_OK "$0 is still in use, so setup stopped. Close BattlePlan and run setup again." /SD IDOK
        SetErrorLevel 1603
        Abort
      ${EndIf}
    ${Loop}
  ${EndIf}
  Pop $2
  Pop $1
  Pop $0
FunctionEnd

Function ${un}BpLaunchExe
  Exch $0
  Exch
  Exch $1
  Push $2
  ${If} ${FileExists} "$0"
    System::Call 'shell32::ShellExecuteW(p 0, w "open", w r0, w "", w r1, i 1) p .r2'
  ${EndIf}
  Pop $2
  Pop $1
  Pop $0
FunctionEnd
!macroend

!insertmacro BP_DEFINE_COORD_FUNCS ""
!insertmacro BP_DEFINE_COORD_FUNCS "un."

!macro BP_CLOSE_OWNED un role name busy closedVar legacyFlagVar t1 t2 t3 t4
  StrCpy $BpCheckTarget1 "${t1}"
  StrCpy $BpCheckTarget2 "${t2}"
  StrCpy $BpCheckTarget3 "${t3}"
  StrCpy $BpCheckTarget4 "${t4}"
  Call ${un}BpFindOwnedProcess
  ${If} $BpFoundOwnedProc = -1
    MessageBox MB_ICONEXCLAMATION|MB_OK "Setup couldn't inspect running processes, so it stopped." /SD IDOK
    SetErrorLevel 1603
    Abort
  ${EndIf}
  ${If} $BpFoundOwnedProc > 0
    !if "${legacyFlagVar}" != ""
      ${If} $BpFoundOwnedProc = 3
      ${OrIf} $BpFoundOwnedProc = 4
        StrCpy ${legacyFlagVar} 1
      ${EndIf}
    !endif
    ${If} $BpPassiveMode <> 1
    ${AndIfNot} ${Silent}
      MessageBox MB_ICONINFORMATION|MB_OKCANCEL "${name} is running. Setup closes it to continue." /SD IDOK IDOK +3
      SetErrorLevel 1602
      Abort
    ${EndIf}
    StrCpy $5 0
    ${Do}
      Call ${un}BpFindOwnedProcess
      ${If} $BpFoundOwnedProc = -1
        MessageBox MB_ICONEXCLAMATION|MB_OK "Setup couldn't inspect running processes, so it stopped." /SD IDOK
        SetErrorLevel 1603
        Abort
      ${EndIf}
      ${IfThen} $BpFoundOwnedProc = 0 ${|} ${ExitDo} ${|}
      IntOp $6 $5 % 8
      ${If} $6 = 0
        Push "\\.\pipe\BattlePlan.$BpMySession.${role}"
        Call ${un}BpAskClosePipe
        ${If} $BpPipeOk <> 0
        ${AndIf} $BpPipeStatus = 89
          StrCpy ${closedVar} 1
        ${EndIf}
        ${If} $BpPipeOk <> 0
        ${AndIf} $BpPipeStatus = 78
          ${If} $BpPipeReason == ""
            MessageBox MB_ICONEXCLAMATION|MB_OK "${busy}" /SD IDOK
          ${Else}
            MessageBox MB_ICONEXCLAMATION|MB_OK "$BpPipeReason$\r$\n$\r$\nSetup stopped. Run it again once ${name} can close." /SD IDOK
          ${EndIf}
          SetErrorLevel 1603
          Abort
        ${EndIf}
      ${EndIf}
      Sleep 500
      IntOp $5 $5 + 1
      ${If} $5 > 240
        MessageBox MB_ICONEXCLAMATION|MB_OK "${name} didn't close, so setup stopped. Close it, then run setup again." /SD IDOK
        SetErrorLevel 1603
        Abort
      ${EndIf}
    ${Loop}
  ${EndIf}
!macroend

!macro BP_STOP_SESSIONS
  ${If} ${FileExists} "$INSTDIR\${BP_CLI_EXE}"
    nsExec::Exec '"$INSTDIR\${BP_CLI_EXE}" session stop --all --keep'
    Pop $0
  ${EndIf}
!macroend

!macro BP_WAIT_INSTALLED_FILES un dir
  Push "${dir}\${BP_APP_EXE}"
  Call ${un}BpWaitFileWritable
  Push "${dir}\${BP_RECORDER_EXE}"
  Call ${un}BpWaitFileWritable
  Push "${dir}\${BP_CLI_EXE}"
  Call ${un}BpWaitFileWritable
  Push "${dir}\${BP_COLLECTOR_DLL}"
  Call ${un}BpWaitFileWritable
  Push "${dir}\${BP_DXC_DLL}"
  Call ${un}BpWaitFileWritable
  Push "${dir}\${BP_DXIL_DLL}"
  Call ${un}BpWaitFileWritable
  Push "${dir}\${BP_LICENSE_FILE}"
  Call ${un}BpWaitFileWritable
  Push "${dir}\${BP_NOTICES_FILE}"
  Call ${un}BpWaitFileWritable
  Push "${dir}\${BP_UNINSTALL_EXE}"
  Call ${un}BpWaitFileWritable
  Push "${dir}\${BP_LEGACY_APP_EXE}"
  Call ${un}BpWaitFileWritable
!macroend

!macro BP_BACKUP_FILE name
  ${If} ${FileExists} "$INSTDIR\${name}"
    ClearErrors
    CopyFiles /SILENT "$INSTDIR\${name}" "$BpBackupDir\${name}"
    ${If} ${Errors}
      MessageBox MB_ICONEXCLAMATION|MB_OK "Setup couldn't back up ${name}, so it stopped before replacing any files." /SD IDOK
      SetErrorLevel 1603
      Abort
    ${EndIf}
  ${EndIf}
!macroend

!macro BP_RESTORE_FILE name
  ClearErrors
  ${If} ${FileExists} "$BpBackupDir\${name}"
    CopyFiles /SILENT "$BpBackupDir\${name}" "$INSTDIR\${name}"
  !if "${name}" != "${BP_LEGACY_APP_EXE}"
  ${Else}
    Delete "$INSTDIR\${name}"
  !endif
  ${EndIf}
  ${If} ${Errors}
    StrCpy $BpRestoreFailures "$BpRestoreFailures ${name}"
  ${EndIf}
!macroend

!macro BP_CLEANUP_BACKUP
  ${If} $BpBackupDir != ""
  ${AndIf} $BpRestoreFailures == ""
    Delete "$BpBackupDir\${BP_APP_EXE}"
    Delete "$BpBackupDir\${BP_RECORDER_EXE}"
    Delete "$BpBackupDir\${BP_CLI_EXE}"
    Delete "$BpBackupDir\${BP_COLLECTOR_DLL}"
    Delete "$BpBackupDir\${BP_DXC_DLL}"
    Delete "$BpBackupDir\${BP_DXIL_DLL}"
    Delete "$BpBackupDir\${BP_LICENSE_FILE}"
    Delete "$BpBackupDir\${BP_NOTICES_FILE}"
    Delete "$BpBackupDir\${BP_UNINSTALL_EXE}"
    Delete "$BpBackupDir\${BP_LEGACY_APP_EXE}"
    RMDir "$BpBackupDir"
    StrCpy $BpBackupDir ""
  ${EndIf}
!macroend

!macro BP_DETECT_LEGACY_INSTALL
  StrCpy $BpLegacyInstallDir ""
  ${If} $INSTDIR == "${BP_LEGACY_TAURI_INSTALL_DIR}"
    ${If} ${FileExists} "$INSTDIR\${BP_LEGACY_APP_EXE}"
    ${OrIf} ${FileExists} "$INSTDIR\${BP_RECORDER_EXE}"
      StrCpy $BpLegacyInstallDir $INSTDIR
    ${EndIf}
    StrCpy $INSTDIR "${BP_DEFAULT_INSTALL_DIR}"
  ${ElseIf} ${FileExists} "$INSTDIR\${BP_LEGACY_APP_EXE}"
    ${If} $INSTDIR != "${BP_DEFAULT_INSTALL_DIR}"
      StrCpy $BpLegacyInstallDir $INSTDIR
      StrCpy $INSTDIR "${BP_DEFAULT_INSTALL_DIR}"
    ${EndIf}
  ${Else}
    ReadRegStr $0 HKCU "${BP_LEGACY_TAURI_REG_KEY}" ""
    ${If} $0 != ""
    ${AndIf} $0 != "$INSTDIR"
      ${If} ${FileExists} "$0\${BP_LEGACY_APP_EXE}"
        StrCpy $BpLegacyInstallDir $0
      ${EndIf}
    ${EndIf}
    ${If} $BpLegacyInstallDir == ""
    ${AndIf} ${FileExists} "${BP_LEGACY_TAURI_INSTALL_DIR}\${BP_LEGACY_APP_EXE}"
      StrCpy $BpLegacyInstallDir "${BP_LEGACY_TAURI_INSTALL_DIR}"
    ${EndIf}
  ${EndIf}
!macroend

Function BpCheckOwnedCommand
  Exch $0
  Push $1
  StrCpy $1 0
  ${If} $0 != ""
    ${If} $0 == '"$INSTDIR\${BP_LEGACY_APP_EXE}" "%1"'
    ${OrIf} $0 == '"$INSTDIR\${BP_LEGACY_APP_EXE}" %1'
    ${OrIf} $0 == '"$INSTDIR\${BP_LEGACY_APP_EXE}" --recording "%1"'
    ${OrIf} $0 == '$INSTDIR\${BP_LEGACY_APP_EXE} "%1"'
      StrCpy $1 1
    ${ElseIf} $BpLegacyInstallDir != ""
      ${If} $0 == '"$BpLegacyInstallDir\${BP_LEGACY_APP_EXE}" "%1"'
      ${OrIf} $0 == '"$BpLegacyInstallDir\${BP_LEGACY_APP_EXE}" %1'
      ${OrIf} $0 == '"$BpLegacyInstallDir\${BP_LEGACY_APP_EXE}" --recording "%1"'
      ${OrIf} $0 == '$BpLegacyInstallDir\${BP_LEGACY_APP_EXE} "%1"'
      ${OrIf} $0 == '"$BpLegacyInstallDir\${BP_APP_EXE}" --recording "%1"'
        StrCpy $1 1
      ${EndIf}
    ${EndIf}
  ${EndIf}
  StrCpy $0 $1
  Pop $1
  Exch $0
FunctionEnd

Function BpRetargetOwnedProgId
  Exch $0
  Push $1
  Push $2
  ${If} $0 != ""
  ${AndIf} $0 != "${BP_PROG_ID}"
    ReadRegStr $1 HKCU "Software\Classes\$0\shell\open\command" ""
    Push $1
    Call BpCheckOwnedCommand
    Pop $2
    ${If} $2 = 1
      WriteRegStr HKCU "Software\Classes\$0\DefaultIcon" "" '"$INSTDIR\${BP_APP_EXE}",0'
      WriteRegStr HKCU "Software\Classes\$0\shell\open\command" "" '"$INSTDIR\${BP_APP_EXE}" --recording "%1"'
      StrCpy $BpMigratedProgId $0
      WriteRegStr HKCU "${BP_UNINST_KEY}\MigratedProgIds" "$0" ""
    ${EndIf}
  ${EndIf}
  Pop $2
  Pop $1
  Pop $0
FunctionEnd

Function BpMigrateOwnedProgIds
  Push $0
  Push $1
  Push $2
  StrCpy $BpMigratedProgId ""

  ReadRegStr $0 HKCU "${BP_USERCHOICE_KEY}" "ProgId"
  Push $0
  Call BpRetargetOwnedProgId

  ReadRegStr $0 HKCU "Software\Classes\${BP_FILE_EXT}" ""
  Push $0
  Call BpRetargetOwnedProgId

  StrCpy $1 0
  ${Do}
    ClearErrors
    EnumRegValue $0 HKCU "Software\Classes\${BP_FILE_EXT}\OpenWithProgids" $1
    ${IfThen} ${Errors} ${|} ${ExitDo} ${|}
    Push $0
    Call BpRetargetOwnedProgId
    IntOp $1 $1 + 1
  ${Loop}

  ReadRegStr $0 HKCU "Software\Classes\Applications\${BP_LEGACY_APP_EXE}\shell\open\command" ""
  Push $0
  Call BpCheckOwnedCommand
  Pop $2
  ${If} $2 = 1
    DeleteRegKey HKCU "Software\Classes\Applications\${BP_LEGACY_APP_EXE}"
  ${EndIf}

  ${If} $BpMigratedProgId != ""
    System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  ${EndIf}

  Pop $2
  Pop $1
  Pop $0
FunctionEnd

Function BpIsOwnedAppTarget
  Exch $0
  Push $1
  StrCpy $1 0
  ${If} $0 == "$INSTDIR\${BP_APP_EXE}"
  ${OrIf} $0 == "$INSTDIR\${BP_LEGACY_APP_EXE}"
    StrCpy $1 1
  ${ElseIf} $BpLegacyInstallDir != ""
    ${If} $0 == "$BpLegacyInstallDir\${BP_APP_EXE}"
    ${OrIf} $0 == "$BpLegacyInstallDir\${BP_LEGACY_APP_EXE}"
      StrCpy $1 1
    ${EndIf}
  ${EndIf}
  StrCpy $0 $1
  Pop $1
  Exch $0
FunctionEnd

Function BpIsOwnedRecorderTarget
  Exch $0
  Push $1
  StrCpy $1 0
  ${If} $0 == "$INSTDIR\${BP_RECORDER_EXE}"
    StrCpy $1 1
  ${ElseIf} $BpLegacyInstallDir != ""
  ${AndIf} $0 == "$BpLegacyInstallDir\${BP_RECORDER_EXE}"
    StrCpy $1 1
  ${EndIf}
  StrCpy $0 $1
  Pop $1
  Exch $0
FunctionEnd

!macro BP_CREATE_SHORTCUT path exe kind
  StrCpy $0 1
  ${If} ${FileExists} "${path}"
    Push "${path}"
    Call BpReadShortcutTarget
    Push $BpLinkTarget
    Call BpIsOwned${kind}Target
    Pop $0
  ${EndIf}
  ${If} $0 = 1
    ClearErrors
    CreateShortcut "${path}" "$INSTDIR\${exe}" "" "$INSTDIR\${exe}" 0
  ${Else}
    SetErrors
  ${EndIf}
!macroend

!macro BP_RETARGET_DESKTOP_SHORTCUT name
  ${If} ${FileExists} "$DESKTOP\${name}.lnk"
    Push "$DESKTOP\${name}.lnk"
    Call BpReadShortcutTarget
    Push $BpLinkTarget
    Call BpIsOwnedAppTarget
    Pop $0
    ${If} $0 = 1
      !insertmacro BP_CREATE_SHORTCUT "$DESKTOP\${BP_APP_NAME}.lnk" "${BP_APP_EXE}" App
      ${IfNot} ${Errors}
      ${AndIf} "${name}" != "${BP_APP_NAME}"
        Delete "$DESKTOP\${name}.lnk"
      ${EndIf}
    ${EndIf}
  ${EndIf}
!macroend

!macro BP_CLEAN_LEGACY_START name kind
  ${If} ${FileExists} "$SMPROGRAMS\${name}.lnk"
    Push "$SMPROGRAMS\${name}.lnk"
    Call BpReadShortcutTarget
    Push $BpLinkTarget
    Call BpIsOwned${kind}Target
    Pop $0
    ${If} $0 = 1
      Delete "$SMPROGRAMS\${name}.lnk"
    ${EndIf}
  ${EndIf}
!macroend

!macro BP_REMOVE_LEGACY_FILES_IN dir
  Delete "${dir}\${BP_LEGACY_APP_EXE}"
  Delete "${dir}\${BP_RECORDER_EXE}"
  Delete "${dir}\${BP_COLLECTOR_DLL}"
  Delete "${dir}\${BP_DXC_DLL}"
  Delete "${dir}\${BP_DXIL_DLL}"
  Delete "${dir}\${BP_LICENSE_FILE}"
  Delete "${dir}\${BP_NOTICES_FILE}"
  Delete "${dir}\${BP_UNINSTALL_EXE}"
  Delete "${dir}\viewer.exe"
  Delete "${dir}\LICENSES\DirectXShaderCompiler-LICENSE-LLVM.txt"
  Delete "${dir}\LICENSES\DirectXShaderCompiler-LICENSE-MIT.txt"
  Delete "${dir}\LICENSES\DirectXShaderCompiler-LICENSE-MS.txt"
  Delete "${dir}\LICENSES\Fontsource-cascadia-code-LICENSE.txt"
  Delete "${dir}\LICENSES\Fontsource-inter-LICENSE.txt"
  Delete "${dir}\LICENSES\Fontsource-roboto-LICENSE.txt"
  Delete "${dir}\LICENSES\Fontsource-roboto-condensed-LICENSE.txt"
  Delete "${dir}\LICENSES\Fontsource-source-serif-4-LICENSE.txt"
  Delete "${dir}\LICENSES\IJG-libjpeg-README.txt"
  Delete "${dir}\LICENSES\Lucide-LICENSE.txt"
  Delete "${dir}\LICENSES\PhysFS-LICENSE.txt"
  Delete "${dir}\LICENSES\SDL-LICENSE.txt"
  Delete "${dir}\LICENSES\byteorder-lite-LICENSE-MIT.txt"
  Delete "${dir}\LICENSES\color_quant-LICENSE-MIT.txt"
  Delete "${dir}\LICENSES\eframe-LICENSE-APACHE.txt"
  Delete "${dir}\LICENSES\eframe-LICENSE-MIT.txt"
  Delete "${dir}\LICENSES\gif-LICENSE-MIT.txt"
  Delete "${dir}\LICENSES\image-LICENSE-MIT.txt"
  Delete "${dir}\LICENSES\libpng-LICENSE.txt"
  Delete "${dir}\LICENSES\libwebp-COPYING.txt"
  Delete "${dir}\LICENSES\libwebp-PATENTS.txt"
  Delete "${dir}\LICENSES\libwebp-sys2-LICENSE.txt"
  Delete "${dir}\LICENSES\moxcms-LICENSE-BSD.txt"
  Delete "${dir}\LICENSES\pxfm-LICENSE-BSD.txt"
  Delete "${dir}\LICENSES\tao-LICENSE-APACHE.txt"
  Delete "${dir}\LICENSES\tao-LICENSE.spdx"
  Delete "${dir}\LICENSES\tauri-LICENSE-APACHE.txt"
  Delete "${dir}\LICENSES\tauri-LICENSE-MIT.txt"
  Delete "${dir}\LICENSES\webp-animation-LICENSE-MIT.txt"
  Delete "${dir}\LICENSES\winit-LICENSE-APACHE.txt"
  Delete "${dir}\LICENSES\xxhash-BSD-2-Clause.txt"
  RMDir "${dir}\LICENSES"
!macroend

!macro BP_UN_REMOVE_OWNED_SHORTCUT path exe
  ${If} ${FileExists} "${path}"
    Push "${path}"
    Call un.BpReadShortcutTarget
    ${If} $BpLinkTarget == "$INSTDIR\${exe}"
      Delete "${path}"
    ${ElseIf} "${exe}" == "${BP_APP_EXE}"
    ${AndIf} $BpLinkTarget == "$INSTDIR\${BP_LEGACY_APP_EXE}"
      Delete "${path}"
    ${EndIf}
  ${EndIf}
!macroend

!macro BP_HOOK_INIT
  StrCpy $BpGuardHandle ""
  StrCpy $BpClosing 0
  StrCpy $BpMySidBuf ""
  StrCpy $BpMySid ""
  StrCpy $BpRecorderClosed 0
  StrCpy $BpReplayClosed 0
  StrCpy $BpReplayWasLegacy 0
  StrCpy $BpBackupDir ""
  StrCpy $BpBackedUp 0
  StrCpy $BpRestoreFailures ""
  !insertmacro BP_DETECT_LEGACY_INSTALL
!macroend

!macro BP_HOOK_ABORT
  !insertmacro BP_CLEANUP_BACKUP
  !insertmacro BP_RELEASE_GUARD
  !insertmacro BP_FREE_IDENTITY
!macroend

!macro BP_HOOK_PREINSTALL
  ${If} $BpPassiveMode == 1
    SetAutoClose true
  ${EndIf}
  !insertmacro BP_TAKE_GUARD
  !insertmacro BP_INIT_IDENTITY
  StrCpy $BpClosing 1

  StrCpy $0 ""
  ${If} $BpLegacyInstallDir != ""
    StrCpy $0 "$BpLegacyInstallDir\${BP_RECORDER_EXE}"
  ${EndIf}
  !insertmacro BP_CLOSE_OWNED "" "recorder" "${BP_RECORDER_NAME}" "${BP_RECORDER_NAME} is recording, saving a recording or attached to the game, so setup stopped. Run it again once ${BP_RECORDER_NAME} is idle." $BpRecorderClosed "" "$INSTDIR\${BP_RECORDER_EXE}" "$0" "" ""

  !insertmacro BP_STOP_SESSIONS
  StrCpy $0 ""
  StrCpy $1 ""
  ${If} $BpLegacyInstallDir != ""
    StrCpy $0 "$BpLegacyInstallDir\${BP_APP_EXE}"
    StrCpy $1 "$BpLegacyInstallDir\${BP_LEGACY_APP_EXE}"
  ${EndIf}
  !insertmacro BP_CLOSE_OWNED "" "dashboard" "${BP_APP_NAME}" "${BP_APP_NAME} has unsaved changes, so setup stopped. Save or discard them in ${BP_APP_NAME}, then run setup again." $BpReplayClosed $BpReplayWasLegacy "$INSTDIR\${BP_APP_EXE}" "$0" "$INSTDIR\${BP_LEGACY_APP_EXE}" "$1"

  !insertmacro BP_WAIT_INSTALLED_FILES "" "$INSTDIR"
  ${If} $BpLegacyInstallDir != ""
  ${AndIf} $BpLegacyInstallDir != "$INSTDIR"
    !insertmacro BP_WAIT_INSTALLED_FILES "" "$BpLegacyInstallDir"
  ${EndIf}

  CreateDirectory "$INSTDIR"
  System::Call 'kernel32::GetTickCount() i .r0'
  StrCpy $0 "$INSTDIR\recovery-$BpMyPid-$0"
  System::Call 'kernel32::CreateDirectoryW(w r0, p 0) i .r1'
  ${If} $1 = 0
    MessageBox MB_ICONEXCLAMATION|MB_OK "Setup couldn't create a backup folder in $INSTDIR, so it stopped before replacing any files." /SD IDOK
    SetErrorLevel 1603
    Abort
  ${EndIf}
  StrCpy $BpBackupDir $0
  !insertmacro BP_BACKUP_FILE "${BP_APP_EXE}"
  !insertmacro BP_BACKUP_FILE "${BP_RECORDER_EXE}"
  !insertmacro BP_BACKUP_FILE "${BP_CLI_EXE}"
  !insertmacro BP_BACKUP_FILE "${BP_COLLECTOR_DLL}"
  !insertmacro BP_BACKUP_FILE "${BP_DXC_DLL}"
  !insertmacro BP_BACKUP_FILE "${BP_DXIL_DLL}"
  !insertmacro BP_BACKUP_FILE "${BP_LICENSE_FILE}"
  !insertmacro BP_BACKUP_FILE "${BP_NOTICES_FILE}"
  !insertmacro BP_BACKUP_FILE "${BP_UNINSTALL_EXE}"
  !insertmacro BP_BACKUP_FILE "${BP_LEGACY_APP_EXE}"
  StrCpy $BpBackedUp 1
!macroend

!macro BP_HOOK_POSTINSTALL
  !insertmacro BP_CLEANUP_BACKUP

  !insertmacro BP_RETARGET_DESKTOP_SHORTCUT "${BP_LEGACY_APP_NAME}"
  !insertmacro BP_RETARGET_DESKTOP_SHORTCUT "${BP_PRODUCT_NAME}"
  !insertmacro BP_RETARGET_DESKTOP_SHORTCUT "${BP_OTHER_APP_NAME}"
  !insertmacro BP_RETARGET_DESKTOP_SHORTCUT "${BP_APP_NAME}"

  !insertmacro BP_CREATE_SHORTCUT "$SMPROGRAMS\${BP_APP_NAME}.lnk" "${BP_APP_EXE}" App
  ${IfNot} ${Errors}
    !insertmacro BP_CLEAN_LEGACY_START "${BP_LEGACY_APP_NAME}" App
    !insertmacro BP_CLEAN_LEGACY_START "${BP_PRODUCT_NAME}" App
    !insertmacro BP_CLEAN_LEGACY_START "${BP_OTHER_APP_NAME}" App
  ${EndIf}
  !insertmacro BP_CREATE_SHORTCUT "$SMPROGRAMS\${BP_RECORDER_NAME}.lnk" "${BP_RECORDER_EXE}" Recorder
  ${IfNot} ${Errors}
    !insertmacro BP_CLEAN_LEGACY_START "${BP_LEGACY_RECORDER_NAME}" Recorder
    !insertmacro BP_CLEAN_LEGACY_START "${BP_LEGACY_APP_NAME} Recorder" Recorder
    !insertmacro BP_CLEAN_LEGACY_START "${BP_PRODUCT_NAME} Recorder" Recorder
    !insertmacro BP_CLEAN_LEGACY_START "${BP_OTHER_RECORDER_NAME}" Recorder
  ${EndIf}

  Call BpMigrateOwnedProgIds

  ${If} $BpLegacyInstallDir != ""
    ReadRegStr $0 HKCU "${BP_RUN_KEY}" "${BP_RUN_VALUE}"
    ${If} $0 == '"$BpLegacyInstallDir\${BP_RECORDER_EXE}"'
    ${OrIf} $0 == '$BpLegacyInstallDir\${BP_RECORDER_EXE}'
    ${OrIf} $0 == '"$BpLegacyInstallDir\${BP_RECORDER_EXE}" --startup'
      ${If} $BpStartRecorder == 0
        DeleteRegValue HKCU "${BP_RUN_KEY}" "${BP_RUN_VALUE}"
      ${Else}
        WriteRegStr HKCU "${BP_RUN_KEY}" "${BP_RUN_VALUE}" '"$INSTDIR\${BP_RECORDER_EXE}" --startup'
      ${EndIf}
    ${EndIf}
  ${EndIf}

  ${If} $BpLegacyInstallDir != ""
  ${AndIf} $BpLegacyInstallDir != "$INSTDIR"
    !insertmacro BP_REMOVE_LEGACY_FILES_IN "$BpLegacyInstallDir"
    ReadRegStr $0 HKCU "${BP_LEGACY_TAURI_REG_KEY}" ""
    ${If} $0 == "$BpLegacyInstallDir"
      DeleteRegKey HKCU "${BP_LEGACY_TAURI_REG_KEY}"
    ${EndIf}
  ${EndIf}

  !insertmacro BP_RELEASE_GUARD
  !insertmacro BP_FREE_IDENTITY
  StrCpy $BpClosing 0

  ${If} $BpRecorderClosed == 1
  ${OrIf} $BpRelaunchRecorder == 1
    Push "$INSTDIR"
    Push "$INSTDIR\${BP_RECORDER_EXE}"
    Call BpLaunchExe
  ${EndIf}
  ${If} $BpReplayClosed == 1
  ${OrIf} $BpRelaunchReplay == 1
    Push "$INSTDIR"
    Push "$INSTDIR\${BP_APP_EXE}"
    Call BpLaunchExe
  ${EndIf}
!macroend

!macro BP_HOOK_INSTFAILED
  ${If} $BpClosing == 1
  ${AndIf} $BpBackedUp == 1
  ${AndIf} $BpBackupDir != ""
  ${AndIf} $BpInstalled <> 1
    !insertmacro BP_RESTORE_FILE "${BP_APP_EXE}"
    !insertmacro BP_RESTORE_FILE "${BP_RECORDER_EXE}"
    !insertmacro BP_RESTORE_FILE "${BP_CLI_EXE}"
    !insertmacro BP_RESTORE_FILE "${BP_COLLECTOR_DLL}"
    !insertmacro BP_RESTORE_FILE "${BP_DXC_DLL}"
    !insertmacro BP_RESTORE_FILE "${BP_DXIL_DLL}"
    !insertmacro BP_RESTORE_FILE "${BP_LICENSE_FILE}"
    !insertmacro BP_RESTORE_FILE "${BP_NOTICES_FILE}"
    !insertmacro BP_RESTORE_FILE "${BP_UNINSTALL_EXE}"
    !insertmacro BP_RESTORE_FILE "${BP_LEGACY_APP_EXE}"
  ${EndIf}
  !insertmacro BP_CLEANUP_BACKUP
  !insertmacro BP_RELEASE_GUARD
  !insertmacro BP_FREE_IDENTITY

  ${If} $BpRestoreFailures != ""
    DetailPrint "Setup couldn't roll back$BpRestoreFailures. Backup folder: $BpBackupDir"
    MessageBox MB_ICONSTOP|MB_OK "Setup couldn't roll back$BpRestoreFailures. Close programs using these files and run setup again before opening BattlePlan. Setup kept the backup folder at $BpBackupDir" /SD IDOK
    SetErrorLevel 1603
  ${ElseIf} $BpClosing == 1
    StrCpy $0 "$INSTDIR"
    ${If} $BpLegacyInstallDir != ""
    ${AndIfNot} ${FileExists} "$INSTDIR\${BP_RECORDER_EXE}"
      StrCpy $0 "$BpLegacyInstallDir"
    ${EndIf}
    ${If} $BpRecorderClosed == 1
    ${OrIf} $BpRelaunchRecorder == 1
      Push "$0"
      Push "$0\${BP_RECORDER_EXE}"
      Call BpLaunchExe
    ${EndIf}
    ${If} $BpReplayClosed == 1
    ${OrIf} $BpRelaunchReplay == 1
      ${If} $BpReplayWasLegacy == 1
      ${AndIf} ${FileExists} "$0\${BP_LEGACY_APP_EXE}"
        Push "$0"
        Push "$0\${BP_LEGACY_APP_EXE}"
        Call BpLaunchExe
      ${Else}
        Push "$0"
        Push "$0\${BP_APP_EXE}"
        Call BpLaunchExe
      ${EndIf}
    ${EndIf}
  ${EndIf}
!macroend

!macro BP_HOOK_UN_INIT
  StrCpy $BpGuardHandle ""
  StrCpy $BpClosing 0
  StrCpy $BpMySidBuf ""
  StrCpy $BpMySid ""
  StrCpy $BpRecorderClosed 0
  StrCpy $BpReplayClosed 0
!macroend

!macro BP_HOOK_PREUNINSTALL
  !insertmacro BP_TAKE_GUARD
  !insertmacro BP_INIT_IDENTITY
  StrCpy $BpClosing 1

  !insertmacro BP_CLOSE_OWNED "un." "recorder" "${BP_RECORDER_NAME}" "${BP_RECORDER_NAME} is recording, saving a recording or attached to the game, so uninstall stopped. Run it again once ${BP_RECORDER_NAME} is idle." $BpRecorderClosed "" "$INSTDIR\${BP_RECORDER_EXE}" "" "" ""

  !insertmacro BP_STOP_SESSIONS
  !insertmacro BP_CLOSE_OWNED "un." "dashboard" "${BP_APP_NAME}" "${BP_APP_NAME} has unsaved changes, so uninstall stopped. Save or discard them in ${BP_APP_NAME}, then run uninstall again." $BpReplayClosed "" "$INSTDIR\${BP_APP_EXE}" "" "" ""

  !insertmacro BP_WAIT_INSTALLED_FILES "un." "$INSTDIR"
!macroend

Function un.BpRemoveMigratedProgId
  ${If} $BpUnMigratedProgId != ""
  ${AndIf} $BpUnMigratedProgId != "${BP_PROG_ID}"
    ReadRegStr $0 HKCU "Software\Classes\$BpUnMigratedProgId\shell\open\command" ""
    ${If} $0 == '"$INSTDIR\${BP_APP_EXE}" --recording "%1"'
      DeleteRegKey HKCU "Software\Classes\$BpUnMigratedProgId"
      ReadRegStr $0 HKCU "Software\Classes\${BP_FILE_EXT}" ""
      ${If} $0 == $BpUnMigratedProgId
        DeleteRegValue HKCU "Software\Classes\${BP_FILE_EXT}" ""
      ${EndIf}
      DeleteRegValue HKCU "Software\Classes\${BP_FILE_EXT}\OpenWithProgids" "$BpUnMigratedProgId"
    ${EndIf}
  ${EndIf}
FunctionEnd

!macro BP_HOOK_POSTUNINSTALL
  !insertmacro BP_UN_REMOVE_OWNED_SHORTCUT "$DESKTOP\${BP_APP_NAME}.lnk" "${BP_APP_EXE}"
  !insertmacro BP_UN_REMOVE_OWNED_SHORTCUT "$DESKTOP\${BP_OTHER_APP_NAME}.lnk" "${BP_APP_EXE}"
  !insertmacro BP_UN_REMOVE_OWNED_SHORTCUT "$DESKTOP\${BP_PRODUCT_NAME}.lnk" "${BP_APP_EXE}"
  !insertmacro BP_UN_REMOVE_OWNED_SHORTCUT "$DESKTOP\${BP_LEGACY_APP_NAME}.lnk" "${BP_APP_EXE}"
  !insertmacro BP_UN_REMOVE_OWNED_SHORTCUT "$SMPROGRAMS\${BP_APP_NAME}.lnk" "${BP_APP_EXE}"
  !insertmacro BP_UN_REMOVE_OWNED_SHORTCUT "$SMPROGRAMS\${BP_OTHER_APP_NAME}.lnk" "${BP_APP_EXE}"
  !insertmacro BP_UN_REMOVE_OWNED_SHORTCUT "$SMPROGRAMS\${BP_RECORDER_NAME}.lnk" "${BP_RECORDER_EXE}"
  !insertmacro BP_UN_REMOVE_OWNED_SHORTCUT "$SMPROGRAMS\${BP_OTHER_RECORDER_NAME}.lnk" "${BP_RECORDER_EXE}"

  ReadRegStr $BpUnMigratedProgId HKCU "${BP_UNINST_KEY}" "MigratedProgId"
  Call un.BpRemoveMigratedProgId
  StrCpy $1 0
  ${Do}
    ClearErrors
    EnumRegValue $BpUnMigratedProgId HKCU "${BP_UNINST_KEY}\MigratedProgIds" $1
    ${IfThen} ${Errors} ${|} ${ExitDo} ${|}
    Call un.BpRemoveMigratedProgId
    IntOp $1 $1 + 1
  ${Loop}
  DeleteRegKey /ifempty HKCU "Software\Classes\${BP_FILE_EXT}\OpenWithProgids"
  DeleteRegKey /ifempty HKCU "Software\Classes\${BP_FILE_EXT}"
  DeleteRegKey HKCU "${BP_UNINST_KEY}"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'

  !insertmacro BP_RELEASE_GUARD
  !insertmacro BP_FREE_IDENTITY
  StrCpy $BpClosing 0
!macroend

!macro BP_HOOK_UNINSTFAILED
  ${If} $BpClosing == 1
    !insertmacro BP_RELEASE_GUARD
    !insertmacro BP_FREE_IDENTITY
    ${If} $BpRecorderClosed == 1
      Push "$INSTDIR"
      Push "$INSTDIR\${BP_RECORDER_EXE}"
      Call un.BpLaunchExe
    ${EndIf}
    ${If} $BpReplayClosed == 1
      Push "$INSTDIR"
      Push "$INSTDIR\${BP_APP_EXE}"
      Call un.BpLaunchExe
    ${EndIf}
  ${Else}
    !insertmacro BP_RELEASE_GUARD
    !insertmacro BP_FREE_IDENTITY
  ${EndIf}
!macroend
