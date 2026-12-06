//! earshot VAD: speech marks per tinyasr frame (file mode) and P(speech) per chunk (live mode).

const HOP: usize = 256; // 16 ms at 16 kHz, earshot's frame
const ON: f32 = 0.5; // speech starts above this probability
const OFF: f32 = 0.35; // and ends at or below this one (tinyasr's default hysteresis)

fn frame(x: &[f32]) -> [f32; HOP] {
    let mut buf = [0.0f32; HOP];
    for (d, s) in buf.iter_mut().zip(x) {
        *d = s.clamp(-1.0, 1.0);
    }
    buf
}

/// A detector for a live session: P(speech) of each chunk = the highest of its frames.
pub struct Stream(Box<earshot::Detector>);

impl Stream {
    pub fn new() -> Stream {
        Stream(earshot::Detector::default_boxed())
    }

    pub fn chunk(&mut self, x: &[f32]) -> f32 {
        x.chunks(HOP).map(|h| self.0.predict_f32(&frame(h))).fold(0.0, f32::max)
    }
}

impl Default for Stream {
    fn default() -> Stream {
        Stream::new()
    }
}

/// Sample ranges of speech in 16 kHz audio (earshot, the hysteresis above).
pub fn speech_runs(audio: &[f32]) -> Vec<(usize, usize)> {
    const JOIN: usize = 16000 * 3 / 10; // runs closer than 0.3 s are one run
    const MIN: usize = 16000 / 10; // runs shorter than 0.1 s are dropped
    let mut d = earshot::Detector::default_boxed();
    let mut on = false;
    let mut runs: Vec<(usize, usize)> = vec![];
    for (i, h) in audio.chunks(HOP).enumerate() {
        let p = d.predict_f32(&frame(h));
        on = p > ON || (on && p > OFF);
        if on {
            let (a, b) = (i * HOP, (i * HOP + h.len()).min(audio.len()));
            match runs.last_mut() {
                Some(last) if a <= last.1 + JOIN => last.1 = b,
                _ => runs.push((a, b)),
            }
        }
    }
    runs.retain(|(a, b)| b - a >= MIN);
    runs
}

/// Splits `range` at its longest quiet stretch (20 ms frames of lowest energy) until every part lasts at most
/// `max_s` seconds; the parts cover the range without gaps.
pub fn cut(audio: &[f32], range: (usize, usize), max_s: f32) -> Vec<(usize, usize)> {
    const F: usize = 320; // 20 ms
    let (a, b) = range;
    let max = (max_s * 16000.0) as usize;
    if b - a <= max || b - a < 2 * F {
        return vec![(a, b)];
    }
    let energy: Vec<f32> = audio[a..b].chunks(F).map(|c| c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).collect();
    let mut sorted = energy.clone();
    sorted.sort_by(f32::total_cmp);
    let (low, median) = (sorted[0], sorted[sorted.len() / 2]);
    let quiet = low + (median - low) * 0.1;
    // the longest run of quiet frames, away from the very ends so no part is a sliver
    let (mut best, mut run_start, mut best_len) = (energy.len() / 2, None, 0);
    let edge = (energy.len() / 10).max(1);
    for (i, &e) in energy.iter().enumerate().chain([(energy.len(), &f32::INFINITY)]) {
        if e <= quiet && i >= edge && i < energy.len() - edge {
            run_start.get_or_insert(i);
        } else if let Some(s) = run_start.take() {
            if i - s > best_len {
                (best, best_len) = ((s + i) / 2, i - s);
            }
        }
    }
    let at = a + best * F;
    let mut out = cut(audio, (a, at), max_s);
    out.extend(cut(audio, (at, b), max_s));
    out
}

/// Speech flag per `frame_len` samples: a frame is speech when any earshot frame inside it is.
pub fn speech_frames(audio: &[f32], frame_len: usize) -> Vec<bool> {
    let mut d = earshot::Detector::default_boxed();
    let mut on = false;
    let hops: Vec<bool> = audio
        .chunks(HOP)
        .map(|h| {
            let p = d.predict_f32(&frame(h));
            on = p > ON || (on && p > OFF);
            on
        })
        .collect();
    let n = audio.len().div_ceil(frame_len);
    (0..n)
        .map(|i| {
            let (a, b) = (i * frame_len / HOP, ((i + 1) * frame_len).div_ceil(HOP).min(hops.len()));
            hops.get(a..b).is_some_and(|s| s.iter().any(|&v| v))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: usize = 16000;

    /// Tone bursts of `burst` s separated by `gap` s of silence, `total` s long.
    fn bursts(total: f32, burst: f32, gap: f32) -> Vec<f32> {
        let n = (total * R as f32) as usize;
        let period = ((burst + gap) * R as f32) as usize;
        let on = (burst * R as f32) as usize;
        (0..n).map(|i| if i % period < on { (i as f32 * 0.07).sin() * 0.3 } else { 0.0 }).collect()
    }

    #[test]
    fn cut_keeps_every_part_within_limit() {
        let x = bursts(45.0, 7.0, 0.3);
        let parts = cut(&x, (0, x.len()), 20.0);
        assert!(parts.len() >= 3, "{parts:?}");
        assert_eq!(parts.first().unwrap().0, 0);
        assert_eq!(parts.last().unwrap().1, x.len());
        for p in parts.windows(2) {
            assert_eq!(p[0].1, p[1].0, "no gaps or overlaps: {parts:?}");
        }
        for &(a, b) in &parts {
            assert!(b - a <= 20 * R, "part of {} s", (b - a) as f32 / R as f32);
        }
        // every cut falls inside a silent gap
        for &(a, _) in &parts[1..] {
            assert_eq!(x[a], 0.0, "cut at {} s is not in a pause", a as f32 / R as f32);
        }
    }

    #[test]
    fn cut_of_short_range_is_itself() {
        let x = bursts(10.0, 2.0, 0.5);
        assert_eq!(cut(&x, (1600, 80000), 20.0), vec![(1600, 80000)]);
    }

    #[test]
    fn speech_runs_of_silence_is_empty() {
        assert!(speech_runs(&vec![0.0; 3 * R]).is_empty());
        assert!(speech_runs(&[]).is_empty());
    }

    #[test]
    fn speech_runs_find_speech() {
        let p = concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples/tg-crop-12-32.wav");
        let Ok((x, 16000)) = crate::wav::read(p) else {
            println!("SKIP: {p} missing");
            return;
        };
        let runs = speech_runs(&x);
        let speech: usize = runs.iter().map(|(a, b)| b - a).sum();
        assert!(!runs.is_empty() && speech > x.len() / 2, "{runs:?}");
        assert!(runs.windows(2).all(|w| w[0].1 <= w[1].0), "sorted, not overlapping");
    }
}
