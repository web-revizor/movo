//! The recording pill window: always on top, never takes the focus, lets clicks through except on its stop and cancel
//! buttons, left out of screen capture, on the screen with the cursor. Two looks: dictation, and a conversation being
//! recorded (`PillHandle::conversation`). The call prompt (`PillHandle::offer`) is a window of its own, `offer.rs`.
//! `Pill::start` runs on the UI thread (Slint's); `PillHandle` works from any thread.

pub mod glass;
pub mod offer;
pub mod scene;
pub mod talk;
pub mod theme;

use std::cell::RefCell;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::{WinitWindowAccessor, winit};
use slint::{Color, ComponentHandle, Model, ModelRc, VecModel};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::Graphics::Dwm::{DWM_WINDOW_CORNER_PREFERENCE, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, EnumThreadWindows, GWLP_WNDPROC, GetClassNameW, WM_CLOSE, WNDPROC, GWL_EXSTYLE, GetCursorPos, GetWindowLongPtrW, HWND_TOPMOST, LWA_ALPHA, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SetLayeredWindowAttributes,
    SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos, ShowWindow, WDA_EXCLUDEFROMCAPTURE, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};
use windows::core::BOOL;

use scene::{BUTTON, BUTTON_GAP, Flash, HEIGHT, Mark, PAD, Paint, Scene, WIDTH};

slint::include_modules!();

pub const TITLE: &str = "tinyasr-pill";
/// Set by checks: windows open without taking the focus, off the screen.
pub const QUIET_WINDOWS: &str = "MOVO_QUIET_WINDOWS";
const TICK: Duration = Duration::from_millis(25);

/// For recordings without the real mouse (the promo): 0 the real cursor decides, 1 off the pill, 2 on it.
static DEMO_HOVER: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Stands in for the cursor being on the conversation pill (`Some`), or lets the real cursor decide again (`None`).
pub fn demo_hover(on: Option<bool>) {
    DEMO_HOVER.store(on.map_or(0, |o| 1 + o as u8), Ordering::Relaxed);
}

/// Selects the software renderer and the pill's window attributes (other windows keep the defaults). Call once,
/// before any window is made.
pub fn select_backend() -> Result<(), String> {
    use winit::platform::windows::{CornerPreference, WindowAttributesExtWindows};
    slint::BackendSelector::new()
        .renderer_name("software".into())
        .with_winit_window_attributes_hook(|a| {
            if a.title != TITLE && a.title != offer::TITLE {
                // checks (tools/check_app.py) open every window without taking the focus, off the screen
                if std::env::var_os(QUIET_WINDOWS).is_some() {
                    return a.with_active(false).with_position(winit::dpi::PhysicalPosition::new(-32000, -32000));
                }
                return a;
            }
            a.with_active(false)
                .with_window_level(winit::window::WindowLevel::AlwaysOnTop)
                .with_content_protected(true)
                .with_skip_taskbar(true)
                .with_corner_preference(CornerPreference::Round)
                .with_position(winit::dpi::PhysicalPosition::new(-32000, -32000))
        })
        .select()
        .map_err(|e| format!("Slint: {e}"))
}

/// Runs the UI until `quit` (no window needs to be open). `on_close`: another program asked ours to close (WM_CLOSE
/// to one of the UI thread's windows, as `taskkill` without /F or an installer sends); the caller ends the program its
/// usual way. Unhandled, WM_CLOSE would destroy winit's own window that carries `quit` and calls from other threads.
pub fn run(on_close: impl Fn() + 'static) -> Result<(), String> {
    ON_CLOSE.with(|c| *c.borrow_mut() = Some(Box::new(on_close)));
    slint::Timer::single_shot(Duration::ZERO, catch_close);
    slint::Timer::single_shot(Duration::ZERO, no_raw_input);
    slint::run_event_loop_until_quit().map_err(|e| format!("Slint: {e}"))
}

/// winit registers the process for raw keyboard and mouse input. While one of our windows has the focus, Windows then
/// skips our own low-level keyboard hook: no key could be learned or used as a trigger inside our windows. Slint does
/// not use those device events.
fn no_raw_input() {
    let _ = slint::winit_030::invoke_from_active_event_loop(|el| el.listen_device_events(winit::event_loop::DeviceEvents::Never));
}

