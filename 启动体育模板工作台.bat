@echo off
cd /d "%~dp0"
start "" /B pyw "%~dp0web_app.py" --auto-exit
exit /b 0
