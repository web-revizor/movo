"""Fast picture of one screen rectangle (GDI BitBlt of that rectangle only), as a PIL RGB image.

grab(left, top, right, bottom) -> PIL.Image. Windows left out of capture (SetWindowDisplayAffinity) are not in it.
"""
import ctypes
import ctypes.wintypes as wt

from PIL import Image

_u = ctypes.windll.user32
_g = ctypes.windll.gdi32
_g.CreateCompatibleDC.restype = wt.HDC
_g.CreateCompatibleBitmap.restype = wt.HBITMAP
_g.SelectObject.restype = wt.HGDIOBJ
_u.GetDC.restype = wt.HDC
for f, args in (
    (_g.CreateCompatibleDC, [wt.HDC]),
    (_g.CreateCompatibleBitmap, [wt.HDC, ctypes.c_int, ctypes.c_int]),
    (_g.SelectObject, [wt.HDC, wt.HGDIOBJ]),
    (_g.BitBlt, [wt.HDC, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, wt.HDC, ctypes.c_int, ctypes.c_int, wt.DWORD]),
    (_g.GetDIBits, [wt.HDC, wt.HBITMAP, wt.UINT, wt.UINT, ctypes.c_void_p, ctypes.c_void_p, wt.UINT]),
    (_g.DeleteObject, [wt.HGDIOBJ]),
    (_g.DeleteDC, [wt.HDC]),
    (_u.ReleaseDC, [wt.HWND, wt.HDC]),
):
    f.argtypes = args

SRCCOPY, CAPTUREBLT = 0x00CC0020, 0x40000000


class _BMIH(ctypes.Structure):
    _fields_ = [("biSize", wt.DWORD), ("biWidth", ctypes.c_long), ("biHeight", ctypes.c_long), ("biPlanes", wt.WORD),
                ("biBitCount", wt.WORD), ("biCompression", wt.DWORD), ("biSizeImage", wt.DWORD),
                ("biXPelsPerMeter", ctypes.c_long), ("biYPelsPerMeter", ctypes.c_long), ("biClrUsed", wt.DWORD),
                ("biClrImportant", wt.DWORD)]


def grab(left: int, top: int, right: int, bottom: int) -> Image.Image:
    w, h = right - left, bottom - top
    screen = _u.GetDC(None)
    mem = _g.CreateCompatibleDC(screen)
    bmp = _g.CreateCompatibleBitmap(screen, w, h)
    old = _g.SelectObject(mem, bmp)
    try:
        _g.BitBlt(mem, 0, 0, w, h, screen, left, top, SRCCOPY | CAPTUREBLT)
        info = _BMIH(ctypes.sizeof(_BMIH), w, -h, 1, 32, 0, 0, 0, 0, 0, 0)  # top-down 32-bit BGRX
        buf = ctypes.create_string_buffer(w * h * 4)
        _g.GetDIBits(mem, bmp, 0, h, buf, ctypes.byref(info), 0)
        return Image.frombuffer("RGB", (w, h), buf, "raw", "BGRX", 0, 1)
    finally:
        _g.SelectObject(mem, old)
        _g.DeleteObject(bmp)
        _g.DeleteDC(mem)
        _u.ReleaseDC(None, screen)
