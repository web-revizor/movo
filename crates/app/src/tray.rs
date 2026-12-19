//! Notification-area icon with a menu, on its own thread. Comes back after Explorer restarts (TaskbarCreated) and is
//! removed when the `Tray` is dropped. A menu choice arrives as WM_COMMAND with its line's id + 1 (checks post the
//! same message to "click" it); a left click on the icon chooses the main line, a right click shows the menu; WM_CLOSE from another program arrives as the choice `CLOSED`.

use std::cell::RefCell;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_NONE, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIN_BALLOONUSERCLICK, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW,
    GetCursorPos, GetMessageW, GetSystemMetrics, HICON, LR_DEFAULTCOLOR, MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SM_CXSMICON, SM_CYSMICON, SetForegroundWindow, SetMenuDefaultItem, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_APP, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW,
};
use windows::core::{PCWSTR, w};

const CALLBACK: u32 = WM_APP + 1;
const UPDATE: u32 = WM_APP + 2;
/// The choice that comes when another program asks ours to close (WM_CLOSE to the tray window).
pub const CLOSED: usize = usize::MAX;
/// The `Tray` is dropped: remove the icon and end the thread.
const REMOVE: u32 = WM_APP + 3;
/// Show the pending notice.
const NOTICE: u32 = WM_APP + 4;
const IDLE_ICO: &[u8] = include_bytes!("../icons/idle.ico");
const RECORDING_ICO: &[u8] = include_bytes!("../icons/recording.ico");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Idle,
    Recording,
}

/// One menu line as it shows now.
#[derive(Default)]
pub struct Item {
    /// what the choice reports: the same for a line wherever it shows in the menu
    pub id: usize,
    pub label: String,
    pub checked: bool,
    /// shown grey, not choosable
    pub disabled: bool,
    /// bold, and what a left click on the icon chooses
    pub main: bool,
    /// a rule above it
    pub gap: bool,
}

type Items = Box<dyn Fn() -> Vec<Item> + Send>;
type Choice = Box<dyn Fn(usize) + Send>;

struct Look {
    icon: Icon,
    tip: String,
    /// title and text of a notice waiting to be shown
    notice: Option<(String, String)>,
    /// what a click on the last notice chooses
    click: Option<usize>,
}

struct State {
    items: Items,
    choice: Choice,
    look: Arc<Mutex<Look>>,
    icons: [HICON; 2],
    taskbar_created: u32,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

pub struct Tray {
    hwnd: isize,
    look: Arc<Mutex<Look>>,
    thread: Option<JoinHandle<()>>,
}

impl Tray {
    /// `items` is asked for the menu each time it opens; `choice` gets the chosen line's id (on the tray thread).
    pub fn start(icon: Icon, tip: &str, items: Items, choice: Choice) -> Result<Tray, String> {
        let look = Arc::new(Mutex::new(Look { icon, tip: tip.into(), notice: None, click: None }));
        let l = look.clone();
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("tray".into())
            .spawn(move || run(State { items, choice, look: l, icons: [HICON::default(); 2], taskbar_created: 0 }, tx))
            .map_err(|e| e.to_string())?;
        let hwnd = rx.recv().map_err(|_| "tray thread ended".to_string())??;
        Ok(Tray { hwnd, look, thread: Some(thread) })
    }

    /// New icon and tooltip; any thread.
    pub fn set(&self, icon: Icon, tip: &str) {
        if let Ok(mut g) = self.look.lock() {
            g.icon = icon;
            g.tip = tip.into();
        }
        // SAFETY: posting to our window; fails harmlessly if it is gone.
        let _ = unsafe { PostMessageW(Some(HWND(self.hwnd as _)), UPDATE, WPARAM(0), LPARAM(0)) };
    }

    /// A pop-up notice next to the icon (Windows may hold it back, e.g. in focus assist); any thread.
    pub fn notice(&self, title: &str, text: &str) {
        self.notice_click(title, text, None);
    }

    /// A notice whose click reports `click` like a menu line.
    pub fn notice_click(&self, title: &str, text: &str, click: Option<usize>) {
        if let Ok(mut g) = self.look.lock() {
            g.notice = Some((title.into(), text.into()));
            g.click = click;
        }
        // SAFETY: as in set().
        let _ = unsafe { PostMessageW(Some(HWND(self.hwnd as _)), NOTICE, WPARAM(0), LPARAM(0)) };
    }

