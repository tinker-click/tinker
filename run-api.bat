@echo off
rem Start Tinker with the library on the API server set in config.toml ([storage]).
rem   run-api.bat            debug build   (target\debug\tinkerclick.exe)
rem   run-api.bat release    release build (target\release\tinkerclick.exe)
rem Build first with rebuild.bat if the executable is missing.

setlocal
cd /d "%~dp0"

set "PROFILE=debug"
if /i "%~1"=="release" set "PROFILE=release"

if not exist "target\%PROFILE%\tinkerclick.exe" (
  echo target\%PROFILE%\tinkerclick.exe not found. Run rebuild.bat %PROFILE% first.
  exit /b 1
)

start "" "target\%PROFILE%\tinkerclick.exe" --host-api
exit /b 0
