@echo off
setlocal
cd /d "%~dp0..\.."
if not exist ".venv\Scripts\python.exe" (
  echo Install the Python environment first. See tools\cv_lab\README.md.
  pause
  exit /b 1
)
".venv\Scripts\python.exe" "tools\cv_lab\lab.py" %*
if errorlevel 1 pause
