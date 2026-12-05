"""Sends Ctrl+V to the focused window (SendInput), once the user has let go of Ctrl / Alt / Shift / Win (a keyboard
trigger such as Ctrl+Alt+D ends on the main key's release; still-held modifiers would turn the paste into
Ctrl+Alt+V).

send_paste()
"""
import ctypes
import ctypes.wintypes as wt
import time

VK_CONTROL, VK_V = 0x11, 0x56
MODIFIERS = (0x10, 0x11, 0x12, 0x5B, 0x5C)  # Shift, Ctrl, Alt, left / right Win
POLL_S = 0.01
KEYEVENTF_KEYUP = 0x0002
INPUT_KEYBOARD = 1


class _KEYBDINPUT(ctypes.Structure):
    _fields_ = [("wVk", wt.WORD), ("wScan", wt.WORD), ("dwFlags", wt.DWORD), ("time", wt.DWORD),
                ("dwExtraInfo", ctypes.c_size_t)]


class _MOUSEINPUT(ctypes.Structure):
    _fields_ = [("dx", wt.LONG), ("dy", wt.LONG), ("mouseData", wt.DWORD), ("dwFlags", wt.DWORD), ("time", wt.DWORD),
                ("dwExtraInfo", ctypes.c_size_t)]


class _INPUTUNION(ctypes.Union):
    _fields_ = [("ki", _KEYBDINPUT), ("mi", _MOUSEINPUT)]  # mi sets the union to its real (largest) size


class _INPUT(ctypes.Structure):
    _fields_ = [("type", wt.DWORD), ("u", _INPUTUNION)]


_send = ctypes.windll.user32.SendInput
_send.argtypes = [wt.UINT, ctypes.POINTER(_INPUT), ctypes.c_int]
_send.restype = wt.UINT


_async = ctypes.windll.user32.GetAsyncKeyState
_async.argtypes = [ctypes.c_int]
_async.restype = ctypes.c_short


def modifier_held() -> bool:
    return any(_async(vk) & 0x8000 for vk in MODIFIERS)


def _key(vk: int, flags: int = 0) -> _INPUT:
    return _INPUT(INPUT_KEYBOARD, _INPUTUNION(ki=_KEYBDINPUT(vk, 0, flags, 0, 0)))


def send_paste():
    while modifier_held():
        time.sleep(POLL_S)
    seq = (_INPUT * 4)(_key(VK_CONTROL), _key(VK_V), _key(VK_V, KEYEVENTF_KEYUP), _key(VK_CONTROL, KEYEVENTF_KEYUP))
    sent = _send(4, seq, ctypes.sizeof(_INPUT))
    if sent != 4:
        raise OSError(f"SendInput sent {sent} of 4 key events (error {ctypes.GetLastError()})")
