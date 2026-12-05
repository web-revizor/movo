"""Start with Windows: a value in the current user's Run key that starts the dictation without a console.

enabled() -> bool; enable(); disable(); refresh() (rewrites the command if the folder moved; call at each start).
KEY / NAME are module constants so checks can point them at a test key.
"""
import sys
import winreg
from pathlib import Path

KEY = r"Software\Microsoft\Windows\CurrentVersion\Run"
NAME = "tinyasr dictation"
SCRIPT = Path(__file__).resolve().parent / "dictate.py"


def command() -> str:
    pyw = Path(sys.executable).with_name("pythonw.exe")
    return f'"{pyw}" -I -X utf8 "{SCRIPT}"'


def _read():
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, KEY) as k:
            return winreg.QueryValueEx(k, NAME)[0]
    except FileNotFoundError:
        return None


def enabled() -> bool:
    return _read() is not None


def enable():
    with winreg.CreateKey(winreg.HKEY_CURRENT_USER, KEY) as k:
        winreg.SetValueEx(k, NAME, 0, winreg.REG_SZ, command())


def disable():
    if enabled():
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, KEY, 0, winreg.KEY_SET_VALUE) as k:
            winreg.DeleteValue(k, NAME)


def refresh():
    if (v := _read()) is not None and v != command():
        enable()
