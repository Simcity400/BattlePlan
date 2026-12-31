Unicode true
ManifestDPIAware true
RequestExecutionLevel user
SetCompressor zlib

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

!define BP_PRODUCT_NAME "BattlePlan"
!define BP_RECORDER_PRODUCT_NAME "BattlePlan Recorder"
!define BP_PUBLISHER "BattlePlan"
!define BP_DESCRIPTION "Campaign replays and analytics"
!define BP_APP_NAME "BattlePlan (${BP_CHANNEL_LABEL})"
!define BP_OTHER_APP_NAME "BattlePlan (${BP_OTHER_CHANNEL_LABEL})"
!define BP_RECORDER_NAME "${BP_RECORDER_PRODUCT_NAME} (${BP_CHANNEL_LABEL})"
!define BP_OTHER_RECORDER_NAME "${BP_RECORDER_PRODUCT_NAME} (${BP_OTHER_CHANNEL_LABEL})"
!define BP_APP_EXE "battleplan.exe"
!define BP_RECORDER_EXE "battleplan-recorder.exe"
!define BP_CLI_EXE "battleplan-cli.exe"
!define BP_COLLECTOR_DLL "collector.dll"
!define BP_DXC_DLL "dxcompiler.dll"
!define BP_DXIL_DLL "dxil.dll"
!define BP_SDL_DLL "SDL3.dll"
!define BP_GRAPHICS_DLL "wgpu_native.dll"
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

!define BP_SAID_NOT_64_BIT "${BP_APP_NAME} requires 64-bit Windows."
!define BP_SAID_RUNTIME "BattlePlan requires Microsoft Visual C++ Redistributable (x64).$\r$\n$\r$\nInstall it, then choose Retry."
!define BP_SAID_NOT_WRITTEN "Setup couldn't write all required files to $INSTDIR. Close programs using these files and run setup again."
!define BP_SAID_DISK_FULL "Setup couldn't write all required files to $INSTDIR because there is not enough free disk space. Free up disk space and run setup again."

!macro BP_EACH_SHIPPED action
  !insertmacro ${action} "${BP_APP_EXE}"
  !insertmacro ${action} "${BP_RECORDER_EXE}"
  !insertmacro ${action} "${BP_CLI_EXE}"
  !insertmacro ${action} "${BP_COLLECTOR_DLL}"
  !insertmacro ${action} "${BP_SDL_DLL}"
  !insertmacro ${action} "${BP_GRAPHICS_DLL}"
  !insertmacro ${action} "${BP_LICENSE_FILE}"
  !insertmacro ${action} "${BP_NOTICES_FILE}"
!macroend

!macro BP_LAY_FILE name
  StrCpy $BpWriting "$INSTDIR\${name}"
  File "${BP_STAGE_DIR}\${name}"
  IfErrors bp_payload_failed
!macroend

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
VIAddVersionKey "BattlePlanAtomicSetup" "1"
VIAddVersionKey "LegalCopyright" "Copyright (c) BattlePlan contributors"

Var BpPassiveMode
Var BpRelaunchReplay
Var BpReplayArguments
Var BpRelaunchRecorder
Var BpMenuApp
Var BpMenuRecorder
Var BpDesktopApp
Var BpDesktopRecorder
Var BpMenuAppBox
Var BpMenuRecorderBox
Var BpDesktopAppBox
Var BpDesktopRecorderBox
Var BpInstalled
Var BpStage
Var BpMissingVcDlls
Var BpRemoveSettings
Var BpRemoveSettingsBox
Var BpLogFile
Var BpWhy
Var BpWriting

!macro BP_LOG line
  DetailPrint "${line}"
  ${If} $BpLogFile != ""
    Push $9
    ClearErrors
    FileOpen $9 "$BpLogFile" a
    ${IfNot} ${Errors}
      FileSeek $9 0 END
      FileWrite $9 "${line}"
      FileWriteByte $9 13
      FileWriteByte $9 10
      FileClose $9
    ${EndIf}
    Pop $9
  ${EndIf}
