@echo off
cd /d "%~dp0"
set OPENCV_VIDEOIO_MSMF_ENABLE_HW_TRANSFORMS=0
if not exist "target\debug\studypal.exe" powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0setup.ps1"
if errorlevel 1 exit /b 1
start "" "target\debug\studypal.exe" %*
