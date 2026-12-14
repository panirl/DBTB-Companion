@echo off
setlocal EnableExtensions
cd /d "%~dp0"

rem ================================================================
rem  publish_release.bat - one-command release publisher
rem  Usage:  publish_release.bat 2.7.1
rem
rem  Fixes the two recurring failures:
rem   - "fetch first / push rejected"  -> syncs with GitHub first
rem   - "nothing to commit"            -> skips commit when clean,
rem                                       a release never needs a commit
rem ================================================================

rem ===================== CONFIG - adjust these ====================
rem  Files to attach to the GitHub release (space separated).
set "ARTIFACTS=installer\dist\DBTB_Companion_v2.7.0_Setup.exe dist\DBTB_Companion_v2.7.0_Portable.zip dist\releases\latest.json"

rem  Version: passed as arg 1, or asked for.
set "VERSION=%~1"
if "%VERSION%"=="" set /p VERSION=Version to publish, e.g. 2.7.0: 
set "TAG=v%VERSION%"
rem =================== end CONFIG ================================

echo === 1/5 Sync with GitHub ===
git fetch origin
if errorlevel 1 goto :fail
git pull --rebase origin main
if errorlevel 1 goto :rebase_conflict

echo === 2/5 Commit version files - skipped automatically if nothing changed ===
rem  Keep your existing "git add -f" lines here. Example:
git add -f .
git diff --cached --quiet
if errorlevel 1 (
    git commit -m "Release %TAG%"
) else (
    echo Nothing to commit - not an error, continuing.
)

echo === 3/5 Tag %TAG% ===
git tag -f %TAG%
if errorlevel 1 goto :fail

echo === 4/5 Push branch and tag ===
git push origin main
if errorlevel 1 goto :fail
git push origin %TAG%
if errorlevel 1 goto :fail

echo === 5/5 Create the GitHub release ===
where gh >nul 2>nul
if errorlevel 1 goto :no_gh
gh release create %TAG% %ARTIFACTS% --title "DBTB Companion %TAG%" --generate-notes
if errorlevel 1 goto :fail
goto :done

:no_gh
echo gh CLI is not installed. Either install it once:
echo     winget install GitHub.cli
echo ...or do this step manually in the browser:
echo     1. Open https://github.com/PanIRL/DBTB-Companion/releases/new?tag=%TAG%
echo     2. Drag in the artifact files, then click Publish release.
goto :done

:rebase_conflict
echo.
echo git pull --rebase hit a conflict. Two easy options:
echo  - Duplicate Release commit:        git rebase --skip
echo  - Local has nothing unique:        git reset --hard origin/main
echo Then run this script again.
goto :fail

:done
echo.
echo Publish complete: https://github.com/PanIRL/DBTB-Companion/releases
pause
exit /b 0

:fail
echo.
echo Publish failed - check the first error above.
pause
exit /b 1
