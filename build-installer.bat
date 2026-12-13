@echo off
rem Build the Windows installers (NSIS .exe setup and MSI) for Tinker.
rem   build-installer.bat           the NSIS setup .exe
rem   build-installer.bat nsis      the same
rem   build-installer.bat msi       only the MSI (needs the WiX toolset, downloaded automatically)
rem   build-installer.bat all       both installers
rem   build-installer.bat store     the NSIS setup .exe for the Microsoft Store: WebView2 bundled
rem                                 offline and a publisher apart from the product name
rem                                 (src-tauri\tauri.microsoftstore.conf.json)
rem Output: target\release\bundle\nsis\*.exe and target\release\bundle\msi\*.msi

setlocal
cd /d "%~dp0"

rem WANT: the installers this run builds, the only ones it lists and signs.
set "BUNDLES=--bundles nsis"
set WANT="target\release\bundle\nsis\*.exe"
if /i "%~1"=="msi" (
  set "BUNDLES=--bundles msi"
  set WANT="target\release\bundle\msi\*.msi"
)
if /i "%~1"=="all" (
  set "BUNDLES="
  set WANT="target\release\bundle\nsis\*.exe" "target\release\bundle\msi\*.msi"
)
if /i "%~1"=="store" set "BUNDLES=--bundles nsis --config src-tauri\tauri.microsoftstore.conf.json"

rem Cargo may not be on PATH in a fresh shell right after installing rustup.
where cargo >nul 2>&1 || set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
where cargo >nul 2>&1 || (
  echo Cargo was not found. Install Rust from https://rustup.rs and try again.
  exit /b 1
)

rem Use an installed cargo-tauri if there is one, else the npm CLI (as the release workflow does).
set "TAURI="
cargo tauri --version >nul 2>&1 && set "TAURI=cargo tauri"
if not defined TAURI (
  where npx >nul 2>&1 || (
    echo Neither cargo-tauri nor npx was found. Install Node.js from https://nodejs.org
    echo or run: cargo install tauri-cli --version "^2" --locked
    exit /b 1
  )
  set "TAURI=npx --yes @tauri-apps/cli@2"
)

rem A running copy locks the executable, so close it first.
tasklist /fi "imagename eq tinkerclick.exe" 2>nul | find /i "tinkerclick.exe" >nul && (
  echo Closing the running Tinker.click...
  taskkill /im tinkerclick.exe /f >nul 2>&1
  timeout /t 1 /nobreak >nul
)

rem Installers of earlier versions would be signed too, so clear them out first.
for %%f in (%WANT%) do del "%%~ff"

echo Building the Tinker.click installer...
rem tauri.dlls.conf.json puts the voice engine's DLLs beside the app.
call %TAURI% build --config src-tauri\tauri.dlls.conf.json %BUNDLES%
if errorlevel 1 (
  echo.
  echo Installer build FAILED.
  exit /b 1
)

echo.
echo Installers:
for %%f in (%WANT%) do echo %%~nxf

rem Authenticode with SSL.com eSigner, when its credentials are set (the same four the
rem release workflow uses): ES_USERNAME, ES_PASSWORD, ES_TOTP_SECRET and, only when the
rem account has more than one eSigner code signing certificate, ES_CREDENTIAL_ID.
rem The signed copies go to target\release\bundle\signed\ under the same names.
rem CodeSignTool is looked for in CODESIGNTOOL_DIR (default %LOCALAPPDATA%\CodeSignTool)
rem and downloaded there from SSL.com the first time.
set "SIGNED="
set "ES_MISSING="
for %%v in (ES_USERNAME ES_PASSWORD ES_TOTP_SECRET) do if not defined %%v set "ES_MISSING=1"
if defined ES_MISSING (
  echo.
  echo Not signed with Authenticode: set ES_USERNAME, ES_PASSWORD and ES_TOTP_SECRET
  echo ^(and ES_CREDENTIAL_ID if needed^) to sign with eSigner here, or sign online as before.
  goto :after_sign
)
set "ES_CREDENTIAL_ARG="
if defined ES_CREDENTIAL_ID set "ES_CREDENTIAL_ARG=-credential_id="%ES_CREDENTIAL_ID%""
call :find_codesigntool || exit /b 1
set "OUTDIR=%CD%\target\release\bundle\signed"
if exist "%OUTDIR%" rmdir /s /q "%OUTDIR%"
mkdir "%OUTDIR%"
for %%f in (%WANT%) do (
  call :sign "%%~ff" || exit /b 1
)
:after_sign

