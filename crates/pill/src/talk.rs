//! The conversation look's moving parts: the two level meters («Я» microphone, «Вони» the PC's sound) and the two
//! text lines, each the tail of that side's draft that fits on one line, cut at a word from the left with «…». New
//! words fade in; when the tail moves on, the line slides left under the «…». No window code: checked with a fake
//! clock and fake widths. Sizes are logical pixels.

use std::collections::HashMap;

use crate::scene::{LEVEL_DB, LINE_H, PAD, Paint, Palette, SCROLL_EASE, TEXT_TOP, TEXT_W, WORD_FADE_S, WORD_RISE_PX, WordOut, ease_out, mix};

/// Two lines under the header.
pub const CONV_LINES: usize = 2;
pub const CONV_HEIGHT: f32 = TEXT_TOP + LINE_H * CONV_LINES as f32 + PAD;
/// The meters' bars, right of their labels in the header.
pub const METER_W: f32 = 64.0;
pub const METER_MIN: f32 = 4.0;
pub const ELLIPSIS: &str = "…";
/// Words of each side kept for the line; far more than one line holds.
const KEEP: usize = 120;
/// Between a label («Я:») and its text.
const LABEL_GAP: f32 = 8.0;

pub fn title() -> &'static str {
    texts::tr("Запис розмови")
}
pub fn me() -> &'static str {
    texts::tr("Я")
}
pub fn them() -> &'static str {
    texts::tr("Вони")
}
/// A line's label: «Я:», «Вони:».
pub fn label(side: usize) -> String {
    format!("{}:", if side == 0 { me() } else { them() })
}

/// How full a meter is (0..1) for an RMS level: the same dB range as the dictation wave.
pub fn meter_fill(rms: f32) -> f32 {
    let db = 20.0 * rms.max(1e-6).log10();
    ((db - LEVEL_DB.0) / (LEVEL_DB.1 - LEVEL_DB.0)).clamp(0.0, 1.0)
}

/// The meter bar's width for a fill (0..1).
pub fn meter_width(fill: f32) -> f32 {
    METER_MIN + fill.clamp(0.0, 1.0) * (METER_W - METER_MIN)
}

/// The first word of the longest tail of `widths` that fits in `avail` (words joined by `space`); a cut tail leaves
/// room for the «…» (`ell`, its width with the gap after it). With nothing fitting, the last word (cut by `cut_word`).
pub fn first_visible(widths: &[f32], space: f32, avail: f32, ell: f32) -> usize {
    let total: f32 = widths.iter().sum::<f32>() + space * widths.len().saturating_sub(1) as f32;
    if total <= avail {
        return 0;
    }
    let mut used = 0.0;
    for i in (0..widths.len()).rev() {
        let add = widths[i] + if i + 1 < widths.len() { space } else { 0.0 };
        if used + add > avail - ell {
            return (i + 1).min(widths.len() - 1);
        }
        used += add;
    }
    0
}

/// A word too long for the line on its own: «…» and the end of it that fits in `avail`.
pub fn cut_word(word: &str, avail: f32, measure: &mut dyn FnMut(&str) -> f32) -> String {
    let chars: Vec<char> = word.chars().collect();
    for start in 0..chars.len() {
        let s: String = std::iter::once('…').chain(chars[start..].iter().copied()).collect();
        if measure(&s) <= avail {
            return s;
        }
    }
    ELLIPSIS.into()
}

#[derive(Clone, Debug)]
struct Word {
    text: String,
    born: f64,
}

#[derive(Default)]
struct Line {
    words: Vec<Word>,
    /// index of `words[0]` among all the side's words
    first: usize,
    /// how far the words have slid left, px (eases to its target)
    scroll: f32,
    fresh: bool,
}

/// One side's line as drawn: its words (x inside the text column), and how much the «…» shows.
#[derive(Clone, Debug, PartialEq)]
pub struct LineOut {
    pub words: Vec<WordOut>,
    pub ellipsis: f32,
}

pub struct Talk {
    lines: [Line; 2],
    targets: [f32; 2],
    fills: [f32; 2],
    pub seconds: u64,
    widths: HashMap<String, f32>,
    space: f32,
    label_w: Option<f32>,
    ell_w: Option<f32>,
}

