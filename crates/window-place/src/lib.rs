//! Where a window was when it was closed, for opening it there again: its place, its size and whether it filled the
//! screen. Knows nothing of the window toolkit: `of` reads a native window, `fitted` gives the values to open with.
//!
//! - `Place::of(hwnd)` before the window is hidden, `save(file)`;
//! - `Place::load(file)`, `fitted()` before it is shown: `x`, `y` are the outer corner in screen pixels, `width` and
//!   `height` the inner size in logical pixels (the same on a screen of another scale).
//!
//! The file is one line of text; one that cannot be read is no place at all.

use std::path::Path;

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, MonitorFromWindow,
};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GWL_STYLE, GetWindowLongW, GetWindowPlacement, SW_SHOWMAXIMIZED, SW_SHOWMINIMIZED, WINDOW_EX_STYLE, WINDOW_STYLE, WINDOWPLACEMENT, WPF_RESTORETOMAXIMIZED,
    WS_MAXIMIZE, WS_MINIMIZE,
};
use windows::core::BOOL;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub width: f32,
    pub height: f32,
    /// the rest is then the place it goes back to
    pub maximized: bool,
}

/// A screen: the part windows may take (without the taskbar) and its scale.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Screen {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    scale: f32,
}

/// The title bar and the borders, at the scale of 1: enough for a title bar that can be reached.
const FRAME_WIDTH: f32 = 16.0;
const FRAME_HEIGHT: f32 = 39.0;

impl Place {
    /// The place of a window that is there, also a minimized one (then where it would come back).
    pub fn of(hwnd: HWND) -> Option<Place> {
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        // SAFETY: plain queries of a window handle with structures that live through the calls.
        unsafe {
            GetWindowPlacement(hwnd, &mut p).ok()?;
            let shown = p.showCmd;
            let maximized = shown == SW_SHOWMAXIMIZED.0 as u32 || (shown == SW_SHOWMINIMIZED.0 as u32 && p.flags.contains(WPF_RESTORETOMAXIMIZED));
            let dpi = GetDpiForWindow(hwnd);
            let style = WINDOW_STYLE(GetWindowLongW(hwnd, GWL_STYLE) as u32) & !(WS_MAXIMIZE | WS_MINIMIZE);
            let mut frame = RECT::default();
            AdjustWindowRectExForDpi(&mut frame, style, false, WINDOW_EX_STYLE(GetWindowLongW(hwnd, GWL_EXSTYLE) as u32), dpi).ok()?;
            // the normal place is counted from the corner of the work area, not of the screen
            let (screen, work) = areas(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST))?;
            let r = p.rcNormalPosition;
            let scale = dpi as f32 / 96.0;
            let place = Place {
                x: r.left + work.left - screen.left,
                y: r.top + work.top - screen.top,
                width: ((r.right - r.left) - (frame.right - frame.left)) as f32 / scale,
                height: ((r.bottom - r.top) - (frame.bottom - frame.top)) as f32 / scale,
                maximized,
            };
            (dpi > 0 && place.sound()).then_some(place)
        }
    }

    /// The place to open at with the screens there are now: whole on the screen it was on, or on the main one when
    /// that screen is gone.
    pub fn fitted(self) -> Place {
        let screens = screens();
        self.on(&screens)
    }

    fn on(self, screens: &[Screen]) -> Place {
        // the middle of the title bar tells the screen: the window's corner may lie a little off it
        let on = |s: &&Screen| {
            let (x, y) = (self.x + (self.width * s.scale / 2.0) as i32, self.y + (FRAME_HEIGHT * s.scale / 2.0) as i32);
            (s.left..s.right).contains(&x) && (s.top..s.bottom).contains(&y)
        };
        let Some(s) = screens.iter().find(on).or(screens.first()) else { return self };
        let (across, down) = ((s.right - s.left) as f32, (s.bottom - s.top) as f32);
        let width = self.width.min(across / s.scale - FRAME_WIDTH).max(1.0);
        let height = self.height.min(down / s.scale - FRAME_HEIGHT).max(1.0);
        let (outer_w, outer_h) = (((width + FRAME_WIDTH) * s.scale) as i32, ((height + FRAME_HEIGHT) * s.scale) as i32);
        // a window moved to the very side lies past it by its invisible border
        let border = (FRAME_WIDTH / 2.0 * s.scale).ceil() as i32;
        Place {
            x: self.x.min(s.right + border - outer_w).max(s.left - border),
            y: self.y.min(s.bottom + border - outer_h).max(s.top),
            width,
            height,
            maximized: self.maximized,
        }
    }

    pub fn load(file: &Path) -> Option<Place> {
        let text = std::fs::read_to_string(file).ok()?;
        let parts: Vec<&str> = text.split_whitespace().collect();
        let [x, y, width, height, shown] = parts[..] else { return None };
        let p = Place { x: x.parse().ok()?, y: y.parse().ok()?, width: width.parse().ok()?, height: height.parse().ok()?, maximized: shown == "maximized" };
        p.sound().then_some(p)
    }

    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        let tmp = file.with_extension("tmp");
        std::fs::write(&tmp, format!("{} {} {} {} {}\n", self.x, self.y, self.width, self.height, if self.maximized { "maximized" } else { "normal" }))?;
        std::fs::rename(&tmp, file)
    }

    /// Numbers a window can have: a damaged file must not give others.
    fn sound(&self) -> bool {
        const FAR: i32 = 100_000;
        let size = |v: f32| v.is_finite() && (1.0..=FAR as f32).contains(&v);
        (-FAR..=FAR).contains(&self.x) && (-FAR..=FAR).contains(&self.y) && size(self.width) && size(self.height)
    }
}

