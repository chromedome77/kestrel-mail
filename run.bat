@echo off
rem Kestrel Mail launcher: stops any running copy, rebuilds if the source changed, starts the app.
rem Usage: run.bat          (your mail)
rem        run.bat --demo   (throwaway sample mailbox)
rem The app listens on no network port, so there is no port owner to stop; only its own process.
setlocal
cd /d "%~dp0"
rem Build output goes outside the project, in a path without spaces (the resource compiler needs that).
set "CARGO_TARGET_DIR=%USERPROFILE%\.cargo-target\kestrel-mail"
if not "%CARGO_TARGET_DIR: =%"=="%CARGO_TARGET_DIR%" set "CARGO_TARGET_DIR=%SystemDrive%\kestrel-mail-build"
set "EXE=%CARGO_TARGET_DIR%\release\kestrel-mail.exe"
set "PIDFILE=%LOCALAPPDATA%\KestrelMail\app.pid"

if not exist "%PIDFILE%" goto killname
set /p OLDPID=<"%PIDFILE%"
if "%OLDPID%"=="" goto killname
tasklist /FI "PID eq %OLDPID%" /FI "IMAGENAME eq kestrel-mail.exe" 2>nul | find /I "kestrel-mail.exe" >nul
if errorlevel 1 goto killname
taskkill /F /PID %OLDPID% >nul 2>&1
if errorlevel 1 (
  echo Could not stop the running Kestrel Mail ^(process %OLDPID%^). Close it or run this as administrator.
  pause
  exit /b 1
)
echo Stopped previous Kestrel Mail ^(process %OLDPID%^).

:killname
tasklist /FI "IMAGENAME eq kestrel-mail.exe" 2>nul | find /I "kestrel-mail.exe" >nul
if errorlevel 1 goto build
taskkill /F /IM kestrel-mail.exe >nul 2>&1
if errorlevel 1 (
  echo Could not stop another running copy of Kestrel Mail. Close it or run this as administrator.
  pause
  exit /b 1
)
echo Stopped another running copy of Kestrel Mail.

:build
del "%PIDFILE%" >nul 2>&1
where cargo >nul 2>&1
if errorlevel 1 (
  if exist "%EXE%" goto start
  echo Rust is not installed and there is no built app yet. Install Rust from https://rustup.rs and run this again.
  pause
  exit /b 1
)
echo Building Kestrel Mail ^(quick when nothing changed^)...
cargo build --release
if errorlevel 1 (
  echo Build failed. See the messages above.
  pause
  exit /b 1
)

:start
start "" "%EXE%" %*
echo Kestrel Mail started.
endlocal