rem Self-update signs the bytes people download, so it comes after Authenticode, which
rem changes them. sign-update.py puts the installers in dist\updates\ under their download
rem names (Tinker-click.exe, Tinker-click.msi) and adds them to latest.json (UPDATE_NOTES:
rem what is new). The Store build is not for the downloads page.
if /i "%~1"=="store" goto :done
set "UPDATER_KEY=%TINKER_UPDATER_KEY%"
if not defined UPDATER_KEY set "UPDATER_KEY=%USERPROFILE%\.tauri\tinker-updater.key"
if defined SIGNED if exist "%UPDATER_KEY%" (
  echo.
  echo Signing for self-update...
  if defined UPDATE_NOTES (
    python scripts\sign-update.py --notes "%UPDATE_NOTES%" %SIGNED%
  ) else (
    python scripts\sign-update.py %SIGNED%
  )
  if errorlevel 1 (
    echo Self-update signing FAILED.
    exit /b 1
  )
  goto :done
)
echo.
if defined SIGNED (
  echo No updater key at %UPDATER_KEY%: not signed for self-update. Copy it here, or run
  echo   python scripts\sign-update.py --notes "What is new" %SIGNED%
  echo on a computer that has it.
) else (
  echo Next: sign them with Authenticode, then for the downloads folder and self-update run
  echo   python scripts\sign-update.py --notes "What is new" ^<the signed installers^>
)

:done
if exist "target\release\bundle\nsis" start "" "target\release\bundle"
exit /b 0

rem Sets CST to the folder holding CodeSignTool.bat, downloading it if needed.
:find_codesigntool
if not defined CODESIGNTOOL_DIR set "CODESIGNTOOL_DIR=%LOCALAPPDATA%\CodeSignTool"
if not exist "%CODESIGNTOOL_DIR%\CodeSignTool.bat" if not exist "%CODESIGNTOOL_DIR%\*" (
  echo.
  echo Downloading CodeSignTool from SSL.com to %CODESIGNTOOL_DIR%...
  mkdir "%CODESIGNTOOL_DIR%" 2>nul
  curl -sSL -o "%TEMP%\codesigntool.zip" https://www.ssl.com/download/codesigntool-for-windows/ || (
    echo CodeSignTool download FAILED.
    exit /b 1
  )
  tar -xf "%TEMP%\codesigntool.zip" -C "%CODESIGNTOOL_DIR%" || (
    echo CodeSignTool unzip FAILED.
    exit /b 1
  )
  del "%TEMP%\codesigntool.zip"
)
set "CST="
for /r "%CODESIGNTOOL_DIR%" %%b in (CodeSignTool.bat) do if exist "%%b" if not defined CST set "CST=%%~dpb"
if not defined CST (
  echo CodeSignTool.bat was not found in %CODESIGNTOOL_DIR%.
  exit /b 1
)
exit /b 0

rem Signs %1 with eSigner into OUTDIR and adds the signed copy to SIGNED.
:sign
echo.
echo Signing %~nx1 with eSigner...
rem In its own cmd, so an exit in CodeSignTool.bat can't end this script; by its full
rem path, as cmd may not look in the current folder (NoDefaultCurrentDirectoryInExePath).
pushd "%CST%"
cmd /c ""%CST%CodeSignTool.bat" sign -username="%ES_USERNAME%" -password="%ES_PASSWORD%" %ES_CREDENTIAL_ARG% -totp_secret="%ES_TOTP_SECRET%" -input_file_path="%~1" -output_dir_path="%OUTDIR%""
popd
if not exist "%OUTDIR%\%~nx1" (
  echo Authenticode signing of %~nx1 FAILED.
  exit /b 1
)
set SIGNED=%SIGNED% "%OUTDIR%\%~nx1"
exit /b 0