thread_local! {
    static ON_CLOSE: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

/// winit's window procedure of its event target window.
static TARGET_PROC: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

fn close_asked() {
    ON_CLOSE.with(|c| {
        if let Some(f) = c.borrow().as_ref() {
            f();
        }
    });
}

/// Routes WM_CLOSE to winit's event target window (made with the event loop, visible, so `taskkill` picks it) to
/// `on_close` instead of letting it be destroyed.
fn catch_close() {
    extern "system" fn find(h: HWND, found: LPARAM) -> BOOL {
        let mut name = [0u16; 64];
        // SAFETY: a buffer of its length.
        let n = unsafe { GetClassNameW(h, &mut name) } as usize;
        if String::from_utf16_lossy(&name[..n]) == "Winit Thread Event Target" {
            // SAFETY: `found` points to the caller's HWND.
            unsafe { *(found.0 as *mut HWND) = h };
            return BOOL(0);
        }
        BOOL(1)
    }
    extern "system" fn target_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if msg == WM_CLOSE {
            close_asked();
            return LRESULT(0);
        }
        // SAFETY: the procedure this one replaced, kept in TARGET_PROC before the swap.
        unsafe {
            let old: WNDPROC = std::mem::transmute(TARGET_PROC.load(Ordering::SeqCst));
            CallWindowProcW(old, h, msg, wp, lp)
        }
    }
    let mut target = HWND::default();
    // SAFETY: enumerates this thread's windows; `find` writes into `target`, which outlives the call.
    unsafe {
        let _ = EnumThreadWindows(GetCurrentThreadId(), Some(find), LPARAM(&mut target as *mut HWND as isize));
        if !target.is_invalid() {
            TARGET_PROC.store(GetWindowLongPtrW(target, GWLP_WNDPROC), Ordering::SeqCst);
            SetWindowLongPtrW(target, GWLP_WNDPROC, target_proc as *const () as isize);
        }
    }
}

/// Ends `run`; any thread.
pub fn quit() {
    let _ = slint::quit_event_loop();
}

/// Runs `f` on the UI thread; any thread.
pub fn on_ui(f: impl FnOnce() + Send + 'static) {
    let _ = slint::invoke_from_event_loop(f);
}

fn now() -> f64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

fn color(p: Paint) -> Color {
    Color::from_argb_u8((p.alpha.clamp(0.0, 1.0) * 255.0).round() as u8, (p.rgb >> 16) as u8, (p.rgb >> 8) as u8, p.rgb as u8)
}

fn rgb(c: u32) -> Color {
    color(Paint { rgb: c, alpha: 1.0 })
}

/// A text's width in the pill's text font as Slint draws it, logical pixels (a hidden Text of the window measures it,
/// so words placed one by one keep even spaces).
fn text_width(ui: &PillWindow, s: &str) -> f32 {
    ui.set_measure_text(s.into());
    ui.get_measured()
}

/// How and where the pill shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// "bottom-center", "top-left", …
    pub position: String,
    /// "auto" (as Windows), "light", "dark"
    pub theme: String,
    /// 1.0 = its usual size
    pub size: f32,
    /// from the screen edge it sits at (bottom or top) to the pill, logical pixels
    pub margin: f32,
    /// from the left or right screen edge to a pill placed at that side, logical pixels
    pub side: f32,
    /// of the glass background: 0 opaque, 0.5 usual, 1 the bare blur (text and buttons stay opaque)
    pub transparency: f32,
    /// where the conversation look sits, as the user dragged it: its corner's share (0..1) of the room the work area
    /// leaves (x, y); None: the top right corner
    pub conv_at: Option<(f32, f32)>,
}

impl Default for Look {
    fn default() -> Look {
        Look { position: "bottom-center".into(), theme: "auto".into(), size: 1.0, margin: scene::EDGE_MARGIN, side: scene::SIDE_OFFSET, transparency: 0.5, conv_at: None }
    }
}

/// A conversation being recorded, as the pill shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Conversation {
    pub seconds: u64,
    /// RMS of the microphone («Я») and of the PC's sound («Вони»)
    pub me_level: f32,
    pub them_level: f32,
    /// each side's whole text so far; the pill shows the end that fits
    pub me: String,
    pub them: String,
    /// show the lines; false: one row (dot, timer, meters, stop) that folds into a dot while the cursor is away
    pub text: bool,
}

/// Where the dictation pill goes and its size, physical pixels (x, y, width, height): inside the work area `work` of a
/// screen with `dpi` (1.0 = 96 dpi). The pill grows with `look.size`; its distance from the edges follows the screen's
/// scale only, so a bigger pill keeps its place.
pub fn place(work: RECT, dpi: f32, look: &Look) -> (i32, i32, i32, i32) {
    place_sized(work, dpi, look, (WIDTH, HEIGHT))
}

/// The logical size of the pill's look: the dictation one, or the conversation one (with its lines, or `compact`).
pub fn pill_size(conversation: bool, compact: bool) -> (f32, f32) {
    match (conversation, compact) {
        (true, true) => (scene::COMPACT_W, scene::COMPACT_H),
        (true, false) => (WIDTH, talk::CONV_HEIGHT),
        _ => (WIDTH, HEIGHT),
    }
}

/// From the top right corner of the work area to the conversation look, logical pixels.
pub const CONV_EDGE: f32 = 16.0;

/// Where the conversation look of logical `size` goes, physical pixels (x, y, width, height): `look.conv_at` inside
/// the work area, else its top right corner. Its own place, apart from the dictation pill's.
pub fn conv_place(work: RECT, dpi: f32, look: &Look, size: (f32, f32)) -> (i32, i32, i32, i32) {
    let s = dpi * look.size;
    let (w, h) = ((size.0 * s).round() as i32, (size.1 * s).round() as i32);
    let (room_x, room_y) = ((work.right - work.left - w).max(0), (work.bottom - work.top - h).max(0));
    let (x, y) = match look.conv_at {
        Some((fx, fy)) => (work.left + (fx.clamp(0.0, 1.0) * room_x as f32).round() as i32, work.top + (fy.clamp(0.0, 1.0) * room_y as f32).round() as i32),
        None => {
            let e = (CONV_EDGE * dpi).round() as i32;
            ((work.right - w - e).max(work.left), (work.top + e).min(work.top + room_y))
        }
    };
    (x, y, w, h)
}

