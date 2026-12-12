//! What the pill shows at a given moment: every size, colour and animation step, from the state calls (recording,
//! text, processing, flash) and the time. No window code here, so the timing rules are checked with a fake clock.
//! Sizes are logical pixels.

use std::collections::HashMap;

use crate::talk::{self, LineOut, Talk};

pub const WIDTH: f32 = 480.0;
pub const PAD: f32 = 16.0;
pub const HEADER: f32 = 30.0;
pub const LINES: usize = 3;
pub const LINE_H: f32 = 23.0;
pub const TEXT_TOP: f32 = PAD + HEADER + 6.0;
pub const TEXT_W: f32 = WIDTH - 2.0 * PAD;
pub const HEIGHT: f32 = TEXT_TOP + LINE_H * LINES as f32 + PAD;
pub const FONT_PX: f32 = 16.0;
pub const STATE_FONT_PX: f32 = 13.0;
/// Glyphs of Windows' icon font (Segoe Fluent Icons, Segoe MDL2 Assets on Windows 10): the same code in both.
pub const DONE: &str = "\u{EC61}";
pub const FAILED: &str = "\u{EB90}";
pub const PASTE: &str = "\u{E77F}";
pub const CROSS: &str = "\u{E711}";
pub const STOP: &str = "\u{E73B}";
/// From the screen edge (bottom or top) to the pill by default, logical pixels: above a chat window's input field.
pub const EDGE_MARGIN: f32 = 140.0;
pub const SIDE_OFFSET: f32 = 30.0;

pub const RED: u32 = 0xe24b4a;
/// The brand's bright magenta: the recording dot and rings, and the stop button under the pointer; the wave and the spinner take the palette's pink.
pub const MAGENTA: u32 = 0xe6139b;
pub const STOP_HOVER: u32 = 0xf24db5;
pub const AMBER: u32 = 0xef9f27;
pub const GREEN: u32 = 0x3fb950;
/// the stop and cancel buttons (circles right of the level wave)
pub const BUTTON: f32 = 24.0;
pub const BUTTON_GAP: f32 = 8.0;

pub const WORD_FADE_S: f64 = 0.35;
pub const WORD_RISE_PX: f32 = 5.0;
pub const SLIDE_S: f64 = 0.22;
pub const SLIDE_PX: f32 = 36.0;
pub const SUCCESS_HOLD_S: f64 = 0.4;
pub const FAILURE_HOLD_S: f64 = 0.8;
/// The text was not pasted but waits on the clipboard: long enough to read, with a bar counting down.
pub const CLIPBOARD_HOLD_S: f64 = 2.5;
pub const SCROLL_EASE: f32 = 0.25;
pub const RING_S: f64 = 1.4;
pub const RING_R: f32 = 13.0;
pub const SHEEN_S: f64 = 1.3;
pub const SHEEN_W: f32 = 70.0;
pub const MARK_S: f64 = 0.2;
pub const SPIN_S: f64 = 0.9;
pub const BARS: usize = 16;
pub const LEVEL_DB: (f32, f32) = (-58.0, -18.0);
/// The conversation look without text: one row (dot, timer, meters, stop).
pub const COMPACT_W: f32 = 260.0;
pub const COMPACT_H: f32 = 2.0 * PAD + HEADER;
/// It folds into a dot this big after this long without the cursor on it; the cursor on it unfolds it.
pub const DOT_SIZE: f32 = 36.0;
pub const FOLD_AFTER_S: f64 = 5.0;
pub const FOLD_S: f64 = 0.25;

pub fn listening() -> &'static str {
    texts::tr("Слухаю…")
}
/// What the pill shows while the settings window previews it: (sure, draft).
pub fn preview_text() -> (&'static str, &'static str) {
    (texts::tr("Так виглядатиме текст, який ви диктуєте,"), texts::tr("поки ви говорите"))
}
pub fn processing() -> &'static str {
    texts::tr("Розпізнаю…")
}
pub fn done() -> &'static str {
    texts::tr("Готово")
}
pub fn cancelled() -> &'static str {
    texts::tr("Скасовано")
}

/// How strongly the tint covers the acrylic for a background `transparency` (0 opaque, 0.5 the palette's `usual`,
/// 1 the bare blur): linear on each half.
pub fn tint_alpha(usual: u8, transparency: f32) -> u8 {
    let t = transparency.clamp(0.0, 1.0);
    let a = if t <= 0.5 { 255.0 + (usual as f32 - 255.0) * t * 2.0 } else { usual as f32 * (1.0 - t) * 2.0 };
    a.round() as u8
}

