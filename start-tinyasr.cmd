@echo off
rem Push-to-talk dictation with tinyasr (Telegram's model).
rem Hold the learned button / combination, speak, release: the text is pasted. Close the window to quit.
rem Set the button first with learn-button.cmd. Settings: tinyasr-ptt.json.
"%~dp0.venv\Scripts\python.exe" -X utf8 "%~dp0engines\tinyasr_ptt\dictate.py" %*
if errorlevel 1 pause
