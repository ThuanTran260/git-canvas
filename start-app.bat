@echo off
cd /d "%~dp0"

if exist "%~dp0release\win-unpacked\GitHub Contribution Filler.exe" (
  start "" "%~dp0release\win-unpacked\GitHub Contribution Filler.exe"
  exit /b 0
)

echo [Launcher] Starting GitHub Contribution Graph Filler (Electron Desktop Mode)...
call npm run electron
if errorlevel 1 (
  echo [Launcher] Electron launch failed. Falling back to Web App Mode...
  call npm run app
  if errorlevel 1 (
    echo [Launcher] Startup failed. Exiting.
    exit /b 1
  )
)