/// The share (0..1) of the room the work area leaves that a pill at physical (x, y) of size (w, h) sits at: what
/// `conv_place` reads back from `Look::conv_at`.
pub fn conv_share(work: RECT, x: i32, y: i32, w: i32, h: i32) -> (f32, f32) {
    let share = |at: i32, start: i32, room: i32| if room > 0 { ((at - start) as f32 / room as f32).clamp(0.0, 1.0) } else { 0.0 };
    (share(x, work.left, work.right - work.left - w), share(y, work.top, work.bottom - work.top - h))
}

/// As `place`, for a pill of logical `size`.
pub fn place_sized(work: RECT, dpi: f32, look: &Look, size: (f32, f32)) -> (i32, i32, i32, i32) {
    let s = dpi * look.size;
    let (w, h) = ((size.0 * s).round() as i32, (size.1 * s).round() as i32);
    let side = (look.side * dpi).round() as i32;
    let margin = (look.margin * dpi).round() as i32;
    let x = match look.position.rsplit('-').next() {
        Some("left") => work.left + side,
        Some("right") => work.right - w - side,
        _ => (work.left + work.right - w) / 2,
    };
    let x = x.clamp(work.left, (work.right - w).max(work.left));
    let y = if look.position.starts_with("top") { work.top + margin } else { work.bottom - margin - h };
    // never past the screen's edges, whatever the margin
    let y = y.clamp(work.top, (work.bottom - h).max(work.top));
    (x, y, w, h)
}

/// Windows' own icon font: Segoe Fluent Icons (Windows 11), else Segoe MDL2 Assets (Windows 10).
fn icon_font() -> &'static str {
    let fonts = std::env::var_os("WINDIR").map(|w| std::path::PathBuf::from(w).join("Fonts")).unwrap_or_default();
    if fonts.join("SegoeIcons.ttf").is_file() { "Segoe Fluent Icons" } else { "Segoe MDL2 Assets" }
}

/// The work area of the screen with the cursor, logical pixels (width, height).
pub fn work_area() -> (f32, f32) {
    let (r, dpi) = screen_under_cursor();
    ((r.right - r.left) as f32 / dpi, (r.bottom - r.top) as f32 / dpi)
}

/// The work area and scale of the screen with the cursor.
fn screen_under_cursor() -> (RECT, f32) {
    let mut cur = POINT::default();
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let (mut dx, mut dy) = (96u32, 96u32);
    // SAFETY: plain queries with valid out pointers.
    unsafe {
        let _ = GetCursorPos(&mut cur);
        let mon = MonitorFromPoint(cur, MONITOR_DEFAULTTONEAREST);
        let _ = GetMonitorInfoW(mon, &mut mi);
        let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
    }
    (mi.rcWork, dx as f32 / 96.0)
}

struct PillUi {
    ui: PillWindow,
    scene: Scene,
    hwnd: Option<HWND>,
    timer: slint::Timer,
    level: Box<dyn Fn() -> f32>,
    look: Look,
    home: (i32, i32),
    size: (i32, i32),
    /// screen scale × the pill's size: what Slint draws with
    scale: f32,
    shown: bool,
    solid: bool,
    hover: bool,
    /// shown for the settings window, not for a recording: sample text, a made-up level, clicks go through
    preview: bool,
    /// the configured look while a preview shows another one
    held: Option<Look>,
    /// the window is laid out for the conversation look (compact or not)
    laid_conversation: bool,
    laid_compact: bool,
    /// the work area it was placed in, and which sides the conversation look keeps while it folds (right, bottom)
    work: RECT,
    anchor: (bool, bool),
    /// a drag of the conversation look: the cursor and the place where it began, and whether it moved yet
    drag: Option<(POINT, (i32, i32), bool)>,
    /// told the share (`conv_share`) where the user dropped the conversation look
    moved: Option<Box<dyn Fn(f32, f32)>>,
    /// the window's size now (the conversation look folding changes it each frame)
    now_size: (i32, i32),
}

thread_local! {
    static PILL: RefCell<Option<PillUi>> = const { RefCell::new(None) };
}

/// Controls the pill from any thread. Every call is queued to the UI thread.
#[derive(Clone)]
pub struct PillHandle;

impl PillHandle {
    fn with(f: impl FnOnce(&mut PillUi, f64) + Send + 'static) {
        let t = now();
        let _ = slint::invoke_from_event_loop(move || {
            PILL.with(|p| {
                if let Some(p) = p.borrow_mut().as_mut() {
                    f(p, t);
                    // the other look on screen: its size and place at once
                    if p.shown && (p.laid_conversation != (p.scene.mode == scene::Mode::Conversation) || p.laid_compact != p.scene.compact) {
                        p.layout();
                    }
                    p.wake();
                }
            })
        });
    }

