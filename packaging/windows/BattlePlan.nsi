Unicode true
ManifestDPIAware true
RequestExecutionLevel user
SetCompressor /SOLID lzma

!ifndef BP_VERSION
  !error "BP_VERSION must be defined"
!endif
!ifndef BP_VI_VERSION
  !error "BP_VI_VERSION must be defined"
!endif
!ifndef BP_CHANNEL_LABEL
  !error "BP_CHANNEL_LABEL must be defined"
!endif
!ifndef BP_OTHER_CHANNEL_LABEL
  !error "BP_OTHER_CHANNEL_LABEL must be defined"
!endif
!ifndef BP_STAGE_DIR
  !error "BP_STAGE_DIR must be defined"
!endif
!ifndef BP_ICON
  !error "BP_ICON must be defined"
!endif
!ifndef BP_OUT_FILE
  !error "BP_OUT_FILE must be defined"
!endif

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"
!include "nsDialogs.nsh"
!include "x64.nsh"
!include "StrFunc.nsh"
${StrStr}
${UnStrRep}

!define BP_PRODUCT_NAME "BattlePlan"
!define BP_PUBLISHER "BattlePlan"
!define BP_DESCRIPTION "Campaign replays and analytics"
!define BP_APP_NAME "BattlePlan (${BP_CHANNEL_LABEL})"
!define BP_OTHER_APP_NAME "BattlePlan (${BP_OTHER_CHANNEL_LABEL})"
!define BP_RECORDER_NAME "BattlePlan Recorder (${BP_CHANNEL_LABEL})"
!define BP_OTHER_RECORDER_NAME "BattlePlan Recorder (${BP_OTHER_CHANNEL_LABEL})"
!define BP_APP_EXE "battleplan.exe"
!define BP_RECORDER_EXE "battleplan-recorder.exe"
!define BP_CLI_EXE "battleplan-cli.exe"
!define BP_COLLECTOR_DLL "collector.dll"
!define BP_DXC_DLL "dxcompiler.dll"
!define BP_DXIL_DLL "dxil.dll"
!define BP_LICENSE_FILE "LICENSE"
!define BP_NOTICES_FILE "THIRD-PARTY-NOTICES.txt"
!define BP_UNINSTALL_EXE "uninstall.exe"
!define BP_PROG_ID "BattlePlan.Recording"
!define BP_FILE_EXT ".battleplan"
!define BP_FILE_DESC "BattlePlan recording"
!define BP_UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\BattlePlan"
!define BP_CAPABILITIES_KEY "Software\BattlePlan\Capabilities"
!define BP_RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"
!define BP_RUN_VALUE "BattlePlan Recorder"
!define BP_SETUP_MUTEX "Local\BattlePlan.Setup"

Name "${BP_APP_NAME}"
OutFile "${BP_OUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\BattlePlan"
InstallDirRegKey HKCU "${BP_UNINST_KEY}" "InstallLocation"
BrandingText "${BP_APP_NAME} ${BP_VERSION}"

VIProductVersion "${BP_VI_VERSION}"
VIFileVersion "${BP_VI_VERSION}"
VIAddVersionKey "ProductName" "${BP_APP_NAME}"
VIAddVersionKey "CompanyName" "${BP_PUBLISHER}"
VIAddVersionKey "FileDescription" "${BP_APP_NAME} Setup"
VIAddVersionKey "FileVersion" "${BP_VERSION}"
VIAddVersionKey "ProductVersion" "${BP_VERSION}"
VIAddVersionKey "LegalCopyright" "Copyright (c) BattlePlan contributors"

Var BpPassiveMode
Var BpUpdateMode
Var BpRelaunchReplay
Var BpRelaunchRecorder
Var BpStartCheckbox
Var BpStartRecorder
Var BpInstalled
Var BpMissingVcDlls

!ifdef BP_COORDINATION_INCLUDE
  !include "${BP_COORDINATION_INCLUDE}"
