; Keep the old directory usable while we unpack and start the new generation.
; Only the transaction may change live names. NTFS rolls it back on process
; death, on power loss before commit, or when the last handle closes.
Var BpTransaction
Var BpSystemGuard
Var BpAppKey
Var BpListing
Var BpDisplayName
Var BpDisplayVersion
Var BpListedName
Var BpListedVersion
Var BpNeedsRepair
Var BpOlderDir ; The folder that this setup moves an older BattlePlan from.
Var BpListedOlder

!macro BP_RELEASE_GUARD
  ${If} $BpGuardHandle != ""
    System::Call 'kernel32::CloseHandle(p $BpGuardHandle)'
    StrCpy $BpGuardHandle ""
  ${EndIf}
  ${If} $BpSystemGuard != ""
    System::Call 'kernel32::CloseHandle(p $BpSystemGuard)'
    StrCpy $BpSystemGuard ""
  ${EndIf}
!macroend

!macro BP_CLAIM handle name
  System::Call 'kernel32::CreateMutexW(p 0, i 1, w "${name}") p .r0 ?e'
  Pop $1
  ${If} $0 P= 0
    !insertmacro BP_RELEASE_GUARD
    MessageBox MB_ICONEXCLAMATION|MB_OK "Setup couldn't claim BattlePlan's install (error $1), so it stopped." /SD IDOK
    SetErrorLevel 1603
    Abort
  ${EndIf}
  StrCpy ${handle} $0
  ${If} $1 = 183
    !insertmacro BP_RELEASE_GUARD
    !ifmacrodef BP_LOG
      !insertmacro BP_LOG "Another BattlePlan setup is running. Let it finish, then run this one again."
    !endif
    MessageBox MB_ICONEXCLAMATION|MB_OK "Another BattlePlan setup is running. Let it finish, then run this one again." /SD IDOK
    SetErrorLevel 1603
    Abort
  ${EndIf}
!macroend

; Existing releases watch the local mutex. The second guard protects the
; same installation and its private stages across Windows logon sessions.
!macro BP_TAKE_GUARD
  ${If} $BpGuardHandle == ""
    !insertmacro BP_CLAIM $BpGuardHandle "${BP_SETUP_MUTEX}"
    !insertmacro BP_CLAIM $BpSystemGuard "Global\BattlePlan.Setup"
  ${EndIf}
!macroend

!macro BP_BEGIN_STAGE
  CreateDirectory "$INSTDIR"
  ; A killed extraction or rollback can leave a whole generation here.
  ; Reclaim it under the setup guard, even when there is no room for another.
  !insertmacro BP_DROP_FOLDERS stage
  System::Call 'kernel32::GetTickCount() i .r0'
  StrCpy $0 "$INSTDIR\stage-$BpMyPid-$0"
  System::Call 'kernel32::CreateDirectoryW(w r0, p 0) i .r1'
  StrCmp $1 1 0 bp_payload_failed
  StrCpy $BpStage $0
!macroend

; Finish each write before making any name visible. In particular the NSIS
; uninstaller and both graphics libraries have to reach the disk too.
!macro BP_FLUSH_FILE name
  System::Call 'kernel32::CreateFileW(w "$BpStage\${name}", i 0x40000000, i 0, p 0, i 3, i 0, p 0) p .r0'
  StrCmp $0 -1 bp_payload_failed
  System::Call 'kernel32::FlushFileBuffers(p r0) i .r1'
  System::Call 'kernel32::CloseHandle(p r0)'
  StrCmp $1 1 0 bp_payload_failed
!macroend

!macro BP_PUBLISH_FILE name
  StrCpy $BpWriting "$INSTDIR\${name}"
  StrCpy $0 0
  System::Call 'kernel32::MoveFileTransactedW(w "$BpStage\${name}", w "$INSTDIR\${name}", p 0, p 0, i 1, p $BpTransaction) i .r0'
  StrCmp $0 1 0 bp_transaction_failed
!macroend

