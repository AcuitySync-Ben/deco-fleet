@echo off
cd /d "%~dp0"
echo Running the benchmark. This takes under a minute.
echo.
deco-headless.exe bench
echo.
echo Copy the three lines above that start with "300 ships" and "1,000 ships" and send them to Fable.
pause