!macroend

!macro BP_FIND_WHY
  StrCpy $BpWhy "${BP_SAID_NOT_WRITTEN}"
  SectionGetSize ${SecMain} $2
  System::Int64Op $2 * 1024
  Pop $2
  StrCpy $1 $BpWriting
  System::Call 'kernel32::CreateFileW(w r1, i 0x40000000, i 0, p 0, i 3, i 0, p 0) p .r3 ?e'
  Pop $4
  ${If} $3 P<> -1
    System::Call 'kernel32::CloseHandle(p r3)'
  ${ElseIf} $4 = 32
  ${OrIf} $4 = 33
    StrCpy $2 0
  ${EndIf}
  StrCpy $1 $INSTDIR 3
  System::Call 'kernel32::GetDiskFreeSpaceExW(w r1, *l .r4, p 0, p 0) i .r3'
  ${If} $3 <> 0
    System::Int64Op $4 < $2
    Pop $4
    ${If} $4 = 1
      StrCpy $BpWhy "${BP_SAID_DISK_FULL}"
    ${EndIf}
  ${EndIf}
!macroend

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
!define MUI_CUSTOMFUNCTION_ABORT BpAbort
!define MUI_CUSTOMFUNCTION_GUIINIT BpSetupWindow
!define MUI_CUSTOMFUNCTION_UNGUIINIT un.BpSetupWindow
Page custom BpWelcomeShow BpWelcomeLeave
!define MUI_PAGE_HEADER_TEXT "Installing BattlePlan"
!define MUI_PAGE_HEADER_SUBTEXT "${BP_VERSION}"
!define MUI_INSTFILESPAGE_ABORTHEADER_TEXT "Setup stopped"
!define MUI_INSTFILESPAGE_ABORTHEADER_SUBTEXT "${BP_VERSION}"
!define MUI_PAGE_CUSTOMFUNCTION_SHOW BpProgressShow
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE BpProgressLeave
!insertmacro MUI_PAGE_INSTFILES
Page custom BpFinishShow BpFinishLeave
UninstPage custom un.BpConfirmShow un.BpConfirmLeave
!define MUI_PAGE_HEADER_TEXT "Removing BattlePlan"
!define MUI_PAGE_HEADER_SUBTEXT "${BP_VERSION}"
!define /redef MUI_INSTFILESPAGE_ABORTHEADER_TEXT "Uninstall stopped"
!define MUI_PAGE_CUSTOMFUNCTION_SHOW un.BpProgressShow
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE un.BpProgressLeave
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

!macro BP_PARSE_FLAGS
  StrCpy $BpPassiveMode 0
  StrCpy $BpRelaunchReplay 0
  StrCpy $BpReplayArguments ""
  StrCpy $BpRelaunchRecorder 0
  StrCpy $BpRemoveSettings 0
  StrCpy $BpInstalled 0
  StrCpy $BpLogFile ""
  ${GetParameters} $0
  ${GetOptions} $0 "/LOG=" $1
  ${IfNot} ${Errors}
    StrCpy $BpLogFile $1
  ${EndIf}
  System::Call 'kernel32::GetCommandLineW() p .r1'
  System::Call 'shell32::CommandLineToArgvW(p r1, *i .r2) p .r3'
  ${If} $3 P<> 0
    StrCpy $4 $3
    ${DoWhile} $2 > 1
      IntOp $2 $2 - 1
      IntPtrOp $4 $4 + ${NSIS_PTR_SIZE}
      System::Call '*$4(w .r5)'
      StrCpy $6 $5 3
      ${If} $6 == "_?="
      ${OrIf} $6 == "/D="
        ${ExitDo}
      ${ElseIf} $5 == "/P"
        StrCpy $BpPassiveMode 1
      ${ElseIf} $5 == "/R"
        StrCpy $BpRelaunchReplay 1
      ${ElseIf} $5 == "/BATTLEPLANPROFILE"
        GetFullPathName $7 "$EXEDIR\..\..\.."
        StrCpy $8 $7 1 -1
        ${If} $8 == "\"
          StrCpy $7 "$7."
        ${EndIf}
        StrCpy $BpReplayArguments '--data "$7"'
      ${ElseIf} $5 == "/BATTLEPLANRECORDER"
        StrCpy $BpRelaunchRecorder 1
      ${ElseIf} $5 == "/REMOVESETTINGS"
        StrCpy $BpRemoveSettings 1
      ${EndIf}
    ${Loop}
    System::Call 'kernel32::LocalFree(p r3)'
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
    !insertmacro BP_LOG "${BP_SAID_NOT_64_BIT}"
    MessageBox MB_ICONSTOP|MB_OK "${BP_SAID_NOT_64_BIT}" /SD IDOK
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
      !insertmacro BP_LOG "Missing Visual C++ Redistributable DLLs: $BpMissingVcDlls"
      SetErrorLevel 1603
      Abort
    ${EndIf}
    MessageBox MB_ICONSTOP|MB_RETRYCANCEL "${BP_SAID_RUNTIME}" /SD IDCANCEL IDRETRY bp_vc_retry
    SetErrorLevel 1603
    Abort
    bp_vc_retry:
  ${Loop}