    #[cfg(test)]
    fn hwnd(&self) -> HWND {
        HWND(self.hwnd as _)
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // SAFETY: as in set().
        let _ = unsafe { PostMessageW(Some(HWND(self.hwnd as _)), REMOVE, WPARAM(0), LPARAM(0)) };
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(state: State, ready: mpsc::Sender<Result<isize, String>>) {
    let made = (|| -> Result<HWND, String> {
        // SAFETY: a plain hidden window owned by this thread.
        unsafe {
            let inst = GetModuleHandleW(None).map_err(|e| e.to_string())?;
            let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst.into(), lpszClassName: w!("movo-tray"), ..Default::default() };
            RegisterClassW(&wc); // already registered by an earlier Tray of this process: fine
            CreateWindowExW(WINDOW_EX_STYLE(0), w!("movo-tray"), w!("Movo"), WINDOW_STYLE(0), 0, 0, 0, 0, None, None, Some(inst.into()), None)
                .map_err(|e| format!("tray window: {e}"))
        }
    })();
    let hwnd = match made {
        Ok(h) => h,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    let (cx, cy) = small_icon_size();
    let icons = [load_icon(IDLE_ICO, cx, cy), load_icon(RECORDING_ICO, cx, cy)];
    // SAFETY: a static name.
    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    STATE.with(|s| *s.borrow_mut() = Some(State { icons, taskbar_created, ..state }));
    if !notify(hwnd, NIM_ADD) {
        // Explorer not running yet (early in a logon): TaskbarCreated adds it later
    }
    let _ = ready.send(Ok(hwnd.0 as isize));
    let mut msg = MSG::default();
    // SAFETY: this thread's message loop.
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().take() {
            for i in st.icons {
                // SAFETY: icons we made.
                let _ = unsafe { DestroyIcon(i) };
            }
        }
    });
}

fn small_icon_size() -> (i32, i32) {
    // SAFETY: plain queries.
    unsafe { (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON)) }
}

/// The icon image of the .ico file closest to `cx` x `cy`.
fn load_icon(ico: &[u8], cx: i32, cy: i32) -> HICON {
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    let mut best: Option<(i32, &[u8])> = None;
    for i in 0..count {
        let e = &ico[6 + i * 16..6 + i * 16 + 16];
        let w = if e[0] == 0 { 256 } else { e[0] as i32 };
        let size = u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize;
        let at = u32::from_le_bytes([e[12], e[13], e[14], e[15]]) as usize;
        let Some(data) = ico.get(at..at + size) else { continue };
        // prefer the smallest image not below the wanted size, else the largest
        let score = if w >= cx { w - cx } else { 1000 + cx - w };
        if best.is_none_or(|(s, _)| score < s) {
            best = Some((score, data));
        }
    }
    let Some((_, data)) = best else { return HICON::default() };
    // SAFETY: one image of an .ico file (a resource-format icon image).
    unsafe { CreateIconFromResourceEx(data, true, 0x0003_0000, cx, cy, LR_DEFAULTCOLOR) }.unwrap_or_default()
}

fn data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut d = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: 1, uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP, uCallbackMessage: CALLBACK, ..Default::default() };
    STATE.with(|s| {
        if let Some(st) = s.borrow().as_ref()
            && let Ok(look) = st.look.lock()
        {
            d.hIcon = st.icons[(look.icon == Icon::Recording) as usize];
            for (dst, c) in d.szTip.iter_mut().zip(look.tip.encode_utf16().take(127)) {
                *dst = c;
            }
        }
    });
    d
}

fn show_notice(hwnd: HWND) {
    let Some((title, text)) = STATE.with(|s| s.borrow().as_ref().and_then(|st| st.look.lock().ok().and_then(|mut l| l.notice.take()))) else { return };
    let mut d = data(hwnd);
    d.uFlags = NIF_INFO;
    // no icon of its own: Windows heads the notice with the program's name and icon, while Windows 11 dropped one
    // with its own large icon (NIIF_USER | NIIF_LARGE_ICON) without a word
    d.dwInfoFlags = NIIF_NONE;
    for (dst, c) in d.szInfoTitle.iter_mut().zip(title.encode_utf16().take(63)) {
        *dst = c;
    }
    for (dst, c) in d.szInfo.iter_mut().zip(text.encode_utf16().take(255)) {
        *dst = c;
    }
    // SAFETY: a filled NOTIFYICONDATAW for our window.
    let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
}

