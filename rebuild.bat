@echo off
rem Rebuild Tinker.
rem   rebuild.bat            debug build   -> target\debug\tinkerclick.exe
rem   rebuild.bat release    release build -> target\release\tinkerclick.exe
rem   add "run" to start the app after a successful build, e.g. "rebuild.bat release run"

setlocal
cd /d "%~dp0"

set "PROFILE=debug"
set "CARGO_ARGS="
set "RUN="
for %%A in (%*) do (
  if /i "%%~A"=="release" (
    set "PROFILE=release"
    set "CARGO_ARGS=--release"
  )
  if /i "%%~A"=="run" set "RUN=1"
)

rem Cargo may not be on PATH in a fresh shell right after installing rustup.
where cargo >nul 2>&1 || set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
where cargo >nul 2>&1 || (
  echo Cargo was not found. Install Rust from https://rustup.rs and try again.
  exit /b 1
)

rem whisper.cpp (the speech-to-text engine) is built with CMake.
where cmake >nul 2>&1 || (
  echo CMake was not found; it builds the speech engine ^(whisper.cpp^).
  echo Install it with "winget install Kitware.CMake" or from https://cmake.org/download/ and try again.
  exit /b 1
)

rem A running copy locks the executable, so close it first.
tasklist /fi "imagename eq tinkerclick.exe" 2>nul | find /i "tinkerclick.exe" >nul && (
  echo Closing the running Tinker...
  taskkill /im tinkerclick.exe /f >nul 2>&1
  timeout /t 1 /nobreak >nul
)

echo Building Tinker (%PROFILE%)...
cargo build %CARGO_ARGS%
if errorlevel 1 (
  echo.
  echo Build FAILED.
  echo If the error says "Unable to find libclang": the speech engine's bindings need LLVM.
  echo Install it with "winget install LLVM.LLVM" or "scoop install llvm" and try again.
  exit /b 1
)

echo.
echo Built target\%PROFILE%\tinkerclick.exe
if defined RUN start "" "target\%PROFILE%\tinkerclick.exe"
exit /b 0