    pub fn recording(&self) {
        Self::with(|p, t| {
            p.end_preview();
            p.scene.recording(t);
        });
    }

    /// Shows the pill as it would look with `look` (sample text, at its place), or hides that preview (`None`). A
    /// recording or its result on screen comes first: the preview waits for the pill to be free. Changes while shown
    /// move and resize it at once.
    pub fn preview(&self, look: Option<Look>) {
        Self::with(move |p, t| match look {
            Some(look) => {
                let busy = !p.preview && !p.scene.is_away();
                if busy {
                    return;
                }
                let changed = p.look != look;
                if p.held.is_none() {
                    p.held = Some(p.look.clone());
                }
                p.look = look;
                if !p.preview || p.scene.is_away() {
                    p.preview = true;
                    p.scene.recording(t);
                    let (sure, draft) = scene::preview_text();
                    p.scene.text(sure, draft, t);
                } else if changed && p.shown {
                    p.layout();
                }
            }
            None => {
                if p.preview {
                    p.end_preview();
                    p.scene.hide(t);
                }
            }
        });
    }

    pub fn text(&self, sure: &str, draft: &str) {
        let (s, d) = (sure.to_string(), draft.to_string());
        Self::with(move |p, t| p.scene.text(&s, &d, t));
    }

    pub fn processing(&self) {
        Self::with(|p, t| p.scene.processing(t));
    }

    pub fn success(&self) {
        Self::with(|p, t| p.scene.flash(Flash::Success, scene::done(), t));
    }

    pub fn failure(&self, message: &str) {
        let m = message.to_string();
        Self::with(move |p, t| p.scene.flash(Flash::Failure, &m, t));
    }

    /// The text was not pasted and waits on the clipboard: its own look, held longer than a failure.
    pub fn on_clipboard(&self, message: &str) {
        let m = message.to_string();
        Self::with(move |p, t| p.scene.flash(Flash::OnClipboard, &m, t));
    }

    pub fn cancelled(&self) {
        Self::with(|p, t| p.scene.flash(Flash::Cancelled, scene::cancelled(), t));
    }

    /// Shows or updates the conversation look (replacing whatever the pill showed); about 5 times a second.
    pub fn conversation(&self, c: Conversation) {
        Self::with(move |p, t| {
            p.end_preview();
            let ui = &p.ui;
            p.scene.conversation([&c.me, &c.them], [c.me_level, c.them_level], c.seconds, c.text, t, &mut |w| text_width(ui, w));
        });
    }

    /// Hides the conversation look (the pill slides away); a dictation look on screen stays.
    pub fn conversation_end(&self) {
        Self::with(|p, t| {
            if p.scene.mode == scene::Mode::Conversation {
                p.scene.hide(t);
            }
        });
    }

    /// Shows the call prompt for `app` («{app} почав дзвінок»), or replaces the one on screen and starts its 15 s
    /// again (still one answer). Shows with or without the pill; `Pill::on_offer` gets the answer.
    pub fn offer(&self, app: &str) {
        self.ask(offer::Ask::Record(app.to_string()));
    }

    /// The same card asks whether the conversation being recorded is over, as nobody was heard for `minutes`:
    /// `Pill::on_offer` gets true for «Зупинити запис».
    pub fn ask_over(&self, minutes: u64) {
        self.ask(offer::Ask::Over(minutes));
    }

    fn ask(&self, ask: offer::Ask) {
        let t = now();
        on_ui(move || offer::show(&ask, t));
    }

    /// Hides the call prompt without an answer.
    pub fn offer_end(&self) {
        let t = now();
        on_ui(move || offer::end(t));
    }

    /// Draw without the glass (a plain background) from the next time it appears.
    pub fn solid(&self, on: bool) {
        Self::with(move |p, _| p.solid = on);
    }

    /// Place, theme and size for the next time it appears.
    pub fn configure(&self, look: Look) {
        Self::with(move |p, _| match &mut p.held {
            // a preview shows: this look comes back when it ends
            Some(h) => *h = look,
            None => p.look = look,
        });
    }
}

/// The pill as drawn now (RGBA, physical pixels); UI thread only. For checks: the window itself is left out of
/// screen capture.
pub fn snapshot() -> Option<(u32, u32, Vec<u8>)> {
    PILL.with(|p| {
        let p = p.borrow();
        let buf = p.as_ref()?.ui.window().take_snapshot().ok()?;
        Some((buf.width(), buf.height(), buf.as_bytes().to_vec()))
    })
}

pub struct Pill;

