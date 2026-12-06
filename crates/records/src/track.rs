//! One stream of a recording: audio as the device delivers it → 16 kHz → the WAV on disk and the live draft. Silence
//! the device does not deliver (a loopback while nothing plays) is filled by the clock, so both streams stay in step.

use std::path::Path;

use crate::wav::WavWriter;

/// The live recognition of one stream: 16 kHz audio in, the text so far out (None: unchanged).
pub trait Draft {
    fn push(&mut self, x16: &[f32]) -> Option<String>;
    fn finish(self: Box<Self>) -> String;
}

const RATE: f64 = 16000.0;
/// The stream may lag the clock this much before silence is written (packets come in bursts).
const MAX_LAG_S: f64 = 0.3;

pub struct Track {
    wav: WavWriter,
    resampler: Option<engine::resample::Resampler>,
    draft: Box<dyn Draft>,
    text: String,
    written: u64,
}

impl Track {
    pub fn new(wav: &Path, rate: u32, draft: Box<dyn Draft>) -> Result<Track, String> {
        let resampler = if rate == 16000 { None } else { Some(engine::resample::Resampler::new(rate, 16000)?) };
        Ok(Track { wav: WavWriter::create(wav)?, resampler, draft, text: String::new(), written: 0 })
    }

    fn write16(&mut self, x16: &[f32]) -> Result<(), String> {
        if x16.is_empty() {
            return Ok(());
        }
        self.wav.write(x16)?;
        self.written += x16.len() as u64;
        if let Some(t) = self.draft.push(x16) {
            self.text = t;
        }
        Ok(())
    }

    /// Writes silence until `now_s`, in one-second blocks.
    fn fill_to(&mut self, now_s: f64) -> Result<(), String> {
        let target = (now_s.max(0.0) * RATE).round() as u64;
        while self.written < target {
            let n = (target - self.written).min(16000) as usize;
            self.write16(&vec![0.0; n])?;
        }
        Ok(())
    }

    /// Audio as it came; `now_s`: the recording's clock, seconds since its start.
    pub fn push(&mut self, x: &[f32], _now_s: f64) -> Result<(), String> {
        let x16 = match &mut self.resampler {
            Some(r) => r.push(x),
            None => x.to_vec(),
        };
        self.write16(&x16)
    }

    /// No packet came: silence is written up to the clock when the stream is more than 0.3 s behind it.
    pub fn idle(&mut self, now_s: f64) -> Result<(), String> {
        if now_s - self.seconds() > MAX_LAG_S {
            self.fill_to(now_s)?;
        }
        Ok(())
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Seconds written so far.
    pub fn seconds(&self) -> f64 {
        self.written as f64 / RATE
    }

    /// Fills to the clock, closes the WAV; the final draft text.
    pub fn finish(mut self, now_s: f64) -> Result<String, String> {
        if let Some(r) = &mut self.resampler {
            let tail = r.finish();
            self.write16(&tail)?;
        }
        self.fill_to(now_s)?;
        self.wav.finish()?;
        Ok(self.draft.finish())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Text = samples seen so far.
    struct Count(usize);
    impl Draft for Count {
        fn push(&mut self, x16: &[f32]) -> Option<String> {
            self.0 += x16.len();
            Some(self.0.to_string())
        }
        fn finish(self: Box<Self>) -> String {
            format!("{} done", self.0)
        }
    }

    fn temp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("movo-track-test-{name}-{}.wav", std::process::id()))
    }

    fn len_s(p: &Path) -> f64 {
        crate::wav::read(p).unwrap().len() as f64 / 16000.0
    }

    fn tone(n: usize) -> Vec<f32> {
        (0..n).map(|i| (i as f32 * 0.03).sin() * 0.3).collect()
    }

    #[test]
    fn track_writes_16k_from_48k() {
        let p = temp("48k");
        let mut t = Track::new(&p, 48_000, Box::new(Count(0))).unwrap();
        for c in tone(48_000).chunks(480) {
            t.push(c, 0.0).unwrap();
        }
        t.finish(0.0).unwrap();
        assert!((len_s(&p) - 1.0).abs() < 0.01, "{} s", len_s(&p));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn track_fills_silence_by_the_clock() {
        let p = temp("fill");
        let mut t = Track::new(&p, 16_000, Box::new(Count(0))).unwrap();
        t.push(&tone(8_000), 0.5).unwrap();
        t.idle(3.5).unwrap();
        assert!((t.seconds() - 3.5).abs() < 0.02, "{}", t.seconds());
        t.finish(3.5).unwrap();
        assert!((len_s(&p) - 3.5).abs() < 0.02, "{} s", len_s(&p));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn track_does_not_pad_small_lag() {
        let p = temp("lag");
        let mut t = Track::new(&p, 16_000, Box::new(Count(0))).unwrap();
        t.push(&tone(16_000), 1.0).unwrap();
        t.idle(1.2).unwrap();
        assert!((t.seconds() - 1.0).abs() < 1e-9, "{}", t.seconds());
        t.finish(1.0).unwrap();
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn track_finish_fills_to_stop_time() {
        let p = temp("stop");
        let t = Track::new(&p, 16_000, Box::new(Count(0))).unwrap();
        assert_eq!(t.finish(2.0).unwrap(), "32000 done", "the silence also reaches the draft");
        assert!((len_s(&p) - 2.0).abs() < 0.02, "{} s", len_s(&p));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn track_text_is_latest_draft() {
        let p = temp("text");
        let mut t = Track::new(&p, 16_000, Box::new(Count(0))).unwrap();
        assert_eq!(t.text(), "");
        t.push(&tone(1600), 0.1).unwrap();
        t.push(&tone(1600), 0.2).unwrap();
        assert_eq!(t.text(), "3200");
        t.finish(0.2).unwrap();
        let _ = std::fs::remove_file(&p);
    }
}
