//! Low-level mouse / keyboard hooks on a thread of their own.
//!
//! `listen` reports trigger presses and releases, and Esc while recording (cancel); `learn` reports every event and
//! returns the combination pressed twice in a row. Only the hooks a trigger needs are installed (keyboard for keys and
//! modifiers, mouse for buttons); for a mouse trigger the keyboard hook is added only while recording, for Esc.
//! Events Windows marks as injected (our own Ctrl+V) are ignored.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, HHOOK, KBDLLHOOKSTRUCT, LLKHF_INJECTED, LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT,
    PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL,
    WH_MOUSE_LL, WM_APP, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEHWHEEL,
    WM_MOUSEWHEEL, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_XBUTTONDOWN, WM_XBUTTONUP,
};

use crate::trigger::{Button, Edge, LearnEvent, Learner, Matcher, Mod, Mods, Part, Trigger, part_label};

const VK_ESCAPE: u32 = 0x1B;
/// dwExtraInfo of events the checks inject: these count as real input in test builds.
#[cfg(test)]
pub(crate) const TEST_MARK: usize = 0x7465_7374;
const WM_KEYBOARD_ON: u32 = WM_APP + 1;
const WM_KEYBOARD_OFF: u32 = WM_APP + 2;

/// What the hook thread sees, for its handler.
trait Handler {
    /// Returns true to swallow the event.
    fn event(&mut self, part: Part, pressed: bool, before: Mods) -> bool;
    /// A readable line for every event but mouse moves; only when `wants_lines`.
    fn line(&mut self, _line: String) {}
    fn wants_lines(&self) -> bool {
        false
    }
}

struct HookState {
    handler: Box<dyn Handler>,
    held: Vec<(Mod, u32)>, // left and right modifier keys count apart
    keyboard: Option<HHOOK>,
    mouse: Option<HHOOK>,
}

thread_local! {
    static STATE: RefCell<Option<HookState>> = const { RefCell::new(None) };
}

fn held_mods(held: &[(Mod, u32)]) -> Mods {
    held.iter().fold(Mods::default(), |m, (md, _)| m.with(*md))
}

fn dispatch(part: Part, pressed: bool, vk: u32) -> bool {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let Some(st) = s.as_mut() else { return false };
        let before = held_mods(&st.held);
        if let Part::Mod(m) = part {
            st.held.retain(|&(_, v)| v != vk);
            if pressed {
                st.held.push((m, vk));
            }
        }
        st.handler.event(part, pressed, before)
    })
}

fn show(line: Option<String>) {
    let Some(line) = line else { return };
    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().as_mut()
            && st.handler.wants_lines()
        {
            st.handler.line(line);
        }
    });
}

fn wants_lines() -> bool {
    STATE.with(|s| s.borrow().as_ref().is_some_and(|st| st.handler.wants_lines()))
}

