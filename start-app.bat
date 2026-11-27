@echo off
cd /d "%~dp0"

if not exist "dist\index.html" (
  echo [Launcher] dist\index.html not found. Building frontend...
  call npm run build
  if errorlevel 1 (
    echo [Launcher] Build failed. Exiting.
    exit /b 1
  )
)

npx tsx server/launcher.ts
