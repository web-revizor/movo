//! The call prompt: a small glass card near the pill's place, «{app} почав дзвінок / Записати розмову?» with a
//! countdown ring and two buttons. Its own window (so it shows with or without the pill), styled like the pill: on
//! top, never takes the focus, left out of screen capture, clicks pass through except on its buttons. When the pill
//! is on screen where the card would stand, the card moves past it. The pure parts (timing, layout, hit-testing) come
//! first; the window glue after them. Sizes are logical pixels unless said otherwise.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::ComponentHandle;
use slint::winit_030::{WinitWindowAccessor, winit};
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DWM_WINDOW_CORNER_PREFERENCE, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetCursorPos, GetWindowLongPtrW, HWND_TOPMOST, LWA_ALPHA, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SetLayeredWindowAttributes, SetWindowDisplayAffinity,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, WDA_EXCLUDEFROMCAPTURE, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};

use crate::scene::{self, SLIDE_PX, SLIDE_S, ease_out};
use crate::{Look, OfferWindow, PILL, TICK, color, glass, now, place_sized, rgb, theme};

pub const TITLE: &str = "movo-offer";
/// How long the prompt waits for an answer; then it counts as «Не зараз».
pub const OFFER_S: f64 = 15.0;

pub const W: f32 = 320.0;
pub const PAD_X: f32 = 14.0;
pub const PAD_Y: f32 = 12.0;
pub const TITLE_H: f32 = 20.0;
pub const QUESTION_H: f32 = 18.0;
pub const RING: f32 = 18.0;
/// Between the text and the ring.
pub const RING_GAP: f32 = 10.0;
pub const ROW_GAP: f32 = 10.0;
pub const BUTTON_H: f32 = 30.0;
pub const BUTTON_GAP: f32 = 8.0;
/// Inside a button, left and right of its label.
pub const BUTTON_PAD: f32 = 16.0;
pub const BUTTON_MIN: f32 = 84.0;
pub const BUTTONS_Y: f32 = PAD_Y + TITLE_H + QUESTION_H + ROW_GAP;
pub const H: f32 = BUTTONS_Y + BUTTON_H + PAD_Y;
/// Between the card and a pill on screen next to it.
pub const STACK_GAP: f32 = 12.0;
pub const TITLE_PX: f32 = 14.0;
pub const QUESTION_PX: f32 = 12.5;
pub const BUTTON_PX: f32 = 13.0;
/// Share of the way to its place the card moves each tick when the pill pushes it aside.
const MOVE_EASE: f32 = 0.3;

/// What the card asks.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// this program started a call: record it?
    Record(String),
    /// nobody was heard for this many minutes: stop the recording?
    Over(u64),
}

/// The card's words; `yes` is the red button.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Words {
    pub title: String,
    pub question: String,
    pub no: &'static str,
    pub yes: &'static str,
}

