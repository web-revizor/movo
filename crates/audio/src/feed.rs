//! What the input stream's callback feeds: between recordings the last PREROLL seconds are kept (a word started
//! together with the press is not cut); during a recording blocks go to its channel; a lost device ends the
//! recording with an error and marks the stream for reopening. Shared between the audio thread and the app.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

pub const PREROLL_S: f32 = 0.5;
/// No block for this long reads as silence (a loopback sends nothing while the PC is quiet).
const LEVEL_HOLD: Duration = Duration::from_millis(300);

#[derive(Debug, PartialEq)]
pub enum Msg {
    Audio(Vec<f32>),
    TimedAudio(Vec<f32>, Instant),
    /// the microphone stopped working (unplugged, disabled, taken over); the recording ends
    Lost(String),
}

#[derive(Default)]
struct Inner {
    rate: u32,
    pre: VecDeque<Vec<f32>>,
    pre_len: usize,
    tx: Option<Sender<Msg>>,
    level: f32,
    level_at: Option<Instant>,
    lost: bool,
    timed: bool,
}

#[derive(Default)]
pub struct Feed(Mutex<Inner>);

impl Feed {
    /// A new stream at `rate` starts feeding: the pre-roll of an older stream is dropped.
    pub fn reset(&self, rate: u32) {
        if let Ok(mut g) = self.0.lock() {
            g.rate = rate;
            g.pre.clear();
            g.pre_len = 0;
            g.lost = false;
        }
    }

    /// Mono audio from the stream callback.
    pub fn audio(&self, x: &[f32]) {
        self.audio_at(x, None);
    }

    pub(crate) fn audio_at(&self, x: &[f32], captured: Option<Instant>) {
        let Ok(mut g) = self.0.lock() else { return };
        if let Some(tx) = &g.tx {
            let rms = if x.is_empty() { 0.0 } else { (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt() };
            let packet = match captured.filter(|_| g.timed) {
                Some(at) => Msg::TimedAudio(x.to_vec(), at),
                None => Msg::Audio(x.to_vec()),
            };
            let _ = tx.send(packet);
            g.level = rms;
            g.level_at = Some(Instant::now());
            return;
        }
        let max = (PREROLL_S * g.rate as f32) as usize;
        g.pre.push_back(x.to_vec());
        g.pre_len += x.len();
        while g.pre_len > max && g.pre.len() > 1 {
            let n = g.pre.pop_front().map_or(0, |b| b.len());
            g.pre_len -= n;
        }
    }

    /// The stream reported an error it does not recover from.
    pub fn error(&self, e: String) {
        let Ok(mut g) = self.0.lock() else { return };
        g.lost = true;
        g.pre.clear();
        g.pre_len = 0;
        if let Some(tx) = g.tx.take() {
            let _ = tx.send(Msg::Lost(e));
        }
        g.level = 0.0;
    }

    /// Starts a recording: its channel gets the pre-roll first, then every new block. (rate, receiver)
    pub fn begin(&self) -> (u32, Receiver<Msg>) {
        self.begin_stream(false)
    }

    pub fn begin_timed(&self) -> (u32, Receiver<Msg>) {
        self.begin_stream(true)
    }

    fn begin_stream(&self, timed: bool) -> (u32, Receiver<Msg>) {
        let (tx, rx) = channel();
        let Ok(mut g) = self.0.lock() else { return (0, rx) };
        for b in g.pre.drain(..) {
            if !timed {
                let _ = tx.send(Msg::Audio(b));
            }
        }
        g.pre_len = 0;
        g.tx = Some(tx);
        g.timed = timed;
        (g.rate, rx)
    }

    /// Ends the recording (its channel closes once the receiver has read what was sent).
    pub fn end(&self) {
        if let Ok(mut g) = self.0.lock() {
            g.tx = None;
            g.level = 0.0;
        }
    }

    /// RMS of the last block during a recording, 0 otherwise or when no block came lately (for the level bars).
    pub fn level(&self) -> f32 {
        self.0.lock().map_or(0.0, |g| if g.level_at.is_some_and(|t| t.elapsed() <= LEVEL_HOLD) { g.level } else { 0.0 })
    }

    /// The stream was lost and must be reopened before the next recording.
    pub fn lost(&self) -> bool {
        self.0.lock().is_ok_and(|g| g.lost)
    }

    /// Forget what was kept from before (the microphone mode changed).
    pub fn clear_preroll(&self) {
        if let Ok(mut g) = self.0.lock() {
            g.pre.clear();
            g.pre_len = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(rx: &Receiver<Msg>) -> Vec<Msg> {
        rx.try_iter().collect()
    }

    #[test]
    fn recording_gets_the_preroll_then_live_blocks() {
        let f = Feed::default();
        f.reset(1000);
        for i in 0..10 {
            f.audio(&[i as f32; 100]); // 0.1 s each
        }
        let (rate, rx) = f.begin();
        f.audio(&[99.0; 100]);
        f.end();
        f.audio(&[7.0; 100]); // after the end: back to the pre-roll
        assert_eq!(rate, 1000);
        let got = all(&rx);
        let firsts: Vec<f32> = got.iter().map(|m| if let Msg::Audio(a) = m { a[0] } else { -1.0 }).collect();
        assert_eq!(firsts, vec![5.0, 6.0, 7.0, 8.0, 9.0, 99.0], "the last 0.5 s, then the live block");
    }

    #[test]
    fn level_only_while_recording() {
        let f = Feed::default();
        f.reset(1000);
        f.audio(&[0.5; 100]);
        assert_eq!(f.level(), 0.0);
        let (_r, _rx) = f.begin();
        f.audio(&[0.5; 100]);
        assert!((f.level() - 0.5).abs() < 1e-6);
        f.end();
        assert_eq!(f.level(), 0.0);
    }

    #[test]
    fn device_lost_reports_error() {
        let f = Feed::default();
        f.reset(1000);
        let (_r, rx) = f.begin();
        f.audio(&[0.1; 100]);
        f.error("пристрій вимкнено".into());
        let got = all(&rx);
        assert_eq!(got.last(), Some(&Msg::Lost("пристрій вимкнено".into())));
        assert!(f.lost(), "the stream must be reopened");
        f.reset(48_000);
        assert!(!f.lost(), "a new stream clears the mark");
    }

    #[test]
    fn device_lost_while_idle_marks_for_reopen() {
        let f = Feed::default();
        f.reset(1000);
        f.audio(&[0.1; 100]);
        f.error("gone".into());
        assert!(f.lost());
        f.reset(16_000);
        let (rate, rx) = f.begin();
        assert_eq!(rate, 16_000);
        assert_eq!(all(&rx), vec![], "nothing from the old stream");
    }

    #[test]
    fn clear_preroll_drops_old_audio() {
        let f = Feed::default();
        f.reset(1000);
        f.audio(&[1.0; 100]);
        f.clear_preroll();
        let (_r, rx) = f.begin();
        assert_eq!(all(&rx), vec![]);
    }

    #[test]
    fn level_falls_to_zero_when_blocks_stop_coming() {
        // a loopback sends nothing while the PC is silent
        let f = Feed::default();
        f.reset(1000);
        let (_r, _rx) = f.begin();
        f.audio(&[0.5; 100]);
        assert!(f.level() > 0.4);
        std::thread::sleep(std::time::Duration::from_millis(400));
        assert_eq!(f.level(), 0.0);
    }
}
