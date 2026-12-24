; Pure-Rust Desktop NSIS Installer (Zero WebView2, Current-User Install)
Unicode True

!ifndef PRODUCT_NAME
  !define PRODUCT_NAME "GitHub Contribution Filler"
!endif
!ifndef VERSION
  !define VERSION "1.0.0"
!endif
!ifndef PORTABLE_SRC
  !error "PORTABLE_SRC must be passed via /DPORTABLE_SRC=..."
!endif
!ifndef OUT_SETUP
  !error "OUT_SETUP must be passed via /DOUT_SETUP=..."
!endif
!ifndef ICON_FILE
  !error "ICON_FILE must be passed via /DICON_FILE=..."
!endif

; The installer test replaces these so that it cannot reach a real installation.
!ifndef APP_MUTEX
  ; Must match SINGLE_INSTANCE_ID in crates/desktop/src/main.rs.
  !define APP_MUTEX "com.thuantran.github-contribution-filler.desktop"
!endif
!ifndef REG_KEY
  !define REG_KEY "Software\GitHubContributionFiller"
!endif
!ifndef UNINSTALL_KEY
  !define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\GitHubContributionFiller"
!endif
; How long an update waits for the app to close, and how often it tries each step of the swap.
; Both count pauses of 500 ms.
!ifndef WAIT_STEPS
  !define WAIT_STEPS 60
!endif
!ifndef SWAP_STEPS
  !define SWAP_STEPS 20
!endif

Name "${PRODUCT_NAME}"
OutFile "${OUT_SETUP}"
InstallDir "$LOCALAPPDATA\Programs\${PRODUCT_NAME}"
InstallDirRegKey HKCU "${REG_KEY}" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma

!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"

!define MUI_ICON "${ICON_FILE}"
!define MUI_UNICON "${ICON_FILE}"
!define MUI_ABORTWARNING

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES

!define MUI_FINISHPAGE_RUN "$INSTDIR\${PRODUCT_NAME}.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Launch ${PRODUCT_NAME}"
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

; "1" when the app started this Setup with /UPDATE to replace itself.
Var UpdateMode

; Sets $0 to 1 while the app holds its single-instance mutex, else to 0.
!macro QueryAppRunning
  System::Call 'kernel32::OpenMutexW(i 0x00100000, i 0, w "${APP_MUTEX}") p .r0'
  ${If} $0 P<> 0
    System::Call 'kernel32::CloseHandle(p r0)'
    StrCpy $0 1
  ${EndIf}
!macroend

; Abort while the app holds its single-instance mutex: the exe cannot be replaced or deleted.
!macro AbortIfAppRunning
  !insertmacro QueryAppRunning
  ${If} $0 = 1
    MessageBox MB_OK|MB_ICONEXCLAMATION "GitHub Contribution Filler đang chạy. Hãy đóng ứng dụng rồi thử lại." /SD IDOK
    Abort
  ${EndIf}
!macroend

; The app closes right after it starts the update, so give it time. Exit code 3 if it stays open:
; nothing is changed or started, the app is there.
Function WaitForApp
  StrCpy $R0 0
  ${Do}
    !insertmacro QueryAppRunning
    ${If} $0 = 0
      Return
    ${EndIf}
    Sleep 500
    IntOp $R0 $R0 + 1
  ${LoopUntil} $R0 >= ${WAIT_STEPS}
  SetErrorLevel 3
  Quit
FunctionEnd

; Opens the app again after an update, unless somebody already has.
Function StartApp
  !insertmacro QueryAppRunning
  ${If} $0 = 0
    Exec '"$INSTDIR\${PRODUCT_NAME}.exe"'
  ${EndIf}
FunctionEnd

; Swaps the exe by renaming, so that no half written file is ever at its path. A failure leaves or
; puts back the old exe and aborts; .onInstFailed then sets exit code 4 and starts it.
Function ReplaceExe
  ; 1. The new exe, beside the old one.
  ${For} $R0 1 ${SWAP_STEPS}
    ClearErrors
    SetOverwrite try
    File "/oname=${PRODUCT_NAME}.new.exe" "${PORTABLE_SRC}"
    SetOverwrite on
    ${IfNot} ${Errors}
      Goto written
    ${EndIf}
    Sleep 500
  ${Next}
  Abort