unsafe extern "system" fn on_key(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == 0 {
        // SAFETY: for WH_KEYBOARD_LL with code 0, lparam points to a KBDLLHOOKSTRUCT.
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let msg = wparam.0 as u32;
        let pressed = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let known = pressed || msg == WM_KEYUP || msg == WM_SYSKEYUP;
        let injected = info.flags.0 & LLKHF_INJECTED.0 != 0 && !is_test(info.dwExtraInfo);
        let swallow = std::panic::catch_unwind(|| {
            if known && wants_lines() {
                show(Some(key_line(info.vkCode, info.scanCode, pressed, injected)));
            }
            if !known || injected {
                return false;
            }
            let part = Mod::from_vk(info.vkCode).map_or(Part::Key(info.vkCode), Part::Mod);
            dispatch(part, pressed, info.vkCode)
        })
        .unwrap_or(false);
        if swallow {
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn on_mouse(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == 0 {
        // SAFETY: for WH_MOUSE_LL with code 0, lparam points to an MSLLHOOKSTRUCT.
        let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        let msg = wparam.0 as u32;
        let injected = info.flags & LLMHF_INJECTED != 0 && !is_test(info.dwExtraInfo);
        let swallow = std::panic::catch_unwind(|| {
            if wants_lines() {
                show(mouse_line(msg, info.mouseData, injected));
            }
            if injected {
                return false;
            }
            let ev = match msg {
                WM_MBUTTONDOWN | WM_MBUTTONUP => Some((Button::Middle, msg == WM_MBUTTONDOWN)),
                WM_XBUTTONDOWN | WM_XBUTTONUP => {
                    let b = if (info.mouseData >> 16) & 0xFFFF == 1 { Button::X1 } else { Button::X2 };
                    Some((b, msg == WM_XBUTTONDOWN))
                }
                _ => None,
            };
            ev.is_some_and(|(b, pressed)| dispatch(Part::Mouse(b), pressed, 0))
        })
        .unwrap_or(false);
        if swallow {
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn is_test(_extra: usize) -> bool {
    #[cfg(test)]
    return _extra == TEST_MARK;
    #[cfg(not(test))]
    false
}

fn key_line(vk: u32, scan: u32, pressed: bool, injected: bool) -> String {
    let name = Mod::from_vk(vk).map_or_else(|| part_label(Part::Key(vk)), |m| part_label(Part::Mod(m)));
    let dir = if pressed { "↓" } else { "↑" };
    let inj = if injected { " (від програми)" } else { "" };
    format!("клавіша {name} [vk {vk}, scan {scan}] {dir}{inj}")
}

fn mouse_line(msg: u32, data: u32, injected: bool) -> Option<String> {
    let inj = if injected { " (від програми)" } else { "" };
    let delta = || (((data >> 16) & 0xFFFF) as u16 as i16) as i32;
    let what = match msg {
        WM_LBUTTONDOWN => "ліва ↓".to_string(),
        WM_LBUTTONUP => "ліва ↑".into(),
        WM_RBUTTONDOWN => "права ↓".into(),
        WM_RBUTTONUP => "права ↑".into(),
        WM_MBUTTONDOWN => "середня ↓".into(),
        WM_MBUTTONUP => "середня ↑".into(),
        WM_XBUTTONDOWN | WM_XBUTTONUP => {
            format!("X{} {}", (data >> 16) & 0xFFFF, if msg == WM_XBUTTONDOWN { "↓" } else { "↑" })
        }
        WM_MOUSEWHEEL => format!("коліщатко {:+}", delta()),
        WM_MOUSEHWHEEL => format!("коліщатко вбік {:+}", delta()),
        _ => return None,
    };
    Some(format!("миша: {what}{inj}"))
}

/// The hook thread. Dropping it removes the hooks and ends the thread.
struct HookThread {
    tid: u32,
    thread: Option<JoinHandle<()>>,
}

impl HookThread {
    fn start(mouse: bool, keyboard: bool, make: Box<dyn FnOnce() -> Box<dyn Handler> + Send>) -> Result<HookThread, String> {
        let (tx, rx) = mpsc::channel::<Result<u32, String>>();
        let thread = std::thread::Builder::new()
            .name("ptt-hooks".into())
            .spawn(move || {
                let mut msg = MSG::default();
                // SAFETY: plain Win32 calls on this thread; the hook procedures live for the whole program.
                unsafe {
                    let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE); // create the queue before anyone posts
                    STATE.with(|s| *s.borrow_mut() = Some(HookState { handler: make(), held: vec![], keyboard: None, mouse: None }));
                    let r = install(mouse, keyboard);
                    let _ = tx.send(r.map(|_| GetCurrentThreadId()));
                    while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                        match msg.message {
                            WM_KEYBOARD_ON => {
                                let _ = install(false, true);
                            }
                            WM_KEYBOARD_OFF => remove_keyboard(),
                            _ => {
                                let _ = TranslateMessage(&msg);
                                DispatchMessageW(&msg);
                            }
                        }
                    }
                    remove_keyboard();
                    STATE.with(|s| {
                        if let Some(st) = s.borrow_mut().take()
                            && let Some(h) = st.mouse
                        {
                            let _ = UnhookWindowsHookEx(h);
                        }
                    });
                }
            })
            .map_err(|e| format!("hook thread: {e}"))?;
        match rx.recv_timeout(Duration::from_secs(2)) {
            Ok(Ok(tid)) => Ok(HookThread { tid, thread: Some(thread) }),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("the input hooks did not start".into()),
        }
    }

    fn post(&self, msg: u32) {
        // SAFETY: posting to our own hook thread.
        let _ = unsafe { PostThreadMessageW(self.tid, msg, WPARAM(0), LPARAM(0)) };
    }
}

impl Drop for HookThread {
    fn drop(&mut self) {
        self.post(WM_QUIT);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Installs the wanted hooks not yet installed (on the hook thread).
unsafe fn install(mouse: bool, keyboard: bool) -> Result<(), String> {
    let module = unsafe { GetModuleHandleW(None) }.map_err(|e| format!("GetModuleHandle: {e}"))?;
    let inst = HINSTANCE(module.0);
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let st = s.as_mut().expect("hook state set before install");
        if keyboard && st.keyboard.is_none() {
            st.keyboard = Some(unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), Some(inst), 0) }.map_err(|e| format!("keyboard hook: {e}"))?);
        }
        if mouse && st.mouse.is_none() {
            st.mouse = Some(unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), Some(inst), 0) }.map_err(|e| format!("mouse hook: {e}"))?);
        }
        Ok(())
    })
}

