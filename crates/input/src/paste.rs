//! Pastes text at the cursor: offers it on the clipboard (kept out of the clipboard history), sends Ctrl+V once the user
//! has let go of Ctrl / Alt / Shift / Win (a keyboard trigger such as Ctrl+Alt+D ends on D's release; a still-held Alt
//! would make it Ctrl+Alt+V), and once the target has read it puts back what the clipboard held before, every format
//! that is plain memory (text, files, pictures as DIB / PNG, rich text; not GDI handles such as CF_BITMAP, which Windows
//! rebuilds from DIB).
//!
//! The text is offered by delayed rendering: Windows asks our window for it when a program reads it, which tells that
//! the target got it. The target is the program with the foreground when the paste starts; other programs read the
//! clipboard too (clipboard managers and remote-desktop clipboard sync on every change, racing the target) and get
//! nothing: rendered for them, the text would sit on the clipboard and the target's own read go unseen. A read by
//! the target itself before Ctrl+V (many programs look at the clipboard when activated) has the text offered afresh. A target that never reads it (a program run as administrator ignores our keys, no text field has
//! the focus) leaves the text on the clipboard, for the user to paste by hand.

use std::cell::{Cell, RefCell};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, GlobalFree, HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardOwner, GetOpenClipboardWindow, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClassNameW, GetForegroundWindow, GetWindowThreadProcessId, HWND_MESSAGE, MSG, PM_REMOVE,
    PeekMessageW, RegisterClassW, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_DESTROYCLIPBOARD, WM_RENDERALLFORMATS, WM_RENDERFORMAT, WNDCLASSW,
};
use windows::core::{PCWSTR, PWSTR, w};

/// How long the target has to read the text after Ctrl+V; a slower one finds it on the clipboard.
pub const READ_WAIT: Duration = Duration::from_millis(1500);
/// After the target read the text, before the old clipboard goes back (a program may read more than one format).
const AFTER_READ: Duration = Duration::from_millis(200);
/// For checks, whose target is this process: the process whose read counts (0: the one with the foreground).
pub static TARGET_PROCESS: AtomicU32 = AtomicU32::new(0);

/// How a paste ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pasted {
    /// the target read the text; what the clipboard held before is back
    Done,
    /// nothing read the text, or the keys could not be sent: it stays on the clipboard
    OnClipboard,
}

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

pub fn paste(text: &str) -> Result<Pasted, String> {
    paste_with(text, &modifier_held, READ_WAIT)
}

/// `held`: whether a modifier is still down; `wait`: how long the target has to read the text (checks pass their own).
/// An error means the text could not even be put on the clipboard (another program holds it).
pub fn paste_with(text: &str, held: &dyn Fn() -> bool, wait: Duration) -> Result<Pasted, String> {
    TRACE.with(|t| t.borrow_mut().clear());
    START.with(|s| s.set(Some(Instant::now())));
    let r = paste_traced(text, held, wait);
    note(match &r {
        Ok(Pasted::Done) => "pasted".to_string(),
        Ok(Pasted::OnClipboard) => "left on the clipboard".to_string(),
        Err(e) => format!("failed: {e}"),
    });
    let (fg, _) = foreground();
    note(format!("foreground now: {fg}"));
    START.with(|s| s.set(None));
    r
}

fn paste_traced(text: &str, held: &dyn Fn() -> bool, wait: Duration) -> Result<Pasted, String> {
    let old = snapshot().unwrap_or_default(); // an unreadable clipboard is not a reason to lose the text
    let target = target_process();
    let (fg, _) = foreground();
    note(format!("target {} ({target}), foreground {fg}", process_name(target)));
    let owner = Owner::new(text_item(text), target)?;
    owner.offer()?;
    note("offered");
    owner.pump_for(Duration::from_millis(30));
    let mut waited = false;
    while held() {
        waited = true;
        owner.pump_for(Duration::from_millis(10));
    }
    if waited {
        note("modifiers released");
    }
    // a read before this point is not the target's (a clipboard monitor, or a program that looks at the clipboard
    // when it is clicked or activated): the text it rendered would sit on the clipboard and the target's own read go
    // unseen, so it is offered afresh
    if RENDER.with(|r| r.borrow().early) {
        owner.offer()?;
        note("offered again after an early read");
    }
    RENDER.with(|r| r.borrow_mut().keys_sent = true);
    if let Err(e) = send_ctrl_v() {
        note(format!("Ctrl+V not sent: {e}"));
        owner.render_now();
        return Ok(Pasted::OnClipboard);
    }
    note("Ctrl+V sent");
    let deadline = Instant::now() + wait;
    while Instant::now() < deadline && !owner.read() && !owner.lost() {
        owner.pump_for(Duration::from_millis(5));
    }
    if !owner.read() {
        if owner.lost() {
            // another program put something on the clipboard meanwhile: that stays
            return Err("another program replaced the clipboard".into());
        }
        note(format!("not read in {} ms", wait.as_millis()));
        owner.render_now();
        return Ok(Pasted::OnClipboard);
    }
    owner.pump_for(AFTER_READ);
    // what was copied after the paste is the user's: only our own text is replaced
    if !old.is_empty() && owner.owns() {
        put(&old, true)?;
    }
    Ok(Pasted::Done)
}

