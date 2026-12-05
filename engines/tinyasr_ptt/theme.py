"""The Windows look the pill follows: light or dark apps, the accent colour, and whether transparency effects are on.

read() -> Theme; falls back to dark, Windows blue and transparency on where a setting is missing.
"""
import winreg
from dataclasses import dataclass

PERSONALIZE = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"
DWM = r"Software\Microsoft\Windows\DWM"


@dataclass(frozen=True)
class Theme:
    light: bool
    accent: str  # "#rrggbb"
    transparency: bool


def _dword(path: str, name: str):
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, path) as k:
            return int(winreg.QueryValueEx(k, name)[0]) & 0xFFFFFFFF
    except OSError:
        return None


def read(force: str = "auto") -> Theme:
    """force: "auto" (the Windows setting), "light" or "dark"."""
    light = _dword(PERSONALIZE, "AppsUseLightTheme")
    abgr = _dword(DWM, "AccentColor")
    accent = f"#{abgr & 0xFF:02x}{(abgr >> 8) & 0xFF:02x}{(abgr >> 16) & 0xFF:02x}" if abgr is not None else "#0078d4"
    return Theme(
        light=(force == "light") if force != "auto" else bool(light),
        accent=accent,
        transparency=_dword(PERSONALIZE, "EnableTransparency") != 0,
    )