!macro BP_DELETE_FILE name
  StrCpy $BpWriting "$INSTDIR\${name}"
  StrCpy $0 0
  System::Call 'kernel32::DeleteFileTransactedW(w "$INSTDIR\${name}", p $BpTransaction) i .r0 ?e'
  Pop $1
  ${If} $0 != 1
  ${AndIf} $1 != 2 ; An absent file already has the desired state.
    Goto bp_transaction_failed
  ${EndIf}
!macroend

!macro BP_BEGIN_TRANSACTION
  StrCpy $0 -1
  System::Call 'KtmW32::CreateTransaction(p 0, p 0, i 0, i 0, i 0, i 0, p 0) p .r0'
  StrCmp $0 -1 bp_transaction_failed
  StrCpy $BpTransaction $0
!macroend

; The key is in the same KTM transaction as the files. Even the first
; install must have a working removal command the instant it is visible.
!macro BP_LIST_TEXT name value
  StrCpy $2 '${value}'
  StrLen $3 $2
  IntOp $3 $3 + 1
  IntOp $3 $3 * 2
  StrCpy $0 -1
  System::Call 'advapi32::RegSetValueExW(p $BpListing, w "${name}", i 0, i 1, w r2, i r3) i .r0'
  StrCmp $0 0 0 bp_transaction_failed
!macroend

!macro BP_LIST_NUMBER name value
  StrCpy $2 ${value}
  StrCpy $0 -1
  System::Call 'advapi32::RegSetValueExW(p $BpListing, w "${name}", i 0, i 4, *i r2, i 4) i .r0'
  StrCmp $0 0 0 bp_transaction_failed
!macroend

!macro BP_CLOSE_LISTING
  StrCpy $0 -1
  System::Call 'advapi32::RegCloseKey(p $BpListing) i .r0'
  StrCmp $0 0 0 bp_transaction_failed
  StrCpy $BpListing ""
!macroend

; Read through the handle we will change. A missing or empty value is a gap.
; A wrong type, a truncated path or a failed read cannot prove ownership.
!macro BP_READ_LIST_FIELD name
  IntOp $3 ${NSIS_MAX_STRLEN} * 2
  StrCpy $0 -1
  System::Call 'advapi32::RegGetValueW(p $BpListing, p 0, w "${name}", i 2, p 0, w .r2, *i r3r3) i .r0'
  ${If} $0 == 2
    StrCpy $2 ""
  ${Else}
    StrCmp $0 0 0 bp_transaction_failed
    StrLen $1 $2
    IntOp $1 $1 + 1
    IntOp $1 $1 * 2
    StrCmp $1 $3 0 bp_transaction_failed
  ${EndIf}
!macroend

; The WebView app of November wrote every path in quotes alone. Its entry is
; ours to replace in the folder that this setup moves it from.
!macro BP_VERIFY_PATH name expected older
  !insertmacro BP_READ_LIST_FIELD ${name}
  ${If} $2 == ""
    StrCpy $BpNeedsRepair 1
  ${ElseIf} $2 == '${expected}'
    StrCpy $4 path
  ${ElseIf} $2 == '"$INSTDIR${older}"'
  ${OrIf} $2 == '"$BpOlderDir${older}"'
  ${OrIf} $2 == '$BpOlderDir${older}'
    StrCpy $4 path
    StrCpy $BpListedOlder 1
  ${Else}
    Goto bp_transaction_failed
  ${EndIf}
!macroend

