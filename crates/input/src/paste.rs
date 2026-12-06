//! Pastes text at the cursor: puts it on the clipboard (kept out of the clipboard history), sends Ctrl+V once the user
//! has let go of Ctrl / Alt / Shift / Win (a keyboard trigger such as Ctrl+Alt+D ends on D's release; a still-held Alt
//! would make it Ctrl+Alt+V), then puts back what the clipboard held before, every format that is plain memory
//! (text, files, pictures as DIB / PNG, rich text; not GDI handles such as CF_BITMAP, which Windows rebuilds from DIB).

use std::time::Duration;

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE};
use windows::core::{PCWSTR, w};

/// dwExtraInfo of the keys we inject, so a check can tell them from anything else.
pub const PASTE_MARK: usize = 0x7470_7470;
const CF_UNICODETEXT: u32 = 13;
const MODIFIERS: [i32; 5] = [0x10, 0x11, 0x12, 0x5B, 0x5C];
const MAX_SAVED: usize = 256 << 20; // clipboard contents larger than this are not saved (and so not put back)

/// One clipboard format's bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    pub format: u32,
    pub data: Vec<u8>,
}

/// Whether Ctrl / Alt / Shift / Win is held right now.
pub fn modifier_held() -> bool {
    // SAFETY: plain query.
    MODIFIERS.iter().any(|&vk| unsafe { GetAsyncKeyState(vk) } as u16 & 0x8000 != 0)
}

pub fn paste(text: &str) -> Result<(), String> {
    paste_with(text, &modifier_held)
}

/// `held`: whether a modifier is still down (checks pass a fake).
pub fn paste_with(text: &str, held: &dyn Fn() -> bool) -> Result<(), String> {
    let old = snapshot().unwrap_or_default(); // an unreadable clipboard is not a reason to lose the text
    put(&[text_item(text)], true)?;
    std::thread::sleep(Duration::from_millis(30));
    while held() {
        std::thread::sleep(Duration::from_millis(10));
    }
    let sent = send_ctrl_v();
    std::thread::sleep(Duration::from_millis(250)); // let the target read the clipboard before it is restored
    if !old.is_empty() {
        put(&old, true)?;
    }
    sent
}

/// What the clipboard holds now, every format that is plain memory.
pub fn snapshot() -> Result<Vec<Saved>, String> {
    let _open = Open::new()?;
    let mut out = vec![];
    let mut total = 0usize;
    let mut f = 0;
    loop {
        // SAFETY: the clipboard is open.
        f = unsafe { EnumClipboardFormats(f) };
        if f == 0 {
            break;
        }
        if !is_memory_format(f) {
            continue;
        }
        // SAFETY: the clipboard is open; a memory format's handle is an HGLOBAL owned by the clipboard.
        let Ok(h) = (unsafe { GetClipboardData(f) }) else { continue };
        let g = HGLOBAL(h.0);
        let n = unsafe { GlobalSize(g) };
        if n == 0 || total + n > MAX_SAVED {
            continue;
        }
        let p = unsafe { GlobalLock(g) } as *const u8;
        if p.is_null() {
            continue;
        }
        // SAFETY: locked, n bytes long.
        let data = unsafe { std::slice::from_raw_parts(p, n) }.to_vec();
        let _ = unsafe { GlobalUnlock(g) };
        total += n;
        out.push(Saved { format: f, data });
    }
    Ok(out)
}

/// Formats whose data is plain movable memory (not GDI objects, metafile handles or owner-drawn ones).
fn is_memory_format(f: u32) -> bool {
    const CF_BITMAP: u32 = 2;
    const CF_METAFILEPICT: u32 = 3;
    const CF_PALETTE: u32 = 9;
    const CF_ENHMETAFILE: u32 = 14;
    !matches!(f, CF_BITMAP | CF_METAFILEPICT | CF_PALETTE | CF_ENHMETAFILE) && !(0x80..=0x8E).contains(&f) && !(0x200..=0x3FF).contains(&f)
}

