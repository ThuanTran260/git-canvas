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

Name "${PRODUCT_NAME}"
OutFile "${OUT_SETUP}"
InstallDir "$LOCALAPPDATA\Programs\${PRODUCT_NAME}"
InstallDirRegKey HKCU "Software\GitHubContributionFiller" "InstallDir"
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

; Must match SINGLE_INSTANCE_ID in crates/desktop/src/main.rs.
!define APP_MUTEX "com.thuantran.github-contribution-filler.desktop"

; Abort while the app holds its single-instance mutex: the exe cannot be replaced or deleted.
!macro AbortIfAppRunning
  System::Call 'kernel32::OpenMutexW(i 0x00100000, i 0, w "${APP_MUTEX}") p .r0'
  ${If} $0 P<> 0
    System::Call 'kernel32::CloseHandle(p r0)'
    MessageBox MB_OK|MB_ICONEXCLAMATION "GitHub Contribution Filler đang chạy. Hãy đóng ứng dụng rồi thử lại." /SD IDOK
    Abort
  ${EndIf}
!macroend

Function .onInit
  !insertmacro AbortIfAppRunning
FunctionEnd

Function un.onInit
  !insertmacro AbortIfAppRunning
FunctionEnd

Section "Install" SecInstall
  SetOutPath "$INSTDIR"
  File "/oname=${PRODUCT_NAME}.exe" "${PORTABLE_SRC}"
  WriteUninstaller "$INSTDIR\Uninstall.exe"

  WriteRegStr HKCU "Software\GitHubContributionFiller" "InstallDir" "$INSTDIR"

  CreateDirectory "$SMPROGRAMS\${PRODUCT_NAME}"
  CreateShortcut "$SMPROGRAMS\${PRODUCT_NAME}\${PRODUCT_NAME}.lnk" "$INSTDIR\${PRODUCT_NAME}.exe" "" "$INSTDIR\${PRODUCT_NAME}.exe" 0
  CreateShortcut "$SMPROGRAMS\${PRODUCT_NAME}\Uninstall ${PRODUCT_NAME}.lnk" "$INSTDIR\Uninstall.exe" "" "$INSTDIR\Uninstall.exe" 0

  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\GitHubContributionFiller" "DisplayName" "${PRODUCT_NAME}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\GitHubContributionFiller" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\GitHubContributionFiller" "Publisher" "ThuanTran260"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\GitHubContributionFiller" "DisplayIcon" "$INSTDIR\${PRODUCT_NAME}.exe,0"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\GitHubContributionFiller" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\GitHubContributionFiller" "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\GitHubContributionFiller" "NoRepair" 1

  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\GitHubContributionFiller" "EstimatedSize" "$0"
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\${PRODUCT_NAME}.exe"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\${PRODUCT_NAME}\${PRODUCT_NAME}.lnk"
  Delete "$SMPROGRAMS\${PRODUCT_NAME}\Uninstall ${PRODUCT_NAME}.lnk"
  RMDir "$SMPROGRAMS\${PRODUCT_NAME}"

  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\GitHubContributionFiller"
  DeleteRegKey HKCU "Software\GitHubContributionFiller"
  ; Intentionally preserve %APPDATA%\com.thuantran.github-contribution-filler user config and history.
SectionEnd