!else
  !if /FileExists "${__FILEDIR__}\setup_coordination.nsh"
    !include "${__FILEDIR__}\setup_coordination.nsh"
  !endif
!endif

!ifmacrondef BP_HOOK_INIT
  !macro BP_HOOK_INIT
  !macroend
!endif
!ifmacrondef BP_HOOK_GUIINIT
  !macro BP_HOOK_GUIINIT
  !macroend
!endif
!ifmacrondef BP_HOOK_ABORT
  !macro BP_HOOK_ABORT
  !macroend
!endif
!ifmacrondef BP_HOOK_PREINSTALL
  !macro BP_HOOK_PREINSTALL
  !macroend
!endif
!ifmacrondef BP_HOOK_POSTINSTALL
  !macro BP_HOOK_POSTINSTALL
  !macroend
!endif
!ifmacrondef BP_HOOK_INSTFAILED
  !macro BP_HOOK_INSTFAILED
  !macroend
!endif
!ifmacrondef BP_HOOK_UN_INIT
  !macro BP_HOOK_UN_INIT
  !macroend
!endif
!ifmacrondef BP_HOOK_PREUNINSTALL
  !macro BP_HOOK_PREUNINSTALL
  !macroend
!endif
!ifmacrondef BP_HOOK_POSTUNINSTALL
  !macro BP_HOOK_POSTUNINSTALL
  !macroend
!endif
!ifmacrondef BP_HOOK_UNINSTFAILED
  !macro BP_HOOK_UNINSTFAILED
  !macroend
!endif

!define MUI_ICON "${BP_ICON}"
!define MUI_UNICON "${BP_ICON}"
!define MUI_ABORTWARNING
!define MUI_CUSTOMFUNCTION_GUIINIT BpGuiInit
!define MUI_CUSTOMFUNCTION_ABORT BpAbort
!define MUI_WELCOMEPAGE_TEXT "This installs ${BP_APP_NAME} and ${BP_RECORDER_NAME} for your Windows account. No administrator rights are needed.$\r$\n$\r$\n${BP_RECORDER_NAME} records your campaigns while the game runs.$\r$\n$\r$\n$_CLICK"
!define MUI_PAGE_CUSTOMFUNCTION_PRE BpWelcomePre
!define MUI_PAGE_CUSTOMFUNCTION_SHOW BpWelcomeShow
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE BpWelcomeLeave

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

!macro BP_PARSE_FLAGS
  StrCpy $BpPassiveMode 0
  StrCpy $BpUpdateMode 0
  StrCpy $BpRelaunchReplay 0
  StrCpy $BpRelaunchRecorder 0
  StrCpy $BpStartRecorder ""
  StrCpy $BpInstalled 0
  ${GetParameters} $0
  ${GetOptions} $0 "/P" $1
  ${IfNot} ${Errors}
    StrCpy $BpPassiveMode 1
  ${EndIf}
  ${GetOptions} $0 "/UPDATE" $1
  ${IfNot} ${Errors}
    StrCpy $BpUpdateMode 1
  ${EndIf}
  ${GetOptions} $0 "/R" $1
  ${IfNot} ${Errors}
    StrCpy $BpRelaunchReplay 1
  ${EndIf}
  ${GetOptions} $0 "/BATTLEPLANRECORDER" $1
  ${IfNot} ${Errors}
    StrCpy $BpRelaunchRecorder 1
  ${EndIf}
!macroend

!macro BP_CHECK_VC_RUNTIME_DLL dll
  ${IfNot} ${FileExists} "$SYSDIR\${dll}"
    ${If} $BpMissingVcDlls == ""
      StrCpy $BpMissingVcDlls "${dll}"
    ${Else}
      StrCpy $BpMissingVcDlls "$BpMissingVcDlls, ${dll}"
    ${EndIf}
  ${EndIf}
!macroend