impl Talk {
    pub fn new(space: f32) -> Talk {
        Talk { lines: Default::default(), targets: [0.0; 2], fills: [0.0; 2], seconds: 0, widths: HashMap::new(), space, label_w: None, ell_w: None }
    }

    /// A new conversation: empty lines, quiet meters.
    pub fn reset(&mut self) {
        self.lines = Default::default();
        self.targets = [0.0; 2];
        self.fills = [0.0; 2];
        self.seconds = 0;
        self.widths.clear();
        // the language may have changed since: labels are measured again
        self.label_w = None;
    }

    fn width(&mut self, w: &str, measure: &mut dyn FnMut(&str) -> f32) -> f32 {
        *self.widths.entry(w.to_string()).or_insert_with(|| measure(w))
    }

    /// The latest state: each side's whole text so far and RMS level.
    pub fn update(&mut self, texts: [&str; 2], levels: [f32; 2], seconds: u64, now: f64, measure: &mut dyn FnMut(&str) -> f32) {
        self.seconds = seconds;
        self.targets = levels.map(meter_fill);
        for (side, text) in texts.into_iter().enumerate() {
            let all: Vec<&str> = text.split_whitespace().collect();
            let start = all.len().saturating_sub(KEEP);
            for w in &all[start..] {
                self.width(w, measure);
            }
            let line = &mut self.lines[side];
            // the words dropped from the front no longer count in the slide
            let dropped: f32 = line.words.iter().take(start.saturating_sub(line.first)).map(|w| self.widths.get(&w.text).copied().unwrap_or(0.0) + self.space).sum();
            line.scroll = (line.scroll - dropped).max(0.0);
            let old = std::mem::take(&mut line.words);
            let old_first = line.first;
            line.words = all[start..]
                .iter()
                .enumerate()
                .map(|(k, w)| {
                    let same = (start + k).checked_sub(old_first).and_then(|j| old.get(j)).filter(|o| o.text == *w);
                    Word { text: w.to_string(), born: same.map_or(now, |o| o.born) }
                })
                .collect();
            if old.is_empty() && line.first == 0 {
                line.fresh = true;
            }
            line.first = start;
        }
    }

    /// The width of the label column (the longer label and its gap).
    pub fn label_width(&mut self, measure: &mut dyn FnMut(&str) -> f32) -> f32 {
        if let Some(w) = self.label_w {
            return w;
        }
        // labels are drawn bold: a little wider than measured
        let w = (0..2).map(|s| measure(&label(s)) * 1.08).fold(0.0, f32::max).ceil() + LABEL_GAP;
        self.label_w = Some(w);
        w
    }

    /// Meter fills (0..1) after this frame's step towards the last levels: quick to rise, slower to fall.
    pub fn meters(&mut self) -> [f32; 2] {
        for (v, t) in self.fills.iter_mut().zip(self.targets) {
            *v += (t - *v) * if t > *v { 0.5 } else { 0.15 };
        }
        self.fills
    }

    /// Both lines at `now`, words coloured with `pal`.
    pub fn lines(&mut self, now: f64, pal: &Palette, measure: &mut dyn FnMut(&str) -> f32) -> [LineOut; 2] {
        let avail = TEXT_W - self.label_width(measure);
        let ell = match self.ell_w {
            Some(w) => w,
            None => *self.ell_w.insert(measure(ELLIPSIS) + self.space),
        };
        let space = self.space;
        let mut out: [LineOut; 2] = Default::default();
        for (side, o) in out.iter_mut().enumerate() {
            let line = &mut self.lines[side];
            let widths: Vec<f32> = line.words.iter().map(|w| self.widths.get(&w.text).copied().unwrap_or(0.0)).collect();
            let mut xs = Vec::with_capacity(widths.len());
            let mut x = 0.0;
            for w in &widths {
                xs.push(x);
                x += w + space;
            }
            let first = if widths.is_empty() { 0 } else { first_visible(&widths, space, avail, ell) };
            // a single word wider than the line: drawn cut, «…» included
            let cut = (first + 1 == widths.len() && first > 0 && widths[first] > avail - ell) || (widths.len() == 1 && widths[0] > avail);
            let target = if first == 0 && !cut { 0.0 } else if cut { xs[first] } else { xs[first] - ell };
            if line.fresh || (target - line.scroll).abs() > avail {
                line.scroll = target;
                line.fresh = false;
            }
            line.scroll += (target - line.scroll) * SCROLL_EASE;
            if (target - line.scroll).abs() < 0.5 {
                line.scroll = target;
            }
            let s = line.scroll;
            o.ellipsis = if cut { 0.0 } else { (s / ell).clamp(0.0, 1.0) };
            for (i, w) in line.words.iter().enumerate() {
                let x = xs[i] - s;
                if x + widths[i] < 0.0 || x > avail {
                    continue;
                }
                let k = ease_out((now - w.born) / WORD_FADE_S);
                // a word sliding out under the «…» fades away
                let edge = if s > 0.5 && !cut { (x / ell).clamp(0.0, 1.0) } else { 1.0 };
                let text = if cut && i == first { cut_word(&w.text, avail, measure) } else { w.text.clone() };
                let rgb = mix(pal.draft, pal.text, k);
                o.words.push(WordOut { text, x, y: side as f32 * LINE_H + WORD_RISE_PX * (1.0 - k), paint: Paint { rgb, alpha: k * edge } });
            }
        }
        out
    }
}

