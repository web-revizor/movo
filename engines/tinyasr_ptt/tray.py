"""Notification-area (tray) icon with a right-click menu, on its own thread (Shell_NotifyIcon through ctypes).

t = Tray(tip, icon_path, [("Exit", on_exit)]); t.start(); t.set_state(icon_path, tip); t.stop()
An item may have a check mark: (label, on_click, is_checked); is_checked() and a label given as a function are
called each time the menu opens.
Menu callbacks run on the tray thread. A menu item arrives as WM_COMMAND with its 1-based number, so posting
WM_COMMAND (wParam = number) to the window "clicks" it the same way (used by the checks).
"""
import ctypes
import ctypes.wintypes as wt
import threading
from pathlib import Path

u = ctypes.windll.user32
s = ctypes.windll.shell32
k = ctypes.windll.kernel32

LRESULT = ctypes.c_ssize_t
WNDPROC = ctypes.WINFUNCTYPE(LRESULT, wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM)
WM_DESTROY, WM_CLOSE, WM_COMMAND, WM_APP = 0x0002, 0x0010, 0x0111, 0x8000
WM_LBUTTONUP, WM_RBUTTONUP = 0x0202, 0x0205
NIM_ADD, NIM_MODIFY, NIM_DELETE = 0, 1, 2
NIF_MESSAGE, NIF_ICON, NIF_TIP = 1, 2, 4
IMAGE_ICON, LR_LOADFROMFILE, LR_DEFAULTSIZE = 1, 0x10, 0x40
TPM_RIGHTBUTTON = 0x0002
CLASS = "tinyasr-ptt-tray"
MF_STRING, MF_CHECKED = 0, 0x8
CALLBACK = WM_APP + 1


class _WNDCLASSW(ctypes.Structure):
    _fields_ = [("style", wt.UINT), ("lpfnWndProc", WNDPROC), ("cbClsExtra", ctypes.c_int), ("cbWndExtra", ctypes.c_int),
                ("hInstance", wt.HINSTANCE), ("hIcon", wt.HICON), ("hCursor", wt.HANDLE), ("hbrBackground", wt.HBRUSH),
                ("lpszMenuName", wt.LPCWSTR), ("lpszClassName", wt.LPCWSTR)]


class _GUID(ctypes.Structure):
    _fields_ = [("a", wt.DWORD), ("b", wt.WORD), ("c", wt.WORD), ("d", ctypes.c_ubyte * 8)]


class _NOTIFYICONDATAW(ctypes.Structure):
    _fields_ = [("cbSize", wt.DWORD), ("hWnd", wt.HWND), ("uID", wt.UINT), ("uFlags", wt.UINT),
                ("uCallbackMessage", wt.UINT), ("hIcon", wt.HICON), ("szTip", wt.WCHAR * 128), ("dwState", wt.DWORD),
                ("dwStateMask", wt.DWORD), ("szInfo", wt.WCHAR * 256), ("uVersion", wt.UINT),
                ("szInfoTitle", wt.WCHAR * 64), ("dwInfoFlags", wt.DWORD), ("guidItem", _GUID),
                ("hBalloonIcon", wt.HICON)]


u.DefWindowProcW.argtypes = [wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM]
u.DefWindowProcW.restype = LRESULT
u.CreateWindowExW.argtypes = [wt.DWORD, wt.LPCWSTR, wt.LPCWSTR, wt.DWORD, ctypes.c_int, ctypes.c_int, ctypes.c_int,
                              ctypes.c_int, wt.HWND, wt.HMENU, wt.HINSTANCE, wt.LPVOID]
u.CreateWindowExW.restype = wt.HWND
u.RegisterClassW.argtypes = [ctypes.POINTER(_WNDCLASSW)]
u.RegisterClassW.restype = wt.ATOM
u.LoadImageW.argtypes = [wt.HINSTANCE, wt.LPCWSTR, wt.UINT, ctypes.c_int, ctypes.c_int, wt.UINT]
u.LoadImageW.restype = wt.HANDLE
u.CreatePopupMenu.restype = wt.HMENU
u.AppendMenuW.argtypes = [wt.HMENU, wt.UINT, ctypes.c_size_t, wt.LPCWSTR]
u.TrackPopupMenu.argtypes = [wt.HMENU, wt.UINT, ctypes.c_int, ctypes.c_int, ctypes.c_int, wt.HWND, wt.LPVOID]
u.TrackPopupMenu.restype = wt.BOOL
u.DestroyMenu.argtypes = [wt.HMENU]
u.PostMessageW.argtypes = [wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM]
u.DestroyIcon.argtypes = [wt.HICON]
u.RegisterWindowMessageW.argtypes = [wt.LPCWSTR]
u.RegisterWindowMessageW.restype = wt.UINT
s.Shell_NotifyIconW.argtypes = [wt.DWORD, ctypes.POINTER(_NOTIFYICONDATAW)]
s.Shell_NotifyIconW.restype = wt.BOOL
k.GetModuleHandleW.restype = wt.HMODULE