thread_local! {
    static TRACE: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static START: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// What happened during the last paste on this thread, one line per event with the milliseconds since it began:
/// which programs read or took the clipboard and when. Holds no text. For the log of failed pastes.
pub fn last_trace() -> Vec<String> {
    TRACE.with(|t| t.borrow().clone())
}

fn note(line: impl Into<String>) {
    let Some(start) = START.with(Cell::get) else { return };
    let ms = start.elapsed().as_millis();
    TRACE.with(|t| t.borrow_mut().push(format!("+{ms} ms {}", line.into())));
}

/// The foreground window as "exe [window class]", and its process.
fn foreground() -> (String, u32) {
    // SAFETY: plain queries.
    let w = unsafe { GetForegroundWindow() };
    if w.is_invalid() {
        return ("none".into(), 0);
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(w, Some(&mut pid)) };
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(w, &mut buf) };
    let class = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
    (format!("{} ({pid}) [{class}]", process_name(pid)), pid)
}

/// The file name of a process's exe, or "?" when it cannot be opened (a program run as administrator).
fn process_name(pid: u32) -> String {
    if pid == 0 {
        return "?".into();
    }
    // SAFETY: a handle opened and closed here; the buffer is ours.
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return "?".into() };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        if !ok {
            return "?".into();
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        path.rsplit('\\').next().unwrap_or(&path).to_string()
    }
}

/// What our clipboard window hands out when asked (one paste at a time per thread).
#[derive(Default)]
struct Render {
    text: Option<Saved>,
    keys_sent: bool,
    /// the process Ctrl+V goes to
    target: u32,
    /// read by the target before Ctrl+V: rendered, so it is offered afresh before the keys
    early: bool,
    /// read by the target after Ctrl+V was sent
    read: bool,
    /// another program took the clipboard
    lost: bool,
}

thread_local! {
    static RENDER: RefCell<Render> = RefCell::default();
}

unsafe extern "system" fn owner_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        // the clipboard is open by the program reading it: only the data is set
        WM_RENDERFORMAT if w.0 as u32 == CF_UNICODETEXT => {
            RENDER.with(|r| {
                let mut r = r.borrow_mut();
                // a reader that opened the clipboard with no window cannot be told apart: taken for the target
                let reader = reader_process();
                let by_target = reader.is_none_or(|p| p == r.target);
                let who = reader.map_or("a program without a window".to_string(), |p| format!("{} ({p})", process_name(p)));
                let when = if r.keys_sent { "after Ctrl+V" } else { "before Ctrl+V" };
                note(format!("read by {who}, {}, {when}", if by_target { "taken as the target" } else { "not the target, given nothing" }));
                if by_target
                    && let Some(t) = r.text.clone()
                    && set_data(&t).is_ok()
                {
                    if r.keys_sent {
                        r.read = true;
                    } else {
                        r.early = true;
                    }
                }
            });
            LRESULT(0)
        }
        // our window goes away with the text not rendered yet: it stays on the clipboard
        WM_RENDERALLFORMATS => {
            // SAFETY: our window; the clipboard is closed again below.
            unsafe {
                if OpenClipboard(Some(hwnd)).is_ok() {
                    if GetClipboardOwner().is_ok_and(|o| o == hwnd)
                        && let Some(t) = RENDER.with(|r| r.borrow().text.clone())
                    {
                        let _ = set_data(&t);
                    }
                    let _ = CloseClipboard();
                }
            }
            LRESULT(0)
        }
        WM_DESTROYCLIPBOARD => {
            let who = reader_process().map_or("a program without a window".to_string(), |p| format!("{} ({p})", process_name(p)));
            note(format!("clipboard emptied by {who}"));
            RENDER.with(|r| r.borrow_mut().lost = true);
            LRESULT(0)
        }
        // SAFETY: the default handling of our own window.
        _ => unsafe { DefWindowProcW(hwnd, msg, w, l) },
    }
}

/// A message-only window that owns the clipboard while the text is offered; destroyed on drop.
struct Owner {
    hwnd: HWND,
}

