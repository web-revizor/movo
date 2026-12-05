"""Checks of autostart.py against a test key (HKCU\\Software\\tinyasr-ptt-test, deleted at the end): enable writes the
command, refresh rewrites a moved path and leaves a disabled one alone, disable removes it. The real Run key is not
touched.

python test_autostart.py
"""
import sys
import winreg
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import autostart  # noqa: E402

TEST_KEY = r"Software\tinyasr-ptt-test"
autostart.KEY = TEST_KEY
failed = []


def check(name, got, want):
    ok = got == want
    print(f"{'PASS' if ok else 'FAIL'} {name}: {got}")
    if not ok:
        failed.append(name)


try:
    check("off at first", autostart.enabled(), False)
    autostart.refresh()
    check("refresh does not turn it on", autostart.enabled(), False)
    autostart.enable()
    check("enable writes the command", autostart._read(), autostart.command())
    check("command starts pythonw with dictate.py", ("pythonw.exe" in autostart.command(),
                                                     str(autostart.SCRIPT) in autostart.command()), (True, True))
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, TEST_KEY, 0, winreg.KEY_SET_VALUE) as k:
        winreg.SetValueEx(k, autostart.NAME, 0, winreg.REG_SZ, '"D:\\old\\pythonw.exe" "D:\\old\\dictate.py"')
    autostart.refresh()
    check("refresh rewrites a moved folder", autostart._read(), autostart.command())
    autostart.disable()
    check("disable removes it", autostart.enabled(), False)
    autostart.disable()
    check("disable twice is fine", autostart.enabled(), False)
finally:
    try:
        winreg.DeleteKey(winreg.HKEY_CURRENT_USER, TEST_KEY)
    except FileNotFoundError:
        pass
print("all passed" if not failed else f"FAILED: {failed}")
sys.exit(1 if failed else 0)
