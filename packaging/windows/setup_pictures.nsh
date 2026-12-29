; Setup's pages and messages for tools/blood/setup_pictures.py. A setup compiled with this file in place of
; setup_coordination.nsh (/DBP_COORDINATION_INCLUDE) shows what /PICTURE=NAME asks for and installs nothing: both of its
; sections end before they write a file or a key. All it lays down is its own uninstaller, in the folder that Windows
; deletes with it. The names are PAGES and MESSAGES of that tool.
!include "${__FILEDIR__}\setup_coordination.nsh"

!define BP_PICTURE_DIR "C:\Programs\BattlePlan"
; Longer than any picture takes: the tool ends the program.
!define BP_PICTURE_REST 600000

Var BpPicture

!macroundef BP_HOOK_INIT
!macroundef BP_HOOK_ABORT
!macroundef BP_HOOK_PREINSTALL
!macroundef BP_HOOK_POSTINSTALL
!macroundef BP_HOOK_INSTFAILED
!macroundef BP_HOOK_UN_INIT
!macroundef BP_HOOK_PREUNINSTALL
!macroundef BP_HOOK_POSTUNINSTALL
!macroundef BP_HOOK_UNINSTFAILED

!macro BP_PICTURE_ASKED
  ${GetParameters} $0
  ${GetOptions} $0 "/PICTURE=" $BpPicture
  StrCpy $INSTDIR "${BP_PICTURE_DIR}"
!macroend

!macro BP_PICTURE_MESSAGE name buttons text
  ${If} $BpPicture == "${name}"
    MessageBox ${buttons} "${text}"
    Quit
  ${EndIf}
!macroend

!macro BP_HOOK_INIT
  !insertmacro BP_PICTURE_ASKED
  StrCpy $BpMenuApp 1
  StrCpy $BpMenuRecorder 0
  StrCpy $BpDesktopApp 1
  StrCpy $BpDesktopRecorder 0
  !ifdef BP_SAID_BUSY
    !insertmacro BP_PICTURE_MESSAGE "not-64-bit" MB_ICONSTOP|MB_OK "${BP_SAID_NOT_64_BIT}"
    !insertmacro BP_PICTURE_MESSAGE "runtime" MB_ICONSTOP|MB_RETRYCANCEL "${BP_SAID_RUNTIME}"
    !insertmacro BP_PICTURE_MESSAGE "running" MB_ICONINFORMATION|MB_OKCANCEL "${BP_APP_NAME} ${BP_SAID_RUNNING}"
    !insertmacro BP_PICTURE_MESSAGE "busy" MB_ICONEXCLAMATION|MB_OK "${BP_SAID_BUSY}"
    !insertmacro BP_PICTURE_MESSAGE "in-use" MB_ICONEXCLAMATION|MB_OK "$INSTDIR\${BP_APP_EXE} ${BP_SAID_IN_USE}"
    !insertmacro BP_PICTURE_MESSAGE "not-written" MB_ICONSTOP|MB_OK "${BP_SAID_NOT_WRITTEN}"
    !insertmacro BP_PICTURE_MESSAGE "switch-failed" MB_ICONSTOP|MB_OK "${BP_SAID_SWITCH_FAILED}"
  !endif
  ${If} $BpPicture == "uninstall"
  ${OrIf} $BpPicture == "removing"
  ${OrIf} $BpPicture == "uninstall-stopped"
    InitPluginsDir
    WriteUninstaller "$PLUGINSDIR\${BP_UNINSTALL_EXE}"
    ExecWait '"$PLUGINSDIR\${BP_UNINSTALL_EXE}" /PICTURE=$BpPicture _?=$PLUGINSDIR'
    Quit
  ${EndIf}
  ; Setup has taken /PICTURE for its own /P, for GetOptions looks at the first letters alone.
  ${If} $BpPicture == "shortcuts"
    StrCpy $BpPassiveMode 0
  ${Else}
    StrCpy $BpPassiveMode 1
  ${EndIf}
!macroend

!macro BP_HOOK_PREINSTALL
  ${If} $BpPicture == "installing"
    DetailPrint "Updating command-line access"
    Sleep ${BP_PICTURE_REST}
  ${ElseIf} $BpPicture == "stopped"
    Abort
  ${EndIf}
  StrCpy $BpPassiveMode 0
  Return
!macroend

!macro BP_HOOK_UN_INIT
  !insertmacro BP_PICTURE_ASKED
!macroend

!macro BP_HOOK_PREUNINSTALL
  ${If} $BpPicture == "removing"
    DetailPrint "Removing cached files"
    Sleep ${BP_PICTURE_REST}
  ${ElseIf} $BpPicture == "uninstall-stopped"
    Abort
  ${EndIf}
  Return
!macroend
