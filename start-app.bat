@echo off
chcp 65001 >nul
cd /d "%~dp0"

for %%F in ("%~dp0release\GitHub Contribution Filler Portable *.exe") do (
  start "" "%%~fF"
  exit /b 0
)

if exist "%LOCALAPPDATA%\Programs\GitHub Contribution Filler\GitHub Contribution Filler.exe" (
  start "" "%LOCALAPPDATA%\Programs\GitHub Contribution Filler\GitHub Contribution Filler.exe"
  exit /b 0
)

if exist "%~dp0target\release\git-canvas-desktop.exe" (
  start "" "%~dp0target\release\git-canvas-desktop.exe"
  exit /b 0
)

where cargo >nul 2>nul
if errorlevel 1 (
  echo [Launcher] Không tìm thấy bản dựng .exe và chưa cài đặt Rust/Cargo.
  pause
  exit /b 1
)

echo [Launcher] Starting GitHub Contribution Filler (Pure Rust iced Desktop)...
cargo run --release -p git-canvas-desktop
if errorlevel 1 (
  echo [Launcher] Startup failed. Exiting.
  exit /b 1
)