written:

  ; 2. The old exe out of the way. A running exe can be renamed too, so ask before every try
  ; whether the app has been opened by hand: then nothing is changed.
  ${If} ${FileExists} "$INSTDIR\${PRODUCT_NAME}.exe"
    ${For} $R0 1 ${SWAP_STEPS}
      !insertmacro QueryAppRunning
      ${If} $0 = 1
        Delete "$INSTDIR\${PRODUCT_NAME}.new.exe"
        SetErrorLevel 3
        Quit
      ${EndIf}
      Delete "$INSTDIR\${PRODUCT_NAME}.old.exe"
      ClearErrors
      Rename "$INSTDIR\${PRODUCT_NAME}.exe" "$INSTDIR\${PRODUCT_NAME}.old.exe"
      ${IfNot} ${Errors}
        Goto moved
      ${EndIf}
      Sleep 500
    ${Next}
    Abort
  ${EndIf}
moved:

  ; 3. The new exe into its place. From here there is no exe to open by hand: go on or go back.
  ${For} $R0 1 ${SWAP_STEPS}
    ClearErrors
    Rename "$INSTDIR\${PRODUCT_NAME}.new.exe" "$INSTDIR\${PRODUCT_NAME}.exe"
    ${IfNot} ${Errors}
      Goto swapped
    ${EndIf}
    Sleep 500
  ${Next}
  ${For} $R0 1 ${SWAP_STEPS}
    ClearErrors
    Rename "$INSTDIR\${PRODUCT_NAME}.old.exe" "$INSTDIR\${PRODUCT_NAME}.exe"
    ${IfNot} ${Errors}
      Abort
    ${EndIf}
    Sleep 500
  ${Next}
  ; Something holds it against renaming. Reading it is enough for a copy.
  System::Call 'kernel32::CopyFileW(w "$INSTDIR\${PRODUCT_NAME}.old.exe", w "$INSTDIR\${PRODUCT_NAME}.exe", i 1)'
  Abort

swapped:
  ; The closed app may still be unloading its image. What stays is removed by the next update.
  ${For} $R0 1 ${SWAP_STEPS}
    Delete "$INSTDIR\${PRODUCT_NAME}.old.exe"
    ${IfNot} ${FileExists} "$INSTDIR\${PRODUCT_NAME}.old.exe"
      Return
    ${EndIf}
    Sleep 500
  ${Next}
FunctionEnd

Function .onInit
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/UPDATE" $1
  ${If} ${Errors}
    !insertmacro AbortIfAppRunning
  ${Else}
    StrCpy $UpdateMode 1
    SetSilent silent
    Call WaitForApp
  ${EndIf}
FunctionEnd

; Also reached when extracting fails half way, for example on a full disk.
Function .onInstFailed
  ${If} $UpdateMode = 1
    ; The new exe is only removed when there is another one to run.
    ${If} ${FileExists} "$INSTDIR\${PRODUCT_NAME}.exe"
      Delete "$INSTDIR\${PRODUCT_NAME}.new.exe"
    ${EndIf}
    SetErrorLevel 4
    Call StartApp
  ${EndIf}
FunctionEnd

Function un.onInit
  !insertmacro AbortIfAppRunning
FunctionEnd

Section "Install" SecInstall
  SetOutPath "$INSTDIR"
  ${If} $UpdateMode = 1
    Call ReplaceExe
  ${Else}
    File "/oname=${PRODUCT_NAME}.exe" "${PORTABLE_SRC}"
  ${EndIf}
  WriteUninstaller "$INSTDIR\Uninstall.exe"

  WriteRegStr HKCU "${REG_KEY}" "InstallDir" "$INSTDIR"

  CreateDirectory "$SMPROGRAMS\${PRODUCT_NAME}"
  CreateShortcut "$SMPROGRAMS\${PRODUCT_NAME}\${PRODUCT_NAME}.lnk" "$INSTDIR\${PRODUCT_NAME}.exe" "" "$INSTDIR\${PRODUCT_NAME}.exe" 0
  CreateShortcut "$SMPROGRAMS\${PRODUCT_NAME}\Uninstall ${PRODUCT_NAME}.lnk" "$INSTDIR\Uninstall.exe" "" "$INSTDIR\Uninstall.exe" 0

  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${PRODUCT_NAME}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "ThuanTran260"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${PRODUCT_NAME}.exe,0"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1

  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" "$0"

  ${If} $UpdateMode = 1
    Call StartApp
  ${EndIf}
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\${PRODUCT_NAME}.exe"
  Delete "$INSTDIR\${PRODUCT_NAME}.new.exe"
  Delete "$INSTDIR\${PRODUCT_NAME}.old.exe"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\${PRODUCT_NAME}\${PRODUCT_NAME}.lnk"
  Delete "$SMPROGRAMS\${PRODUCT_NAME}\Uninstall ${PRODUCT_NAME}.lnk"
  RMDir "$SMPROGRAMS\${PRODUCT_NAME}"

  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "${REG_KEY}"
  ; Intentionally preserve %APPDATA%\com.thuantran.github-contribution-filler user config and history.
SectionEnd