; Called under the guard before closing anything and again on the transacted
; key. Every path that is left has to lead to this installation, and at least
; one has to be left. The name, publisher and version fit any copy and prove
; nothing. The records for PATH and file types outlive a removal and are no
; entry. The app's own repair (update/native/windows/setup.c) has the same rule.
!macro BP_CHECK_OWNER
  StrCpy $BpNeedsRepair 0
  StrCpy $BpListedOlder 0
  StrCpy $4 "" ; What is left of the entry: nothing, words, or a path to us.
  !insertmacro BP_READ_LIST_FIELD DisplayVersion
  StrCpy $BpListedVersion $2
  !insertmacro BP_READ_LIST_FIELD DisplayName
  StrCpy $BpListedName $2
  ${If} $BpListedName == ""
    StrCpy $BpNeedsRepair 1
  ${ElseIf} $BpListedName != "${BP_PRODUCT_NAME}"
  ${AndIf} $BpListedName != "${BP_APP_NAME}"
  ${AndIf} $BpListedName != "${BP_OTHER_APP_NAME}"
    Goto bp_transaction_failed
  ${EndIf}
  !insertmacro BP_READ_LIST_FIELD Publisher
  ${If} $2 == ""
    StrCpy $BpNeedsRepair 1
  ${ElseIf} $2 != "${BP_PUBLISHER}"
    Goto bp_transaction_failed
  ${EndIf}
  ${If} "$2$BpListedName$BpListedVersion" != ""
    StrCpy $4 words
  ${EndIf}
  !insertmacro BP_VERIFY_PATH InstallLocation "$INSTDIR" ""
  !insertmacro BP_VERIFY_PATH UninstallString '"$INSTDIR\${BP_UNINSTALL_EXE}"' "\${BP_UNINSTALL_EXE}"
  !insertmacro BP_VERIFY_PATH QuietUninstallString '"$INSTDIR\${BP_UNINSTALL_EXE}" /S' "\${BP_UNINSTALL_EXE}"
  !insertmacro BP_VERIFY_PATH DisplayIcon '"$INSTDIR\${BP_APP_EXE}",0' "\${BP_LEGACY_APP_EXE}"
  StrCmp $4 words bp_transaction_failed
!macroend

!macro BP_REGISTER size
  StrCmp $BpAppKey "" bp_transaction_failed
  StrCpy $0 -1
  ; HKEY_CURRENT_USER, KEY_QUERY_VALUE | KEY_SET_VALUE | KEY_WOW64_64KEY.
  System::Call 'advapi32::RegCreateKeyTransactedW(p 0x80000001, w "$BpAppKey", i 0, p 0, i 0, i 0x103, p 0, *p .r1, p 0, p $BpTransaction, p 0) i .r0'
  StrCmp $0 0 0 bp_transaction_failed
  StrCpy $BpListing $1
  !insertmacro BP_CHECK_OWNER
  !insertmacro BP_LIST_TEXT InstallLocation "$INSTDIR"
  !insertmacro BP_LIST_TEXT UninstallString '"$INSTDIR\${BP_UNINSTALL_EXE}"'
  !insertmacro BP_LIST_TEXT QuietUninstallString '"$INSTDIR\${BP_UNINSTALL_EXE}" /S'
  !insertmacro BP_LIST_TEXT DisplayIcon '"$INSTDIR\${BP_APP_EXE}",0'
  !insertmacro BP_LIST_TEXT Publisher "${BP_PUBLISHER}"
  !insertmacro BP_LIST_NUMBER NoModify 1
  !insertmacro BP_LIST_NUMBER NoRepair 1
  !if "${size}" == "new"
    SectionGetSize ${SecMain} $4
    !insertmacro BP_LIST_NUMBER EstimatedSize $4
  !endif
  !insertmacro BP_LIST_TEXT DisplayVersion "$BpDisplayVersion"
  !insertmacro BP_LIST_TEXT DisplayName "$BpDisplayName"
  !insertmacro BP_CLOSE_LISTING
!macroend

!macro BP_UNLIST_VALUE name
  StrCpy $0 -1
  System::Call 'advapi32::RegDeleteValueW(p $BpListing, w "${name}") i .r0'
  ${If} $0 != 0
  ${AndIf} $0 != 2
    Goto bp_transaction_failed
  ${EndIf}
!macroend