Function BpCheckVcRuntime
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP|MB_OK "${BP_APP_NAME} requires 64-bit Windows." /SD IDOK
    SetErrorLevel 1603
    Abort
  ${EndIf}
  ${Do}
    StrCpy $BpMissingVcDlls ""
    ${DisableX64FSRedirection}
    !insertmacro BP_CHECK_VC_RUNTIME_DLL "MSVCP140.dll"
    !insertmacro BP_CHECK_VC_RUNTIME_DLL "VCRUNTIME140.dll"
    !insertmacro BP_CHECK_VC_RUNTIME_DLL "VCRUNTIME140_1.dll"
    ${EnableX64FSRedirection}
    ${If} $BpMissingVcDlls == ""
      ${ExitDo}
    ${EndIf}
    ${If} ${Silent}
    ${OrIf} $BpPassiveMode == 1
      SetErrorLevel 1603
      Abort
    ${EndIf}
    MessageBox MB_ICONEXCLAMATION|MB_RETRYCANCEL "Microsoft Visual C++ Redistributable (x64) is required by BattlePlan's shader compiler and is missing ($BpMissingVcDlls).$\r$\n$\r$\nInstall the Microsoft Visual C++ Redistributable for x64, then choose Retry to continue, or Cancel to stop without changing your system." /SD IDCANCEL IDRETRY bp_vc_retry
    SetErrorLevel 1603
    Abort
    bp_vc_retry:
  ${Loop}
FunctionEnd

!macro BP_REMOVE_OBSOLETE_FILES
  Delete "$INSTDIR\replay-desktop.exe"
  Delete "$INSTDIR\viewer.exe"
  Delete "$INSTDIR\LICENSES\DirectXShaderCompiler-LICENSE-LLVM.txt"
  Delete "$INSTDIR\LICENSES\DirectXShaderCompiler-LICENSE-MIT.txt"
  Delete "$INSTDIR\LICENSES\DirectXShaderCompiler-LICENSE-MS.txt"
  Delete "$INSTDIR\LICENSES\Fontsource-cascadia-code-LICENSE.txt"
  Delete "$INSTDIR\LICENSES\Fontsource-inter-LICENSE.txt"
  Delete "$INSTDIR\LICENSES\Fontsource-roboto-LICENSE.txt"
  Delete "$INSTDIR\LICENSES\Fontsource-roboto-condensed-LICENSE.txt"
  Delete "$INSTDIR\LICENSES\Fontsource-source-serif-4-LICENSE.txt"
  Delete "$INSTDIR\LICENSES\IJG-libjpeg-README.txt"
  Delete "$INSTDIR\LICENSES\Lucide-LICENSE.txt"
  Delete "$INSTDIR\LICENSES\PhysFS-LICENSE.txt"
  Delete "$INSTDIR\LICENSES\SDL-LICENSE.txt"
  Delete "$INSTDIR\LICENSES\byteorder-lite-LICENSE-MIT.txt"
  Delete "$INSTDIR\LICENSES\color_quant-LICENSE-MIT.txt"
  Delete "$INSTDIR\LICENSES\eframe-LICENSE-APACHE.txt"
  Delete "$INSTDIR\LICENSES\eframe-LICENSE-MIT.txt"
  Delete "$INSTDIR\LICENSES\gif-LICENSE-MIT.txt"
  Delete "$INSTDIR\LICENSES\image-LICENSE-MIT.txt"
  Delete "$INSTDIR\LICENSES\libpng-LICENSE.txt"
  Delete "$INSTDIR\LICENSES\libwebp-COPYING.txt"
  Delete "$INSTDIR\LICENSES\libwebp-PATENTS.txt"
  Delete "$INSTDIR\LICENSES\libwebp-sys2-LICENSE.txt"
  Delete "$INSTDIR\LICENSES\moxcms-LICENSE-BSD.txt"
  Delete "$INSTDIR\LICENSES\pxfm-LICENSE-BSD.txt"
  Delete "$INSTDIR\LICENSES\tao-LICENSE-APACHE.txt"
  Delete "$INSTDIR\LICENSES\tao-LICENSE.spdx"
  Delete "$INSTDIR\LICENSES\tauri-LICENSE-APACHE.txt"
  Delete "$INSTDIR\LICENSES\tauri-LICENSE-MIT.txt"
  Delete "$INSTDIR\LICENSES\webp-animation-LICENSE-MIT.txt"
  Delete "$INSTDIR\LICENSES\winit-LICENSE-APACHE.txt"
  Delete "$INSTDIR\LICENSES\xxhash-BSD-2-Clause.txt"
  RMDir "$INSTDIR\LICENSES"