fn notify(hwnd: HWND, op: windows::Win32::UI::Shell::NOTIFY_ICON_MESSAGE) -> bool {
    let d = data(hwnd);
    // SAFETY: a filled NOTIFYICONDATAW for our window.
    unsafe { Shell_NotifyIconW(op, &d) }.as_bool()
}

fn menu(hwnd: HWND) {
    let items = STATE.with(|s| s.borrow().as_ref().map(|st| (st.items)())).unwrap_or_default();
    // SAFETY: a popup menu shown and destroyed here; the choice comes back as WM_COMMAND.
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        for it in &items {
            let label: Vec<u16> = it.label.encode_utf16().chain([0]).collect();
            let mut flags = if it.checked { MF_STRING | MF_CHECKED } else { MF_STRING };
            if it.disabled {
                flags |= MF_GRAYED;
            }
            if it.gap {
                let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
            }
            let _ = AppendMenuW(m, flags, it.id + 1, PCWSTR(label.as_ptr()));
            if it.main {
                let _ = SetMenuDefaultItem(m, it.id as u32 + 1, 0);
            }
        }
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd); // else the menu does not close on a click elsewhere
        let _ = TrackPopupMenu(m, TPM_RIGHTBUTTON, pt.x, pt.y, None, hwnd, None);
        let _ = DestroyMenu(m);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0)); // lets the menu close properly
    }
}

/// A left click: the main line, or the menu when there is none.
fn click(hwnd: HWND) {
    let main = STATE.with(|s| s.borrow().as_ref().and_then(|st| (st.items)().iter().find(|i| i.main).map(|i| i.id)));
    match main {
        Some(id) => {
            if !cfg!(test) {
                // the window it opens may come to the front only while we are in front; SAFETY: our window
                let _ = unsafe { SetForegroundWindow(hwnd) };
            }
            choose(id);
        }
        None => menu(hwnd),
    }
}

/// Runs the choice callback for `i`.
fn choose(i: usize) {
    // take the callback out while it runs (it may not re-enter the window procedure through STATE)
    let choice = STATE.with(|s| s.borrow_mut().as_mut().map(|st| std::mem::replace(&mut st.choice, Box::new(|_| {}))));
    if let Some(c) = choice {
        c(i);
        STATE.with(|s| {
            if let Some(st) = s.borrow_mut().as_mut() {
                st.choice = c;
            }
        });
    }
}

extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let taskbar_created = STATE.with(|s| s.borrow().as_ref().map_or(0, |st| st.taskbar_created));
    match msg {
        CALLBACK if lp.0 as u32 == WM_LBUTTONUP => {
            click(hwnd);
            LRESULT(0)
        }
        CALLBACK if lp.0 as u32 == WM_RBUTTONUP => {
            menu(hwnd);
            LRESULT(0)
        }
        CALLBACK if lp.0 as u32 == NIN_BALLOONUSERCLICK => {
            let click = STATE.with(|s| s.borrow().as_ref().and_then(|st| st.look.lock().ok().and_then(|mut l| l.click.take())));
            if let Some(i) = click {
                choose(i);
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = wp.0 & 0xFFFF;
            if id >= 1 {
                choose(id - 1);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            choose(CLOSED);
            LRESULT(0)
        }
        UPDATE => {
            notify(hwnd, NIM_MODIFY);
            LRESULT(0)
        }
        NOTICE => {
            show_notice(hwnd);
            LRESULT(0)
        }
        REMOVE => {
            notify(hwnd, NIM_DELETE);
            // SAFETY: our window.
            let _ = unsafe { DestroyWindow(hwnd) };
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: ends this thread's loop.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        m if m != 0 && m == taskbar_created => {
            // Explorer restarted (also sent on a DPI change while the icon exists): add it again
            notify(hwnd, NIM_DELETE);
            notify(hwnd, NIM_ADD);
            LRESULT(0)
        }
        // SAFETY: default handling.
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// Whether our icon is in the notification area now.
#[cfg(test)]
pub fn shown(hwnd: HWND) -> bool {
    use windows::Win32::UI::Shell::{NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect};
    let id = NOTIFYICONIDENTIFIER { cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32, hWnd: hwnd, uID: 1, ..Default::default() };
    // SAFETY: a filled identifier.
    unsafe { Shell_NotifyIconGetRect(&id) }.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn until(f: impl Fn() -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(2);
        while Instant::now() < end {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        f()
    }

    #[test]
    fn icon_shows_changes_comes_back_and_goes() {
        let chosen = Arc::new(Mutex::new(vec![]));
        let c = chosen.clone();
        let items: Items = Box::new(|| vec![Item { id: 0, label: "Один".into(), ..Default::default() }, Item { id: 1, label: "Два".into(), checked: true, disabled: true, ..Default::default() }]);
        let t = Tray::start(Icon::Idle, "test tip", items, Box::new(move |i| c.lock().unwrap().push(i))).unwrap();
        let h = t.hwnd();
        assert!(until(|| shown(h)), "icon shown");
        t.set(Icon::Recording, "запис");
        assert!(until(|| shown(h)));
        // Explorer restarting loses every icon: remove ours as it would, then send what the new Explorer sends
        let gone = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: h, uID: 1, ..Default::default() };
        assert!(unsafe { Shell_NotifyIconW(NIM_DELETE, &gone) }.as_bool());
        assert!(!shown(h));
        let tc = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        unsafe { PostMessageW(Some(h), tc, WPARAM(0), LPARAM(0)) }.unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert!(until(|| shown(h)), "icon back after TaskbarCreated");
        unsafe { PostMessageW(Some(h), WM_COMMAND, WPARAM(2), LPARAM(0)) }.unwrap();
        assert!(until(|| *chosen.lock().unwrap() == [1]), "menu line 2 chosen: {:?}", chosen.lock().unwrap());
        drop(t);
        assert!(!shown(h), "icon removed");
    }

    #[test]
    fn click_on_a_notice_chooses_what_it_was_shown_with() {
        let chosen = Arc::new(Mutex::new(vec![]));
        let c = chosen.clone();
        let t = Tray::start(Icon::Idle, "test tip", Box::new(Vec::new), Box::new(move |i| c.lock().unwrap().push(i))).unwrap();
        let h = t.hwnd();
        // set as notice_click does, without showing a notice on the user's screen
        t.look.lock().unwrap().click = Some(7);
        unsafe { PostMessageW(Some(h), CALLBACK, WPARAM(0), LPARAM(NIN_BALLOONUSERCLICK as isize)) }.unwrap();
        assert!(until(|| *chosen.lock().unwrap() == [7]), "{:?}", chosen.lock().unwrap());
        unsafe { PostMessageW(Some(h), CALLBACK, WPARAM(0), LPARAM(NIN_BALLOONUSERCLICK as isize)) }.unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(*chosen.lock().unwrap(), [7], "a notice without a click (or clicked once already) chooses nothing");
    }

    #[test]
    fn left_click_chooses_the_main_line() {
        let chosen = Arc::new(Mutex::new(vec![]));
        let c = chosen.clone();
        let items: Items = Box::new(|| vec![Item { id: 3, label: "Один".into(), ..Default::default() }, Item { id: 5, label: "Два".into(), main: true, ..Default::default() }]);
        let t = Tray::start(Icon::Idle, "test tip", items, Box::new(move |i| c.lock().unwrap().push(i))).unwrap();
        unsafe { PostMessageW(Some(t.hwnd()), CALLBACK, WPARAM(0), LPARAM(WM_LBUTTONUP as isize)) }.unwrap();
        assert!(until(|| *chosen.lock().unwrap() == [5]), "{:?}", chosen.lock().unwrap());
    }

    #[test]
    fn close_from_outside_asks_to_quit() {
        // WM_CLOSE from another program (taskkill without /F, an installer): the choice CLOSED comes, the icon stays
        // until the program drops the tray
        let chosen = Arc::new(Mutex::new(vec![]));
        let c = chosen.clone();
        let items: Items = Box::new(Vec::new);
        let t = Tray::start(Icon::Idle, "test tip", items, Box::new(move |i| c.lock().unwrap().push(i))).unwrap();
        let h = t.hwnd();
        assert!(until(|| shown(h)), "icon shown");
        unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
        assert!(until(|| *chosen.lock().unwrap() == [CLOSED]), "close asked: {:?}", chosen.lock().unwrap());
        assert!(shown(h), "icon kept until the tray is dropped");
        drop(t);
        assert!(!shown(h), "icon removed");
    }

    #[test]
    fn icons_load() {
        assert!(!load_icon(IDLE_ICO, 16, 16).is_invalid());
        assert!(!load_icon(RECORDING_ICO, 16, 16).is_invalid());
    }
}
