@echo off
rem Double-click to run Pickadee from this source. The options are in dev.ps1.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0dev.ps1" %*
if errorlevel 1 pause
