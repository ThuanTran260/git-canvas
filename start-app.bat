@echo off
chcp 65001 >nul
cd /d "%~dp0"

for %%F in ("%~dp0release\GitHub Contribution Filler Portable *.exe") do (
  start "" "%%~fF"
  exit /b 0
)

if exist "%LOCALAPPDATA%\GitHub Contribution Filler\github-contribution-filler.exe" (
  start "" "%LOCALAPPDATA%\GitHub Contribution Filler\github-contribution-filler.exe"
  exit /b 0
)

if exist "%~dp0src-tauri\target\release\github-contribution-filler.exe" (
  start "" "%~dp0src-tauri\target\release\github-contribution-filler.exe"
  exit /b 0
)

if not exist "%~dp0node_modules\" (
  echo [Launcher] Chạy npm ci trước.
  pause
  exit /b 1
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
