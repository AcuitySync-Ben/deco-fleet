@echo off
cd /d "%~dp0"
set PLAYERS=2
set MINUTES=5
set /p PLAYERS=How many computers in total, counting this one? [2] 
set /p MINUTES=How many minutes should the match run? [5] 
echo.
echo If Windows asks about network access, click Allow (tick both boxes).
echo.
deco-net.exe host --players %PLAYERS% --minutes %MINUTES%
echo.
pause