!macroend

Function .onInit
  SetShellVarContext current
  SetRegView 64
  !insertmacro BP_PARSE_FLAGS
  !insertmacro BP_HOOK_INIT
  Call BpCheckVcRuntime
FunctionEnd

Function BpGuiInit
  !insertmacro BP_HOOK_GUIINIT
FunctionEnd

Function BpAbort
  !insertmacro BP_HOOK_ABORT
FunctionEnd

Function BpWelcomePre
  ${If} $BpPassiveMode == 1
    Abort
  ${EndIf}
FunctionEnd

Function BpWelcomeShow
  ${NSD_CreateCheckbox} 120u 172u 195u 12u "Start ${BP_RECORDER_NAME} when Windows starts"
  Pop $BpStartCheckbox
  SetCtlColors $BpStartCheckbox "" "${MUI_BGCOLOR}"
  ReadRegStr $0 HKCU "${BP_RUN_KEY}" "${BP_RUN_VALUE}"
  ${If} $0 != ""
    ${NSD_Check} $BpStartCheckbox
  ${EndIf}
FunctionEnd

Function BpWelcomeLeave
  ${NSD_GetState} $BpStartCheckbox $BpStartRecorder
FunctionEnd

Function .onInstFailed
  !insertmacro BP_HOOK_INSTFAILED
FunctionEnd

Function un.onInit
  SetShellVarContext current
  SetRegView 64
  !insertmacro BP_PARSE_FLAGS
  !insertmacro BP_HOOK_UN_INIT
FunctionEnd

Function un.onUninstFailed
  !insertmacro BP_HOOK_UNINSTFAILED
FunctionEnd

