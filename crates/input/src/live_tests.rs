//! Checks on the real hooks, SendInput and clipboard. Injected events carry a mark; a catcher hook installed before
//! the hooks under test sees (and swallows) only marked events that got past them, so nothing reaches the focused
//! window and no focus is needed. They change the clipboard for a moment and put the user's contents back.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT,
    SendInput, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, KBDLLHOOKSTRUCT, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetWindowsHookExW,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_QUIT, WM_SYSKEYDOWN, WM_XBUTTONDOWN, WM_XBUTTONUP,
};

use crate::hooks::{Signal, TEST_MARK, listen};
use crate::paste::{self, PASTE_MARK, Pasted};
use crate::trigger::Trigger;

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    // the target of these checks is this process (its hook thread reads the clipboard on V), not the foreground window
    paste::TARGET_PROCESS.store(std::process::id(), Ordering::SeqCst);
    ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner())
}

/// (what, down): "key:<vk>" or "mouse:x1|x2", seen by the catcher.
type Seen = (String, bool);

static SEEN: Mutex<Vec<(Seen, Option<String>)>> = Mutex::new(Vec::new());
static READ_CLIPBOARD_ON_V: AtomicBool = AtomicBool::new(false);
/// A slow target: reads the clipboard this long after V goes down, into `LATE`.
static READ_LATE_MS: AtomicU64 = AtomicU64::new(0);
static LATE: Mutex<Option<String>> = Mutex::new(None);

unsafe extern "system" fn catch_key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: WH_KEYBOARD_LL hands a KBDLLHOOKSTRUCT.
    let k = unsafe { &*(l.0 as *const KBDLLHOOKSTRUCT) };
    if code == 0 && (k.dwExtraInfo == TEST_MARK || k.dwExtraInfo == PASTE_MARK) {
        let down = w.0 as u32 == WM_KEYDOWN || w.0 as u32 == WM_SYSKEYDOWN;
        let clip = (READ_CLIPBOARD_ON_V.load(Ordering::SeqCst) && down && k.vkCode == 0x56).then(|| paste::read_text().ok().flatten().unwrap_or_default());
        SEEN.lock().unwrap().push(((format!("key:{}", k.vkCode), down), clip));
        let late = READ_LATE_MS.load(Ordering::SeqCst);
        if late > 0 && down && k.vkCode == 0x56 {
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(late));
                *LATE.lock().unwrap() = paste::read_text().ok().flatten();
            });
        }
        return LRESULT(1);
    }
    unsafe { CallNextHookEx(None, code, w, l) }
}

unsafe extern "system" fn catch_mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: WH_MOUSE_LL hands an MSLLHOOKSTRUCT.
    let m = unsafe { &*(l.0 as *const MSLLHOOKSTRUCT) };
    let msg = w.0 as u32;
    if code == 0 && m.dwExtraInfo == TEST_MARK && (msg == WM_XBUTTONDOWN || msg == WM_XBUTTONUP) {
        SEEN.lock().unwrap().push(((format!("mouse:x{}", (m.mouseData >> 16) & 0xFFFF), msg == WM_XBUTTONDOWN), None));
        return LRESULT(1);
    }
    unsafe { CallNextHookEx(None, code, w, l) }
}

/// The catcher's thread; dropping it removes the hooks.
struct Catcher(u32, Option<std::thread::JoinHandle<()>>);

impl Catcher {
    fn start() -> Catcher {
        SEEN.lock().unwrap().clear();
        let (tx, rx) = mpsc::channel();
        let t = std::thread::spawn(move || unsafe {
            let mut msg = MSG::default();
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
            let k = SetWindowsHookExW(WH_KEYBOARD_LL, Some(catch_key), None, 0).unwrap();
            let m = SetWindowsHookExW(WH_MOUSE_LL, Some(catch_mouse), None, 0).unwrap();
            tx.send(GetCurrentThreadId()).unwrap();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {}
            let _ = UnhookWindowsHookEx(k);
            let _ = UnhookWindowsHookEx(m);
        });
        Catcher(rx.recv().unwrap(), Some(t))
    }

    fn take(&self) -> Vec<Seen> {
        std::thread::sleep(Duration::from_millis(150));
        SEEN.lock().unwrap().drain(..).map(|(s, _)| s).collect()
    }
}

impl Drop for Catcher {
    fn drop(&mut self) {
        unsafe {
            let _ = PostThreadMessageW(self.0, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(t) = self.1.take() {
            let _ = t.join();
        }
    }
}

fn key(vk: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, time: 0, dwExtraInfo: TEST_MARK } },
    }
}

fn xbutton(which: u32, up: bool, extra: usize) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: which, dwFlags: if up { MOUSEEVENTF_XUP } else { MOUSEEVENTF_XDOWN }, time: 0, dwExtraInfo: extra } },
    }
}