; Leave the PATH ownership record and migrated file associations available
; for their cleanup after commit. Neither makes an Installed Apps entry.
!macro BP_UNREGISTER
  StrCmp $BpAppKey "" bp_transaction_failed
  StrCpy $0 -1
  System::Call 'advapi32::RegOpenKeyTransactedW(p 0x80000001, w "$BpAppKey", i 0, i 0x103, *p .r1, p $BpTransaction, p 0) i .r0'
  ${If} $0 != 2
    StrCmp $0 0 0 bp_transaction_failed
    StrCpy $BpListing $1
    !insertmacro BP_CHECK_OWNER
    !insertmacro BP_UNLIST_VALUE DisplayName
    !insertmacro BP_UNLIST_VALUE DisplayVersion
    !insertmacro BP_UNLIST_VALUE Publisher
    !insertmacro BP_UNLIST_VALUE DisplayIcon
    !insertmacro BP_UNLIST_VALUE InstallLocation
    !insertmacro BP_UNLIST_VALUE UninstallString
    !insertmacro BP_UNLIST_VALUE QuietUninstallString
    !insertmacro BP_UNLIST_VALUE NoModify
    !insertmacro BP_UNLIST_VALUE NoRepair
    !insertmacro BP_UNLIST_VALUE EstimatedSize
    !insertmacro BP_CLOSE_LISTING
  ${EndIf}
!macroend

!macro BP_COMMIT_TRANSACTION
  StrCpy $0 0
  System::Call 'KtmW32::CommitTransaction(p $BpTransaction) i .r0'
  StrCmp $0 1 0 bp_transaction_failed
  System::Call 'kernel32::CloseHandle(p $BpTransaction)'
  StrCpy $BpTransaction ""
!macroend

; A copy of either uninstaller can have started before an update. Remove
; the union of both payloads, including the uninstaller, in the same commit.
!macro BP_REMOVE_PAYLOAD
  !insertmacro BP_BEGIN_TRANSACTION
  !insertmacro BP_EACH_SHIPPED BP_DELETE_FILE
  ; Earlier releases installed these beside the app.
  !insertmacro BP_DELETE_FILE "${BP_DXC_DLL}"
  !insertmacro BP_DELETE_FILE "${BP_DXIL_DLL}"
  !ifdef BP_RUST_PAYLOAD
    !insertmacro BP_DELETE_FILE "${BP_SDL_DLL}"
    !insertmacro BP_DELETE_FILE "${BP_GRAPHICS_DLL}"
  !endif
  !insertmacro BP_DELETE_FILE "${BP_UNINSTALL_EXE}"
  !insertmacro BP_UNREGISTER
  !insertmacro BP_COMMIT_TRANSACTION
  Goto bp_removed
  bp_transaction_failed:
    !insertmacro BP_CANCEL_TRANSACTION
    Goto bp_remove_failed
  bp_removed:
!macroend

!macro BP_HOOK_PAYLOAD_COMPLETE
  !insertmacro BP_EACH_SHIPPED BP_FLUSH_FILE
  !insertmacro BP_FLUSH_FILE "${BP_UNINSTALL_EXE}"
  ; Both CLIs run the desktop beside them. Exercise the loader, including
  ; its imports, before giving up the last runnable program.
  nsExec::Exec /TIMEOUT=120000 '"$BpStage\${BP_CLI_EXE}" --help'
  Pop $0
  SetOutPath "$INSTDIR"
  ${If} $0 != "0"
    MessageBox MB_ICONSTOP|MB_OK "The new BattlePlan could not start. Check the installation files and run setup again." /SD IDOK
    SetErrorLevel 1603
    Abort
  ${EndIf}

  !insertmacro BP_BEGIN_TRANSACTION
  StrCpy $BpDisplayName "${BP_APP_NAME}"
  StrCpy $BpDisplayVersion "${BP_VERSION}"
  !insertmacro BP_REGISTER new
  !insertmacro BP_EACH_SHIPPED BP_PUBLISH_FILE
  ; Earlier releases installed these beside the app.
  !insertmacro BP_DELETE_FILE "${BP_DXC_DLL}"
  !insertmacro BP_DELETE_FILE "${BP_DXIL_DLL}"
  !insertmacro BP_PUBLISH_FILE "${BP_UNINSTALL_EXE}"
  !ifdef BP_RUST_PAYLOAD
    !insertmacro BP_DELETE_FILE "${BP_SDL_DLL}"
    !insertmacro BP_DELETE_FILE "${BP_GRAPHICS_DLL}"
  !endif
  !insertmacro BP_COMMIT_TRANSACTION
  RMDir "$BpStage"
  StrCpy $BpStage ""
  Goto bp_published

  bp_transaction_failed:
    !insertmacro BP_CANCEL_TRANSACTION
    MessageBox MB_ICONSTOP|MB_OK "${BP_SAID_SWITCH_FAILED}" /SD IDOK
    SetErrorLevel 1603
    Abort
  bp_published:
!macroend

!define BP_SAID_SWITCH_FAILED "Setup couldn't switch to the new BattlePlan. Check that the folder is on a local NTFS drive with free space and close programs using it."

!macro BP_CANCEL_TRANSACTION
  ${If} $BpListing != ""
    System::Call 'advapi32::RegCloseKey(p $BpListing)'
    StrCpy $BpListing ""
  ${EndIf}
  ${If} $BpTransaction != ""
    System::Call 'KtmW32::RollbackTransaction(p $BpTransaction)'
    System::Call 'kernel32::CloseHandle(p $BpTransaction)'
    StrCpy $BpTransaction ""
  ${EndIf}
!macroend

; A setup predating the transaction could leave either half behind.
; Repair the installed generation before even trying to stage the next.
!macro BP_INSTALLED_STRING field output
  System::Call 'version::VerQueryValueW(p r5, w "\StringFileInfo\040904b0\${field}", *p .r1, *i .r2) i .r0'
  ${If} $0 != 0
  ${AndIf} $2 > 1
    System::Call '*$1(&w$2 .r3)'
    StrCpy ${output} $3
  ${EndIf}
!macroend

!macro BP_DEFINE_REPAIR un
Function ${un}BpRepairRegistration
  StrCmp $BpAppKey "" bp_transaction_failed
  StrCpy $0 -1
  System::Call 'advapi32::RegOpenKeyExW(p 0x80000001, w "$BpAppKey", i 0, i 0x101, *p .r1) i .r0'
  ${If} $0 == 2
    StrCpy $BpNeedsRepair 1
    StrCpy $BpListedName ""
    StrCpy $BpListedVersion ""
  ${Else}
    StrCmp $0 0 0 bp_transaction_failed
    StrCpy $BpListing $1
    !insertmacro BP_CHECK_OWNER
    !insertmacro BP_CLOSE_LISTING
    ; The older BattlePlan keeps its entry until the new one is committed.
    ${If} $BpListedOlder == 1
      Return
    ${EndIf}
  ${EndIf}
  StrCpy $BpDisplayName $BpListedName
  StrCpy $BpDisplayVersion $BpListedVersion
  ${If} ${FileExists} "$INSTDIR\${BP_APP_EXE}"
  ${AndIf} ${FileExists} "$INSTDIR\${BP_UNINSTALL_EXE}"
    ; Use the installed binary's version, never the incoming version.
    System::Call 'version::GetFileVersionInfoSizeW(w "$INSTDIR\${BP_APP_EXE}", p 0) i .r6'
    ${If} $6 > 0
      System::Alloc $6
      Pop $5
      ${If} $5 P<> 0
        System::Call 'version::GetFileVersionInfoW(w "$INSTDIR\${BP_APP_EXE}", i 0, i r6, p r5) i .r0'
        ${If} $0 != 0
          !insertmacro BP_INSTALLED_STRING ProductName $BpDisplayName
          !insertmacro BP_INSTALLED_STRING ProductVersion $BpDisplayVersion
        ${EndIf}
        System::Free $5
      ${EndIf}
    ${EndIf}
    ${If} $BpDisplayName == ""
      StrCpy $BpDisplayName "${BP_PRODUCT_NAME}"
    ${EndIf}
    ${If} $BpDisplayName != "${BP_PRODUCT_NAME}"
    ${AndIf} $BpDisplayName != "${BP_APP_NAME}"
    ${AndIf} $BpDisplayName != "${BP_OTHER_APP_NAME}"
      Goto bp_transaction_failed
    ${EndIf}
    ${If} $BpNeedsRepair == 0
    ${AndIf} $BpDisplayName == $BpListedName
    ${AndIf} $BpDisplayVersion == $BpListedVersion
      Return
    ${EndIf}
    !insertmacro BP_BEGIN_TRANSACTION
    !insertmacro BP_REGISTER repair
  ${ElseIf} $BpListedName != ""
    ; Neither a disconnected volume nor access denied proves removal.
    System::Call 'kernel32::GetFileAttributesW(w "$INSTDIR\${BP_APP_EXE}") i .r0 ?e'
    Pop $1
    StrCmp $0 -1 0 bp_keep_listing
    StrCmp $1 2 0 bp_keep_listing
    System::Call 'kernel32::GetFileAttributesW(w "$INSTDIR\${BP_UNINSTALL_EXE}") i .r0 ?e'
    Pop $1
    StrCmp $0 -1 0 bp_keep_listing
    StrCmp $1 2 0 bp_keep_listing
    !insertmacro BP_BEGIN_TRANSACTION
    !insertmacro BP_UNREGISTER
  ${Else}
    bp_keep_listing:
    Return
  ${EndIf}
  !insertmacro BP_COMMIT_TRANSACTION
  Return
  bp_transaction_failed:
    !insertmacro BP_CANCEL_TRANSACTION
    MessageBox MB_ICONSTOP|MB_OK "Setup couldn't verify or repair the Installed Apps entry for BattlePlan in $INSTDIR. Check which copy is registered before trying again." /SD IDOK
    SetErrorLevel 1603
    Abort