fn remove_keyboard() {
    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().as_mut()
            && let Some(h) = st.keyboard.take()
        {
            // SAFETY: a hook this thread installed.
            let _ = unsafe { UnhookWindowsHookEx(h) };
        }
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    Press,
    Release,
    /// Esc while recording
    Cancel,
}

struct ListenHandler {
    m: Matcher,
    recording: Arc<AtomicBool>,
    esc_cancels: bool,
    esc_down: bool,
    tx: Sender<Signal>,
}

impl Handler for ListenHandler {
    fn event(&mut self, part: Part, pressed: bool, before: Mods) -> bool {
        if self.esc_cancels && part == Part::Key(VK_ESCAPE) && part != self.m.trigger.main {
            if pressed && self.recording.load(Ordering::SeqCst) {
                if !self.esc_down {
                    self.esc_down = true;
                    let _ = self.tx.send(Signal::Cancel);
                }
                return true;
            }
            if !pressed && self.esc_down {
                self.esc_down = false;
                return true; // the matching up of a swallowed down
            }
            return false;
        }
        let (swallow, edge) = self.m.handle(part, pressed, before);
        if let Some(e) = edge {
            let _ = self.tx.send(if e == Edge::Press { Signal::Press } else { Signal::Release });
        }
        swallow
    }
}

/// Watches the trigger; signals arrive on the receiver `listen` returns. Dropping it removes the hooks.
pub struct Listener {
    hooks: HookThread,
    recording: Arc<AtomicBool>,
    keyboard_on_demand: bool,
}

impl Listener {
    /// Tell the hooks whether a recording runs (Esc cancels only then).
    pub fn set_recording(&self, on: bool) {
        self.recording.store(on, Ordering::SeqCst);
        if self.keyboard_on_demand {
            self.hooks.post(if on { WM_KEYBOARD_ON } else { WM_KEYBOARD_OFF });
        }
    }
}

/// `esc_cancels`: Esc while recording sends `Signal::Cancel` (and is swallowed).
pub fn listen(trigger: Trigger, esc_cancels: bool) -> Result<(Listener, Receiver<Signal>), String> {
    let (tx, rx) = mpsc::channel();
    let recording = Arc::new(AtomicBool::new(false));
    let r = recording.clone();
    let keyboard = trigger.needs_keyboard_hook();
    let make = Box::new(move || -> Box<dyn Handler> { Box::new(ListenHandler { m: Matcher::new(trigger), recording: r, esc_cancels, esc_down: false, tx }) });
    let hooks = HookThread::start(trigger.needs_mouse_hook(), keyboard, make)?;
    Ok((Listener { hooks, recording, keyboard_on_demand: esc_cancels && !keyboard }, rx))
}

/// What `learn` shows while it listens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LearnLine {
    /// every input event but mouse moves, readable
    Event(String),
    Step(LearnEvent),
}

struct LearnHandler {
    learner: Learner,
    tx: Sender<LearnLine>,
}

impl Handler for LearnHandler {
    fn event(&mut self, part: Part, pressed: bool, _before: Mods) -> bool {
        if let Some(ev) = self.learner.feed(part, pressed) {
            let _ = self.tx.send(LearnLine::Step(ev));
        }
        // swallow mouse buttons while learning so Back / Forward do not fire
        matches!(part, Part::Mouse(_))
    }

    fn line(&mut self, line: String) {
        let _ = self.tx.send(LearnLine::Event(line));
    }

    fn wants_lines(&self) -> bool {
        true
    }
}

/// The combination pressed `confirm` times in a row; None on timeout or once `cancel` is set.
/// `show` gets every event and every step, on the calling thread.
pub fn learn(confirm: usize, timeout: Option<Duration>, cancel: &AtomicBool, mut show: impl FnMut(&LearnLine)) -> Result<Option<Trigger>, String> {
    let (tx, rx) = mpsc::channel();
    let make = Box::new(move || -> Box<dyn Handler> { Box::new(LearnHandler { learner: Learner::new(confirm), tx }) });
    let _hooks = HookThread::start(true, true, make)?;
    let t0 = Instant::now();
    while !cancel.load(Ordering::SeqCst) && timeout.is_none_or(|t| t0.elapsed() < t) {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(l) => {
                show(&l);
                if let LearnLine::Step(LearnEvent::Done(t)) = l {
                    return Ok(Some(t));
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err("the input hooks stopped".into()),
        }
    }
    Ok(None)
}