fn send(seq: &[INPUT]) {
    // SAFETY: valid INPUTs.
    assert_eq!(unsafe { SendInput(seq, size_of::<INPUT>() as i32) } as usize, seq.len());
    std::thread::sleep(Duration::from_millis(100));
}

fn signals(rx: &Receiver<Signal>) -> Vec<Signal> {
    std::thread::sleep(Duration::from_millis(100));
    rx.try_iter().collect()
}

fn s(what: &str, down: bool) -> Seen {
    (what.to_string(), down)
}

#[test]
fn mouse_trigger_fires_and_is_swallowed() {
    let _g = serial();
    let c = Catcher::start();
    let (_l, rx) = listen(Trigger::parse("mouse:x2").unwrap(), true).unwrap();
    send(&[xbutton(2, false, TEST_MARK), xbutton(2, true, TEST_MARK)]);
    assert_eq!(signals(&rx), vec![Signal::Press, Signal::Release]);
    assert_eq!(c.take(), vec![], "the trigger button must not reach other programs");
    // the other side button is not ours: it passes
    send(&[xbutton(1, false, TEST_MARK), xbutton(1, true, TEST_MARK)]);
    assert_eq!(signals(&rx), vec![]);
    assert_eq!(c.take(), vec![s("mouse:x1", true), s("mouse:x1", false)]);
}

#[test]
fn injected_events_of_other_programs_are_ignored() {
    let _g = serial();
    let c = Catcher::start();
    let (_l, rx) = listen(Trigger::parse("mouse:x2").unwrap(), true).unwrap();
    // marked for the catcher only as a paste key would be: injected, not ours to take
    send(&[xbutton(2, false, PASTE_MARK), xbutton(2, true, PASTE_MARK)]);
    assert_eq!(signals(&rx), vec![]);
    drop(c);
}

#[test]
fn esc_cancels_only_while_recording() {
    let _g = serial();
    let c = Catcher::start();
    let (l, rx) = listen(Trigger::parse("mouse:x2").unwrap(), true).unwrap();
    send(&[key(0x1B, false), key(0x1B, true)]);
    assert_eq!(signals(&rx), vec![]);
    assert_eq!(c.take(), vec![s("key:27", true), s("key:27", false)], "Esc passes when not recording");
    l.set_recording(true);
    std::thread::sleep(Duration::from_millis(100)); // the keyboard hook is added on the hook thread
    send(&[key(0x1B, false), key(0x1B, false), key(0x1B, true)]); // with an auto-repeat
    assert_eq!(signals(&rx), vec![Signal::Cancel]);
    assert_eq!(c.take(), vec![], "Esc while recording is swallowed");
    l.set_recording(false);
    std::thread::sleep(Duration::from_millis(100));
    send(&[key(0x1B, false), key(0x1B, true)]);
    assert_eq!(signals(&rx), vec![]);
    assert_eq!(c.take(), vec![s("key:27", true), s("key:27", false)]);
}

#[test]
fn esc_passes_when_not_recording_with_a_keyboard_trigger() {
    // a keyboard trigger keeps the keyboard hook all the time: Esc must still pass between recordings
    let _g = serial();
    let c = Catcher::start();
    let (l, rx) = listen(Trigger::parse("key:124").unwrap(), true).unwrap();
    send(&[key(0x1B, false), key(0x1B, true)]);
    assert_eq!(signals(&rx), vec![]);
    assert_eq!(c.take(), vec![s("key:27", true), s("key:27", false)]);
    l.set_recording(true);
    send(&[key(0x1B, false), key(0x1B, true)]);
    assert_eq!(signals(&rx), vec![Signal::Cancel]);
    assert_eq!(c.take(), vec![]);
}

#[test]
fn esc_does_not_cancel_when_switched_off() {
    let _g = serial();
    let c = Catcher::start();
    let (l, rx) = listen(Trigger::parse("key:124").unwrap(), false).unwrap();
    l.set_recording(true);
    send(&[key(0x1B, false), key(0x1B, true)]);
    assert_eq!(signals(&rx), vec![]);
    assert_eq!(c.take(), vec![s("key:27", true), s("key:27", false)]);
}

#[test]
fn keyboard_trigger_with_modifiers() {
    let _g = serial();
    let c = Catcher::start();
    let (_l, rx) = listen(Trigger::parse("ctrl+key:124").unwrap(), true).unwrap();
    send(&[key(0x7C, false), key(0x7C, true)]); // F13 alone: not ours
    assert_eq!(signals(&rx), vec![]);
    send(&[key(0xA2, false), key(0x7C, false), key(0x7C, true), key(0xA2, true)]);
    assert_eq!(signals(&rx), vec![Signal::Press, Signal::Release]);
    assert_eq!(c.take(), vec![s("key:124", true), s("key:124", false), s("key:162", true), s("key:162", false)], "F13 swallowed only with Ctrl; Ctrl passes");
}

