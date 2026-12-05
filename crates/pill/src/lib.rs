//! The recording pill window: always on top, never takes the focus, lets clicks through except on its stop and cancel
//! buttons, left out of screen capture, on the screen with the cursor. `Pill::start` runs on the UI thread (Slint's);
//! `PillHandle` works from any thread.

pub mod glass;
pub mod scene;
pub mod theme;

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::{WinitWindowAccessor, winit};
use slint::{Color, ComponentHandle, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DWM_WINDOW_CORNER_PREFERENCE, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateFontW, DeleteDC, DeleteObject, GetMonitorInfoW, GetTextExtentPoint32W, HDC, HFONT, HGDIOBJ, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromPoint, SelectObject,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetCursorPos, GetWindowLongPtrW, HWND_TOPMOST, LWA_ALPHA, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOSIZE, SetLayeredWindowAttributes,
    SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos, ShowWindow, WDA_EXCLUDEFROMCAPTURE, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};
use windows::core::w;

use scene::{BUTTON, BUTTON_GAP, Flash, HEIGHT, Mark, PAD, Paint, Scene, WIDTH};

slint::include_modules!();

pub const TITLE: &str = "tinyasr-pill";
const TICK: Duration = Duration::from_millis(25);
/// how often the glass looks at the screen under it again (each picture also waits for the screen's refresh)
const GLASS_EVERY: Duration = Duration::from_millis(25);

