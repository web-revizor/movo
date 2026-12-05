"""Shows raw HID input (Windows Raw Input) from every collection of one device, to find buttons that low-level
mouse / keyboard hooks never see (vendor or consumer-control reports).

  python hid_sniff.py [VID]          default VID 17EF (Lenovo); Ctrl+C or close to quit

Lists the device's top-level collections, then prints each report that differs from the previous one of the same
collection (mouse movement is left out). Press the extra buttons and watch which lines appear.
"""
import ctypes
import ctypes.wintypes as wt
import sys
import threading
import time

user32 = ctypes.WinDLL("user32", use_last_error=True)
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)

RIM_TYPEMOUSE, RIM_TYPEKEYBOARD, RIM_TYPEHID = 0, 1, 2
RIDI_DEVICENAME, RIDI_DEVICEINFO = 0x20000007, 0x2000000B
RID_INPUT = 0x10000003
RIDEV_INPUTSINK, RIDEV_PAGEONLY = 0x00000100, 0x00000020
WM_INPUT = 0x00FF
HWND_MESSAGE = wt.HWND(-3)


class RAWINPUTDEVICELIST(ctypes.Structure):
    _fields_ = [("hDevice", wt.HANDLE), ("dwType", wt.DWORD)]


class RID_DEVICE_INFO_HID(ctypes.Structure):
    _fields_ = [("dwVendorId", wt.DWORD), ("dwProductId", wt.DWORD), ("dwVersionNumber", wt.DWORD),
                ("usUsagePage", wt.USHORT), ("usUsage", wt.USHORT)]


class RID_DEVICE_INFO(ctypes.Structure):
    class _U(ctypes.Union):
        _fields_ = [("hid", RID_DEVICE_INFO_HID), ("pad", ctypes.c_byte * 24)]
    _fields_ = [("cbSize", wt.DWORD), ("dwType", wt.DWORD), ("u", _U)]


class RAWINPUTDEVICE(ctypes.Structure):
    _fields_ = [("usUsagePage", wt.USHORT), ("usUsage", wt.USHORT), ("dwFlags", wt.DWORD), ("hwndTarget", wt.HWND)]


class RAWINPUTHEADER(ctypes.Structure):
    _fields_ = [("dwType", wt.DWORD), ("dwSize", wt.DWORD), ("hDevice", wt.HANDLE), ("wParam", wt.WPARAM)]


WNDPROC = ctypes.WINFUNCTYPE(ctypes.c_ssize_t, wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM)


class WNDCLASSW(ctypes.Structure):
    _fields_ = [("style", wt.UINT), ("lpfnWndProc", WNDPROC), ("cbClsExtra", ctypes.c_int), ("cbWndExtra", ctypes.c_int),
                ("hInstance", wt.HINSTANCE), ("hIcon", wt.HICON), ("hCursor", wt.HANDLE), ("hbrBackground", wt.HBRUSH),
                ("lpszMenuName", wt.LPCWSTR), ("lpszClassName", wt.LPCWSTR)]


user32.GetRawInputDeviceList.argtypes = [ctypes.c_void_p, ctypes.POINTER(wt.UINT), wt.UINT]
user32.GetRawInputDeviceInfoW.argtypes = [wt.HANDLE, wt.UINT, ctypes.c_void_p, ctypes.POINTER(wt.UINT)]
user32.GetRawInputData.argtypes = [wt.HANDLE, wt.UINT, ctypes.c_void_p, ctypes.POINTER(wt.UINT), wt.UINT]
user32.RegisterRawInputDevices.argtypes = [ctypes.POINTER(RAWINPUTDEVICE), wt.UINT, wt.UINT]
user32.DefWindowProcW.argtypes = [wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM]
user32.DefWindowProcW.restype = ctypes.c_ssize_t
user32.CreateWindowExW.argtypes = [wt.DWORD, wt.LPCWSTR, wt.LPCWSTR, wt.DWORD, ctypes.c_int, ctypes.c_int, ctypes.c_int,
                                   ctypes.c_int, wt.HWND, wt.HMENU, wt.HINSTANCE, wt.LPVOID]
