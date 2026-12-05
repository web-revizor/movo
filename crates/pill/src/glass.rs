//! The pill's glass: Windows' own acrylic under the window (blurred live by the system, no screen reading of ours).
//! Set through the window's accent, the API Windows 10 and 11 use for it; the Windows 11 system backdrop was tried
//! too, but its grey layer looks solid over ordinary windows.

use windows::Win32::Foundation::HWND;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::core::{s, w};

const ACCENT_DISABLED: u32 = 0;
const ACCENT_ACRYLIC: u32 = 4;
/// WCA_ACCENT_POLICY
const ATTR_ACCENT: u32 = 19;
/// draw the gradient colour over the blur
const FLAG_GRADIENT: u32 = 2;

#[repr(C)]
struct AccentPolicy {
    state: u32,
    flags: u32,
    gradient: u32,
    animation: u32,
}

#[repr(C)]
struct CompositionData {
    attr: u32,
    data: *mut AccentPolicy,
    size: usize,
}

/// The accent's colour: `tint` (0xRRGGBB) with `alpha`, as 0xAABBGGRR.
pub fn gradient(tint: u32, alpha: u8) -> u32 {
    (alpha as u32) << 24 | (tint & 0xFF) << 16 | (tint & 0xFF00) | (tint >> 16 & 0xFF)
}

fn set_accent(hwnd: HWND, state: u32, gradient: u32) -> bool {
    // SAFETY: user32's SetWindowCompositionAttribute(HWND, *mut data) -> BOOL, present since Windows 10; the policy
    // outlives the call.
    unsafe {
        let Ok(user32) = LoadLibraryW(w!("user32.dll")) else { return false };
        let Some(f) = GetProcAddress(user32, s!("SetWindowCompositionAttribute")) else { return false };
        let f: extern "system" fn(HWND, *mut CompositionData) -> i32 = std::mem::transmute(f);
        let mut policy = AccentPolicy { state, flags: FLAG_GRADIENT, gradient, animation: 0 };
        let mut data = CompositionData { attr: ATTR_ACCENT, data: &mut policy, size: size_of::<AccentPolicy>() };
        f(hwnd, &mut data) != 0
    }
}

/// Acrylic under the window, `tint` (0xRRGGBB) laid over it with `alpha`. False if Windows refused: draw solid then.
pub fn acrylic(hwnd: HWND, tint: u32, alpha: u8) -> bool {
    set_accent(hwnd, ACCENT_ACRYLIC, gradient(tint, alpha))
}

/// No acrylic: the window draws its own background.
pub fn off(hwnd: HWND) {
    set_accent(hwnd, ACCENT_DISABLED, 0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gradient_is_abgr() {
        assert_eq!(gradient(0x1e1e22, 0x30), 0x30221e1e);
        assert_eq!(gradient(0xf4f4f6, 0x60), 0x60f6f4f4);
    }
}