FunctionEnd

!macro BP_USER_PATH action
  InitPluginsDir
  File "/oname=$PLUGINSDIR\user-path.ps1" "${__FILEDIR__}\user-path.ps1"
  DetailPrint "Updating command-line access"
  nsExec::ExecToLog '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\user-path.ps1" -Action ${action} -Folder "$INSTDIR" -InstallKey "${BP_UNINST_KEY}"'
  Pop $0
  ${If} $0 != 0
    DetailPrint "The user PATH could not be updated (${action}, $0); battleplan-cli stays in $INSTDIR."
  ${EndIf}
  SendMessage ${HWND_BROADCAST} ${WM_SETTINGCHANGE} 0 "STR:Environment" /TIMEOUT=500
!macroend

!macro BP_REMOVE_OBSOLETE_FILES
  Delete "$INSTDIR\replay-desktop.exe"
  Delete "$INSTDIR\viewer.exe"
  Delete "$INSTDIR\WebView2Loader.dll"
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
  SetAutoClose true
  SetRegView 64
  !insertmacro BP_PARSE_FLAGS
  !insertmacro BP_HOOK_INIT
  Call BpCheckVcRuntime
FunctionEnd

Function BpAbort
  !insertmacro BP_HOOK_ABORT
FunctionEnd

Var BpPage
Var BpArtwork
Var BpLogo
Var BpTitleFont
Var BpLabelFont
Var BpBodyFont
Var BpSmallFont
Var BpOpenCheckbox

!define BP_HEADER "12151C"
!define BP_INK "151820"

!macro BP_LABEL x y width height text font ink background
  nsDialogs::CreateControl STATIC "${DEFAULT_STYLES}|${SS_NOPREFIX}" 0 ${x}u ${y}u ${width}u ${height}u "${text}"
  Pop $0
  SetCtlColors $0 "${ink}" "${background}"
  SendMessage $0 ${WM_SETFONT} ${font} 0
!macroend

!macro BP_CHOICE x y width label box value
  ${NSD_CreateCheckbox} ${x}u ${y}u ${width}u 16u "${label}"
  Pop ${box}
  SetCtlColors ${box} "" "${MUI_BGCOLOR}"
  SendMessage ${box} ${WM_SETFONT} $BpBodyFont 0
  ${NSD_SetState} ${box} ${value}
!macroend

!macro BP_BOUNDS control x y width height
  System::Call '*(i ${x}, i ${y}, i ${width}, i ${height}) p .r0'
  System::Call 'user32::MapDialogRect(p $HWNDPARENT, p r0)'
  System::Call '*$0(i .r1, i .r2, i .r3, i .r4)'
  System::Free $0
  System::Call 'user32::MoveWindow(p ${control}, i r1, i r2, i r3, i r4, i 1)'
!macroend

