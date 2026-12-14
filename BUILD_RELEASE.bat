@echo off
setlocal EnableExtensions enabledelayedexpansion
cd /d "%~dp0"

rem DBTB Companion release builder: app + overlay DLL + portable zip + installer.
rem Usage: BUILD_RELEASE.bat [version] [github owner/name]
rem   - version defaults to the Cargo.toml version
rem   - the GitHub repository is BAKED INTO the binary as the auto-updater
rem     feed (default PanIRL/DBTB-Companion). It must match the repository
rem     you publish to - see GITHUB_SETUP.md.

set "VER=%~1"
if not defined VER (
  for /f "tokens=2 delims==" %%V in ('findstr /b /c:"version = " rust\Cargo.toml') do set "VER=%%V"
  set "VER=!VER:"=!"
  set "VER=!VER: =!"
)
if not defined VER (
  echo ERROR: could not read the version from rust\Cargo.toml; pass it as the first argument.
  pause & exit /b 1
)

set "REPO=%~2"
if not defined REPO set "REPO=PanIRL/DBTB-Companion"
set "DBTB_GITHUB_REPO=%REPO%"
set "DBTB_GITHUB_BRANCH=main"
echo Building DBTB Companion v%VER% (updater feed: github.com/%REPO%, branch %DBTB_GITHUB_BRANCH%)

set DBTB_NO_PAUSE=1
pushd rust
call BUILD_WINDOWS.bat
set "BUILDERR=%errorlevel%"
popd
if not "%BUILDERR%"=="0" goto :fail

if not exist dist mkdir dist
if exist dist\app rmdir /s /q dist\app
mkdir dist\app
copy /Y rust\release\DBTB_Companion_Rust.exe "dist\app\DBTB Companion.exe" >nul || goto :fail
copy /Y rust\release\dbtb_overlay.dll "dist\app\dbtb_overlay.dll" >nul || goto :fail
if exist rust\release\dbtb_core.dll copy /Y rust\release\dbtb_core.dll "dist\app\dbtb_core.dll" >nul
copy /Y README.md dist\app\README.md >nul
copy /Y CHANGELOG.md dist\app\CHANGELOG.md >nul

echo Packing the portable zip...
powershell -NoProfile -ExecutionPolicy Bypass -Command "Compress-Archive -Path 'dist\app\*' -DestinationPath 'dist\DBTB_Companion_v%VER%_Portable.zip' -Force" || goto :fail

set "PF86=%ProgramFiles(x86)%"
set "ISCC="
for %%P in ("%PF86%\Inno Setup 6\ISCC.exe" "%ProgramFiles%\Inno Setup 6\ISCC.exe") do if exist "%%~P" set "ISCC=%%~P"
if not defined ISCC (
  echo WARNING: Inno Setup 6 was not found - building WITHOUT the installer exe.
  echo          Install it from https://jrsoftware.org/isdl.php and rerun to add the installer.
  goto :json
)
echo Compiling the installer...
"%ISCC%" /DAppVersion=%VER% installer\installer.iss || goto :fail

:json
set "SETUP="
if exist "dist\DBTB_Companion_v%VER%_Setup.exe" set "SETUP=dist\DBTB_Companion_v%VER%_Setup.exe"
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\make_latest.ps1 -Zip "dist\DBTB_Companion_v%VER%_Portable.zip" -SetupExe "%SETUP%" -Out "dist\releases\latest.json" || goto :fail
echo.
echo Release built in dist\:
echo   DBTB_Companion_v%VER%_Portable.zip
if defined SETUP echo   DBTB_Companion_v%VER%_Setup.exe
echo   releases\latest.json  (the updater's feed entry)
echo.
echo Run COMMIT_RELEASE.bat to publish these to the GitHub repository.
pause
exit /b 0

:fail
echo Release build failed. Check the first error above.
pause
exit /b 1
