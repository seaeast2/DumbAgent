@echo off
setlocal EnableExtensions DisableDelayedExpansion
if /i "%~1"=="--help" goto help
if /i "%~1"=="/?" goto help
pushd "%~dp0.." || exit /b 1
where pwsh.exe >nul 2>&1
if errorlevel 1 (
    echo PowerShell 7.2 or later is required. 1>&2
    goto failed
)
set "compiler=%ISCC_EXE%"
if not defined compiler for %%F in (ISCC.exe) do set "compiler=%%~$PATH:F"
for %%V in (7 6) do (
    for %%P in ("%ProgramFiles%" "%ProgramFiles(x86)%" "%LOCALAPPDATA%\Programs") do (
        if not defined compiler if exist "%%~P\Inno Setup %%V\ISCC.exe" set "compiler=%%~P\Inno Setup %%V\ISCC.exe"
    )
)
if not defined compiler goto missing
if not exist "%compiler%" goto missing
set "stage=target\package\inno-%RANDOM%-%RANDOM%"
mkdir "%stage%" || goto failed
rem This step builds both projects, checks the ZIP and exports only its verified file list.
pwsh.exe -NoLogo -NoProfile -File "scripts\package-windows.ps1" -Profile release -InstallerStage "%stage%" %*
if errorlevel 1 goto failed
if not exist "%stage%\payload.iss" goto failed
"%compiler%" /Qp "/DStageDir=..\%stage%" "scripts\windows-installer.iss"
if errorlevel 1 goto failed
set "setup="
set /p "setup="<"%stage%\setup.txt"
if not defined setup goto failed
pwsh.exe -NoLogo -NoProfile -Command "$ErrorActionPreference='Stop'; $file=Get-Item -LiteralPath $env:setup; $hash=(Get-FileHash -Algorithm SHA256 -LiteralPath $file.FullName).Hash; Set-Content -Encoding ascii -LiteralPath ($file.FullName+'.sha256') -Value ($hash+'  '+$file.Name); Write-Host $file.FullName"
if errorlevel 1 goto failed
del /q "%stage%\setup.txt" "%stage%\payload.iss"
rmdir "%stage%"
popd
exit /b 0
:missing
echo Install Inno Setup 6.3+ or set ISCC_EXE to the full path of ISCC.exe. 1>&2
:failed
echo Windows installer build failed. 1>&2
popd
exit /b 1
:help
echo Usage: installer-windows.bat [-Jobs N] [-Offline] [-Window]
exit /b 0
