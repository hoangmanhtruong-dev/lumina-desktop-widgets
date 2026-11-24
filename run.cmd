@echo off
setlocal
cd /d "%~dp0"

if not exist "native-dock\target\release\lumen.exe" (
  if exist "native-dock\target\debug\lumen.exe" (
    start "" "native-dock\target\debug\lumen.exe" %*
    exit /b
  )
  cargo build --release --locked --manifest-path native-dock/Cargo.toml
  if errorlevel 1 exit /b 1
)

start "" "native-dock\target\release\lumen.exe" %*
exit /b