user32.CreateWindowExW.restype = wt.HWND


def devices(vid: int) -> dict:
    """handle -> (type, usage page, usage, name) for every raw-input device of this vendor."""
    n = wt.UINT(0)
    user32.GetRawInputDeviceList(None, ctypes.byref(n), ctypes.sizeof(RAWINPUTDEVICELIST))
    arr = (RAWINPUTDEVICELIST * n.value)()
    user32.GetRawInputDeviceList(arr, ctypes.byref(n), ctypes.sizeof(RAWINPUTDEVICELIST))
    out = {}
    for d in arr[:n.value]:
        size = wt.UINT(0)
        user32.GetRawInputDeviceInfoW(d.hDevice, RIDI_DEVICENAME, None, ctypes.byref(size))
        buf = ctypes.create_unicode_buffer(size.value + 1)
        user32.GetRawInputDeviceInfoW(d.hDevice, RIDI_DEVICENAME, buf, ctypes.byref(size))
        name = buf.value
        if f"VID_{vid:04X}" not in name.upper():
            continue
        info = RID_DEVICE_INFO(cbSize=ctypes.sizeof(RID_DEVICE_INFO))
        size = wt.UINT(ctypes.sizeof(info))
        user32.GetRawInputDeviceInfoW(d.hDevice, RIDI_DEVICEINFO, ctypes.byref(info), ctypes.byref(size))
        page, usage = (info.u.hid.usUsagePage, info.u.hid.usUsage) if d.dwType == RIM_TYPEHID else \
            ((1, 2) if d.dwType == RIM_TYPEMOUSE else (1, 6))
        out[d.hDevice or 0] = (d.dwType, page, usage, name)
    return out


T0 = time.perf_counter()


def stamp() -> str:
    return f"{time.perf_counter() - T0:8.3f}s"


def read_direct(name: str):
    """Reads input reports straight from a HID collection Raw Input cannot register (e.g. usage 0); prints changes."""
    k = ctypes.WinDLL("kernel32", use_last_error=True)
    k.CreateFileW.restype = wt.HANDLE
    k.CreateFileW.argtypes = [wt.LPCWSTR, wt.DWORD, wt.DWORD, wt.LPVOID, wt.DWORD, wt.DWORD, wt.HANDLE]
    h = k.CreateFileW(name, 0x80000000, 3, None, 3, 0, None)  # GENERIC_READ, share read+write, OPEN_EXISTING
    if h in (None, wt.HANDLE(-1).value):
        print(f"  direct read {name.split('#')[1]}: cannot open (error {ctypes.get_last_error()})", flush=True)
        return
    print(f"  direct read {name.split('#')[1]}: open, listening", flush=True)
    buf = ctypes.create_string_buffer(256)
    n = wt.DWORD(0)
    prev = None
    while k.ReadFile(h, buf, len(buf), ctypes.byref(n), None):
        data = buf.raw[:n.value]
        if data != prev:
            prev = data
            print(f"  {stamp()}  direct {name.split('#')[1]}: {data.hex(' ')}", flush=True)
    print(f"  direct read stopped (error {ctypes.get_last_error()})", flush=True)