/// (the whole screen, the part windows may take)
fn areas(m: HMONITOR) -> Option<(RECT, RECT)> {
    let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: the structure lives through the call.
    unsafe { GetMonitorInfoW(m, &mut i) }.as_bool().then_some((i.rcMonitor, i.rcWork))
}

/// The screens, the main one first.
fn screens() -> Vec<Screen> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, all: LPARAM) -> BOOL {
        // SAFETY: `all` is the vector given below, alive and used by nobody else during the enumeration.
        unsafe { (*(all.0 as *mut Vec<HMONITOR>)).push(m) };
        true.into()
    }
    let mut all: Vec<HMONITOR> = vec![];
    // SAFETY: the callback runs only during this call.
    let main = unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut all as isize));
        MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY)
    };
    all.sort_by_key(|m| *m != main);
    all.into_iter()
        .filter_map(|m| {
            let (_, w) = areas(m)?;
            let (mut dx, mut dy) = (96, 96);
            // SAFETY: the two numbers live through the call; left as they are when it fails.
            let _ = unsafe { GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) };
            Some(Screen { left: w.left, top: w.top, right: w.right, bottom: w.bottom, scale: dx.max(1) as f32 / 96.0 })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: Screen = Screen { left: 0, top: 0, right: 1920, bottom: 1032, scale: 1.0 };
    const LEFT: Screen = Screen { left: -2560, top: 0, right: 0, bottom: 1392, scale: 1.25 };
    const P: Place = Place { x: 300, y: 200, width: 960.0, height: 600.0, maximized: false };

    #[test]
    fn a_place_on_a_screen_stays_as_it_was() {
        for p in [P, Place { x: -2000, ..P }, Place { x: -8, y: 0, ..P }, Place { maximized: true, ..P }, Place { x: 1920 - 976 + 8, ..P }] {
            assert_eq!(p.on(&[MAIN, LEFT]), p);
        }
    }

    #[test]
    fn a_window_of_a_screen_that_is_gone_comes_whole_to_the_main_one() {
        let p = Place { x: -2000, y: 900, maximized: true, ..P }.on(&[MAIN]);
        assert!(p.x >= -8 && p.y >= 0 && p.y + 639 <= 1032 + 8, "{p:?}");
        assert_eq!((p.width, p.height, p.maximized), (960.0, 600.0, true));
    }

    #[test]
    fn a_window_larger_than_the_screen_is_made_smaller() {
        let small = Screen { right: 1280, bottom: 680, scale: 1.0, ..MAIN };
        let p = Place { width: 1900.0, height: 1000.0, ..P }.on(&[small]);
        assert_eq!((p.width, p.height), (1264.0, 641.0));
        assert!((-8..=8).contains(&p.x) && (0..=8).contains(&p.y), "{p:?}");
        assert_eq!(P.on(&[]), P, "no screen known: as it was");
    }

    #[test]
    fn a_file_reads_back_and_a_damaged_one_is_no_place() {
        let f = std::env::temp_dir().join(format!("window-place-{}.txt", std::process::id()));
        assert_eq!(Place::load(&f), None);
        for p in [P, Place { x: -2000, y: -3, width: 1013.6, height: 700.8, maximized: true }] {
            p.save(&f).unwrap();
            assert_eq!(Place::load(&f), Some(p));
        }
        for bad in ["", "1 2 3", "1 2 NaN 600 normal", "1 2 960 -5 normal", "99999999 2 960 600 normal", "a b c d e"] {
            std::fs::write(&f, bad).unwrap();
            assert_eq!(Place::load(&f), None, "{bad}");
        }
        let _ = std::fs::remove_file(&f);
    }

    #[test]
    fn there_is_a_main_screen() {
        let s = screens();
        assert!(s.first().is_some_and(|m| (m.left..m.right).contains(&0) || m.left > 0), "{s:?}");
    }
}