/// Puts `items` on the clipboard, replacing what it holds. `private`: kept out of the clipboard history and cloud.
pub fn put(items: &[Saved], private: bool) -> Result<(), String> {
    let mut all: Vec<Saved> = items.to_vec();
    if private {
        let zero = 0u32.to_le_bytes().to_vec();
        all.push(Saved { format: register(w!("ExcludeClipboardContentFromMonitorProcessing")), data: vec![0] });
        all.push(Saved { format: register(w!("CanIncludeInClipboardHistory")), data: zero.clone() });
        all.push(Saved { format: register(w!("CanUploadToCloudClipboard")), data: zero });
    }
    let _open = Open::new()?;
    // SAFETY: the clipboard is open and owned by our window.
    unsafe { EmptyClipboard() }.map_err(|e| format!("EmptyClipboard: {e}"))?;
    for it in &all {
        if it.format == 0 {
            continue;
        }
        // SAFETY: a fresh movable block, filled and handed to the clipboard (which then owns it).
        unsafe {
            let g = GlobalAlloc(GMEM_MOVEABLE, it.data.len().max(1)).map_err(|e| format!("GlobalAlloc: {e}"))?;
            let p = GlobalLock(g) as *mut u8;
            if p.is_null() {
                let _ = GlobalFree(Some(g));
                return Err("GlobalLock failed".into());
            }
            std::ptr::copy_nonoverlapping(it.data.as_ptr(), p, it.data.len());
            let _ = GlobalUnlock(g);
            if SetClipboardData(it.format, Some(HANDLE(g.0))).is_err() {
                let _ = GlobalFree(Some(g));
                return Err(format!("SetClipboardData (format {})", it.format));
            }
        }
    }
    Ok(())
}

/// Line breaks as Windows programs expect them on the clipboard (\r\n).
pub fn text_item(text: &str) -> Saved {
    let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
    let data = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    Saved { format: CF_UNICODETEXT, data }
}

/// The clipboard's text, if it holds any.
pub fn read_text() -> Result<Option<String>, String> {
    Ok(snapshot()?.into_iter().find(|s| s.format == CF_UNICODETEXT).map(|s| {
        let w: Vec<u16> = s.data.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|&c| c != 0).collect();
        String::from_utf16_lossy(&w)
    }))
}

fn send_ctrl_v() -> Result<(), String> {
    let key = |vk: u16, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, time: 0, dwExtraInfo: PASTE_MARK },
        },
    };
    let seq = [key(0x11, false), key(0x56, false), key(0x56, true), key(0x11, true)];
    // SAFETY: a valid INPUT array.
    let sent = unsafe { SendInput(&seq, size_of::<INPUT>() as i32) };
    if sent as usize != seq.len() { Err(format!("SendInput sent {sent} of {} key events", seq.len())) } else { Ok(()) }
}

/// The clipboard opened by a message-only window of ours (a null owner makes SetClipboardData fail), closed on drop.
struct Open {
    hwnd: HWND,
}

impl Open {
    fn new() -> Result<Open, String> {
        // SAFETY: a message-only STATIC window on this thread, destroyed in drop.
        let hwnd = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), PCWSTR::null(), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None) }
            .map_err(|e| format!("clipboard window: {e}"))?;
        // another program may hold the clipboard for a moment
        for _ in 0..50 {
            // SAFETY: our window.
            if unsafe { OpenClipboard(Some(hwnd)) }.is_ok() {
                return Ok(Open { hwnd });
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        // SAFETY: our window.
        let _ = unsafe { DestroyWindow(hwnd) };
        Err("the clipboard is busy (another program holds it)".into())
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: opened in new().
        unsafe {
            let _ = CloseClipboard();
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// The id of a named clipboard format.
pub fn register_name(name: &str) -> u32 {
    let w: Vec<u16> = name.encode_utf16().chain([0]).collect();
    register(PCWSTR(w.as_ptr()))
}

fn register(name: PCWSTR) -> u32 {
    // SAFETY: a static name.
    unsafe { RegisterClipboardFormatW(name) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_breaks_go_to_the_clipboard_as_crlf() {
        let text = |s: &str| {
            let d = text_item(s).data;
            String::from_utf16(&d.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()).unwrap()
        };
        assert_eq!(text("а\n\nб\r\nв"), "а\r\n\r\nб\r\nв\0");
        assert_eq!(text("без"), "без\0");
    }

    #[test]
    fn only_memory_formats_are_saved() {
        assert!(is_memory_format(13)); // CF_UNICODETEXT
        assert!(is_memory_format(8)); // CF_DIB
        assert!(is_memory_format(0xC0FF)); // registered (PNG, HTML, ...)
        for f in [2, 3, 9, 14, 0x80, 0x82, 0x200, 0x300] {
            assert!(!is_memory_format(f), "{f}");
        }
    }

    #[test]
    fn text_item_is_utf16_with_nul() {
        assert_eq!(text_item("Аб").data, vec![0x10, 0x04, 0x31, 0x04, 0, 0]);
    }
}