!macro BP_SETUP_CALLBACKS prefix
Function ${prefix}BpSetupWindow
  InitPluginsDir
  File "/oname=$PLUGINSDIR\modern-wizard.bmp" "${__FILEDIR__}\assets\setup.bmp"
  CreateFont $BpTitleFont "Segoe UI" 15 600
  CreateFont $BpLabelFont "Segoe UI" 10 600
  CreateFont $BpBodyFont "Segoe UI" 10
  CreateFont $BpSmallFont "Segoe UI" 9
  ShowWindow $mui.Branding.Background ${SW_HIDE}
  ShowWindow $mui.Branding.Text ${SW_HIDE}
  ShowWindow $mui.Line.Standard ${SW_HIDE}
  ShowWindow $mui.Line.FullWindow ${SW_SHOW}
  GetDlgItem $0 $HWNDPARENT 1036
  ShowWindow $0 ${SW_HIDE}
  !insertmacro BP_BOUNDS $mui.Button.Cancel 164 199 70 18
  !insertmacro BP_BOUNDS $mui.Button.Next 239 199 70 18
  SendMessage $mui.Button.Cancel ${WM_SETFONT} $BpSmallFont 1
  SendMessage $mui.Button.Next ${WM_SETFONT} $BpSmallFont 1

  SetCtlColors $mui.Header.Background "" "${BP_HEADER}"
  SetCtlColors $mui.Header.Image "" "${BP_HEADER}"
  SetCtlColors $mui.Header.Text "FFFFFF" "${BP_HEADER}"
  SetCtlColors $mui.Header.SubText "B1BDCF" "${BP_HEADER}"
  !insertmacro BP_BOUNDS $mui.Header.Background 0 0 200 57
  !insertmacro BP_BOUNDS $mui.Header.Image 17 16 30 28
  !insertmacro BP_BOUNDS $mui.Header.Text 55 11 145 21
  !insertmacro BP_BOUNDS $mui.Header.SubText 56 32 144 16
  SendMessage $mui.Header.Text ${WM_SETFONT} $BpTitleFont 0
  SendMessage $mui.Header.SubText ${WM_SETFONT} $BpSmallFont 0
  LoadAndSetImage /EXERESOURCE /RESIZETOFIT $mui.Header.Image ${IMAGE_ICON} 0 103 $BpLogo
  IntOp $5 ${WS_CHILD} | ${WS_VISIBLE}
  IntOp $5 $5 | ${SS_BITMAP}
  System::Call 'user32::CreateWindowExW(i 0, w "STATIC", w "", i r5, i 0, i 0, i 0, i 0, p $HWNDPARENT, p 0, p 0, p 0) p .r5'
  !insertmacro BP_BOUNDS r5 200 0 131 57
  ${NSD_SetStretchedBitmap} $5 "$PLUGINSDIR\modern-wizard.bmp" $BpArtwork
FunctionEnd

Function ${prefix}BpProgressShow
  ShowWindow $mui.Button.Back ${SW_HIDE}
  ShowWindow $mui.Button.Next ${SW_HIDE}
  ShowWindow $mui.Button.Cancel ${SW_HIDE}
  !insertmacro BP_BOUNDS $mui.InstFilesPage 0 57 331 136
  !insertmacro BP_BOUNDS $mui.InstFilesPage.Text 18 22 290 17
  !insertmacro BP_BOUNDS $mui.InstFilesPage.ProgressBar 18 44 290 8
  !insertmacro BP_BOUNDS $mui.InstFilesPage.ShowLogButton 18 70 80 18
  !insertmacro BP_BOUNDS $mui.InstFilesPage.Log 18 62 290 66
  SetCtlColors $mui.InstFilesPage "" "${MUI_BGCOLOR}"
  SetCtlColors $mui.InstFilesPage.Text "${BP_INK}" "${MUI_BGCOLOR}"
  SendMessage $mui.InstFilesPage.Text ${WM_SETFONT} $BpBodyFont 0
  SendMessage $mui.InstFilesPage.ShowLogButton ${WM_SETFONT} $BpSmallFont 0
FunctionEnd