impl Default for LineOut {
    fn default() -> LineOut {
        LineOut { words: vec![], ellipsis: 0.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::DARK;

    /// 9 px a character, as the scene's tests measure
    fn m(s: &str) -> f32 {
        s.chars().count() as f32 * 9.0
    }

    fn talk() -> Talk {
        Talk::new(4.0)
    }

    #[test]
    fn tail_fits_whole_text_without_ellipsis() {
        assert_eq!(first_visible(&[40.0, 40.0, 40.0], 4.0, 128.0, 14.0), 0, "128 = 3 × 40 + 2 spaces: fits");
        assert_eq!(first_visible(&[], 4.0, 100.0, 14.0), 0);
    }

    #[test]
    fn tail_is_cut_at_a_word_leaving_room_for_the_ellipsis() {
        // 4 words of 40: 172 wide; 130 available, 116 after the «…»: the last two (84) fit, a third (128) does not
        assert_eq!(first_visible(&[40.0; 4], 4.0, 130.0, 14.0), 2);
        // a short word at the start of the tail still fits
        assert_eq!(first_visible(&[40.0, 40.0, 10.0, 40.0, 40.0], 4.0, 120.0, 14.0), 2);
        // nothing fits: the last word alone, to be cut
        assert_eq!(first_visible(&[40.0, 500.0], 4.0, 130.0, 14.0), 1);
    }

    #[test]
    fn long_word_is_cut_from_the_left() {
        let mut mm = |s: &str| m(s);
        assert_eq!(cut_word("абвгдеє", 36.0, &mut mm), "…деє");
        assert_eq!(cut_word("абв", 5.0, &mut mm), "…");
    }

    #[test]
    fn meter_follows_level_in_db() {
        assert_eq!(meter_fill(0.0), 0.0, "silence: empty");
        assert_eq!(meter_fill(1.0), 1.0, "loud: full");
        let quiet = meter_fill(10f32.powf(LEVEL_DB.0 / 20.0) * 1.01);
        assert!(quiet < 0.01, "{quiet}");
        let mid = meter_fill(10f32.powf((LEVEL_DB.0 + LEVEL_DB.1) / 40.0));
        assert!((mid - 0.5).abs() < 0.01, "{mid}");
        assert_eq!(meter_width(0.0), METER_MIN, "an empty meter still shows a dot");
        assert_eq!(meter_width(1.0), METER_W);
        assert_eq!(meter_width(3.0), METER_W);
    }

    #[test]
    fn meters_rise_fast_and_fall_slowly() {
        let mut t = talk();
        t.update(["", ""], [0.1, 0.0], 0, 0.0, &mut m);
        let up = t.meters();
        assert!(up[0] >= meter_fill(0.1) * 0.5 && up[1] == 0.0, "{up:?}");
        for _ in 0..20 {
            t.meters();
        }
        t.update(["", ""], [0.0, 0.0], 0, 1.0, &mut m);
        let down = t.meters();
        assert!(down[0] > meter_fill(0.1) * 0.8, "falls slowly: {down:?}");
    }

    #[test]
    fn short_text_shows_whole_and_new_words_fade_in() {
        let mut t = talk();
        t.update(["Привіт усім", ""], [0.0; 2], 3, 0.0, &mut m);
        let l = t.lines(0.0, &DARK, &mut m);
        assert_eq!(l[0].words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>(), ["Привіт", "усім"]);
        assert!(l[0].words[0].paint.alpha < 0.01, "a new word starts invisible");
        assert!(l[1].words.is_empty() && l[0].ellipsis == 0.0);
        t.update(["Привіт усім, друзі", ""], [0.0; 2], 3, 1.0, &mut m);
        let l = t.lines(1.0, &DARK, &mut m);
        assert_eq!(l[0].words[0].paint, Paint::solid(DARK.text), "kept words keep their birth");
        assert!(l[0].words[2].paint.alpha < 0.01);
    }

    #[test]
    fn long_text_slides_to_its_tail_under_the_ellipsis() {
        let mut t = talk();
        let label = t.label_width(&mut m);
        let avail = TEXT_W - label;
        let words: Vec<String> = (0..30).map(|i| format!("слово{i:02}")).collect(); // 63 px each
        t.update([&words[..10].join(" "), "Вони"], [0.0; 2], 0, 0.0, &mut m);
        let l = t.lines(0.0, &DARK, &mut m);
        assert!(l[0].ellipsis == 1.0, "starts at its tail, «…» shown");
        let last = l[0].words.last().unwrap();
        assert_eq!(last.text, "слово09");
        assert!(last.x + 63.0 <= avail + 0.1);
        let ell = m(ELLIPSIS) + 4.0;
        assert!(l[0].words.iter().filter(|w| w.paint.alpha > 0.0).all(|w| w.x >= ell - 0.1 || w.paint.alpha == 0.0));
        // two more words: the line eases to the new tail, then rests there
        t.update([&words[..12].join(" "), "Вони"], [0.0; 2], 0, 1.0, &mut m);
        let x_of = |l: &[LineOut; 2]| l[0].words.iter().find(|w| w.text == "слово11").map(|w| w.x).unwrap();
        let mid = x_of(&t.lines(1.0, &DARK, &mut m));
        let mut l = t.lines(1.0, &DARK, &mut m);
        for i in 0..40 {
            l = t.lines(1.0 + i as f64 * 0.025, &DARK, &mut m);
        }
        let first = l[0].words.iter().find(|w| w.paint.alpha > 0.5).unwrap();
        assert!((first.x - ell).abs() < 0.6, "first whole word right after «…»: {}", first.x);
        assert_eq!(l[0].words.last().unwrap().text, "слово11");
        let end = x_of(&l);
        assert!(mid > end + 20.0, "slid, not jumped: {mid} then {end}");
    }

    #[test]
    fn whole_draft_of_a_long_call_keeps_a_bounded_list() {
        let mut t = talk();
        let many = vec!["так"; 5000].join(" ");
        t.update([&many, &many], [0.0; 2], 3600, 0.0, &mut m);
        for _ in 0..3 {
            t.lines(0.1, &DARK, &mut m);
        }
        assert!(t.lines[0].words.len() <= KEEP);
        let more = format!("{many} кінець");
        t.update([&more, &many], [0.0; 2], 3601, 1.0, &mut m);
        let mut l = t.lines(1.0, &DARK, &mut m);
        for i in 0..40 {
            l = t.lines(1.0 + i as f64 * 0.025, &DARK, &mut m);
        }
        assert_eq!(l[0].words.last().unwrap().text, "кінець");
        assert_eq!(l[0].ellipsis, 1.0);
    }

    #[test]
    fn a_single_overlong_word_is_cut() {
        let mut t = talk();
        let long = "а".repeat(80); // 720 px
        t.update([&format!("так {long}"), &long], [0.0; 2], 0, 0.0, &mut m);
        let l = t.lines(1.0, &DARK, &mut m);
        let avail = TEXT_W - t.label_width(&mut m);
        for line in &l {
            let w = line.words.iter().find(|w| w.text.starts_with('…')).expect("cut word");
            assert!(m(&w.text) <= avail && w.x.abs() < 0.6, "{} at {}", w.text, w.x);
            assert_eq!(line.ellipsis, 0.0, "the cut word carries its own «…»");
        }
    }
}