impl Owner {
    fn new(text: Saved, target: u32) -> Result<Owner, String> {
        static CLASS: OnceLock<bool> = OnceLock::new();
        let class = w!("MovoPasteOwner");
        CLASS.get_or_init(|| {
            // SAFETY: a class with a static name and our window procedure.
            unsafe {
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(owner_proc),
                    hInstance: GetModuleHandleW(None).map(Into::into).unwrap_or_default(),
                    lpszClassName: class,
                    ..Default::default()
                };
                RegisterClassW(&wc) != 0
            }
        });
        RENDER.with(|r| *r.borrow_mut() = Render { text: Some(text), target, ..Render::default() });
        // SAFETY: a message-only window of the class above, destroyed in drop.
        let hwnd = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), class, PCWSTR::null(), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None) }
            .map_err(|e| format!("clipboard window: {e}"))?;
        Ok(Owner { hwnd })
    }

    /// Empties the clipboard and offers the text, to be rendered when read.
    fn offer(&self) -> Result<(), String> {
        let _open = Open::with(self.hwnd, 200)?;
        // SAFETY: the clipboard is open by our window, which becomes its owner.
        unsafe {
            EmptyClipboard().map_err(|e| format!("EmptyClipboard: {e}"))?;
            for it in private_marks() {
                set_data(&it)?;
            }
            // a null handle offers the format; it returns null on success too
            let _ = SetClipboardData(CF_UNICODETEXT, None);
            IsClipboardFormatAvailable(CF_UNICODETEXT).map_err(|e| format!("SetClipboardData (delayed): {e}"))?;
        }
        RENDER.with(|r| r.borrow_mut().lost = false); // EmptyClipboard told the earlier owner, maybe us
        Ok(())
    }

    /// Handles messages (render requests) for `d`.
    fn pump_for(&self, d: Duration) {
        let until = Instant::now() + d;
        loop {
            let mut msg = MSG::default();
            // SAFETY: plain message pumping of this thread.
            while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe { DispatchMessageW(&msg) };
            }
            if Instant::now() >= until {
                return;
            }
            std::thread::sleep(Duration::from_millis(2).min(until - Instant::now()));
        }
    }

    fn read(&self) -> bool {
        RENDER.with(|r| r.borrow().read)
    }

    fn lost(&self) -> bool {
        RENDER.with(|r| r.borrow().lost)
    }

    fn owns(&self) -> bool {
        // SAFETY: plain query.
        unsafe { GetClipboardOwner() }.is_ok_and(|o| o == self.hwnd)
    }

    /// Puts the text itself on the clipboard (no longer offered), so it stays there after our window is gone.
    fn render_now(&self) {
        if let Ok(_open) = Open::with(self.hwnd, 200)
            && self.owns()
            && let Some(t) = RENDER.with(|r| r.borrow().text.clone())
        {
            let _ = set_data(&t);
        }
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        // SAFETY: created in new(); an offered text not rendered yet is rendered on WM_RENDERALLFORMATS.
        let _ = unsafe { DestroyWindow(self.hwnd) };
        RENDER.with(|r| *r.borrow_mut() = Render::default());
    }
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
        all.extend(private_marks());
    }
    let _open = Open::new()?;
    // SAFETY: the clipboard is open and owned by our window.
    unsafe { EmptyClipboard() }.map_err(|e| format!("EmptyClipboard: {e}"))?;
    for it in &all {
        set_data(it)?;
    }
    Ok(())
}

/// Formats that keep the clipboard's contents out of the clipboard history, the cloud and clipboard monitors.
fn private_marks() -> [Saved; 3] {
    let zero = 0u32.to_le_bytes().to_vec();
    [
        Saved { format: register(w!("ExcludeClipboardContentFromMonitorProcessing")), data: vec![0] },
        Saved { format: register(w!("CanIncludeInClipboardHistory")), data: zero.clone() },
        Saved { format: register(w!("CanUploadToCloudClipboard")), data: zero },
    ]
}

/// Hands one format's bytes to the clipboard, which must be open (or being read, for a delayed format).
fn set_data(it: &Saved) -> Result<(), String> {
    if it.format == 0 {
        return Ok(());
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

/// The process whose window has the foreground (where Ctrl+V goes), or the one a check set.
fn target_process() -> u32 {
    match TARGET_PROCESS.load(Ordering::SeqCst) {
        0 => {
            let mut pid = 0;
            // SAFETY: plain queries.
            unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid)) };
            pid
        }
        p => p,
    }
}

/// The process that has the clipboard open now (asked during its read), if it opened it with a window.
fn reader_process() -> Option<u32> {
    // SAFETY: plain queries.
    let w = unsafe { GetOpenClipboardWindow() }.ok()?;
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(w, Some(&mut pid)) };
    (pid != 0).then_some(pid)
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
    /// a window made for this, destroyed on drop
    own: Option<HWND>,
}

impl Open {
    fn new() -> Result<Open, String> {
        // SAFETY: a message-only STATIC window on this thread, destroyed in drop.
        let hwnd = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), PCWSTR::null(), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None) }
            .map_err(|e| format!("clipboard window: {e}"))?;
        match Open::with(hwnd, 50) {
            Ok(mut o) => {
                o.own = Some(hwnd);
                Ok(o)
            }
            Err(e) => {
                // SAFETY: our window.
                let _ = unsafe { DestroyWindow(hwnd) };
                Err(e)
            }
        }
    }

    /// Opened by `hwnd`, which the caller keeps; tried `tries` times 10 ms apart.
    fn with(hwnd: HWND, tries: u32) -> Result<Open, String> {
        // another program may hold the clipboard for a moment
        for _ in 0..tries {
            // SAFETY: a window of ours.
            if unsafe { OpenClipboard(Some(hwnd)) }.is_ok() {
                return Ok(Open { own: None });
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Err("the clipboard is busy (another program holds it)".into())
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: opened in new() / with().
        unsafe {
            let _ = CloseClipboard();
            if let Some(h) = self.own {
                let _ = DestroyWindow(h);
            }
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