Function ${prefix}BpProgressLeave
  IfAbort 0 done
  !insertmacro BP_BOUNDS $mui.Button.Back 0 0 0 0
  !insertmacro BP_BOUNDS $mui.Button.Cancel 239 199 70 18
  ShowWindow $mui.Button.Cancel ${SW_SHOW}
  done:
FunctionEnd
!macroend

!insertmacro BP_SETUP_CALLBACKS ""
!insertmacro BP_SETUP_CALLBACKS "un."

!macro BP_SETUP_PAGE title
  !insertmacro MUI_HEADER_TEXT "${title}" "${BP_VERSION}"
  nsDialogs::Create 1044
  Pop $BpPage
  !insertmacro BP_BOUNDS $BpPage 0 57 331 136
  SetCtlColors $BpPage "" "${MUI_BGCOLOR}"
!macroend

Function BpWelcomeShow
  ${If} $BpPassiveMode == 1
    Abort
  ${EndIf}
  !insertmacro BP_SETUP_PAGE "Install BattlePlan"

  !insertmacro BP_LABEL 18 11 286 15 "Shortcuts" $BpSmallFont 626877 "${MUI_BGCOLOR}"
  !insertmacro BP_LABEL 18 32 120 17 "${BP_PRODUCT_NAME}" $BpLabelFont "${BP_INK}" "${MUI_BGCOLOR}"
  !insertmacro BP_CHOICE 146 30 78 "Start menu" $BpMenuAppBox $BpMenuApp
  !insertmacro BP_CHOICE 236 30 72 "Desktop" $BpDesktopAppBox $BpDesktopApp
  !insertmacro BP_LABEL 18 58 120 17 "${BP_RECORDER_PRODUCT_NAME}" $BpLabelFont "${BP_INK}" "${MUI_BGCOLOR}"
  !insertmacro BP_CHOICE 146 56 78 "Start menu" $BpMenuRecorderBox $BpMenuRecorder
  !insertmacro BP_CHOICE 236 56 72 "Desktop" $BpDesktopRecorderBox $BpDesktopRecorder
  nsDialogs::Show
FunctionEnd

Function BpWelcomeLeave
  ${NSD_GetState} $BpMenuAppBox $BpMenuApp
  ${NSD_GetState} $BpMenuRecorderBox $BpMenuRecorder
  ${NSD_GetState} $BpDesktopAppBox $BpDesktopApp
  ${NSD_GetState} $BpDesktopRecorderBox $BpDesktopRecorder
FunctionEnd

Function BpOpenInstallFolder
  ExecShell "open" "$INSTDIR"
FunctionEnd

Function BpFinishShow
  ${If} $BpPassiveMode == 1
  ${OrIf} $BpRelaunchReplay == 1
    Abort
  ${EndIf}
  !insertmacro BP_SETUP_PAGE "BattlePlan is ready"
  !insertmacro BP_LABEL 18 23 294 17 "Install location" $BpLabelFont "${BP_INK}" "${MUI_BGCOLOR}"
  ${NSD_CreateLink} 18u 42u 294u 35u "$INSTDIR"
  Pop $0
  SetCtlColors $0 "2359CC" "${MUI_BGCOLOR}"
  SendMessage $0 ${WM_SETFONT} $BpBodyFont 0
  ${NSD_OnClick} $0 BpOpenInstallFolder
  !insertmacro BP_LABEL 18 87 290 1 "" $BpBodyFont E8EAF0 E8EAF0
  !insertmacro BP_CHOICE 18 103 292 "Open BattlePlan" $BpOpenCheckbox 1
  ShowWindow $mui.Button.Back ${SW_HIDE}
  ShowWindow $mui.Button.Next ${SW_SHOW}
  ${NSD_SetText} $mui.Button.Next "Finish"
  nsDialogs::Show
FunctionEnd

Function BpFinishLeave
  ${NSD_GetState} $BpOpenCheckbox $0
  ${If} $0 == 1
    ExecShell "open" "$INSTDIR\${BP_APP_EXE}"
  ${EndIf}