impl Pill {
    /// Makes the (hidden) pill on this thread, which must run the Slint event loop. `level`: microphone RMS now;
    /// `on_stop` / `on_cancel`: its buttons were clicked.
    pub fn start(
        level: Box<dyn Fn() -> f32>,
        look: Look,
        on_stop: impl Fn() + 'static,
        on_cancel: impl Fn() + 'static,
    ) -> Result<PillHandle, String> {
        let ui = PillWindow::new().map_err(|e| format!("pill: {e}"))?;
        ui.set_icon_font(icon_font().into());
        ui.set_glyph_cross(scene::CROSS.into());
        ui.set_glyph_stop(scene::STOP.into());
        ui.on_stop_clicked(on_stop);
        ui.on_cancel_clicked(on_cancel);
        ui.window().on_close_requested(|| {
            close_asked();
            slint::CloseRequestResponse::KeepWindowShown
        });
        // the pill sets its own scale (screen scale × its size) each time it appears; Windows' DPI changes would undo it
        ui.window().on_winit_window_event(|_, e| match e {
            winit::event::WindowEvent::ScaleFactorChanged { .. } => slint::winit_030::EventResult::PreventDefault,
            _ => slint::winit_030::EventResult::Propagate,
        });
        ui.set_font_px(scene::FONT_PX);
        ui.set_state_font_px(scene::STATE_FONT_PX);
        ui.show().map_err(|e| format!("pill: {e}"))?;
        offer::start()?;
        let space = text_width(&ui, "x x") - text_width(&ui, "xx");
        PILL.with(|p| {
            *p.borrow_mut() = Some(PillUi {
                ui,
                scene: Scene::new(space),
                hwnd: None,
                timer: slint::Timer::default(),
                level,
                look,
                home: (0, 0),
                size: (0, 0),
                scale: 0.0,
                shown: false,
                solid: false,
                hover: false,
                preview: false,
                held: None,
                laid_conversation: false,
                laid_compact: false,
                work: RECT::default(),
                anchor: (true, false),
                drag: None,
                moved: None,
                now_size: (0, 0),
            })
        });
        PILL.with(|p| {
            if let Some(p) = p.borrow().as_ref() {
                p.ui.on_drag(|k| {
                    PILL.with(|p| {
                        if let Some(p) = p.borrow_mut().as_mut() {
                            p.drag(k);
                        }
                    })
                });
            }
        });
        // winit makes the window once the event loop runs: styles go on at the first tick that finds it
        let t = slint::Timer::default();
        t.start(slint::TimerMode::Repeated, Duration::from_millis(20), || {
            PILL.with(|p| {
                if let Some(p) = p.borrow_mut().as_mut()
                    && p.hwnd.is_none()
                {
                    p.setup();
                }
            })
        });
        std::mem::forget(t); // runs for the program's life; a no-op once set up
        Ok(PillHandle)
    }

    /// `f`: the conversation look's stop button was clicked. UI thread, after `start`; replaces an earlier one.
    pub fn on_conversation_stop(f: impl Fn() + 'static) {
        PILL.with(|p| {
            if let Some(p) = p.borrow().as_ref() {
                p.ui.on_conversation_stop_clicked(f);
            }
        });
    }

    /// `f`: the user dropped the conversation look somewhere else; gets its place as `Look::conv_at` reads it (keep
    /// it for the next recordings). UI thread, after `start`; replaces an earlier one.
    pub fn on_conversation_moved(f: impl Fn(f32, f32) + 'static) {
        PILL.with(|p| {
            if let Some(p) = p.borrow_mut().as_mut() {
                p.moved = Some(Box::new(f));
            }
        });
    }

    /// `f`: the answer to a shown call prompt, once per prompt: true for «Записати», false for «Не зараз» or when
    /// its 15 s ran out; not called after `PillHandle::offer_end`. UI thread, after `start`; replaces an earlier one.
    pub fn on_offer(f: impl Fn(bool) + 'static) {
        offer::set_on_answer(f);
    }
}

