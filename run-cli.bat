@echo off
rem Run tinker-cli, the command line tools for tenkts-server (a local data folder, for testing).
rem Every argument goes to tinker-cli:
rem   run-cli.bat errors summary --since 7d
rem   run-cli.bat errors list --kind panic,server --since 24h
rem   run-cli.bat errors show 1312
rem   run-cli.bat --help
rem The data folder is %TENKTS_SERVER_DATA%, else .\data. Builds the tool if it is missing.

setlocal
cd /d "%~dp0"

set "BIN=target\release\tinker-cli.exe"
if not exist "%BIN%" set "BIN=target\debug\tinker-cli.exe"
if not exist "%BIN%" (
  cargo build --release -q -p tenkts-server --bin tinker-cli || exit /b 1
  set "BIN=target\release\tinker-cli.exe"
)

"%BIN%" %*
exit /b %errorlevel%