FunctionEnd

Function un.onInit
  SetShellVarContext current
  SetAutoClose true
  SetRegView 64
  !insertmacro BP_PARSE_FLAGS
  !insertmacro BP_HOOK_UN_INIT
FunctionEnd

Function un.BpConfirmShow
  !insertmacro BP_SETUP_PAGE "Uninstall BattlePlan"
  !insertmacro BP_LABEL 18 19 294 17 "Install location" $BpLabelFont "${BP_INK}" "${MUI_BGCOLOR}"
  !insertmacro BP_LABEL 18 38 294 38 "$INSTDIR" $BpBodyFont 626877 "${MUI_BGCOLOR}"
  !insertmacro BP_LABEL 18 81 290 1 "" $BpBodyFont E8EAF0 E8EAF0
  !insertmacro BP_CHOICE 18 95 294 "Remove settings, pages and campaign notes" $BpRemoveSettingsBox $BpRemoveSettings
  !insertmacro BP_LABEL 18 117 294 16 "Recordings are kept" $BpSmallFont 626877 "${MUI_BGCOLOR}"
  nsDialogs::Show
FunctionEnd

Function un.BpConfirmLeave
  ${NSD_GetState} $BpRemoveSettingsBox $BpRemoveSettings
FunctionEnd

Function un.BpCleanData
  InitPluginsDir
  File "/oname=$PLUGINSDIR\uninstall-data.ps1" "${__FILEDIR__}\uninstall-data.ps1"
  retry:
  SetDetailsPrint both
  DetailPrint "Removing cached files"
  nsExec::ExecToLog '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\uninstall-data.ps1" -Local "$LOCALAPPDATA" -Roaming "$APPDATA" -RemoveSettings $BpRemoveSettings'
  Pop $0
  ${If} $0 != 0
    !insertmacro BP_LOG "Some BattlePlan files couldn't be removed. Close any programs using them and run uninstall again."
    MessageBox MB_ICONEXCLAMATION|MB_RETRYCANCEL "Some BattlePlan files couldn't be removed. Close any programs using them and choose Retry." /SD IDCANCEL IDRETRY retry
    SetErrorLevel 1603
    Abort
  ${EndIf}
FunctionEnd

Function un.onUninstFailed
  !insertmacro BP_HOOK_UNINSTFAILED
FunctionEnd

Section "BattlePlan" SecMain
  SectionIn RO
  SetShellVarContext current
  SetRegView 64
  !insertmacro BP_HOOK_PREINSTALL

  StrCmp $BpStage "" bp_payload_failed
  ClearErrors
  StrCpy $1 $INSTDIR
  StrCpy $INSTDIR $BpStage
  SetOutPath "$INSTDIR"
  StrCpy $INSTDIR $1
  IfErrors bp_payload_failed
  AllowSkipFiles off
  !insertmacro BP_EACH_SHIPPED BP_LAY_FILE
  AllowSkipFiles on
  IfErrors bp_payload_failed
  StrCpy $BpWriting "$INSTDIR\${BP_UNINSTALL_EXE}"
  StrCpy $1 $INSTDIR
  StrCpy $INSTDIR $BpStage
  WriteUninstaller "$INSTDIR\${BP_UNINSTALL_EXE}"
  StrCpy $INSTDIR $1
  IfErrors bp_payload_failed bp_payload_complete

  bp_payload_failed:
    !insertmacro BP_FIND_WHY
    MessageBox MB_ICONSTOP|MB_OK "$BpWhy" /SD IDOK
    SetErrorLevel 1603
    Abort

  bp_payload_complete:
  !ifmacrodef BP_HOOK_PAYLOAD_COMPLETE
    !insertmacro BP_HOOK_PAYLOAD_COMPLETE
  !endif
  !insertmacro BP_REMOVE_OBSOLETE_FILES

  WriteRegStr HKCU "Software\Classes\${BP_PROG_ID}" "" "${BP_FILE_DESC}"
  WriteRegStr HKCU "Software\Classes\${BP_PROG_ID}\DefaultIcon" "" '"$INSTDIR\${BP_APP_EXE}",0'
  WriteRegStr HKCU "Software\Classes\${BP_PROG_ID}\shell\open\command" "" '"$INSTDIR\${BP_APP_EXE}" --recording "%1"'
  WriteRegStr HKCU "Software\Classes\${BP_FILE_EXT}\OpenWithProgids" "${BP_PROG_ID}" ""
  WriteRegStr HKCU "Software\Classes\Applications\${BP_APP_EXE}\shell\open\command" "" '"$INSTDIR\${BP_APP_EXE}" --recording "%1"'

  WriteRegStr HKCU "${BP_CAPABILITIES_KEY}" "ApplicationName" "${BP_PRODUCT_NAME}"
  WriteRegStr HKCU "${BP_CAPABILITIES_KEY}" "ApplicationDescription" "${BP_DESCRIPTION}"
  WriteRegStr HKCU "${BP_CAPABILITIES_KEY}\FileAssociations" "${BP_FILE_EXT}" "${BP_PROG_ID}"
  WriteRegStr HKCU "Software\RegisteredApplications" "${BP_PRODUCT_NAME}" "${BP_CAPABILITIES_KEY}"

  !insertmacro BP_USER_PATH "add"

  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'

  StrCpy $BpInstalled 1
  !insertmacro BP_HOOK_POSTINSTALL