Section "BattlePlan" SecMain
  SectionIn RO
  SetShellVarContext current
  SetRegView 64
  !insertmacro BP_HOOK_PREINSTALL

  SetOutPath "$INSTDIR"
  ${If} ${FileExists} "$INSTDIR\${BP_CLI_EXE}"
    nsExec::Exec '"$INSTDIR\${BP_CLI_EXE}" session stop --all'
    Pop $0
  ${EndIf}
  File "${BP_STAGE_DIR}\${BP_APP_EXE}"
  File "${BP_STAGE_DIR}\${BP_RECORDER_EXE}"
  File "${BP_STAGE_DIR}\${BP_CLI_EXE}"
  File "${BP_STAGE_DIR}\${BP_COLLECTOR_DLL}"
  File "${BP_STAGE_DIR}\${BP_DXC_DLL}"
  File "${BP_STAGE_DIR}\${BP_DXIL_DLL}"
  File "${BP_STAGE_DIR}\${BP_LICENSE_FILE}"
  File "${BP_STAGE_DIR}\${BP_NOTICES_FILE}"
  WriteUninstaller "$INSTDIR\${BP_UNINSTALL_EXE}"

  !insertmacro BP_REMOVE_OBSOLETE_FILES

  Delete "$SMPROGRAMS\${BP_OTHER_APP_NAME}.lnk"
  Delete "$SMPROGRAMS\${BP_OTHER_RECORDER_NAME}.lnk"
  CreateShortcut "$SMPROGRAMS\${BP_APP_NAME}.lnk" "$INSTDIR\${BP_APP_EXE}" "" "$INSTDIR\${BP_APP_EXE}" 0
  CreateShortcut "$SMPROGRAMS\${BP_RECORDER_NAME}.lnk" "$INSTDIR\${BP_RECORDER_EXE}" "" "$INSTDIR\${BP_RECORDER_EXE}" 0

  ${If} $BpStartRecorder == 1
    WriteRegStr HKCU "${BP_RUN_KEY}" "${BP_RUN_VALUE}" '"$INSTDIR\${BP_RECORDER_EXE}" --startup'
  ${ElseIf} $BpStartRecorder == 0
    ReadRegStr $0 HKCU "${BP_RUN_KEY}" "${BP_RUN_VALUE}"
    ${If} $0 == '"$INSTDIR\${BP_RECORDER_EXE}" --startup'
    ${OrIf} $0 == '"$INSTDIR\${BP_RECORDER_EXE}"'
    ${OrIf} $0 == '$INSTDIR\${BP_RECORDER_EXE}'
      DeleteRegValue HKCU "${BP_RUN_KEY}" "${BP_RUN_VALUE}"
    ${EndIf}
  ${EndIf}

  WriteRegStr HKCU "${BP_UNINST_KEY}" "DisplayName" "${BP_APP_NAME}"
  WriteRegStr HKCU "${BP_UNINST_KEY}" "DisplayVersion" "${BP_VERSION}"
  WriteRegStr HKCU "${BP_UNINST_KEY}" "Publisher" "${BP_PUBLISHER}"
  WriteRegStr HKCU "${BP_UNINST_KEY}" "DisplayIcon" '"$INSTDIR\${BP_APP_EXE}",0'
  WriteRegStr HKCU "${BP_UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${BP_UNINST_KEY}" "UninstallString" '"$INSTDIR\${BP_UNINSTALL_EXE}"'
  WriteRegStr HKCU "${BP_UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\${BP_UNINSTALL_EXE}" /S'
  WriteRegDWORD HKCU "${BP_UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${BP_UNINST_KEY}" "NoRepair" 1
  SectionGetSize ${SecMain} $0
  WriteRegDWORD HKCU "${BP_UNINST_KEY}" "EstimatedSize" $0

  WriteRegStr HKCU "Software\Classes\${BP_PROG_ID}" "" "${BP_FILE_DESC}"
  WriteRegStr HKCU "Software\Classes\${BP_PROG_ID}\DefaultIcon" "" '"$INSTDIR\${BP_APP_EXE}",0'
  WriteRegStr HKCU "Software\Classes\${BP_PROG_ID}\shell\open\command" "" '"$INSTDIR\${BP_APP_EXE}" --recording "%1"'
  WriteRegStr HKCU "Software\Classes\${BP_FILE_EXT}\OpenWithProgids" "${BP_PROG_ID}" ""
  WriteRegStr HKCU "Software\Classes\Applications\${BP_APP_EXE}\shell\open\command" "" '"$INSTDIR\${BP_APP_EXE}" --recording "%1"'

  WriteRegStr HKCU "${BP_CAPABILITIES_KEY}" "ApplicationName" "${BP_PRODUCT_NAME}"
  WriteRegStr HKCU "${BP_CAPABILITIES_KEY}" "ApplicationDescription" "${BP_DESCRIPTION}"
  WriteRegStr HKCU "${BP_CAPABILITIES_KEY}\FileAssociations" "${BP_FILE_EXT}" "${BP_PROG_ID}"
  WriteRegStr HKCU "Software\RegisteredApplications" "${BP_PRODUCT_NAME}" "${BP_CAPABILITIES_KEY}"

  ReadRegStr $0 HKCU "Environment" "Path"
  ${StrStr} $1 ";$0;" ";$INSTDIR;"
  ${If} $1 == ""
    ${If} $0 == ""
      WriteRegExpandStr HKCU "Environment" "Path" "$INSTDIR"
    ${Else}
      WriteRegExpandStr HKCU "Environment" "Path" "$0;$INSTDIR"
    ${EndIf}
    SendMessage ${HWND_BROADCAST} ${WM_SETTINGCHANGE} 0 "STR:Environment" /TIMEOUT=500
  ${EndIf}

  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'

  StrCpy $BpInstalled 1
  !insertmacro BP_HOOK_POSTINSTALL