impl Ask {
    pub fn words(&self) -> Words {
        use texts::{tr, trf};
        match self {
            Ask::Record(app) => Words { title: trf("{} почав дзвінок", &[app]), question: tr("Записати розмову?").into(), no: tr("Не зараз"), yes: tr("Записати") },
            Ask::Over(minutes) => Words { title: tr("Розмова закінчилася?").into(), question: trf("Уже {} хв нікого не чути", &[minutes]), no: tr("Ще триває"), yes: tr("Зупинити запис") },
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// The two buttons, right-aligned on the bottom row, each as wide as its label needs (`*_text`: label widths).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Buttons {
    pub not_now: Rect,
    pub record: Rect,
}

pub fn buttons(not_now_text: f32, record_text: f32) -> Buttons {
    let width = |t: f32| (t + 2.0 * BUTTON_PAD).ceil().max(BUTTON_MIN);
    let rw = width(record_text);
    let record = Rect { x: W - PAD_X - rw, y: BUTTONS_Y, w: rw, h: BUTTON_H };
    let nw = width(not_now_text);
    // labels too long for the card: «Не зараз» keeps at least its pad from the left edge
    let nx = (record.x - BUTTON_GAP - nw).max(PAD_X);
    let not_now = Rect { x: nx, y: BUTTONS_Y, w: (record.x - BUTTON_GAP - nx).min(nw), h: BUTTON_H };
    Buttons { not_now, record }
}

/// Which button a point of the card is on: `Some(true)` Записати, `Some(false)` Не зараз, `None` neither.
pub fn hit(b: &Buttons, x: f32, y: f32) -> Option<bool> {
    if b.record.contains(x, y) {
        Some(true)
    } else if b.not_now.contains(x, y) {
        Some(false)
    } else {
        None
    }
}

/// The share of the waiting time left (1 → 0) for a prompt shown at `since`.
pub fn time_left(since: f64, now: f64) -> f32 {
    (1.0 - (now - since) / OFFER_S).clamp(0.0, 1.0) as f32
}

/// The countdown ring's arc for `left` (1 → 0): it starts full and empties clockwise from the top. Empty: nothing.
pub fn ring_arc(left: f32) -> String {
    if left <= 0.0 {
        return String::new();
    }
    let c = RING / 2.0;
    scene::arc_path(c, c, c - 2.0, 90.0, 359.9 * left.min(1.0) as f64)
}

/// Where the card goes, physical pixels (x, y, width, height): at the pill's place by the `look`'s rules, inside the
/// work area `work` of a screen with `dpi`; with the pill on screen at `pill` (x, y, width, height) where the card
/// would overlap it, past the pill away from the screen edge.
pub fn place(work: RECT, dpi: f32, look: &Look, pill: Option<WinRect>) -> WinRect {
    let (x, y, w, h) = place_sized(work, dpi, look, (W, H));
    let Some((px, py, pw, ph)) = pill else { return (x, y, w, h) };
    let overlaps = x < px + pw && px < x + w && y < py + ph && py < y + h;
    if !overlaps {
        return (x, y, w, h);
    }
    let gap = (STACK_GAP * dpi).round() as i32;
    let y = if look.position.starts_with("top") { py + ph + gap } else { py - gap - h };
    (x, y.clamp(work.top, (work.bottom - h).max(work.top)), w, h)
}

/// The prompt's life: shown, answered once (a button or the timeout), sliding in and out.
#[derive(Clone, Debug, Default)]
pub struct Prompt {
    /// shown and not answered yet: since when (the countdown's start)
    waiting: Option<f64>,
    /// (start, appearing)
    slide: Option<(f64, bool)>,
    visible: bool,
}

/// One drawn moment of the prompt.
#[derive(Clone, Debug, PartialEq)]
pub struct PromptFrame {
    pub visible: bool,
    /// offset from its place while sliding (logical, towards the screen edge) and opacity
    pub dy: f32,
    pub alpha: f32,
    pub left: f32,
    /// its buttons answer now
    pub live: bool,
    /// the waiting time ran out at this frame: the answer «Не зараз» is due
    pub timed_out: bool,
}

impl Prompt {
    /// Hidden or on its way out: showing again slides it in.
    pub fn is_away(&self) -> bool {
        !self.visible || matches!(self.slide, Some((_, false)))
    }

    /// Shows the prompt, or keeps it on screen with the countdown started again.
    pub fn show(&mut self, now: f64) {
        if self.is_away() {
            self.slide = Some((now, true));
        }
        self.visible = true;
        self.waiting = Some(now);
    }

    /// A button was clicked: true if this prompt still waited for its answer (it slides away then).
    pub fn answer(&mut self, now: f64) -> bool {
        let waited = self.waiting.take().is_some();
        if waited {
            self.leave(now);
        }
        waited
    }

    /// Hidden without an answer.
    pub fn end(&mut self, now: f64) {
        self.waiting = None;
        self.leave(now);
    }

    fn leave(&mut self, now: f64) {
        if !self.is_away() {
            self.slide = Some((now, false));
        }
    }

    /// `from_top`: the card stands at the top of the screen and slides from above.
    pub fn frame(&mut self, now: f64, from_top: bool) -> PromptFrame {
        let mut timed_out = false;
        if let Some(since) = self.waiting
            && now - since >= OFFER_S
        {
            self.waiting = None;
            self.leave(now);
            timed_out = true;
        }
        let (mut dy, mut alpha) = (0.0, 1.0);
        if let Some((start, appearing)) = self.slide {
            let k = (now - start) / SLIDE_S;
            let e = ease_out(if appearing { k } else { 1.0 - k });
            dy = (SLIDE_PX * (1.0 - e)).round() * if from_top { -1.0 } else { 1.0 };
            alpha = e;
            if k >= 1.0 {
                self.slide = None;
                if !appearing {
                    self.visible = false;
                }
            }
        }
        let left = self.waiting.map_or(0.0, |s| time_left(s, now));
        PromptFrame { visible: self.visible, dy, alpha, left, live: self.waiting.is_some() && self.slide.is_none(), timed_out }
    }
}

// ---- the window ----

struct OfferUi {
    ui: OfferWindow,
    hwnd: Option<HWND>,
    timer: slint::Timer,
    prompt: Prompt,
    on_answer: Option<Rc<dyn Fn(bool)>>,
    words: Words,
    buttons: Buttons,
    look: Look,
    work: RECT,
    dpi: f32,
    /// where the window stands now (physical, without the slide), and its size
    pos: (i32, f32),
    size: (i32, i32),
    scale: f32,
    from_top: bool,
    shown: bool,
    hover: bool,
}

thread_local! {
    static OFFER: RefCell<Option<OfferUi>> = const { RefCell::new(None) };
}

/// Checks (`QUIET_WINDOWS`) keep the card this far left of its place, off every screen.
pub const QUIET_SHIFT: i32 = -30000;

fn quiet_shift() -> i32 {
    static QUIET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *QUIET.get_or_init(|| std::env::var_os(crate::QUIET_WINDOWS).is_some()) { QUIET_SHIFT } else { 0 }
}

/// Makes the (hidden) prompt window; UI thread, from `Pill::start`.
pub(crate) fn start() -> Result<(), String> {
    let ui = OfferWindow::new().map_err(|e| format!("offer: {e}"))?;
    ui.on_answered(clicked);
    ui.window().on_close_requested(|| {
        crate::close_asked();
        slint::CloseRequestResponse::KeepWindowShown
    });
    ui.window().on_winit_window_event(|_, e| match e {
        winit::event::WindowEvent::ScaleFactorChanged { .. } => slint::winit_030::EventResult::PreventDefault,
        _ => slint::winit_030::EventResult::Propagate,
    });
    ui.set_pad_x(PAD_X);
    ui.set_pad_y(PAD_Y);
    ui.set_title_h(TITLE_H);
    ui.set_question_h(QUESTION_H);
    ui.set_ring_size(RING);
    ui.set_title_w(W - 2.0 * PAD_X - RING - RING_GAP);
    ui.set_buttons_y(BUTTONS_Y);
    ui.set_button_h(BUTTON_H);
    ui.set_title_px(TITLE_PX);
    ui.set_question_px(QUESTION_PX);
    ui.set_button_px(BUTTON_PX);
    ui.set_win_w(W);
    ui.set_win_h(H);
    ui.show().map_err(|e| format!("offer: {e}"))?;
    OFFER.with(|o| {
        *o.borrow_mut() = Some(OfferUi {
            ui,
            hwnd: None,
            timer: slint::Timer::default(),
            prompt: Prompt::default(),
            on_answer: None,
            words: Words::default(),
            buttons: Buttons::default(),
            look: Look::default(),
            work: RECT::default(),
            dpi: 1.0,
            pos: (0, 0.0),
            size: (0, 0),
            scale: 0.0,
            from_top: false,
            shown: false,
            hover: false,
        })
    });
    let t = slint::Timer::default();
    t.start(slint::TimerMode::Repeated, Duration::from_millis(20), || {
        OFFER.with(|o| {
            if let Ok(mut o) = o.try_borrow_mut()
                && let Some(o) = o.as_mut()
                && o.hwnd.is_none()
            {
                o.setup();
            }
        })
    });
    std::mem::forget(t); // a no-op once set up
    Ok(())
}

pub(crate) fn set_on_answer(f: impl Fn(bool) + 'static) {
    OFFER.with(|o| {
        if let Some(o) = o.borrow_mut().as_mut() {
            o.on_answer = Some(Rc::new(f));
        }
    });
}

/// Shows or replaces the prompt; UI thread.
pub(crate) fn show(ask: &Ask, t: f64) {
    OFFER.with(|o| {
        if let Some(o) = o.borrow_mut().as_mut() {
            let words = ask.words();
            o.ui.set_title_text(words.title.as_str().into());
            o.ui.set_question(words.question.as_str().into());
            o.ui.set_not_now(words.no.into());
            o.ui.set_record(words.yes.into());
            let other = (o.words.no, o.words.yes) != (words.no, words.yes);
            o.words = words;
            let away = o.prompt.is_away();
            o.prompt.show(t);
            if away || other || !o.shown {
                o.layout();
            }
            o.wake();
        }
    });
}

/// Hides the prompt without an answer; UI thread.
pub(crate) fn end(t: f64) {
    OFFER.with(|o| {
        if let Some(o) = o.borrow_mut().as_mut() {
            o.prompt.end(t);
        }
    });
}

/// A button of the card: the answer goes out once per shown prompt.
fn clicked(yes: bool) {
    let f = OFFER.with(|o| {
        let mut o = o.try_borrow_mut().ok()?;
        let o = o.as_mut()?;
        if o.prompt.answer(now()) { o.on_answer.clone() } else { None }
    });
    if let Some(f) = f {
        f(yes);
    }
}

/// The prompt as drawn now (RGBA, physical pixels); UI thread only. For checks.
pub fn snapshot() -> Option<(u32, u32, Vec<u8>)> {
    OFFER.with(|o| {
        let o = o.borrow();
        let buf = o.as_ref()?.ui.window().take_snapshot().ok()?;
        Some((buf.width(), buf.height(), buf.as_bytes().to_vec()))
    })
}

/// The buttons' places on the card as laid out now (for checks).
pub fn laid_buttons() -> Buttons {
    OFFER.with(|o| o.borrow().as_ref().map(|o| o.buttons).unwrap_or_default())
}

/// The pill's look and solid setting, and its rectangle while it is on screen (not sliding away).
/// x, y, width, height; physical pixels.
type WinRect = (i32, i32, i32, i32);

fn pill_state() -> Option<(Look, bool, Option<WinRect>)> {
    PILL.with(|p| {
        let p = p.try_borrow().ok()?;
        let p = p.as_ref()?;
        let look = p.held.clone().unwrap_or_else(|| p.look.clone());
        let on = p.shown && !p.scene.is_away();
        Some((look, p.solid, on.then_some((p.home.0, p.home.1, p.size.0, p.size.1))))
    })
}

impl OfferUi {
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
            let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
            let round = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&round as *const DWM_WINDOW_CORNER_PREFERENCE).cast(), 4);
        }
        self.hwnd = Some(hwnd);
        self.wake();
    }

    fn wake(&mut self) {
        let Some(hwnd) = self.hwnd else { return };
        if self.shown || !self.prompt.visible {
            return;
        }
        if self.scale == 0.0 {
            self.layout();
        }
        // SAFETY: our window.
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        self.shown = true;
        self.timer.start(slint::TimerMode::Repeated, TICK, || {
            let f = OFFER.with(|o| {
                let mut o = o.try_borrow_mut().ok()?;
                o.as_mut()?.tick()
            });
            if let Some(f) = f {
                f(false);
            }
        });
        self.tick();
    }

    /// Theme, size, buttons and place from the pill's look and the screen with the cursor.
    fn layout(&mut self) {
        let Some(hwnd) = self.hwnd else { return };
        let (look, solid, pill) = pill_state().unwrap_or((Look::default(), false, None));
        let mut th = theme::read(&look.theme);
        th.transparency &= !solid;
        let pal = if th.light { scene::LIGHT } else { scene::DARK };
        self.from_top = look.position.starts_with("top");
        let (work, dpi) = crate::screen_under_cursor();
        (self.work, self.dpi) = (work, dpi);
        let scale = dpi * look.size;
        if scale != self.scale {
            self.scale = scale;
            self.ui.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: scale });
        }
        self.look = look;
        let measure = |ui: &OfferWindow, s: &str, bold: bool| {
            ui.set_measure_text(s.into());
            if bold { ui.get_measured_bold() } else { ui.get_measured() }
        };
        self.buttons = buttons(measure(&self.ui, self.words.no, false), measure(&self.ui, self.words.yes, true));
        let b = self.buttons;
        self.ui.set_not_now_x(b.not_now.x);
        self.ui.set_not_now_w(b.not_now.w);
        self.ui.set_record_x(b.record.x);
        self.ui.set_record_w(b.record.w);
        self.ui.set_text_color(rgb(pal.text));
        self.ui.set_muted(rgb(pal.draft));
        self.ui.set_ghost_hover(color(scene::Paint { rgb: pal.muted, alpha: 0.22 }));
        self.ui.set_ring_track(color(scene::Paint { rgb: pal.muted, alpha: 0.3 }));
        self.ui.set_ring_color(rgb(th.accent));
        self.ui.set_record_color(rgb(scene::RED));
        self.ui.set_record_hover(rgb(scene::mix(scene::RED, 0xffffff, 0.15)));
        let glass = th.transparency && glass::acrylic(hwnd, pal.tint, scene::tint_alpha(pal.tint_alpha, self.look.transparency));
        if !glass {
            glass::off(hwnd);
        }
        self.ui.set_bg(if glass { slint::Color::from_argb_u8(0, 0, 0, 0) } else { rgb(pal.bg) });
        let border = COLORREF((pal.border & 0xFF) << 16 | (pal.border & 0xFF00) | (pal.border >> 16 & 0xFF));
        let (x, y, w, h) = place(work, dpi, &self.look, pill);
        self.pos = (x, y as f32);
        self.size = (w, h);
        // SAFETY: our window; a COLORREF for the border attribute.
        unsafe {
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, (&border as *const COLORREF).cast(), 4);
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA);
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x + quiet_shift(), y, w, h, SWP_NOACTIVATE);
        }
    }

    /// One frame; returns the answer callback when the waiting time ran out (called after the borrow ends).
    fn tick(&mut self) -> Option<Rc<dyn Fn(bool)>> {
        let hwnd = self.hwnd?;
        let f = self.prompt.frame(now(), self.from_top);
        let due = if f.timed_out { self.on_answer.clone() } else { None };
        if !f.visible {
            self.timer.stop();
            self.shown = false;
            // SAFETY: our window.
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            self.set_click_through(hwnd, true);
            return due;
        }
        self.ui.set_ring_arc(ring_arc(f.left).into());
        // the pill coming or going moves the card out of its way, smoothly
        let pill = pill_state().and_then(|s| s.2);
        let target = place(self.work, self.dpi, &self.look, pill).1 as f32;
        let d = target - self.pos.1;
        self.pos.1 = if d.abs() < 1.0 { target } else { self.pos.1 + d * MOVE_EASE };
        let y = (self.pos.1 + f.dy * self.scale).round() as i32;
        // SAFETY: our window.
        unsafe {
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), self.pos.0 + quiet_shift(), y, self.size.0, self.size.1, SWP_NOACTIVATE);
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), (f.alpha * 255.0).round() as u8, LWA_ALPHA);
        }
        let over = f.live && self.cursor_on_buttons(y);
        if over != self.hover {
            self.set_click_through(hwnd, !over);
        }
        due
    }

    fn cursor_on_buttons(&self, y: i32) -> bool {
        let mut c = POINT::default();
        // SAFETY: plain query.
        let _ = unsafe { GetCursorPos(&mut c) };
        let s = self.scale;
        hit(&self.buttons, (c.x - self.pos.0 - quiet_shift()) as f32 / s, (c.y - y) as f32 / s).is_some()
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
    fn card_size() {
        assert_eq!((W, H), (320.0, 102.0));
    }

    #[test]
    fn countdown_empties_in_15_s() {
        assert_eq!(time_left(10.0, 10.0), 1.0);
        assert!((time_left(10.0, 17.5) - 0.5).abs() < 1e-6);
        assert_eq!(time_left(10.0, 25.0), 0.0);
        assert_eq!(time_left(10.0, 99.0), 0.0, "never below empty");
        assert!(ring_arc(1.0).starts_with("M 9.00 2.00 A 7.00 7.00 0 1 0"), "full ring from the top: {}", ring_arc(1.0));
        assert!(ring_arc(0.25).contains(" 0 0 0 "), "a quarter left: small arc");
        assert_eq!(ring_arc(0.0), "");
    }

    #[test]
    fn prompt_times_out_once() {
        let mut p = Prompt::default();
        p.show(1.0);
        let f = p.frame(1.0, false);
        assert!(f.visible && f.alpha == 0.0 && f.dy == SLIDE_PX && !f.live, "slides in from below");
        let f = p.frame(1.0 + SLIDE_S + 0.01, false);
        assert!(f.live && f.alpha == 1.0 && f.dy == 0.0);
        assert!(!p.frame(1.0 + OFFER_S - 0.01, false).timed_out);
        let f = p.frame(1.0 + OFFER_S, false);
        assert!(f.timed_out && !f.live && f.left == 0.0);
        assert!(!p.frame(1.0 + OFFER_S + 0.05, false).timed_out, "the timeout comes once");
        assert!(!p.answer(1.0 + OFFER_S + 0.06), "a late click is not a second answer");
        assert!(!p.frame(1.0 + OFFER_S + SLIDE_S + 0.01, false).visible, "gone after sliding away");
    }

    #[test]
    fn answer_once_and_end_gives_none() {
        let mut p = Prompt::default();
        p.show(0.0);
        p.frame(1.0, true);
        assert!(p.answer(2.0));
        assert!(!p.answer(2.01), "the second click is ignored");
        assert!(p.frame(2.0 + SLIDE_S / 2.0, true).dy < 0.0, "a card at the top slides up");
        assert!(!p.frame(2.0 + OFFER_S, true).timed_out, "answered: no timeout");
        let mut p = Prompt::default();
        p.show(0.0);
        p.end(3.0);
        assert!(!p.answer(3.01), "ended: nothing to answer");
        for t in [3.1, 10.0, 20.0] {
            assert!(!p.frame(t, false).timed_out);
        }
        assert!(!p.frame(20.0, false).visible);
    }

    #[test]
    fn showing_again_restarts_the_countdown() {
        let mut p = Prompt::default();
        p.show(0.0);
        p.frame(1.0, false);
        p.show(10.0);
        let f = p.frame(10.0, false);
        assert!(f.live && f.alpha == 1.0, "stays on screen, no second slide");
        assert!(!p.frame(16.0, false).timed_out, "15 s counted from the new call");
        assert!(p.frame(25.0, false).timed_out);
        // shown again while sliding away: slides back in
        p.show(25.05);
        let f = p.frame(25.05, false);
        assert!(f.visible && f.alpha == 0.0);
        assert!(p.frame(25.05 + SLIDE_S + 0.01, false).live);
    }

    #[test]
    fn buttons_right_aligned_and_hit() {
        let b = buttons(52.0, 60.0);
        assert_eq!(b.record, Rect { x: W - PAD_X - 92.0, y: BUTTONS_Y, w: 92.0, h: BUTTON_H });
        assert_eq!(b.not_now, Rect { x: b.record.x - BUTTON_GAP - BUTTON_MIN, y: BUTTONS_Y, w: BUTTON_MIN, h: BUTTON_H });
        assert_eq!(hit(&b, b.record.x + 1.0, BUTTONS_Y + 15.0), Some(true));
        assert_eq!(hit(&b, b.not_now.x + 1.0, BUTTONS_Y + 15.0), Some(false));
        assert_eq!(hit(&b, b.record.x - BUTTON_GAP / 2.0, BUTTONS_Y + 15.0), None, "the gap between them lets clicks through");
        assert_eq!(hit(&b, W / 2.0, PAD_Y + 10.0), None, "the text lets clicks through");
        assert_eq!(hit(&b, W - PAD_X - 4.0, PAD_Y + 8.0), None, "the ring lets clicks through");
        assert_eq!(hit(&b, b.record.x + 1.0, BUTTONS_Y + BUTTON_H), None, "below the row");
        // labels far too long: still inside the card, not overlapping
        let b = buttons(400.0, 150.0);
        assert!(b.not_now.x >= PAD_X && b.not_now.x + b.not_now.w <= b.record.x - BUTTON_GAP + 0.01);
    }

    #[test]
    fn card_place_and_the_pill() {
        let look = Look::default();
        // alone: at the pill's place (bottom centre, 140 px up)
        assert_eq!(place(WORK, 1.0, &look, None), ((1920 - 320) / 2, 1040 - 140 - 102, 320, 102));
        // the dictation pill on screen there: the card stands above it
        let pill = crate::place(WORK, 1.0, &look);
        assert_eq!(place(WORK, 1.0, &look, Some(pill)).1, pill.1 - 12 - 102);
        // a pill at the top: the card goes below it; 150 % scales the card and the gap
        let top = Look { position: "top-right".into(), margin: 60.0, ..Look::default() };
        let pill = crate::place(WORK, 1.5, &top);
        let (x, y, w, h) = place(WORK, 1.5, &top, Some(pill));
        assert_eq!((x, y, w, h), (1920 - 480 - 45, pill.1 + pill.3 + 18, 480, 153));
        // a pill somewhere else (another screen) changes nothing
        assert_eq!(place(WORK, 1.0, &look, Some((-2000, 900, 480, 137))), place(WORK, 1.0, &look, None));
        // never off the work area
        let far = Look { margin: 900.0, ..Look::default() };
        let pill = crate::place(WORK, 1.0, &far);
        assert!(place(WORK, 1.0, &far, Some(pill)).1 >= 0);
    }
}