/// Runs `learn` (two presses to confirm) while `seq` is injected; the learned trigger and every step it reported.
fn learn_from(seq: &[INPUT]) -> (Option<Trigger>, Vec<crate::trigger::LearnEvent>) {
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel();
    let st = stop.clone();
    let t = std::thread::spawn(move || {
        crate::hooks::learn(2, Some(Duration::from_secs(3)), &st, |l| {
            if let crate::hooks::LearnLine::Step(e) = l {
                let _ = tx.send(e.clone());
            }
        })
    });
    std::thread::sleep(Duration::from_millis(300)); // the hooks start on their thread
    send(seq);
    std::thread::sleep(Duration::from_millis(200));
    stop.store(true, Ordering::SeqCst);
    let r = t.join().unwrap().unwrap();
    (r, rx.try_iter().collect())
}

#[test]
fn learn_takes_any_side_button_and_key_combinations() {
    let _g = serial();
    let c = Catcher::start();
    let x1 = [xbutton(1, false, TEST_MARK), xbutton(1, true, TEST_MARK)];
    assert_eq!(learn_from(&[x1, x1].concat()).0, Some(Trigger::parse("mouse:x1").unwrap()));
    let ctrl_alt_d = [key(0xA2, false), key(0xA4, false), key(0x44, false), key(0x44, true), key(0xA4, true), key(0xA2, true)];
    assert_eq!(learn_from(&[ctrl_alt_d, ctrl_alt_d].concat()).0, Some(Trigger::parse("ctrl+alt+key:68").unwrap()));
    let f13 = [key(0x7C, false), key(0x7C, true)];
    assert_eq!(learn_from(&[f13, f13].concat()).0, Some(Trigger::parse("key:124").unwrap()));
    let a = [key(0x41, false), key(0x41, true)];
    let (r, steps) = learn_from(&a);
    assert_eq!(r, None);
    assert_eq!(steps, vec![crate::trigger::LearnEvent::Typing(crate::trigger::Part::Key(0x41))]);
    drop(c);
}

/// Restores the user's clipboard however the check ends.
struct KeepClipboard(Vec<paste::Saved>);

impl Drop for KeepClipboard {
    fn drop(&mut self) {
        paste::put(&self.0, true).expect("put the user's clipboard back");
    }
}

#[test]
fn paste_sends_ctrl_v_with_the_text_and_restores_the_clipboard() {
    let _g = serial();
    let _keep = KeepClipboard(paste::snapshot().unwrap());
    let custom = paste::register_name("movo check format");
    let before = vec![paste::text_item("до вставки"), paste::Saved { format: custom, data: vec![1, 2, 3, 250] }];
    paste::put(&before, true).unwrap();
    let c = Catcher::start();
    READ_CLIPBOARD_ON_V.store(true, Ordering::SeqCst);
    let r = paste::paste_with("продиктований текст", &|| false, paste::READ_WAIT);
    READ_CLIPBOARD_ON_V.store(false, Ordering::SeqCst);
    assert_eq!(r, Ok(Pasted::Done));
    let seen = SEEN.lock().unwrap().clone();
    drop(c);
    let keys: Vec<Seen> = seen.iter().map(|(s, _)| s.clone()).collect();
    assert_eq!(keys, vec![s("key:162", true), s("key:86", true), s("key:86", false), s("key:162", false)]);
    assert_eq!(seen[1].1.as_deref(), Some("продиктований текст"), "the clipboard holds the text when V goes down");
    let after = paste::snapshot().unwrap();
    for item in &before {
        assert!(after.contains(item), "format {} put back", item.format);
    }
}

#[test]
fn paste_waits_while_a_modifier_is_held() {
    let _g = serial();
    let _keep = KeepClipboard(paste::snapshot().unwrap());
    let c = Catcher::start();
    let until = Instant::now() + Duration::from_millis(300);
    let t0 = Instant::now();
    let held = Arc::new(AtomicBool::new(false));
    let h = held.clone();
    paste::paste_with(
        "x",
        &move || {
            h.store(true, Ordering::SeqCst);
            Instant::now() < until
        },
        Duration::from_millis(100),
    )
    .unwrap();
    assert!(held.load(Ordering::SeqCst));
    let keys = c.take();
    assert_eq!(keys.len(), 4, "{keys:?}");
    assert!(t0.elapsed() >= Duration::from_millis(300));
}

