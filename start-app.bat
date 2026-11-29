@echo off
cd /d "%~dp0"

if exist "%~dp0release\GitHub Contribution Filler Portable 1.0.0.exe" (
  start "" "%~dp0release\GitHub Contribution Filler Portable 1.0.0.exe"
  exit /b 0
)

if exist "%LOCALAPPDATA%\Programs\GitHub Contribution Filler\github-contribution-filler.exe" (
  start "" "%LOCALAPPDATA%\Programs\GitHub Contribution Filler\github-contribution-filler.exe"
  exit /b 0
)

if exist "%~dp0src-tauri\target\release\github-contribution-filler.exe" (
  start "" "%~dp0src-tauri\target\release\github-contribution-filler.exe"
  exit /b 0
)

echo [Launcher] Starting GitHub Contribution Graph Filler (Tauri Desktop Mode)...
call npm run tauri:dev
if errorlevel 1 (
  echo [Launcher] Tauri launch failed. Falling back to Web App Mode...
  call npm run app
  if errorlevel 1 (
    echo [Launcher] Startup failed. Exiting.
    exit /b 1
  )
)
