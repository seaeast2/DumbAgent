@echo off
setlocal EnableExtensions DisableDelayedExpansion
if /i "%~1"=="--help" goto help
if /i "%~1"=="/?" goto help
pushd "%~dp0.." || exit /b 1
where pwsh.exe >nul 2>&1
if errorlevel 1 (
    echo PowerShell 7.2 or later is required. 1>&2
    popd
    exit /b 1
)
rem Use the same pinned runner, compiler and architecture checks as the ZIP build.
pwsh.exe -NoLogo -NoProfile -File "scripts\package-windows.ps1" -BuildOnly %*
set "result=%errorlevel%"
popd
exit /b %result%
:help
echo Usage: build-windows.bat [-Profile release^|debug] [-Jobs N] [-Offline]
exit /b 0
