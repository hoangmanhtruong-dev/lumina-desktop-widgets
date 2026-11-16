@echo off
setlocal
cd /d "%~dp0"
set LUMINA_DEV_PRO=1

rem If the release binary is already built, launch it immediately for instant startup.
if exist "%~dp0native-dock\target\release\lumen.exe" (
  start "" "%~dp0native-dock\target\release\lumen.exe" %*
  exit /b 0
)

rem Fallback to debug binary if release has not been built yet.
if exist "%~dp0native-dock\target\debug\lumen.exe" (
  start "" "%~dp0native-dock\target\debug\lumen.exe" %*
  exit /b 0
)

rem Build release binary if cargo is available.
where cargo >nul 2>nul
if not errorlevel 1 (
  echo Building LuminaDock release binary...
  cargo build --release --manifest-path "%~dp0native-dock\Cargo.toml"
  if exist "%~dp0native-dock\target\release\lumen.exe" (
    start "" "%~dp0native-dock\target\release\lumen.exe" %*
    exit /b 0
  )
)

where pythonw >nul 2>nul
if not errorlevel 1 (
  start "" pythonw "%~dp0Launch Lumen.pyw"
  exit /b 0
)
python "%~dp0run_lumen.py"
exit /b %errorlevel%