impl PillUi {
    fn setup(&mut self) {
        let hwnd = self.ui.window().with_winit_window(|w: &winit::window::Window| match w.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut _)),
            _ => None,
        });
        let Some(Some(hwnd)) = hwnd else { return };
        // SAFETY: style changes on our own window.
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0 | WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) as isize);
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA);
            let _ = ShowWindow(hwnd, SW_HIDE);
            // set here, not only through winit's attributes: they did not reach this window
            let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
            let round = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&round as *const DWM_WINDOW_CORNER_PREFERENCE).cast(), 4);
        }
        self.hwnd = Some(hwnd);
        self.wake();
    }

    /// A state call came: start drawing if the pill was hidden.
    fn wake(&mut self) {
        let Some(hwnd) = self.hwnd else { return };
        if self.scene.mode == scene::Mode::Hidden || self.shown {
            return;
        }
        self.layout();
        // SAFETY: our window.
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        self.shown = true;
        self.timer.start(slint::TimerMode::Repeated, TICK, || {
            PILL.with(|p| {
                if let Some(p) = p.borrow_mut().as_mut() {
                    p.tick();
                }
            })
        });
        self.tick();
    }

    /// Back to the configured look; a pill already on screen moves there at once.
    fn end_preview(&mut self) {
        self.preview = false;
        if let Some(look) = self.held.take()
            && look != self.look
        {
            self.look = look;
            if self.shown {
                self.layout();
            }
        }
    }

    /// Theme, place, size and glass from `look` and the screen with the cursor.
    fn layout(&mut self) {
        let Some(hwnd) = self.hwnd else { return };
        let mut th = theme::read(&self.look.theme);
        th.transparency &= !self.solid;
        let pal = if th.light { scene::LIGHT } else { scene::DARK };
        self.scene.pal = pal;
        self.scene.accent = th.accent;
        self.scene.from_top = self.look.position.starts_with("top");
        let (work, dpi) = screen_under_cursor();
        let conversation = self.scene.mode == scene::Mode::Conversation;
        let compact = conversation && self.scene.compact;
        self.laid_conversation = conversation;
        self.laid_compact = self.scene.compact;
        let size = pill_size(conversation, compact);
        self.ui.set_win_w(size.0);
        self.ui.set_win_h(size.1);
        let (x, y, w, h) = if conversation { conv_place(work, dpi, &self.look, size) } else { place_sized(work, dpi, &self.look, size) };
        if conversation {
            // it slides in from the nearer edge and folds toward its nearer corner
            self.anchor = (x + w / 2 > (work.left + work.right) / 2, y + h / 2 > (work.top + work.bottom) / 2);
            self.scene.from_top = !self.anchor.1;
        }
        self.work = work;
        self.home = (x, y);
        self.size = (w, h);
        self.now_size = (w, h);
        let scale = dpi * self.look.size;
        if scale != self.scale {
            self.scale = scale;
            self.ui.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: scale });
        }
        self.ui.set_accent(rgb(pal.wave));
        self.ui.set_cancel_color(rgb(pal.muted));
        self.ui.set_cancel_sign(rgb(pal.text));
        self.ui.set_me_color(rgb(pal.wave));
        self.ui.set_them_color(rgb(pal.them));
        self.ui.set_meter_track(color(scene::Paint { rgb: pal.muted, alpha: 0.28 }));
        self.ui.set_text_color(rgb(pal.text));
        self.ui.set_label_me(talk::label(0).into());
        self.ui.set_label_them(talk::label(1).into());
        self.ui.set_meter_me(talk::me().into());
        self.ui.set_meter_them(talk::them().into());
        // the acrylic, or a solid background where Windows has none
        let glass = th.transparency && glass::acrylic(hwnd, pal.tint, scene::tint_alpha(pal.tint_alpha, self.look.transparency));
        if !glass {
            glass::off(hwnd);
        }
        self.scene.glass = glass;
        self.ui.set_bg(if glass { Color::from_argb_u8(0, 0, 0, 0) } else { rgb(pal.bg) });
        let border = COLORREF((pal.border & 0xFF) << 16 | (pal.border & 0xFF00) | (pal.border >> 16 & 0xFF));
        // SAFETY: our window; a COLORREF for the border attribute.
        unsafe {
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, (&border as *const COLORREF).cast(), 4);
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA);
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), self.home.0, self.home.1, self.size.0, self.size.1, SWP_NOACTIVATE);
        }
    }

    fn tick(&mut self) {
        let Some(hwnd) = self.hwnd else { return };
        // a preview breathes like a voice instead of listening to the microphone
        let level = if self.preview { 0.05 + 0.04 * (now() * 5.0).sin().abs() as f32 } else { (self.level)() };
        let ui = &self.ui;
        let f = self.scene.frame(now(), level, &mut |w| text_width(ui, w));
        if !f.visible {
            self.timer.stop();
            self.shown = false;
            // SAFETY: our window.
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            self.set_click_through(hwnd, true);
            return;
        }
        let ui = &self.ui;
        ui.set_ring1_r(f.rings[0].0);
        ui.set_ring1(color(f.rings[0].1));
        ui.set_ring2_r(f.rings[1].0);
        ui.set_ring2(color(f.rings[1].1));
        ui.set_dot_r(f.dot_r);
        ui.set_dot(color(f.dot));
        ui.set_state_text(f.state_text.as_str().into());
        ui.set_state_color(color(f.state_paint));
        ui.set_timer(f.timer.as_str().into());
        ui.set_timer_color(color(f.timer_paint));
        let bars: Vec<f32> = f.bars.to_vec();
        let same = ui.get_bars().iter().eq(bars.iter().copied());
        if !same {
            ui.set_bars(ModelRc::new(VecModel::from(bars)));
        }
        ui.set_bar_color(color(f.bar_paint));
        ui.set_wave(f.wave);
        ui.set_countdown(f.countdown);
        ui.set_buttons(f.buttons);
        ui.set_mark_color(rgb(f.mark_rgb));
        match &f.mark {
            Mark::None => ui.set_mark(0),
            Mark::Spinner { arc, track } => {
                ui.set_mark(1);
                ui.set_spin_arc(arc.as_str().into());
                ui.set_spin_track(color(*track));
            }
            Mark::Sign { glyph, k } => {
                ui.set_mark(2);
                ui.set_sign(glyph.to_string().into());
                ui.set_sign_k(*k);
            }
        }
        let words: Vec<WordItem> = f.words.iter().map(|w| WordItem { text: w.text.as_str().into(), x: w.x, y: w.y, color: color(w.paint) }).collect();
        ui.set_words(ModelRc::new(VecModel::from(words)));
        ui.set_conv(f.conversation);
        if f.conversation {
            ui.set_meter_me_w(f.meters[0]);
            ui.set_meter_them_w(f.meters[1]);
            ui.set_label_w(f.label_w);
            let items = |l: &talk::LineOut| -> ModelRc<WordItem> {
                ModelRc::new(VecModel::from(l.words.iter().map(|w| WordItem { text: w.text.as_str().into(), x: w.x, y: w.y, color: color(w.paint) }).collect::<Vec<_>>()))
            };
            ui.set_conv_words(items(&f.lines[0]));
            ui.set_conv_words2(items(&f.lines[1]));
            ui.set_ellipsis_me(f.lines[0].ellipsis);
            ui.set_ellipsis_them(f.lines[1].ellipsis);
        }
        ui.set_compact(f.compact);
        ui.set_fold(f.fold);
        // folding: from the full size to the dot's, toward the corner it keeps
        let (w, h) = if f.compact {
            let d = scene::DOT_SIZE * self.scale;
            let lerp = |a: i32, b: f32| (a as f32 + (b - a as f32) * f.fold).round() as i32;
            (lerp(self.size.0, d), lerp(self.size.1, d))
        } else {
            self.size
        };
        if (w, h) != self.now_size {
            self.now_size = (w, h);
            ui.set_win_w(w as f32 / self.scale);
            ui.set_win_h(h as f32 / self.scale);
        }
        let x = if self.anchor.0 && f.conversation { self.home.0 + self.size.0 - w } else { self.home.0 };
        let y0 = if self.anchor.1 && f.conversation { self.home.1 + self.size.1 - h } else { self.home.1 };
        let y = y0 + (f.dy * self.scale).round() as i32;
        // SAFETY: our window.
        unsafe {
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), (f.alpha * 255.0).round() as u8, LWA_ALPHA);
        }
        let mut c = POINT::default();
        // SAFETY: plain query.
        let _ = unsafe { GetCursorPos(&mut c) };
        let on_pill = match DEMO_HOVER.load(Ordering::Relaxed) {
            0 => c.x >= x && c.x < x + w && c.y >= y && c.y < y + h,
            n => n == 2,
        };
        if f.conversation {
            self.scene.hover(now(), on_pill || self.drag.is_some());
        }
        // clicks go through the pill except on its buttons; the conversation look takes them all (it can be dragged)
        let s = self.scale;
        let over = !self.preview
            && (self.drag.is_some()
                || (f.conversation && on_pill)
                || (f.buttons && on_pill && on_buttons(false, (c.x - x) as f32 / s, (c.y - y) as f32 / s)));
        if over != self.hover {
            self.set_click_through(hwnd, !over);
        }
    }

    /// The conversation look dragged with the mouse: 0 pressed, 1 moved, 2 released. Only the place changes here;
    /// the next frame moves the window (moving it inside the mouse event would deliver that event again).
    fn drag(&mut self, k: i32) {
        let mut c = POINT::default();
        // SAFETY: plain query.
        let _ = unsafe { GetCursorPos(&mut c) };
        match (k, self.drag) {
            (0, _) => self.drag = Some((c, self.home, false)),
            (1, Some((start, home, _))) => {
                let (dx, dy) = (c.x - start.x, c.y - start.y);
                if dx.abs() + dy.abs() < 3 && !self.drag.is_some_and(|d| d.2) {
                    return;
                }
                // kept on the screen under the cursor
                let (work, _) = screen_under_cursor();
                let x = (home.0 + dx).clamp(work.left, (work.right - self.size.0).max(work.left));
                let y = (home.1 + dy).clamp(work.top, (work.bottom - self.size.1).max(work.top));
                self.home = (x, y);
                self.work = work;
                self.drag = Some((start, home, true));
            }
            (2, Some((_, _, moved))) => {
                self.drag = None;
                if moved {
                    let w = self.work;
                    self.anchor = (self.home.0 + self.size.0 / 2 > (w.left + w.right) / 2, self.home.1 + self.size.1 / 2 > (w.top + w.bottom) / 2);
                    let at = conv_share(w, self.home.0, self.home.1, self.size.0, self.size.1);
                    self.look.conv_at = Some(at);
                    if let Some(f) = &self.moved {
                        f(at.0, at.1);
                    }
                }
            }
            _ => {}
        }
    }

    fn set_click_through(&mut self, hwnd: HWND, through: bool) {
        self.hover = !through;
        // SAFETY: style change on our own window.
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let t = WS_EX_TRANSPARENT.0 as isize;
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, if through { ex | t } else { ex & !t });
        }
    }
}

