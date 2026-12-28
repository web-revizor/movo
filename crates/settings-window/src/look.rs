//! The look the program's windows wear: the brand's, always dark, or «as Windows» (the .slint side: ui/look.slint).

use std::cell::Cell;

use slint::private_unstable_api::ensure_context;
use slint::private_unstable_api::re_exports::ColorScheme;
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::winit::window::Window;
use slint::winit_030::WinitWindowAccessor;
use slint::ComponentHandle;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};

use crate::{SettingsWindow, Wear, WhatsNewWindow};

/// The places of `Form::look`, as `Wear.look` has them.
pub const BRAND: usize = 0;
pub const WINDOWS: usize = 1;

thread_local! {
    static LOOK: Cell<usize> = const { Cell::new(WINDOWS) };
    /// what the frames of the windows were last given: one look is on all of them
    static DARK_FRAME: Cell<bool> = const { Cell::new(false) };
}

/// The look of the windows opened from now on, and of «Що нового» at once. The settings window changes by itself, from
/// its own switch.
pub fn wear(look: usize) {
    LOOK.set(look);
    crate::whatsnew::on_open(|ui| ui.global::<Wear>().set_look(look as i32));
}

macro_rules! dress {
    ($name:ident, $window:ty) => {
        /// A new window: how it knows the theme of Windows, and its frame that goes with the look.
        pub(crate) fn $name(ui: &$window) {
            let g = ui.global::<Wear>();
            // read in a binding: it follows the theme by itself
            g.on_system_dark(|| ensure_context().is_ok_and(|c| c.color_scheme(None) == ColorScheme::Dark));
            let w = ui.as_weak();
            g.on_worn(move |dark| {
                if let Some(ui) = w.upgrade() {
                    ui.window().with_winit_window(|w: &Window| frame(w, dark));
                    crate::recoloured();
                }
            });
            g.set_look(LOOK.get() as i32);
            g.set_told(true);
        }
    };
}
dress!(settings, SettingsWindow);
dress!(whats_new, WhatsNewWindow);

/// The title bar dark or light.
pub(crate) fn frame(w: &Window, dark: bool) {
    DARK_FRAME.set(dark);
    if let Ok(RawWindowHandle::Win32(h)) = w.window_handle().map(|h| h.as_raw()) {
        frame_again(HWND(h.hwnd.get() as *mut _));
    }
}

/// The same for a window whose frame was changed past it.
pub(crate) fn frame_again(hwnd: HWND) {
    let on = windows::core::BOOL::from(DARK_FRAME.get());
    // SAFETY: a live window of this thread, and a value of the size told. Refused by an old Windows: the frame stays.
    let _ = unsafe { DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const on).cast(), size_of_val(&on) as u32) };
}