/// Colours per Windows mode (0xRRGGBB). bg: without glass; tint laid over Windows' acrylic with tint_alpha.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub bg: u32,
    pub tint: u32,
    pub tint_alpha: u8,
    pub text: u32,
    pub draft: u32,
    pub state: u32,
    pub muted: u32,
    pub border: u32,
    /// None: the accent colour
    pub sheen: Option<u32>,
    /// the brand's pink of the level wave and the spinner (pale on dark glass, deep on light); also «Я» of a conversation
    pub wave: u32,
    /// «Вони» of a conversation: their meter and label
    pub them: u32,
}

pub const DARK: Palette =
    Palette { bg: 0x2a2a2f, tint: 0x1e1e22, tint_alpha: 0x30, text: 0xf4f4f6, draft: 0xa4a4ac, state: 0xd4d4da, muted: 0xa8a8b0, border: 0x5a5a62, sheen: Some(0xffffff), wave: 0xffb0d0, them: 0x9fd8ff };
pub const LIGHT: Palette =
    Palette { bg: 0xececef, tint: 0xf4f4f6, tint_alpha: 0x60, text: 0x17171b, draft: 0x62626a, state: 0x2e2e35, muted: 0x55555d, border: 0xffffff, sheen: None, wave: 0xbd0078, them: 0x0067c0 };

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Hidden,
    Recording,
    Processing,
    Flash,
    /// a call being recorded: its own look (talk.rs)
    Conversation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flash {
    Success,
    Failure,
    Cancelled,
    /// the text was not pasted and waits on the clipboard
    OnClipboard,
}

/// A colour with its opacity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paint {
    pub rgb: u32,
    pub alpha: f32,
}