def main():
    vid = int(sys.argv[1], 16) if len(sys.argv) > 1 else 0x17EF
    devs = devices(vid)
    if not devs:
        sys.exit(f"No raw-input device with VID {vid:04X}")
    kinds = {RIM_TYPEMOUSE: "mouse", RIM_TYPEKEYBOARD: "keyboard", RIM_TYPEHID: "hid"}
    print(f"Collections of VID {vid:04X}:")
    for h, (t, page, usage, name) in devs.items():
        print(f"  {kinds[t]:8} page 0x{page:04X} usage 0x{usage:02X}  {name.split('#')[1] if '#' in name else name}")

    last: dict = {}

    @WNDPROC
    def proc(hwnd, msg, wparam, lparam):
        if msg == WM_INPUT:
            size = wt.UINT(0)
            user32.GetRawInputData(lparam, RID_INPUT, None, ctypes.byref(size), ctypes.sizeof(RAWINPUTHEADER))
            buf = ctypes.create_string_buffer(size.value)
            user32.GetRawInputData(lparam, RID_INPUT, buf, ctypes.byref(size), ctypes.sizeof(RAWINPUTHEADER))
            hdr = RAWINPUTHEADER.from_buffer_copy(buf)
            dev = devs.get(hdr.hDevice or 0)
            if dev:
                body = buf.raw[ctypes.sizeof(RAWINPUTHEADER):]
                if hdr.dwType == RIM_TYPEHID:
                    rep_size, count = int.from_bytes(body[0:4], "little"), int.from_bytes(body[4:8], "little")
                    data = body[8:8 + rep_size * count]
                    line = f"hid page 0x{dev[1]:04X}/0x{dev[2]:02X}: {data.hex(' ')}"
                elif hdr.dwType == RIM_TYPEKEYBOARD:
                    make, flags, vk, m = (int.from_bytes(body[0:2], "little"), int.from_bytes(body[2:4], "little"),
                                       int.from_bytes(body[6:8], "little"), int.from_bytes(body[8:12], "little"))
                    line = f"keyboard: vk 0x{vk:02X} scan 0x{make:02X} flags {flags} msg 0x{m:04X}"
                else:
                    btn_flags = int.from_bytes(body[4:6], "little")
                    if not btn_flags:  # movement only
                        return 0
                    line = f"mouse: button flags 0x{btn_flags:04X} data {int.from_bytes(body[6:8], 'little')}"
                key = (hdr.hDevice, hdr.dwType)
                if last.get(key) != line or hdr.dwType == RIM_TYPEMOUSE:
                    last[key] = line
                    print(f"  {stamp()}  {line}", flush=True)
            return 0
        return user32.DefWindowProcW(hwnd, msg, wparam, lparam)

    hinst = kernel32.GetModuleHandleW(None)
    wc = WNDCLASSW(lpfnWndProc=proc, hInstance=hinst, lpszClassName="hid_sniff")
    user32.RegisterClassW(ctypes.byref(wc))
    hwnd = user32.CreateWindowExW(0, "hid_sniff", "hid_sniff", 0, 0, 0, 0, 0, HWND_MESSAGE, None, hinst, None)
    pages = sorted({(p, u) for (_t, p, u, _n) in devs.values()})
    regs = (RAWINPUTDEVICE * len(pages))(*[RAWINPUTDEVICE(p, u, RIDEV_INPUTSINK, hwnd) for p, u in pages])
    if not user32.RegisterRawInputDevices(regs, len(pages), ctypes.sizeof(RAWINPUTDEVICE)):
        print(f"RegisterRawInputDevices failed for some collections (error {ctypes.get_last_error()}); "
              "trying one by one")
        for r in regs:
            ok = user32.RegisterRawInputDevices(ctypes.byref(r), 1, ctypes.sizeof(RAWINPUTDEVICE))
            print(f"  page 0x{r.usUsagePage:04X} usage 0x{r.usUsage:02X}: {'ok' if ok else f'error {ctypes.get_last_error()}'}")
    for t, page, usage, name in devs.values():
        if t == RIM_TYPEHID and usage == 0:
            threading.Thread(target=read_direct, args=(name,), daemon=True).start()
    print("\nPress the extra buttons now (movement is hidden). Ctrl+C or close to quit.\n", flush=True)
    msg = wt.MSG()
    while user32.GetMessageW(ctypes.byref(msg), None, 0, 0) > 0:
        user32.TranslateMessage(ctypes.byref(msg))
        user32.DispatchMessageW(ctypes.byref(msg))


if __name__ == "__main__":
    main()
