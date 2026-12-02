@echo off
cd /d "%~dp0"
set /p INVITE=Paste the invite address from the host, then press Enter: 
echo.
deco-net.exe join "%INVITE%"
echo.
pause