impl Paint {
    pub(crate) fn solid(rgb: u32) -> Paint {
        Paint { rgb, alpha: 1.0 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WordOut {
    pub text: String,
    /// position inside the text area
    pub x: f32,
    pub y: f32,
    pub paint: Paint,
}

/// What the result mark shows in the buttons' place.
#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    None,
    /// SVG path of the turning arc (in a BUTTON × BUTTON box) and the colour of its track
    Spinner { arc: String, track: Paint },
    /// Windows' filled status icon (`DONE` or `FAILED`) and how far it has grown in (0..1)
    Sign { glyph: &'static str, k: f32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub visible: bool,
    /// the window's offset from its place while sliding, and its opacity
    pub dy: f32,
    pub alpha: f32,
    pub glass: bool,
    pub rings: [(f32, Paint); 2],
    pub dot_r: f32,
    pub dot: Paint,
    pub state_text: String,
    pub state_paint: Paint,
    pub timer: String,
    pub timer_paint: Paint,
    pub bars: [f32; BARS],
    pub bar_paint: Paint,
    /// the level wave is drawn (hidden while a notice needs the header's width)
    pub wave: bool,
    /// the bar along the bottom counting a notice's time down (1..0; 0: none), in the dot's colour
    pub countdown: f32,
    pub buttons: bool,
    pub mark: Mark,
    pub mark_rgb: u32,
    pub words: Vec<WordOut>,
    /// the conversation look: its stop button, meter bar widths («Я», «Вони»), lines and the labels' column width
    pub conversation: bool,
    pub meters: [f32; 2],
    pub lines: [LineOut; 2],
    pub label_w: f32,
    /// the conversation look without text (one row), and how far it is folded into a dot (0..1, eased)
    pub compact: bool,
    pub fold: f32,
}

#[derive(Clone, Debug)]
struct Word {
    text: String,
    sure: bool,
    born: f64,
    turned: f64,
}

pub struct Scene {
    pub mode: Mode,
    mode_since: f64,
    started: f64,
    words: Vec<Word>,
    widths: HashMap<String, f32>,
    space: f32,
    scroll: f32,
    levels: [f32; BARS],
    smoothed: f32,
    state_text: String,
    dot: u32,
    flash: Option<Flash>,
    /// (start, appearing)
    slide: Option<(f64, bool)>,
    leave_at: Option<f64>,
    pub pal: Palette,
    pub accent: u32,
    pub glass: bool,
    /// slide from above (pill at the top of the screen)
    pub from_top: bool,
    pub talk: Talk,
    /// the conversation look without text; folding state: linear 0..1, the frame time it was at, the cursor last on it
    pub compact: bool,
    fold: f32,
    fold_at: f64,
    seen_at: f64,
}

pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |s: u32| {
        let (x, y) = ((a >> s & 0xFF) as f32, (b >> s & 0xFF) as f32);
        ((x + (y - x) * t).round() as u32) << s
    };
    ch(16) | ch(8) | ch(0)
}

/// Slow start and end (0..1).
pub fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn ease_out(t: f64) -> f32 {
    let t = t.clamp(0.0, 1.0);
    (1.0 - (1.0 - t).powi(3)) as f32
}

impl Scene {
    /// `space`: the width of a space in the text font.
    pub fn new(space: f32) -> Scene {
        Scene {
            mode: Mode::Hidden,
            mode_since: 0.0,
            started: 0.0,
            words: vec![],
            widths: HashMap::new(),
            space,
            scroll: 0.0,
            levels: [0.0; BARS],
            smoothed: 0.0,
            state_text: String::new(),
            dot: MAGENTA,
            flash: None,
            slide: None,
            leave_at: None,
            pal: DARK,
            accent: 0x0078d4,
            glass: true,
            from_top: false,
            talk: Talk::new(space),
            compact: false,
            fold: 0.0,
            fold_at: 0.0,
            seen_at: 0.0,
        }
    }

    /// Hidden or on its way out: a new state slides it in again.
    pub fn is_away(&self) -> bool {
        self.mode == Mode::Hidden || matches!(self.slide, Some((_, false)))
    }

    fn enter(&mut self, mode: Mode, state: &str, dot: u32, now: f64) {
        self.leave_at = None;
        let away = self.is_away();
        self.mode = mode;
        self.mode_since = now;
        self.state_text = state.into();
        self.dot = dot;
        if matches!(mode, Mode::Recording | Mode::Conversation) || away {
            // a recording starts empty, and so does a result shown on its own (not the last recording's text)
            self.words.clear();
            self.scroll = 0.0;
            self.levels = [0.0; BARS];
            self.started = now;
            self.flash = None;
        }
        if away {
            self.slide = Some((now, true));
        }
    }

    pub fn recording(&mut self, now: f64) {
        self.enter(Mode::Recording, listening(), MAGENTA, now);
    }

    /// A conversation being recorded: each side's whole text so far (me, them), RMS levels and its length. Replaces
    /// whatever the pill showed.
    /// `text`: the lines are shown; without them the look is one row that folds into a dot after `FOLD_AFTER_S`
    /// without the cursor on it.
    pub fn conversation(&mut self, texts: [&str; 2], levels: [f32; 2], seconds: u64, text: bool, now: f64, measure: &mut dyn FnMut(&str) -> f32) {
        self.compact = !text;
        if self.mode != Mode::Conversation || self.is_away() {
            if self.mode != Mode::Conversation {
                self.talk.reset();
                (self.fold, self.fold_at, self.seen_at) = (0.0, now, now);
            }
            self.enter(Mode::Conversation, talk::title(), MAGENTA, now);
        }
        self.talk.update(texts, levels, seconds, now, measure);
    }

    /// Whether the cursor is on the pill now: it unfolds and stays open while it is.
    pub fn hover(&mut self, now: f64, on: bool) {
        if on {
            self.seen_at = now;
        }
    }

    pub fn processing(&mut self, now: f64) {
        self.enter(Mode::Processing, processing(), AMBER, now);
    }

    /// A result shown for a moment, then the pill slides away.
    pub fn flash(&mut self, kind: Flash, text: &str, now: f64) {
        let (dot, hold) = match kind {
            Flash::Success => (GREEN, SUCCESS_HOLD_S),
            Flash::Failure => (RED, FAILURE_HOLD_S),
            Flash::Cancelled => (self.pal.muted, SUCCESS_HOLD_S),
            Flash::OnClipboard => (AMBER, CLIPBOARD_HOLD_S),
        };
        if self.is_away() {
            self.enter(Mode::Flash, text, dot, now);
        }
        self.mode = Mode::Flash;
        self.mode_since = now;
        self.state_text = text.into();
        self.dot = dot;
        self.flash = Some(kind);
        for w in &mut self.words {
            if !w.sure {
                w.sure = true;
                w.turned = now;
            }
        }
        self.leave_at = Some(now + hold);
    }

    pub fn hide(&mut self, now: f64) {
        if !self.is_away() {
            self.leave_at = None;
            self.slide = Some((now, false));
        }
    }

    /// The text heard so far: `sure` words, then `draft` ones the recognizer may still change.
    pub fn text(&mut self, sure: &str, draft: &str, now: f64) {
        let new: Vec<(&str, bool)> = sure.split_whitespace().map(|w| (w, true)).chain(draft.split_whitespace().map(|w| (w, false))).collect();
        let old = std::mem::take(&mut self.words);
        self.words = new
            .into_iter()
            .enumerate()
            .map(|(i, (text, sure))| {
                let same = old.get(i).filter(|o| o.text == text);
                let born = same.map_or(now, |o| o.born);
                // a grey word that became sure turns to the text colour gradually instead of jumping
                let turned = match same {
                    Some(o) if sure && !o.sure => now,
                    Some(o) => o.turned,
                    None => 0.0,
                };
                Word { text: text.into(), sure, born, turned }
            })
            .collect();
    }

    fn sheen_at(&self, x: f32, now: f64) -> f32 {
        if self.mode != Mode::Processing {
            return 0.0;
        }
        let k = ((now - self.mode_since) % SHEEN_S / SHEEN_S) as f32;
        let centre = -SHEEN_W + k * (WIDTH + 2.0 * SHEEN_W);
        0.55 * (-((x - centre) / SHEEN_W).powi(2)).exp()
    }

    /// The frame at `now`; `level`: microphone RMS of the last block; `measure`: a word's width in the text font.
    pub fn frame(&mut self, now: f64, level: f32, measure: &mut dyn FnMut(&str) -> f32) -> Frame {
        if let Some(at) = self.leave_at
            && now >= at
        {
            self.hide(now);
        }
        let (mut dy, mut alpha) = (0.0, 1.0);
        if let Some((start, appearing)) = self.slide {
            let k = (now - start) / SLIDE_S;
            let t = if appearing { k } else { 1.0 - k };
            let e = ease_out(t);
            dy = (SLIDE_PX * (1.0 - e)).round() * if self.from_top { -1.0 } else { 1.0 };
            alpha = e;
            if k >= 1.0 {
                self.slide = None;
                if !appearing {
                    self.mode = Mode::Hidden;
                }
            }
        }
        let p = self.pal;
        let sheen = p.sheen.unwrap_or(self.accent);
        let live = matches!(self.mode, Mode::Recording | Mode::Processing | Mode::Conversation);
        let none = Paint { rgb: 0, alpha: 0.0 };
        let mut rings = [(0.0, none); 2];
        if matches!(self.mode, Mode::Recording | Mode::Conversation) {
            for (i, off) in [0.0, 0.5].into_iter().enumerate() {
                let k = (((now - self.started) / RING_S + off) % 1.0) as f32;
                rings[i] = (5.0 + (RING_R - 5.0) * ease_out(k as f64), Paint { rgb: self.dot, alpha: 1.0 - k });
            }
        }
        let pulse = (0.5 + 0.5 * (now * 2.0 * std::f64::consts::PI / 1.2).sin()) as f32;
        let (dot_r, dot) = if live { (4.0 + 1.5 * pulse, Paint { rgb: self.dot, alpha: 0.5 + 0.5 * pulse }) } else { (5.0, Paint::solid(self.dot)) };
        let sx = PAD + 22.0;
        let state_paint = Paint::solid(mix(p.state, sheen, self.sheen_at(sx + 30.0, now)));
        let timer = if self.mode == Mode::Conversation {
            clock(self.talk.seconds)
        } else if live {
            clock((now - self.started).max(0.0) as u64)
        } else {
            String::new()
        };
        match self.mode {
            Mode::Recording => {
                let db = 20.0 * level.max(1e-6).log10();
                let lv = ((db - LEVEL_DB.0) / (LEVEL_DB.1 - LEVEL_DB.0)).clamp(0.0, 1.0);
                self.smoothed = self.smoothed * 0.5 + lv * 0.5;
                self.levels.rotate_left(1);
                self.levels[BARS - 1] = self.smoothed;
            }
            Mode::Processing => {
                for (i, v) in self.levels.iter_mut().enumerate() {
                    *v = (0.25 + 0.2 * (now * 6.0 - i as f64 * 0.5).sin()) as f32;
                }
            }
            _ => self.levels.iter_mut().for_each(|v| *v *= 0.8),
        }
        let bars = self.levels.map(|v| 3.0 + v * (HEADER - 8.0));
        let bar_paint = Paint::solid(if self.mode == Mode::Flash { self.dot } else { p.wave });
        let mark = match self.mode {
            Mode::Processing => {
                let k = (now - self.mode_since) / SPIN_S;
                let ext = 200.0 + 70.0 * (k * std::f64::consts::PI).sin();
                let start = -(k * 360.0) % 360.0;
                Mark::Spinner { arc: arc_path(BUTTON / 2.0, BUTTON / 2.0, BUTTON / 2.0 - 3.0, start, ext), track: Paint { rgb: p.wave, alpha: 0.3 } }
            }
            Mode::Flash => {
                let k = ease_out((now - self.mode_since) / MARK_S);
                let glyph = match self.flash {
                    Some(Flash::Success) => DONE,
                    Some(Flash::OnClipboard) => PASTE,
                    _ => FAILED,
                };
                Mark::Sign { glyph, k }
            }
            _ => Mark::None,
        };
        let notice = self.mode == Mode::Flash && self.flash == Some(Flash::OnClipboard);
        let countdown = match self.leave_at {
            Some(at) if notice => ((at - now) / CLIPBOARD_HOLD_S).clamp(0.0, 1.0) as f32,
            _ => 0.0,
        };
        let words = self.layout(now, sheen, measure);
        let conversation = self.mode == Mode::Conversation;
        let compact = conversation && self.compact;
        // folding counts from the moment the wait ended, unfolding from the frame before
        let since = now - self.seen_at - FOLD_AFTER_S;
        let step = ((now - self.fold_at).max(0.0) / FOLD_S) as f32;
        self.fold = if compact && since >= 0.0 { (self.fold + step).min((since / FOLD_S) as f32).max(self.fold).min(1.0) } else { (self.fold - step).max(0.0) };
        self.fold_at = now;
        let fold = smooth(self.fold);
        let (meters, lines, label_w) = if conversation {
            (self.talk.meters().map(talk::meter_width), self.talk.lines(now, &p, measure), self.talk.label_width(measure))
        } else {
            ([0.0; 2], Default::default(), 0.0)
        };
        Frame {
            visible: self.mode != Mode::Hidden,
            dy,
            alpha,
            glass: self.glass,
            rings,
            dot_r,
            dot,
            state_text: self.state_text.clone(),
            state_paint,
            timer,
            timer_paint: Paint::solid(p.muted),
            bars,
            bar_paint,
            wave: !notice,
            countdown,
            buttons: self.mode == Mode::Recording,
            mark,
            mark_rgb: self.dot,
            words,
            conversation,
            meters,
            lines,
            label_w,
            compact,
            fold,
        }
    }

    fn layout(&mut self, now: f64, sheen: u32, measure: &mut dyn FnMut(&str) -> f32) -> Vec<WordOut> {
        let mut laid = vec![];
        let (mut x, mut line) = (0.0f32, 0usize);
        for (i, w) in self.words.iter().enumerate() {
            let wd = *self.widths.entry(w.text.clone()).or_insert_with(|| measure(&w.text));
            if x > 0.0 && x + wd > TEXT_W {
                x = 0.0;
                line += 1;
            }
            laid.push((i, x, wd, line));
            x += wd + self.space;
        }
        let lines = if laid.is_empty() { 0 } else { line + 1 };
        let target = lines.saturating_sub(LINES) as f32 * LINE_H;
        self.scroll += (target - self.scroll) * SCROLL_EASE;
        if (target - self.scroll).abs() < 0.5 {
            self.scroll = target;
        }
        let p = self.pal;
        let mut out = vec![];
        for (i, x, wd, line) in laid {
            let w = &self.words[i];
            let y = line as f32 * LINE_H - self.scroll;
            if y + LINE_H < 0.0 {
                continue;
            }
            let k = ease_out((now - w.born) / WORD_FADE_S);
            let mut base = if w.sure { p.text } else { p.draft };
            if w.sure && w.turned > 0.0 {
                base = mix(p.draft, p.text, ease_out((now - w.turned) / WORD_FADE_S));
            }
            base = mix(base, sheen, self.sheen_at(PAD + x + wd / 2.0, now));
            out.push(WordOut { text: w.text.clone(), x, y: y + WORD_RISE_PX * (1.0 - k), paint: Paint { rgb: base, alpha: k } });
        }
        out
    }
}

/// A recording's length: «4:05», «1:02:09».
pub fn clock(s: u64) -> String {
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// An arc around (cx, cy) with radius r, from `start` degrees (counter-clockwise from 3 o'clock) over `extent`.
pub(crate) fn arc_path(cx: f32, cy: f32, r: f32, start: f64, extent: f64) -> String {
    let pt = |deg: f64| {
        let a = deg.to_radians();
        (cx + r * a.cos() as f32, cy - r * a.sin() as f32)
    };
    let (x0, y0) = pt(start);
    let (x1, y1) = pt(start + extent);
    let large = if extent.abs() > 180.0 { 1 } else { 0 };
    format!("M {x0:.2} {y0:.2} A {r:.2} {r:.2} 0 {large} 0 {x1:.2} {y1:.2}")
}

#[cfg(test)]
mod tests {

    #[test]
    fn background_transparency() {
        assert_eq!(tint_alpha(0x30, 0.5), 0x30, "the middle keeps the usual tint");
        assert_eq!(tint_alpha(0x30, 0.0), 255, "0 % transparent: opaque");
        assert_eq!(tint_alpha(0x30, 1.0), 0, "100 %: the bare blur");
        assert_eq!(tint_alpha(0x60, 0.75), 0x30);
        assert_eq!(tint_alpha(0x60, 0.25), 176);
        assert_eq!(tint_alpha(0x30, 7.0), 0, "out of range is clamped");
    }

    use super::*;

    fn scene() -> Scene {
        Scene::new(4.0)
    }

    fn frame(s: &mut Scene, now: f64) -> Frame {
        s.frame(now, 0.01, &mut |w: &str| w.chars().count() as f32 * 9.0)
    }

    #[test]
    fn slides_in_then_stays() {
        let mut s = scene();
        s.recording(0.0);
        let f = frame(&mut s, 0.0);
        assert!(f.visible && f.alpha == 0.0 && f.dy == SLIDE_PX);
        let f = frame(&mut s, SLIDE_S / 2.0);
        assert!(f.alpha > 0.5 && f.dy > 0.0 && f.dy < SLIDE_PX, "{} {}", f.alpha, f.dy);
        let f = frame(&mut s, 1.0);
        assert_eq!((f.alpha, f.dy), (1.0, 0.0));
        assert!(f.buttons);
        assert_eq!(f.state_text, listening());
        s.from_top = true;
        s.hide(2.0);
        assert!(frame(&mut s, 2.0 + SLIDE_S / 2.0).dy < 0.0, "a pill at the top slides up");
    }

    #[test]
    fn success_holds_then_slides_away() {
        let mut s = scene();
        s.recording(0.0);
        frame(&mut s, 1.0);
        s.processing(2.0);
        let f = frame(&mut s, 2.1);
        assert!(matches!(f.mark, Mark::Spinner { .. }) && !f.buttons);
        s.flash(Flash::Success, done(), 3.0);
        assert!(matches!(frame(&mut s, 3.0 + MARK_S).mark, Mark::Sign { .. }));
        assert!(frame(&mut s, 3.0 + SUCCESS_HOLD_S - 0.01).alpha == 1.0, "held");
        frame(&mut s, 3.0 + SUCCESS_HOLD_S); // starts leaving
        assert!(frame(&mut s, 3.0 + SUCCESS_HOLD_S + SLIDE_S / 2.0).alpha < 1.0);
        assert!(!frame(&mut s, 3.0 + SUCCESS_HOLD_S + SLIDE_S + 0.01).visible);
        assert_eq!(s.mode, Mode::Hidden);
    }

    #[test]
    fn failure_without_recording_appears_and_goes() {
        let mut s = scene();
        s.flash(Flash::Failure, "Нічого не почуто", 0.0);
        let f = frame(&mut s, 0.5);
        assert!(f.visible && f.state_text == "Нічого не почуто" && f.mark_rgb == RED);
        frame(&mut s, FAILURE_HOLD_S);
        assert!(!frame(&mut s, FAILURE_HOLD_S + SLIDE_S + 0.01).visible);
    }

    #[test]
    fn on_clipboard_notice_holds_counts_down_and_frees_the_header() {
        let mut s = scene();
        s.recording(0.0);
        s.text("Зустріч о третій", "", 0.5);
        s.flash(Flash::OnClipboard, "Не вдалося вставити. Ctrl+V вставить", 1.0);
        let f = frame(&mut s, 1.0);
        assert!(f.visible && f.mark_rgb == AMBER && !f.wave && (f.countdown - 1.0).abs() < 1e-6);
        assert!(matches!(f.mark, Mark::Sign { glyph: PASTE, .. }));
        assert!(!f.words.is_empty(), "the text that waits on the clipboard stays in view");
        let half = frame(&mut s, 1.0 + CLIPBOARD_HOLD_S / 2.0);
        assert!(half.visible && (half.countdown - 0.5).abs() < 0.01, "{}", half.countdown);
        assert!(frame(&mut s, 1.0 + CLIPBOARD_HOLD_S - 0.01).alpha == 1.0, "held for the whole time");
        frame(&mut s, 1.0 + CLIPBOARD_HOLD_S);
        assert!(!frame(&mut s, 1.0 + CLIPBOARD_HOLD_S + SLIDE_S + 0.01).visible);
        // other results keep the wave and draw no bar
        s.flash(Flash::Failure, "Нічого не почуто", 10.0);
        let f = frame(&mut s, 10.1);
        assert!(f.wave && f.countdown == 0.0);
    }

    #[test]
    fn recording_while_leaving_comes_back() {
        let mut s = scene();
        s.flash(Flash::Success, done(), 0.0);
        frame(&mut s, 0.5);
        frame(&mut s, SUCCESS_HOLD_S + 0.05); // leaving
        assert!(s.is_away());
        s.recording(SUCCESS_HOLD_S + 0.1);
        let f = frame(&mut s, SUCCESS_HOLD_S + 0.1 + SLIDE_S + 0.01);
        assert!(f.visible && f.alpha == 1.0 && f.state_text == listening());
        assert!(f.words.is_empty() && f.timer == "0:00");
    }

    #[test]
    fn words_keep_their_birth_and_turn_gradually() {
        let mut s = scene();
        s.recording(0.0);
        s.text("Привіт", "сві", 1.0);
        let f = frame(&mut s, 1.0 + WORD_FADE_S);
        assert_eq!(f.words.len(), 2);
        assert_eq!(f.words[0].paint, Paint::solid(DARK.text));
        assert_eq!(f.words[1].paint.rgb, DARK.draft);
        // "сві" replaced by "світ" (new word fades in), then "світ" becomes sure (turns, does not jump)
        s.text("Привіт", "світ", 2.0);
        assert!(frame(&mut s, 2.0).words[1].paint.alpha < 0.01, "a new word starts invisible");
        s.text("Привіт світ", "", 3.0);
        let mid = frame(&mut s, 3.0 + WORD_FADE_S / 4.0).words[1].paint.rgb;
        assert!(mid != DARK.draft && mid != DARK.text, "turning: {mid:06x}");
        assert_eq!(frame(&mut s, 3.0 + WORD_FADE_S).words[1].paint.rgb, DARK.text);
        assert_eq!(frame(&mut s, 4.0).words[0].paint.alpha, 1.0, "the first word kept its birth time");
    }

    #[test]
    fn long_text_wraps_and_scrolls_to_the_last_lines() {
        let mut s = scene();
        s.recording(0.0);
        let many = vec!["слово"; 60].join(" "); // 45 px per word: 9 per line, 7 lines
        s.text(&many, "", 0.0);
        let mut f = frame(&mut s, 0.0);
        for i in 0..40 {
            f = frame(&mut s, 0.1 + i as f64 * 0.025);
        }
        let max_y = f.words.iter().map(|w| w.y).fold(f32::MIN, f32::max);
        assert!((max_y - 2.0 * LINE_H).abs() < 0.6, "the last line is the third shown: {max_y}");
        assert!(f.words.iter().all(|w| w.x + 45.0 <= TEXT_W + 0.1));
        assert!(f.words.len() < 60, "lines scrolled out of view are not drawn");
    }

    #[test]
    fn failure_on_its_own_shows_no_old_text() {
        let mut s = scene();
        s.recording(0.0);
        s.text("старий текст", "", 0.0);
        s.flash(Flash::Success, done(), 1.0);
        frame(&mut s, 1.0 + SUCCESS_HOLD_S);
        frame(&mut s, 1.0 + SUCCESS_HOLD_S + SLIDE_S + 0.01);
        assert_eq!(s.mode, Mode::Hidden);
        s.flash(Flash::Failure, "Мікрофон не відкрився", 5.0);
        assert!(frame(&mut s, 5.5).words.is_empty());
    }

    #[test]
    fn flash_makes_draft_words_sure() {
        let mut s = scene();
        s.recording(0.0);
        s.text("", "може", 0.0);
        s.flash(Flash::Success, done(), 1.0);
        assert_eq!(frame(&mut s, 1.0 + WORD_FADE_S).words[0].paint.rgb, DARK.text);
    }

    #[test]
    fn level_moves_the_newest_bar() {
        let mut s = scene();
        s.recording(0.0);
        let quiet = frame(&mut s, 0.5).bars[BARS - 1];
        let mut f = frame(&mut s, 0.525);
        for i in 0..5 {
            f = s.frame(0.55 + i as f64 * 0.025, 0.1, &mut |_| 10.0);
        }
        assert!(f.bars[BARS - 1] > quiet + 10.0, "{} vs {quiet}", f.bars[BARS - 1]);
        assert!(f.bars[0] < quiet + 0.1, "older bars keep older levels");
    }

    #[test]
    fn conversation_replaces_dictation_and_slides_away() {
        let mut s = scene();
        s.recording(0.0);
        s.text("диктую", "", 0.0);
        frame(&mut s, 1.0);
        s.conversation(["Привіт", "Добрий день"], [0.05, 0.0], 75, true, 2.0, &mut |w| w.chars().count() as f32 * 9.0);
        let f = frame(&mut s, 3.0);
        assert!(f.conversation && !f.buttons && f.words.is_empty(), "dictation parts gone");
        assert_eq!((f.state_text.as_str(), f.timer.as_str()), (talk::title(), "1:15"));
        assert_eq!(f.lines[0].words[0].text, "Привіт");
        assert_eq!(f.lines[1].words.len(), 2);
        assert!(f.meters[0] > f.meters[1] && f.meters[1] == talk::METER_MIN);
        assert!(f.rings[0].1.alpha > 0.0, "the dot rings as while recording");
        s.hide(4.0);
        assert!(frame(&mut s, 4.0 + SLIDE_S / 2.0).alpha < 1.0);
        assert!(!frame(&mut s, 4.0 + SLIDE_S + 0.01).visible);
        // the next conversation starts clean, sliding in
        s.conversation(["", ""], [0.0; 2], 0, true, 5.0, &mut |_| 10.0);
        let f = frame(&mut s, 5.0);
        assert!(f.visible && f.alpha == 0.0 && f.lines.iter().all(|l| l.words.is_empty()));
    }

    #[test]
    fn compact_conversation_folds_into_a_dot_and_the_cursor_unfolds_it() {
        let mut s = scene();
        let m = &mut |_: &str| 10.0;
        s.conversation(["", ""], [0.02, 0.0], 0, false, 0.0, m);
        let mut f = frame(&mut s, 0.1);
        assert!(f.compact && f.fold == 0.0);
        // the cursor on it at 2 s: still open 5 s after that, folding when they pass
        s.hover(2.0, true);
        f = frame(&mut s, 6.9);
        assert_eq!(f.fold, 0.0, "open 5 s after the cursor left");
        f = frame(&mut s, 7.0 + FOLD_S / 2.0);
        assert!(f.fold > 0.1 && f.fold < 0.9, "folding, not jumping: {}", f.fold);
        f = frame(&mut s, 7.0 + FOLD_S + 0.05);
        assert_eq!(f.fold, 1.0);
        // the cursor comes back: it unfolds over the same time (frames come every few ms)
        assert_eq!(frame(&mut s, 8.99).fold, 1.0);
        s.hover(9.0, true);
        frame(&mut s, 9.0);
        f = frame(&mut s, 9.0 + FOLD_S / 2.0);
        assert!(f.fold > 0.1 && f.fold < 0.9, "unfolding: {}", f.fold);
        f = frame(&mut s, 9.0 + FOLD_S + 0.05);
        assert_eq!(f.fold, 0.0);
        // with the text shown it never folds
        s.conversation(["а", "б"], [0.0; 2], 9, true, 10.0, m);
        assert!(!frame(&mut s, 30.0).compact && frame(&mut s, 31.0).fold == 0.0);
    }

    #[test]
    fn clock_shows_hours_only_when_needed() {
        assert_eq!(clock(0), "0:00");
        assert_eq!(clock(599), "9:59");
        assert_eq!(clock(3729), "1:02:09");
    }

    #[test]
    fn paths() {
        assert!(arc_path(12.0, 12.0, 9.0, 0.0, 270.0).starts_with("M 21.00 12.00 A 9.00 9.00 0 1 0"));
    }
}
