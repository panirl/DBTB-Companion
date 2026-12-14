@echo off
setlocal EnableExtensions
cd /d "%~dp0"
set "VER="
for /f "tokens=2 delims==" %%V in ('findstr /b /c:"version = " Cargo.toml') do set "VER=%%V"
set "VER=%VER:"=%"
set "VER=%VER: =%"
if not defined VER (
  echo ERROR: could not read the version from Cargo.toml.
  pause
  exit /b 1
)
echo DBTB Companion v%VER% - Rust Windows build (app + overlay DLL)
where cargo >nul 2>nul
if errorlevel 1 (
  echo ERROR: Cargo was not found. Install Rust stable with the MSVC target.
  pause
  exit /b 1
)
if defined CMAKE_BIN (
  if not exist "%CMAKE_BIN%\cmake.exe" (
    echo ERROR: CMAKE_BIN does not contain cmake.exe: %CMAKE_BIN%
    pause
    exit /b 1
  )
  set "PATH=%CMAKE_BIN%;%PATH%"
) else if exist "C:\Program Files\CMake\bin\cmake.exe" (
  set "PATH=C:\Program Files\CMake\bin;%PATH%"
)
where cmake >nul 2>nul
if errorlevel 1 (
  echo ERROR: CMake was not found. Install CMake 3.31.x.
  pause
  exit /b 1
)
for /f "tokens=3" %%V in ('cmake --version ^| findstr /b /c:"cmake version"') do set "CMAKE_VERSION=%%V"
if not defined CMAKE_VERSION goto :fail
for /f "tokens=1,2 delims=." %%A in ("%CMAKE_VERSION%") do (
  set "CMAKE_MAJOR=%%A"
  set "CMAKE_MINOR=%%B"
)
echo Using CMake %CMAKE_VERSION%
if %CMAKE_MAJOR% GEQ 4 (
  echo ERROR: CMake 4.x is incompatible with the bundled Keystone CMake sources. Use CMake 3.31.x.
  goto :fail
)
if %CMAKE_MAJOR% LSS 3 goto :fail
if %CMAKE_MAJOR% EQU 3 if %CMAKE_MINOR% LSS 20 goto :fail
set "CMAKE_GENERATOR=Visual Studio 17 2022"
set "CMAKE_GENERATOR_PLATFORM=x64"
echo Building the application (dbtb-companion.exe + dbtb_core.dll)...
cargo build --release -p dbtb-companion
if errorlevel 1 goto :fail
echo Building the in-game overlay DLL (dbtb_overlay.dll, hudhook 0.9 + Dear ImGui)...
pushd overlay_dll
cargo build --release --target x86_64-pc-windows-msvc
if errorlevel 1 goto :fail
popd
if not exist release mkdir release
copy /Y target\release\dbtb-companion.exe release\DBTB_Companion_Rust.exe >nul
if errorlevel 1 goto :fail
if exist target\release\dbtb_core.dll copy /Y target\release\dbtb_core.dll release\dbtb_core.dll >nul
echo The in-game overlay DLL must sit next to the companion executable; the app injects it on demand.
copy /Y overlay_dll\target\x86_64-pc-windows-msvc\release\dbtb_overlay.dll release\dbtb_overlay.dll >nul
if errorlevel 1 goto :fail
copy /Y ..\README.md release\README.txt >nul
powershell -NoProfile -ExecutionPolicy Bypass -Command "if (Test-Path 'release\DBTB_Companion_Rust_Windows_x64_v%VER%.zip') { Remove-Item 'release\DBTB_Companion_Rust_Windows_x64_v%VER%.zip' -Force }; Compress-Archive -Path 'release\*' -DestinationPath 'release\DBTB_Companion_Rust_Windows_x64_v%VER%.zip' -Force"
if errorlevel 1 goto :fail
echo.
echo Build complete: %CD%\release\DBTB_Companion_Rust_Windows_x64_v%VER%.zip
if not defined DBTB_NO_PAUSE pause
exit /b 0
:fail
echo Build failed. Check the first error above and verify the Rust MSVC toolchain, CMake 3.31.x, Visual Studio C++ Build Tools and Windows SDK.
if not defined DBTB_NO_PAUSE pause
exit /b 1
