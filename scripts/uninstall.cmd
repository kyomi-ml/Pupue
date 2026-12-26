@echo off
rem Parse the whole block before PowerShell removes the installed wrapper.
setlocal
cd /d "%TEMP%" || exit /b 1
(
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0uninstall.ps1" %*
    if errorlevel 1 exit /b 1
    exit /b 0
)