/// Whether a point of the pill (logical, from its corner) is on its buttons: stop and cancel while dictating, the
/// stop in the corner of the conversation look.
pub fn on_buttons(conversation: bool, lx: f32, ly: f32) -> bool {
    let top = PAD + scene::HEADER / 2.0 - BUTTON / 2.0;
    let left = if conversation { WIDTH - PAD - BUTTON } else { WIDTH - PAD - 2.0 * BUTTON - BUTTON_GAP };
    lx >= left && lx < WIDTH - PAD && ly >= top && ly < top + BUTTON
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: RECT = RECT { left: 0, top: 0, right: 1920, bottom: 1040 };

    fn look(position: &str, size: f32, margin: f32) -> Look {
        Look { position: position.into(), size, margin, ..Look::default() }
    }

    #[test]
    fn pill_position_dpi() {
        // 100 %: bottom centre, 140 px above the work area's bottom by default
        assert_eq!(place(WORK, 1.0, &Look::default()), ((1920 - 480) / 2, 1040 - 140 - 137, 480, 137));
        // screen at 150 %: sized and offset in logical pixels (720 × 206 physical)
        assert_eq!(place(WORK, 1.5, &look("bottom-center", 1.0, 140.0)), ((1920 - 720) / 2, 1040 - 210 - 206, 720, 206));
        assert_eq!(place(WORK, 1.5, &look("top-right", 1.0, 60.0)), (1920 - 720 - 45, 90, 720, 206));
        // a second screen left of the main one, with its own work area
        let left = RECT { left: -2560, top: 0, right: 0, bottom: 1400 };
        let (x, y, ..) = place(left, 1.25, &look("bottom-left", 1.0, 90.0));
        assert_eq!((x, y), (-2560 + 38, 1400 - 113 - 171));
    }

    #[test]
    fn pill_size_keeps_the_margin() {
        // 130 %: 624 × 178, still 140 px from the bottom and centred; corners keep their side offset
        assert_eq!(place(WORK, 1.0, &look("bottom-center", 1.3, 140.0)), ((1920 - 624) / 2, 1040 - 140 - 178, 624, 178));
        assert_eq!(place(WORK, 1.0, &look("top-left", 1.3, 140.0)), (30, 140, 624, 178));
        // screen 150 % × size 80 %: 576 × 164 physical, margin by the screen's scale only (100 → 150)
        assert_eq!(place(WORK, 1.5, &look("bottom-right", 0.8, 100.0)), (1920 - 576 - 45, 1040 - 150 - 164, 576, 164));
    }

    #[test]
    fn pill_margin_stays_on_screen() {
        // a margin taller than the screen leaves the pill at the opposite edge, not off screen
        assert_eq!(place(WORK, 1.0, &look("bottom-center", 1.0, 2000.0)).1, 0);
        assert_eq!(place(WORK, 1.0, &look("top-center", 1.0, 2000.0)).1, 1040 - 137);
        assert_eq!(place(WORK, 1.0, &look("bottom-center", 1.0, 0.0)).1, 1040 - 137);
    }

    #[test]
    fn conversation_look_size_and_place() {
        let (w, h) = pill_size(true, false);
        assert_eq!((w, h), (480.0, 114.0), "as wide as dictation, two lines instead of three");
        // same edge rules: bottom centre 140 px up, and at 150 % × 130 % sized by both
        assert_eq!(place_sized(WORK, 1.0, &Look::default(), (w, h)), ((1920 - 480) / 2, 1040 - 140 - 114, 480, 114));
        assert_eq!(place_sized(WORK, 1.5, &look("top-left", 1.3, 60.0), (w, h)), (45, 90, 936, 222));
    }

    #[test]
    fn conversation_look_has_its_own_place() {
        let size = pill_size(true, true);
        assert_eq!(size, (260.0, 62.0), "one row");
        // top right by default, whatever the dictation pill's place
        assert_eq!(conv_place(WORK, 1.0, &Look::default(), size), (1920 - 260 - 16, 16, 260, 62));
        assert_eq!(conv_place(WORK, 1.5, &look("bottom-left", 1.0, 140.0), size), (1920 - 390 - 24, 24, 390, 93));
        // where it was dropped, as a share of the room: the same spot on a screen of another size
        let at = conv_share(WORK, 830, 489, 260, 62);
        assert_eq!(conv_place(WORK, 1.0, &Look { conv_at: Some(at), ..Look::default() }, size), (830, 489, 260, 62));
        let other = RECT { left: -2560, top: 0, right: 0, bottom: 1400 };
        let (x, y, ..) = conv_place(other, 1.0, &Look { conv_at: Some((1.0, 0.5)), ..Look::default() }, size);
        assert_eq!((x, y), (-260, (1400 - 62) / 2));
        // a share out of range stays on screen
        assert_eq!(conv_place(WORK, 1.0, &Look { conv_at: Some((7.0, -1.0)), ..Look::default() }, size), (1920 - 260, 0, 260, 62));
    }

    #[test]
    fn only_the_buttons_take_clicks() {
        // dictation: stop (408..432) and cancel (440..464) across the header's middle
        assert!(on_buttons(false, 420.0, 31.0) && on_buttons(false, 452.0, 31.0));
        assert!(!on_buttons(false, 400.0, 31.0) && !on_buttons(false, 420.0, 60.0));
        // conversation: only the stop in the corner; the meters left of it let clicks through
        assert!(on_buttons(true, 452.0, 31.0));
        assert!(!on_buttons(true, 420.0, 31.0) && !on_buttons(true, 452.0, 80.0));
    }
}