FunctionEnd
!macroend
!insertmacro BP_DEFINE_REPAIR ""
!insertmacro BP_DEFINE_REPAIR "un."

!macro BP_DROP_FILE name
  Delete "$BpStage\${name}"
!macroend

!macro BP_DISCARD_STAGE
  ${If} $BpStage != ""
    System::Call 'kernel32::GetFileAttributesW(w "$BpStage") i .r0'
    IntOp $0 $0 & 0x410
    ${If} $0 = 0x10
      !insertmacro BP_EACH_SHIPPED BP_DROP_FILE
      ; Earlier releases installed these beside the app.
      !insertmacro BP_DROP_FILE "${BP_DXC_DLL}"
      !insertmacro BP_DROP_FILE "${BP_DXIL_DLL}"
      !ifdef BP_RUST_PAYLOAD
        !insertmacro BP_DROP_FILE "${BP_SDL_DLL}"
        !insertmacro BP_DROP_FILE "${BP_GRAPHICS_DLL}"
      !endif
      !insertmacro BP_DROP_FILE "${BP_UNINSTALL_EXE}"
      !insertmacro BP_DROP_FILE "${BP_LEGACY_APP_EXE}"
      RMDir "$BpStage\restore.pending"
      Delete "$BpStage\restore.pending"
      Delete "$BpStage\restore.next"
      RMDir "$BpStage"
    ${EndIf}
    StrCpy $BpStage ""
  ${EndIf}
!macroend

; Clean only our exact <pid>-<signed GetTickCount> names. Older setups
; used recovery-* for backups. Never interpret them as an instruction.
!macro BP_DROP_FOLDERS prefix
  FindFirst $R8 $R9 "$INSTDIR\${prefix}-*"
  ${While} $R9 != ""
    StrLen $R0 "${prefix}-"
    StrCpy $R0 $R9 "" $R0
    IntOp $R1 $R0 + 0
    StrLen $R2 "$R1-"
    StrCpy $R2 $R0 "" $R2
    IntOp $R2 $R2 + 0
    ${If} $R9 S== "${prefix}-$R1-$R2"
    ${AndIf} $R1 > 0
      StrCpy $BpStage "$INSTDIR\$R9"
      !insertmacro BP_DISCARD_STAGE
    ${EndIf}
    FindNext $R8 $R9
  ${EndWhile}
  FindClose $R8
!macroend
