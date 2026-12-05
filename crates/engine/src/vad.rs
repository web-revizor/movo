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
