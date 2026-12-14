@echo off
setlocal EnableExtensions EnableDelayedExpansion
cd /d "%~dp0"

rem Publishes a compiled release (portable zip + installer exe) to the GitHub
rem repository the auto-updater reads from:
rem   1. pick the portable zip (and optionally the installer exe) via dialogs
rem   2. copies them into releases\ and regenerates releases\latest.json
rem      (version parsed from the zip name + SHA-256 per file)
rem   3. commits and pushes to the current branch (main)
rem   4. optionally creates a GitHub Release too when the gh CLI is installed
rem Run this as the repository owner only: it pushes with YOUR git credentials.
rem Keep the repository free of collaborators (see GITHUB_SETUP.md) so nobody
rem else can push a release.

where git >nul 2>nul || (echo ERROR: git not found. Install Git for Windows. & pause & exit /b 1)

for /f "delims=" %%N in ('git config user.name') do set "GITNAME=%%N"
if /i not "%GITNAME%"=="PanIRL" (
  echo WARNING: git user.name is "%GITNAME%", not PanIRL.
  echo The release repository should accept commits from the owner only.
  choice /C YN /M "Commit anyway"
  if errorlevel 2 exit /b 1
)

rem --- pick the portable zip -------------------------------------------------
set "ZIP="
for /f "usebackq delims=" %%F in (`powershell -NoProfile -STA -Command "Add-Type -AssemblyName System.Windows.Forms; $d=New-Object System.Windows.Forms.OpenFileDialog; $d.Filter='Portable zip (*.zip)|*.zip'; $d.InitialDirectory=(Join-Path (Get-Location) 'dist'); if ($d.ShowDialog() -eq 'OK') { $d.FileName }"`) do set "ZIP=%%F"
if not defined ZIP (
  echo No zip selected.
  pause & exit /b 1
)

rem --- pick the installer exe (optional) --------------------------------------
set "SETUP="
for /f "usebackq delims=" %%F in (`powershell -NoProfile -STA -Command "Add-Type -AssemblyName System.Windows.Forms; $d=New-Object System.Windows.Forms.OpenFileDialog; $d.Filter='Installer exe (*.exe)|*.exe'; $d.InitialDirectory=(Join-Path (Get-Location) 'dist'); if ($d.ShowDialog() -eq 'OK') { $d.FileName }"`) do set "SETUP=%%F"

rem --- regenerate the feed and copy the artifacts into releases\ --------------
if not defined SETUP (
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts\make_latest.ps1 -Zip "%ZIP%" -Out "releases\latest.json" || goto :fail
) else (
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts\make_latest.ps1 -Zip "%ZIP%" -SetupExe "%SETUP%" -Out "releases\latest.json" || goto :fail
)
for /f "usebackq delims=" %%V in (`powershell -NoProfile -Command "(Get-Content 'releases\latest.json' | ConvertFrom-Json).version"`) do set "VER=%%V"
echo Publishing release v%VER%:
type releases\latest.json
echo.

git add releases
git commit -m "Release v%VER%" || (echo Nothing to commit - the release files did not change? & pause & exit /b 1)
git push origin HEAD || goto :fail

rem --- optional GitHub Release (the updater does not need it) ------------------
where gh >nul 2>nul
if not errorlevel 1 (
  choice /C YN /M "Also create a GitHub Release v%VER% with the same files"
  if not errorlevel 2 (
    gh release create "v%VER%" --title "DBTB Companion v%VER%" --notes "DBTB Companion v%VER%" "%ZIP%"
    if defined SETUP gh release upload "v%VER%" "%SETUP%" --clobber
  )
)

echo.
echo Published. The companion now finds v%VER% through releases\latest.json.
pause
exit /b 0

:fail
echo Publish failed. Check the first error above (push rejected?).
pause
exit /b 1
