//! What Windows says to an open window and winit passes nothing on about: its accent colour changed (Slint reads it when
//! a window is made and when the theme turns light or dark), and a setting of it changed, any one: winit then gives the
//! frame the theme of Windows again, so it gets the one of the look back.

use slint::Color;
use slint::private_unstable_api::ensure_context;
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::winit::window::Window;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{WM_DWMCOLORIZATIONCOLORCHANGED, WM_NCDESTROY, WM_SETTINGCHANGE};

const ID: usize = 0x4d6f_766f;

/// Follows the colour until the window is destroyed. Setting it once recolours every open window.
pub(crate) fn follow(w: &Window) {
    if let Ok(RawWindowHandle::Win32(h)) = w.window_handle().map(|h| h.as_raw()) {
        // SAFETY: a live window of this thread; `proc` takes itself off when it is destroyed.
        let _ = unsafe { SetWindowSubclass(HWND(h.hwnd.get() as *mut _), Some(proc), ID, 0) };
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, _: usize) -> LRESULT {
    match msg {
        WM_DWMCOLORIZATIONCOLORCHANGED => {
            // 0xAARRGGBB; the alpha is the glass's, and Slint takes a clear colour for none
            let c = Color::from_argb_encoded(wp.0 as u32 | 0xFF00_0000);
            // later: the message may come while Slint is in the middle of something
            let _ = slint::invoke_from_event_loop(move || {
                if let Ok(ctx) = ensure_context() {
                    ctx.set_accent_color(c);
                }
            });
        }
        WM_SETTINGCHANGE => {
            // SAFETY: the message as it came; winit answers it here.
            let done = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
            crate::look::frame_again(hwnd);
            return done;
        }
        // SAFETY: the same window, procedure and id as in `follow`.
        WM_NCDESTROY => drop(unsafe { RemoveWindowSubclass(hwnd, Some(proc), ID) }),
        _ => {}
    }
    // SAFETY: the message as it came.
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}
