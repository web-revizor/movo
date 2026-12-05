//! The Windows look the pill follows: light or dark apps, the accent colour, transparency effects on or off.

use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::core::{PCWSTR, w};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    pub light: bool,
    /// 0xRRGGBB
    pub accent: u32,
    pub transparency: bool,
}

fn dword(path: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut v = 0u32;
    let mut len = 4u32;
    // SAFETY: a DWORD read into a DWORD.
    unsafe { RegGetValueW(HKEY_CURRENT_USER, path, name, RRF_RT_REG_DWORD, None, Some((&mut v as *mut u32).cast()), Some(&mut len)) }.ok().ok()?;
    Some(v)
}

/// `force`: "auto" (the Windows setting), "light" or "dark". Missing settings: dark, Windows blue, transparency on.
pub fn read(force: &str) -> Theme {
    let personalize = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let light = match force {
        "light" => true,
        "dark" => false,
        _ => dword(personalize, w!("AppsUseLightTheme")).is_some_and(|v| v != 0),
    };
    let accent = dword(w!(r"Software\Microsoft\Windows\DWM"), w!("AccentColor")).map_or(0x0078d4, |abgr| {
        (abgr & 0xFF) << 16 | (abgr >> 8 & 0xFF) << 8 | (abgr >> 16 & 0xFF)
    });
    Theme { light, accent, transparency: dword(personalize, w!("EnableTransparency")) != Some(0) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn forced_modes() {
        assert!(super::read("light").light);
        assert!(!super::read("dark").light);
    }
}
