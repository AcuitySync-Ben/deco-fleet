@echo off
cd /d "%~dp0"
echo Playing a 2-minute match between 4 copies of the program on this computer.
echo If Windows asks about network access, click Allow.
echo.
deco-net.exe local --players 4 --minutes 2
echo.
pause
