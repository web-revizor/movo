@echo off
rem Press the mouse button, key or combination to hold for dictation (start-tinyasr.cmd); saved to tinyasr-ptt.json.
"%~dp0.venv\Scripts\python.exe" -X utf8 "%~dp0engines\tinyasr_ptt\dictate.py" --learn
pause