SectionEnd

Function .onInstFailed
  !insertmacro BP_HOOK_INSTFAILED
FunctionEnd

Section "Uninstall"
  SetShellVarContext current
  SetRegView 64
  !insertmacro BP_HOOK_PREUNINSTALL

  Call un.BpCleanData
  DetailPrint "Removing ${BP_PRODUCT_NAME} and ${BP_RECORDER_PRODUCT_NAME}"
  SetOutPath "$PLUGINSDIR"
  !ifmacrodef BP_REMOVE_PAYLOAD
    !insertmacro BP_REMOVE_PAYLOAD
  !else
    Goto bp_remove_failed
  !endif
  !insertmacro BP_REMOVE_OBSOLETE_FILES
  !ifmacrodef BP_DROP_FOLDERS
    !insertmacro BP_DROP_FOLDERS stage
    !insertmacro BP_DROP_FOLDERS recovery
  !endif
  RMDir "$INSTDIR"

  ReadRegStr $0 HKCU "${BP_RUN_KEY}" "${BP_RUN_VALUE}"
  ${If} $0 == '"$INSTDIR\${BP_RECORDER_EXE}" --startup'
  ${OrIf} $0 == '"$INSTDIR\${BP_RECORDER_EXE}"'
  ${OrIf} $0 == '$INSTDIR\${BP_RECORDER_EXE}'
    DeleteRegValue HKCU "${BP_RUN_KEY}" "${BP_RUN_VALUE}"
  ${EndIf}

  !insertmacro BP_USER_PATH "remove"
  DeleteRegKey HKCU "Software\Classes\${BP_PROG_ID}"
  DeleteRegValue HKCU "Software\Classes\${BP_FILE_EXT}\OpenWithProgids" "${BP_PROG_ID}"
  DeleteRegKey HKCU "Software\Classes\Applications\${BP_APP_EXE}"
  DeleteRegKey HKCU "${BP_CAPABILITIES_KEY}"
  DeleteRegKey /ifempty HKCU "Software\BattlePlan"
  DeleteRegValue HKCU "Software\RegisteredApplications" "${BP_PRODUCT_NAME}"

  !insertmacro BP_HOOK_POSTUNINSTALL
  Goto bp_remove_done
  bp_remove_failed:
    !insertmacro BP_LOG "Some files in $INSTDIR couldn't be removed. Close programs using them and run uninstall again."
    MessageBox MB_ICONSTOP|MB_OK "Some files in $INSTDIR couldn't be removed. Close programs using them and run uninstall again." /SD IDOK
    SetErrorLevel 1603
    Abort
  bp_remove_done:
SectionEnd
