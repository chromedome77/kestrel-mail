@echo off
rem Builds Kestrel Mail and packs it into dist\KestrelMail-<version>-win64.zip
setlocal
cd /d "%~dp0"
rem Build output goes outside the project, in a path without spaces (the resource compiler needs that).
set "CARGO_TARGET_DIR=%USERPROFILE%\.cargo-target\kestrel-mail"
if not "%CARGO_TARGET_DIR: =%"=="%CARGO_TARGET_DIR%" set "CARGO_TARGET_DIR=%SystemDrive%\kestrel-mail-build"
set "REL=%CARGO_TARGET_DIR%\release"
set "VER="
for /f "tokens=2 delims== " %%v in ('findstr /b /c:"version" Cargo.toml') do if not defined VER set "VER=%%~v"
if not defined VER set "VER=0.0.0"
set "STAGE=dist\KestrelMail"
set "ZIP=dist\KestrelMail-%VER%-win64.zip"

echo Building Kestrel Mail %VER%...
cargo build --release
if errorlevel 1 (
  echo Build failed. If Kestrel Mail is open, close it and run this again.
  pause
  exit /b 1
)

if exist "%STAGE%" rmdir /s /q "%STAGE%"
mkdir "%STAGE%"
copy /y "%REL%\kestrel-mail.exe" "%STAGE%\" >nul || goto fail
copy /y "%REL%\WebView2Loader.dll" "%STAGE%\" >nul || goto fail

rem Optional code signing. Set KESTREL_SIGN_CERT to the SHA-1 thumbprint of a code-signing certificate in
rem your Windows certificate store, and have signtool.exe (Windows SDK) on PATH. Without it the exe is unsigned.
if defined KESTREL_SIGN_CERT (
  signtool sign /sha1 %KESTREL_SIGN_CERT% /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 "%STAGE%\kestrel-mail.exe"
  if errorlevel 1 (
    echo Signing failed. Check the thumbprint and that signtool.exe is installed.
    goto fail
  )
  echo Signed kestrel-mail.exe.
) else (
  echo Not signed: KESTREL_SIGN_CERT is not set.
)
copy /y "packaging\README.txt" "%STAGE%\" >nul || goto fail
copy /y "ui\vendor\lucide-LICENSE.txt" "%STAGE%\" >nul 2>&1

if exist "%ZIP%" del "%ZIP%"
powershell -NoProfile -Command "Compress-Archive -Path '%STAGE%' -DestinationPath '%ZIP%' -CompressionLevel Optimal"
if errorlevel 1 goto fail
echo Done: %~dp0%ZIP%
endlocal
exit /b 0

:fail
echo Packaging failed. See the messages above.
pause
exit /b 1