/// A target that ignores the keys (a program run as administrator, no text field focused): nothing reads the text.
#[test]
fn text_nobody_read_stays_on_the_clipboard() {
    let _g = serial();
    let _keep = KeepClipboard(paste::snapshot().unwrap());
    paste::put(&[paste::text_item("до вставки")], true).unwrap();
    let c = Catcher::start();
    let r = paste::paste_with("продиктований текст", &|| false, Duration::from_millis(300));
    drop(c);
    assert_eq!(r, Ok(Pasted::OnClipboard));
    assert_eq!(paste::read_text().unwrap().as_deref(), Some("продиктований текст"), "the dictation is not lost");
}

/// A slow target reads the clipboard well after Ctrl+V: it still gets the dictation, and the old contents come back.
#[test]
fn a_slow_target_gets_the_dictation_not_the_old_clipboard() {
    let _g = serial();
    let _keep = KeepClipboard(paste::snapshot().unwrap());
    paste::put(&[paste::text_item("до вставки")], true).unwrap();
    let c = Catcher::start();
    *LATE.lock().unwrap() = None;
    READ_LATE_MS.store(600, Ordering::SeqCst);
    let r = paste::paste_with("продиктований текст", &|| false, paste::READ_WAIT);
    let until = Instant::now() + Duration::from_secs(2);
    while LATE.lock().unwrap().is_none() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    READ_LATE_MS.store(0, Ordering::SeqCst);
    drop(c);
    assert_eq!(r, Ok(Pasted::Done));
    assert_eq!(LATE.lock().unwrap().as_deref(), Some("продиктований текст"));
    assert_eq!(paste::read_text().unwrap().as_deref(), Some("до вставки"), "the old contents are back");
}

/// A program that reads the clipboard before Ctrl+V (many check it when their window is clicked or activated) must
/// not hide the target's own read: the paste still counts as done and the old contents come back.
#[test]
fn a_read_before_ctrl_v_does_not_hide_the_paste() {
    let _g = serial();
    let _keep = KeepClipboard(paste::snapshot().unwrap());
    paste::put(&[paste::text_item("до вставки")], true).unwrap();
    let c = Catcher::start();
    let early = Arc::new(Mutex::new(None));
    let e = early.clone();
    READ_CLIPBOARD_ON_V.store(true, Ordering::SeqCst);
    let r = paste::paste_with(
        "продиктований текст",
        &move || {
            let mut e = e.lock().unwrap();
            if e.is_none() {
                *e = Some(paste::read_text().unwrap());
            }
            false
        },
        paste::READ_WAIT,
    );
    READ_CLIPBOARD_ON_V.store(false, Ordering::SeqCst);
    let seen = SEEN.lock().unwrap().clone();
    drop(c);
    assert_eq!(*early.lock().unwrap(), Some(Some("продиктований текст".to_string())), "the early reader got the text");
    assert_eq!(seen[1].1.as_deref(), Some("продиктований текст"), "the clipboard holds the text when V goes down");
    assert_eq!(r, Ok(Pasted::Done));
    assert_eq!(paste::read_text().unwrap().as_deref(), Some("до вставки"), "the old contents are back");
}

/// Another program reading the clipboard during the paste (a clipboard manager, remote-desktop clipboard sync) gets
/// nothing and is not taken for the target: the paste ends with the text left on the clipboard for the user.
#[test]
fn another_programs_read_is_not_the_paste() {
    let _g = serial();
    let _keep = KeepClipboard(paste::snapshot().unwrap());
    paste::put(&[paste::text_item("до вставки")], true).unwrap();
    // the target is some other process: this one's reads on V are a stranger's
    paste::TARGET_PROCESS.store(4, Ordering::SeqCst);
    let c = Catcher::start();
    READ_CLIPBOARD_ON_V.store(true, Ordering::SeqCst);
    let r = paste::paste_with("продиктований текст", &|| false, Duration::from_millis(300));
    READ_CLIPBOARD_ON_V.store(false, Ordering::SeqCst);
    let seen = SEEN.lock().unwrap().clone();
    drop(c);
    paste::TARGET_PROCESS.store(std::process::id(), Ordering::SeqCst);
    assert_eq!(seen[1].1.as_deref(), Some(""), "the stranger got no text");
    assert_eq!(r, Ok(Pasted::OnClipboard));
    let trace = paste::last_trace();
    assert!(trace.iter().any(|l| l.contains("not the target, given nothing")), "{trace:?}");
    assert!(trace.iter().any(|l| l.contains("Ctrl+V sent")) && trace.last().is_some_and(|l| l.contains("foreground now")), "{trace:?}");
    assert_eq!(paste::read_text().unwrap().as_deref(), Some("продиктований текст"), "the dictation is not lost");
}