_TASKBAR_CREATED = u.RegisterWindowMessageW("TaskbarCreated")  # Explorer restarted: the icon must be added again


def _icon(path: Path):
    h = u.LoadImageW(None, str(path), IMAGE_ICON, 0, 0, LR_LOADFROMFILE | LR_DEFAULTSIZE)
    if not h:
        raise OSError(f"cannot load icon {path}")
    return h


class Tray:
    def __init__(self, tip: str, icon: Path, items: list[tuple]):
        """items: (label, on_click) or (label, on_click, is_checked); label: text or a function returning it."""
        self._tip, self._icon_path, self._items = tip, icon, items
        self._hicon = None
        self.hwnd = None
        self._ready = threading.Event()
        self._proc = WNDPROC(self._wndproc)  # kept: Windows calls it for the window's life

    def start(self):
        threading.Thread(target=self._run, daemon=True, name="tray").start()
        self._ready.wait()

    def set_state(self, icon: Path, tip: str):
        """New icon and tooltip; any thread."""
        old, self._hicon, self._tip = self._hicon, _icon(icon), tip
        self._notify(NIM_MODIFY)
        u.DestroyIcon(old)

    def labels(self) -> list[str]:
        """The menu's item texts as they show now."""
        return [it[0]() if callable(it[0]) else it[0] for it in self._items]

    def checks(self) -> list[bool]:
        """Which items show a check mark now (items given a third element: a function returning the state)."""
        return [bool(it[2]()) if len(it) > 2 else False for it in self._items]

    def stop(self):
        if self.hwnd:
            u.PostMessageW(self.hwnd, WM_CLOSE, 0, 0)

    def _data(self) -> _NOTIFYICONDATAW:
        d = _NOTIFYICONDATAW()
        d.cbSize = ctypes.sizeof(d)
        d.hWnd, d.uID = self.hwnd, 1
        d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP
        d.uCallbackMessage, d.hIcon, d.szTip = CALLBACK, self._hicon, self._tip[:127]
        return d

    def _notify(self, op: int):
        if not s.Shell_NotifyIconW(op, ctypes.byref(self._data())) and op != NIM_DELETE:
            raise OSError(f"Shell_NotifyIcon({op}) failed")

    def _run(self):
        inst = k.GetModuleHandleW(None)
        wc = _WNDCLASSW(lpfnWndProc=self._proc, hInstance=inst, lpszClassName=CLASS)
        u.RegisterClassW(ctypes.byref(wc))
        self.hwnd = u.CreateWindowExW(0, wc.lpszClassName, "tinyasr dictation", 0, 0, 0, 0, 0, None, None, inst, None)
        self._hicon = _icon(self._icon_path)
        self._notify(NIM_ADD)
        self._ready.set()
        msg = wt.MSG()
        while u.GetMessageW(ctypes.byref(msg), None, 0, 0) > 0:
            u.TranslateMessage(ctypes.byref(msg))
            u.DispatchMessageW(ctypes.byref(msg))

    def _menu(self):
        m = u.CreatePopupMenu()
        for i, (label, checked) in enumerate(zip(self.labels(), self.checks()), 1):
            u.AppendMenuW(m, MF_STRING | (MF_CHECKED if checked else 0), i, label)
        pt = wt.POINT()
        u.GetCursorPos(ctypes.byref(pt))
        u.SetForegroundWindow(self.hwnd)  # else the menu does not close on a click elsewhere
        u.TrackPopupMenu(m, TPM_RIGHTBUTTON, pt.x, pt.y, 0, self.hwnd, None)  # a choice comes as WM_COMMAND
        u.DestroyMenu(m)
        u.PostMessageW(self.hwnd, 0, 0, 0)  # WM_NULL: lets the menu close properly (TrackPopupMenu docs)

    def _wndproc(self, hwnd, msg, wparam, lparam):
        if msg == CALLBACK and lparam in (WM_RBUTTONUP, WM_LBUTTONUP):
            self._menu()
            return 0
        if msg == WM_COMMAND and 1 <= (wparam & 0xFFFF) <= len(self._items):
            self._items[(wparam & 0xFFFF) - 1][1]()
            return 0
        if msg == _TASKBAR_CREATED:  # also sent while the icon still exists (e.g. DPI change): replace it
            self._notify(NIM_DELETE)
            self._notify(NIM_ADD)
            return 0
        if msg == WM_CLOSE:
            self._notify(NIM_DELETE)
            u.DestroyWindow(hwnd)
            return 0
        if msg == WM_DESTROY:
            u.PostQuitMessage(0)
            return 0
        return u.DefWindowProcW(hwnd, msg, wparam, lparam)