/// Selects the software renderer and the pill's window attributes (other windows keep the defaults). Call once,
/// before any window is made.
pub fn select_backend() -> Result<(), String> {
    use winit::platform::windows::{CornerPreference, WindowAttributesExtWindows};
    slint::BackendSelector::new()
        .renderer_name("software".into())
        .with_winit_window_attributes_hook(|a| {
            if a.title != TITLE {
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

/// Runs the UI until `quit` (no window needs to be open).
pub fn run() -> Result<(), String> {
    slint::run_event_loop_until_quit().map_err(|e| format!("Slint: {e}"))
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

/// Text widths in the pill's font (GDI, logical pixels; the drawn font may differ by a pixel or two per word).
struct Measure {
    dc: HDC,
    font: HFONT,
    old: HGDIOBJ,
}

impl Measure {
    fn new() -> Measure {
        // SAFETY: a memory DC with our font selected, released in drop.
        unsafe {
            let dc = CreateCompatibleDC(None);
            let font = CreateFontW(-(scene::FONT_PX as i32), 0, 0, 0, 400, 0, 0, 0, Default::default(), Default::default(), Default::default(), Default::default(), 0, w!("Segoe UI"));
            let old = SelectObject(dc, font.into());
            Measure { dc, font, old }
        }
    }

    fn width(&self, s: &str) -> f32 {
        let t: Vec<u16> = s.encode_utf16().collect();
        let mut sz = Default::default();
        // SAFETY: our DC, a valid string.
        let _ = unsafe { GetTextExtentPoint32W(self.dc, &t, &mut sz) };
        sz.cx as f32 + 1.0 // the drawn font may be a little wider
    }
}

impl Drop for Measure {
    fn drop(&mut self) {
        // SAFETY: made in new().
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.font.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// Where the pill goes: `position` ("bottom-center", "top-left", …) inside the work area `work` of a screen with
/// `scale` (1.0 = 96 dpi). Physical pixels.
pub fn place(work: RECT, scale: f32, position: &str) -> (i32, i32) {
    let (w, h) = ((WIDTH * scale).round() as i32, (HEIGHT * scale).round() as i32);
    let side = (scene::SIDE_OFFSET * scale).round() as i32;
    let x = match position.rsplit('-').next() {
        Some("left") => work.left + side,
        Some("right") => work.right - w - side,
        _ => (work.left + work.right - w) / 2,
    };
    let y = if position.starts_with("top") { work.top + (scene::TOP_OFFSET * scale).round() as i32 } else { work.bottom - (scene::BOTTOM_OFFSET * scale).round() as i32 - h };
    (x, y)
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

/// What the glass thread works on.
#[derive(Default)]
struct GlassJob {
    rect: Option<RECT>,
    tint: u32,
    share: f32,
}

struct PillUi {
    ui: PillWindow,
    scene: Scene,
    hwnd: Option<HWND>,
    timer: slint::Timer,
    measure: Measure,
    level: Box<dyn Fn() -> f32>,
    position: String,
    theme: String,
    home: (i32, i32),
    scale: f32,
    shown: bool,
    solid: bool,
    hover: bool,
    glass: Arc<Mutex<GlassJob>>,
    glass_wake: Arc<AtomicBool>,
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
                    p.wake();
                }
            })
        });
    }

    pub fn recording(&self) {
        Self::with(|p, t| p.scene.recording(t));
    }

    pub fn text(&self, sure: &str, draft: &str) {
        let (s, d) = (sure.to_string(), draft.to_string());
        Self::with(move |p, t| p.scene.text(&s, &d, t));
    }

    pub fn processing(&self) {
        Self::with(|p, t| p.scene.processing(t));
    }

    pub fn success(&self) {
        Self::with(|p, t| p.scene.flash(Flash::Success, scene::DONE, t));
    }

    pub fn failure(&self, message: &str) {
        let m = message.to_string();
        Self::with(move |p, t| p.scene.flash(Flash::Failure, &m, t));
    }

    pub fn cancelled(&self) {
        Self::with(|p, t| p.scene.flash(Flash::Cancelled, scene::CANCELLED, t));
    }

    /// Draw without the glass (a plain background) from the next time it appears.
    pub fn solid(&self, on: bool) {
        Self::with(move |p, _| p.solid = on);
    }

    /// Position ("bottom-center", …) and theme ("auto", "light", "dark") for the next time it appears.
    pub fn configure(&self, position: &str, theme: &str) {
        let (pos, th) = (position.to_string(), theme.to_string());
        Self::with(move |p, _| {
            p.position = pos;
            p.theme = th;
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
        position: &str,
        theme: &str,
        on_stop: impl Fn() + 'static,
        on_cancel: impl Fn() + 'static,
    ) -> Result<PillHandle, String> {
        let ui = PillWindow::new().map_err(|e| format!("pill: {e}"))?;
        ui.on_stop_clicked(on_stop);
        ui.on_cancel_clicked(on_cancel);
        ui.set_font_px(scene::FONT_PX);
        ui.set_state_font_px(scene::STATE_FONT_PX);
        ui.show().map_err(|e| format!("pill: {e}"))?;
        let measure = Measure::new();
        let space = measure.width(" ") - 1.0;
        let glass = Arc::new(Mutex::new(GlassJob::default()));
        let glass_wake = Arc::new(AtomicBool::new(false));
        glass_thread(ui.as_weak(), glass.clone(), glass_wake.clone());
        PILL.with(|p| {
            *p.borrow_mut() = Some(PillUi {
                ui,
                scene: Scene::new(space),
                hwnd: None,
                timer: slint::Timer::default(),
                measure,
                level,
                position: position.into(),
                theme: theme.into(),
                home: (0, 0),
                scale: 1.0,
                shown: false,
                solid: false,
                hover: false,
                glass,
                glass_wake,
            })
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
}

fn glass_thread(weak: slint::Weak<PillWindow>, job: Arc<Mutex<GlassJob>>, wake: Arc<AtomicBool>) {
    std::thread::Builder::new()
        .name("pill-glass".into())
        .spawn(move || {
            loop {
                let (rect, tint, share) = match job.lock() {
                    Ok(g) => (g.rect, g.tint, g.share),
                    Err(_) => return,
                };
                let Some(r) = rect else {
                    // idle until the pill shows again
                    while !wake.swap(false, Ordering::SeqCst) {
                        std::thread::park_timeout(Duration::from_millis(500));
                    }
                    continue;
                };
                let t0 = Instant::now();
                if let Some(pic) = glass::grab(r, tint, share) {
                    let w = weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = w.upgrade() {
                            let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(pic.w, pic.h);
                            buf.make_mut_bytes().copy_from_slice(&pic.rgba);
                            ui.set_glass(slint::Image::from_rgba8(buf));
                        }
                    });
                }
                std::thread::sleep(GLASS_EVERY.saturating_sub(t0.elapsed()));
            }
        })
        .expect("glass thread");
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
        let mut th = theme::read(&self.theme);
        th.transparency &= !self.solid;
        let pal = if th.light { scene::LIGHT } else { scene::DARK };
        self.scene.pal = pal;
        self.scene.accent = th.accent;
        self.scene.glass = th.transparency;
        self.scene.from_top = self.position.starts_with("top");
        let (work, scale) = screen_under_cursor();
        self.scale = scale;
        self.home = place(work, scale, &self.position);
        let (w, h) = ((WIDTH * scale).round() as i32, (HEIGHT * scale).round() as i32);
        let rect = RECT { left: self.home.0, top: self.home.1, right: self.home.0 + w, bottom: self.home.1 + h };
        self.ui.set_bg(rgb(pal.bg));
        self.ui.set_accent(rgb(th.accent));
        self.ui.set_cancel_color(rgb(pal.muted));
        self.ui.set_cancel_sign(rgb(pal.text));
        self.ui.set_show_glass(th.transparency);
        if th.transparency {
            // the first picture before the pill shows, so it never appears without its glass
            if let Some(pic) = glass::grab(rect, pal.tint, pal.tint_share) {
                let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(pic.w, pic.h);
                buf.make_mut_bytes().copy_from_slice(&pic.rgba);
                self.ui.set_glass(slint::Image::from_rgba8(buf));
            }
        }
        if let Ok(mut g) = self.glass.lock() {
            *g = GlassJob { rect: th.transparency.then_some(rect), tint: pal.tint, share: pal.tint_share };
        }
        self.glass_wake.store(true, Ordering::SeqCst);
        let border = COLORREF((pal.border & 0xFF) << 16 | (pal.border & 0xFF00) | (pal.border >> 16 & 0xFF));
        // SAFETY: our window; a COLORREF for the border attribute.
        unsafe {
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, (&border as *const COLORREF).cast(), 4);
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA);
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), self.home.0, self.home.1, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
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

    fn tick(&mut self) {
        let Some(hwnd) = self.hwnd else { return };
        let level = (self.level)();
        let m = &self.measure;
        let f = self.scene.frame(now(), level, &mut |w| m.width(w));
        if !f.visible {
            self.timer.stop();
            self.shown = false;
            if let Ok(mut g) = self.glass.lock() {
                g.rect = None;
            }
            // SAFETY: our window.
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            self.set_click_through(hwnd, true);
            return;
        }
        let ui = &self.ui;
        ui.set_glass_y(-f.dy);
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
        ui.set_buttons(f.buttons);
        ui.set_mark_color(rgb(f.mark_rgb));
        match &f.mark {
            Mark::None => ui.set_mark(0),
            Mark::Spinner { arc, track } => {
                ui.set_mark(1);
                ui.set_spin_arc(arc.as_str().into());
                ui.set_spin_track(color(*track));
            }
            Mark::Sign { disc, path } => {
                ui.set_mark(2);
                ui.set_disc(*disc);
                ui.set_sign(path.as_str().into());
            }
        }
        let words: Vec<WordItem> = f.words.iter().map(|w| WordItem { text: w.text.as_str().into(), x: w.x, y: w.y, color: color(w.paint) }).collect();
        ui.set_words(ModelRc::new(VecModel::from(words)));
        let y = self.home.1 + (f.dy * self.scale).round() as i32;
        // SAFETY: our window.
        unsafe {
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), self.home.0, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), (f.alpha * 255.0).round() as u8, LWA_ALPHA);
        }
        if let Ok(mut g) = self.glass.lock() {
            // the picture is of the pill's place; while it slides it keeps the last one
            if f.dy == 0.0 && f.glass {
                let (w, h) = ((WIDTH * self.scale).round() as i32, (HEIGHT * self.scale).round() as i32);
                g.rect = Some(RECT { left: self.home.0, top: self.home.1, right: self.home.0 + w, bottom: self.home.1 + h });
            } else {
                g.rect = None;
            }
        }
        self.glass_wake.store(true, Ordering::SeqCst);
        // clicks go through the pill except on its buttons
        let over = f.buttons && self.cursor_on_buttons(hwnd, y);
        if over != self.hover {
            self.set_click_through(hwnd, !over);
        }
    }

    fn cursor_on_buttons(&self, _hwnd: HWND, y: i32) -> bool {
        let mut c = POINT::default();
        // SAFETY: plain query.
        let _ = unsafe { GetCursorPos(&mut c) };
        let s = self.scale;
        let (lx, ly) = ((c.x - self.home.0) as f32 / s, (c.y - y) as f32 / s);
        let top = PAD + scene::HEADER / 2.0 - BUTTON / 2.0;
        let left = WIDTH - PAD - 2.0 * BUTTON - BUTTON_GAP;
        lx >= left && lx < WIDTH - PAD && ly >= top && ly < top + BUTTON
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

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: RECT = RECT { left: 0, top: 0, right: 1920, bottom: 1040 };

    #[test]
    fn pill_position_dpi() {
        // 100 %: bottom centre, 90 px above the work area's bottom
        assert_eq!(place(WORK, 1.0, "bottom-center"), ((1920 - 480) / 2, 1040 - 90 - 137));
        // 150 %: sized and offset in logical pixels (720 × 206 physical)
        assert_eq!(place(WORK, 1.5, "bottom-center"), ((1920 - 720) / 2, 1040 - 135 - 206));
        assert_eq!(place(WORK, 1.5, "top-right"), (1920 - 720 - 45, 90));
        // a second screen left of the main one, with its own work area
        let left = RECT { left: -2560, top: 0, right: 0, bottom: 1400 };
        let (x, y) = place(left, 1.25, "bottom-left");
        assert_eq!((x, y), (-2560 + 38, 1400 - 113 - 171));
    }
}
