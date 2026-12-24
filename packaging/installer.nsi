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
!ifndef LICENSE_SRC
  !error "LICENSE_SRC must be passed via /DLICENSE_SRC=..."
!endif
!ifndef THIRD_PARTY_SRC
  !error "THIRD_PARTY_SRC must be passed via /DTHIRD_PARTY_SRC=..."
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
; How long an update waits for the app to close, how often it tries each step of the swap and how
; often it tries to open the app. A step is a pause of STEP_MS.
!ifndef WAIT_STEPS
  !define WAIT_STEPS 60
!endif
!ifndef SWAP_STEPS
  !define SWAP_STEPS 20
!endif
!ifndef START_STEPS
  !define START_STEPS 10
!endif
!ifndef STEP_MS
  !define STEP_MS 500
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
!include "WordFunc.nsh"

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

; One update at a time: a second Setup leaves everything to the first one, which opens the app.
; The handle is never closed, so the mutex lives exactly as long as this process.
Function ClaimUpdate
  System::Call 'kernel32::CreateMutexW(p 0, i 0, w "${APP_MUTEX}.setup") p .r0 ?e'
  Pop $1
  ; 183 is ERROR_ALREADY_EXISTS.
  ${If} $0 P= 0
  ${OrIf} $1 = 183
    SetErrorLevel 3
    Quit
  ${EndIf}
FunctionEnd

; The app closes right after it starts the update, so give it time. Exit code 3 if it stays open:
; nothing is changed or started, the app is there.
Function WaitForApp
  StrCpy $R0 0
  ${Do}
    !insertmacro QueryAppRunning
    ${If} $0 = 0
      Return
    ${EndIf}
    ${If} $R0 >= ${WAIT_STEPS}
      SetErrorLevel 3
      Quit
    ${EndIf}
    Sleep ${STEP_MS}
    IntOp $R0 $R0 + 1
  ${Loop}
FunctionEnd

; Opens the app again after an update, unless somebody already has. Something may hold the new exe
; for a moment, so a start that fails is tried again.
Function StartApp
  ${For} $R0 1 ${START_STEPS}
    !insertmacro QueryAppRunning
    ${If} $0 = 1
      Return
    ${EndIf}
    ClearErrors
    Exec '"$INSTDIR\${PRODUCT_NAME}.exe"'
    ${IfNot} ${Errors}
      Return
    ${EndIf}
    Sleep ${STEP_MS}
  ${Next}
FunctionEnd

; Sets $0 to 1 once the contents of the new exe are on the disk, else to 0. MOVEFILE_WRITE_THROUGH
; does not do this: Microsoft only promises a flush for a move done as copy and delete.
!macro FlushNewExe
  ; GENERIC_WRITE, shared for everything, OPEN_EXISTING
  System::Call 'kernel32::CreateFileW(w "$INSTDIR\${PRODUCT_NAME}.new.exe", i 0x40000000, i 7, p 0, i 3, i 0, p 0) p .r1'
  StrCpy $0 0
  ${If} $1 P<> -1
    System::Call 'kernel32::FlushFileBuffers(p r1) i .r0'
    System::Call 'kernel32::CloseHandle(p r1)'
  ${EndIf}
!macroend

; Writes the new exe beside the old one and moves it over in one step: a whole exe is at its path
; at every moment, also when this process is killed. A failure aborts; .onInstFailed then sets
; exit code 4 and starts the old one.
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
    Sleep ${STEP_MS}
  ${Next}
  Abort
written:

  ; 2. Over the old one. Windows refuses that while the exe runs or is held, and also while it is
  ; read-only.
  SetFileAttributes "$INSTDIR\${PRODUCT_NAME}.exe" NORMAL
  ; $2 is 1 once the new exe is on the disk. It stays there, so from then on only the move is tried:
  ; whoever opens the file later cannot stop the move through the flush.
  StrCpy $2 0
  ${For} $R0 1 ${SWAP_STEPS}
    ${If} $2 = 0
      !insertmacro FlushNewExe
      StrCpy $2 $0
    ${EndIf}
    ; Opened by hand in the meantime: the exe is not changed.
    !insertmacro QueryAppRunning
    ${If} $0 = 1
      Delete "$INSTDIR\${PRODUCT_NAME}.new.exe"
      SetErrorLevel 3
      Quit
    ${EndIf}
    ${If} $2 = 1
      ; MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH
      System::Call 'kernel32::MoveFileExW(w "$INSTDIR\${PRODUCT_NAME}.new.exe", w "$INSTDIR\${PRODUCT_NAME}.exe", i 9) i .r0'
      ${If} $0 <> 0
        Return
      ${EndIf}
    ${EndIf}
    Sleep ${STEP_MS}
  ${Next}
  Abort
FunctionEnd

Function .onInit
  ${GetParameters} $0
  ClearErrors
  ; The word /UPDATE as it stands, not /UPDATER or /update.
  ${WordFindS} " $0 " " " "E//UPDATE" $1
  ${If} ${Errors}
    !insertmacro AbortIfAppRunning
  ${Else}
    StrCpy $UpdateMode 1
    SetSilent silent
    Call ClaimUpdate
    Call WaitForApp
  ${EndIf}
FunctionEnd

; Also reached when extracting fails half way, for example on a full disk.
Function .onInstFailed
  ${If} $UpdateMode = 1
    Delete "$INSTDIR\${PRODUCT_NAME}.new.exe"
    SetErrorLevel 4
    Call StartApp
  ${EndIf}
FunctionEnd

Function un.onInit
  !insertmacro AbortIfAppRunning
FunctionEnd

Section "Install" SecInstall
  SetOutPath "$INSTDIR"
  ; The license texts, before the exe: none of them may hold an update up, so one that is held or
  ; read-only is skipped.
  SetOverwrite try
  File "/oname=LICENSE.txt" "${LICENSE_SRC}"
  File "/oname=THIRD-PARTY-LICENSES.txt" "${THIRD_PARTY_SRC}"
  SetOverwrite on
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
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\THIRD-PARTY-LICENSES.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\${PRODUCT_NAME}\${PRODUCT_NAME}.lnk"
  Delete "$SMPROGRAMS\${PRODUCT_NAME}\Uninstall ${PRODUCT_NAME}.lnk"
  RMDir "$SMPROGRAMS\${PRODUCT_NAME}"

  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "${REG_KEY}"
  ; Intentionally preserve %APPDATA%\com.thuantran.github-contribution-filler user config and history.
SectionEnd
