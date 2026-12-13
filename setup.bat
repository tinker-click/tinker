@echo off
rem Set up a Windows machine to build and run Tinker from source.
rem   setup.bat           check prerequisites, install what is missing (via winget), fetch dependencies
rem   setup.bat build     ... and then do a debug build (rebuild.bat)
rem   setup.bat tauri     ... and also install the Tauri CLI (needed by build-installer.bat if Node.js is absent)
rem Needs: Windows 10/11 with winget (App Installer). Node.js is NOT required.

setlocal EnableDelayedExpansion
cd /d "%~dp0"

set "BUILD="
set "TAURI_CLI="
for %%A in (%*) do (
  if /i "%%~A"=="build" set "BUILD=1"
  if /i "%%~A"=="tauri" set "TAURI_CLI=1"
)

set "NEED_RESTART="

echo === Tinker setup ===
echo.

where winget >nul 2>&1
if errorlevel 1 (
  set "HAVE_WINGET="
  echo [warn] winget not found. Missing tools will have to be installed by hand.
) else (
  set "HAVE_WINGET=1"
)

rem --- 1. Visual Studio C++ Build Tools (MSVC linker, required by the Rust MSVC toolchain) ---
set "VSWHERE=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe"
set "HAVE_MSVC="
if exist "%VSWHERE%" (
  for /f "usebackq delims=" %%I in (`"%VSWHERE%" -products * -latest -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`) do set "HAVE_MSVC=%%I"
)
if defined HAVE_MSVC (
  echo [ok]   MSVC build tools: !HAVE_MSVC!
) else (
  echo [miss] Visual Studio C++ Build Tools
  if defined HAVE_WINGET (
    echo        Installing ^(this is large and can take a while^)...
    winget install --id Microsoft.VisualStudio.2022.BuildTools -e --accept-source-agreements --accept-package-agreements --override "--passive --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
    if errorlevel 1 (
      echo [fail] Could not install the build tools. Install "Desktop development with C++" from
      echo        https://visualstudio.microsoft.com/visual-cpp-build-tools/ and re-run setup.bat.
      exit /b 1
    )
    set "NEED_RESTART=1"
  ) else (
    echo        Install "Desktop development with C++" from https://visualstudio.microsoft.com/visual-cpp-build-tools/
    exit /b 1
  )
)

rem --- 2. WebView2 runtime (ships with Windows 11 and current Windows 10; Tauri needs it) ---
set "HAVE_WV2="
reg query "HKLM\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" /v pv >nul 2>&1 && set "HAVE_WV2=1"
reg query "HKCU\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" /v pv >nul 2>&1 && set "HAVE_WV2=1"
if defined HAVE_WV2 (
  echo [ok]   WebView2 runtime
) else (
  echo [miss] WebView2 runtime
  if defined HAVE_WINGET (
    winget install --id Microsoft.EdgeWebView2Runtime -e --accept-source-agreements --accept-package-agreements
    if errorlevel 1 echo [warn] WebView2 install failed. Get it from https://developer.microsoft.com/microsoft-edge/webview2/
  ) else (
    echo        Get it from https://developer.microsoft.com/microsoft-edge/webview2/
  )
)

rem --- 3. Rust (stable, MSVC toolchain) ---
rem Cargo may not be on PATH in a fresh shell right after installing rustup.
where cargo >nul 2>&1 || set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
where cargo >nul 2>&1
if errorlevel 1 (
  echo [miss] Rust
  if defined HAVE_WINGET (
    winget install --id Rustlang.Rustup -e --accept-source-agreements --accept-package-agreements
    set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
    where rustup >nul 2>&1 && rustup default stable-x86_64-pc-windows-msvc
  )
  where cargo >nul 2>&1
  if errorlevel 1 (
    echo [fail] Rust is not available. Install it from https://rustup.rs and re-run setup.bat.
    exit /b 1
  )
) else (
  for /f "delims=" %%V in ('cargo --version') do echo [ok]   %%V
)

rem --- 3b. CMake (builds whisper.cpp, the speech-to-text engine) ---
where cmake >nul 2>&1
if errorlevel 1 (
  echo [miss] CMake
  if defined HAVE_WINGET (
    winget install --id Kitware.CMake -e --accept-source-agreements --accept-package-agreements
    echo        Open a new terminal afterwards so cmake is on the PATH.
  ) else (
    echo        Get it from https://cmake.org/download/
  )
) else (
  echo [ok]   CMake
)

rem --- 4. Optional Tauri CLI ---
if defined TAURI_CLI (
  cargo tauri --version >nul 2>&1
  if errorlevel 1 (
    echo Installing the Tauri CLI ^(this compiles it, so it takes a few minutes^)...
    cargo install tauri-cli --version "^2" --locked
    if errorlevel 1 (
      echo [fail] Could not install tauri-cli.
      exit /b 1
    )
  ) else (
    echo [ok]   Tauri CLI
  )
) else (
  cargo tauri --version >nul 2>&1 || where npx >nul 2>&1 || echo [info] For build-installer.bat you also need the Tauri CLI: re-run "setup.bat tauri" ^(or install Node.js^).
)

rem --- 5. Fetch crate dependencies ---
echo.
echo Fetching dependencies...
cargo fetch --locked
if errorlevel 1 (
  echo [fail] cargo fetch failed.
  exit /b 1
)

if defined NEED_RESTART (
  echo.
  echo The C++ build tools were just installed. If the build below fails to link,
  echo open a new terminal and run "rebuild.bat".
)

if defined BUILD (
  echo.
  call rebuild.bat
  exit /b !errorlevel!
)

echo.
echo Setup complete. Next steps:
echo   rebuild.bat             debug build        (add "run" to start it)
echo   rebuild.bat release     release build
echo   run-local.bat           start with the local library
echo   build-installer.bat     build the Windows installers
exit /b 0
