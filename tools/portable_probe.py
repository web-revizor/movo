"""Run by check_portable.py with the portable python (-I): imports everything the dictation uses, opens Tk, loads
tinyasr through the portable settings, then prints one JSON line: Python modules and DLLs loaded from outside the
portable folder.

<portable>/python/python.exe -I tools/portable_probe.py <portable folder>
"""
import ctypes
import ctypes.wintypes as wt
import json
import sys
from pathlib import Path

root = Path(sys.argv[1]).resolve()
sys.path.insert(0, str(root / "engines" / "tinyasr_ptt"))
import importlib  # noqa: E402
import tkinter  # noqa: E402

for name in ("gain", "keys", "overlay", "screengrab", "theme", "tray", "trigger",
             "numpy", "PIL.Image", "pyperclip", "sounddevice", "soxr"):
    importlib.import_module(name)
import asr  # noqa: E402
import dictate  # noqa: E402

tkinter.Tk().destroy()
cfg = dictate.load_config()
asr.Models(dictate.place(cfg["dll"]), dictate.place(cfg["model"]), 2)

me = Path(__file__).resolve()
modules = sorted({f for f in (getattr(m, "__file__", None) for m in list(sys.modules.values()))
                  if f and Path(f).resolve() != me and not Path(f).resolve().is_relative_to(root)})
k = ctypes.windll.kernel32
psapi = ctypes.windll.psapi
k.GetCurrentProcess.restype = wt.HANDLE
psapi.EnumProcessModules.argtypes = [wt.HANDLE, ctypes.c_void_p, wt.DWORD, ctypes.POINTER(wt.DWORD)]
k.GetModuleFileNameW.argtypes = [wt.HMODULE, wt.LPWSTR, wt.DWORD]
handles = (wt.HMODULE * 2048)()
need = wt.DWORD()
psapi.EnumProcessModules(k.GetCurrentProcess(), handles, ctypes.sizeof(handles), ctypes.byref(need))
buf = ctypes.create_unicode_buffer(1024)
dlls = []
for h in handles[: need.value // ctypes.sizeof(wt.HMODULE)]:
    k.GetModuleFileNameW(h, buf, 1024)
    if not Path(buf.value).resolve().is_relative_to(root):
        dlls.append(buf.value)
print(json.dumps({"modules": modules, "dlls": sorted(dlls)}))