SectionEnd

Section "Uninstall"
  SetShellVarContext current
  SetRegView 64
  !insertmacro BP_HOOK_PREUNINSTALL

  ${If} ${FileExists} "$INSTDIR\${BP_CLI_EXE}"
    nsExec::Exec '"$INSTDIR\${BP_CLI_EXE}" session stop --all'
    Pop $0
  ${EndIf}
  Delete "$INSTDIR\${BP_APP_EXE}"
  Delete "$INSTDIR\${BP_RECORDER_EXE}"
  Delete "$INSTDIR\${BP_CLI_EXE}"
  Delete "$INSTDIR\${BP_COLLECTOR_DLL}"
  Delete "$INSTDIR\${BP_DXC_DLL}"
  Delete "$INSTDIR\${BP_DXIL_DLL}"
  Delete "$INSTDIR\${BP_LICENSE_FILE}"
  Delete "$INSTDIR\${BP_NOTICES_FILE}"
  Delete "$INSTDIR\${BP_UNINSTALL_EXE}"
  !insertmacro BP_REMOVE_OBSOLETE_FILES
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\${BP_APP_NAME}.lnk"
  Delete "$SMPROGRAMS\${BP_RECORDER_NAME}.lnk"
  Delete "$SMPROGRAMS\${BP_OTHER_APP_NAME}.lnk"
  Delete "$SMPROGRAMS\${BP_OTHER_RECORDER_NAME}.lnk"

  ReadRegStr $0 HKCU "${BP_RUN_KEY}" "${BP_RUN_VALUE}"
  ${If} $0 == '"$INSTDIR\${BP_RECORDER_EXE}" --startup'
  ${OrIf} $0 == '"$INSTDIR\${BP_RECORDER_EXE}"'
  ${OrIf} $0 == '$INSTDIR\${BP_RECORDER_EXE}'
    DeleteRegValue HKCU "${BP_RUN_KEY}" "${BP_RUN_VALUE}"
  ${EndIf}

  DeleteRegKey HKCU "${BP_UNINST_KEY}"
  DeleteRegKey HKCU "Software\Classes\${BP_PROG_ID}"
  DeleteRegValue HKCU "Software\Classes\${BP_FILE_EXT}\OpenWithProgids" "${BP_PROG_ID}"
  DeleteRegKey /ifempty HKCU "Software\Classes\${BP_FILE_EXT}\OpenWithProgids"
  DeleteRegKey /ifempty HKCU "Software\Classes\${BP_FILE_EXT}"
  DeleteRegKey HKCU "Software\Classes\Applications\${BP_APP_EXE}"
  DeleteRegKey HKCU "${BP_CAPABILITIES_KEY}"
  DeleteRegKey /ifempty HKCU "Software\BattlePlan"
  DeleteRegValue HKCU "Software\RegisteredApplications" "${BP_PRODUCT_NAME}"

  ReadRegStr $0 HKCU "Environment" "Path"
  ${UnStrRep} $1 ";$0;" ";$INSTDIR;" ";"
  StrCpy $1 $1 "" 1
  StrCpy $1 $1 -1
  ${If} $1 != $0
    WriteRegExpandStr HKCU "Environment" "Path" "$1"
    SendMessage ${HWND_BROADCAST} ${WM_SETTINGCHANGE} 0 "STR:Environment" /TIMEOUT=500
  ${EndIf}
  RMDir /r "$LOCALAPPDATA\BattlePlan\agent"

  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'

  !insertmacro BP_HOOK_POSTUNINSTALL
SectionEnd
