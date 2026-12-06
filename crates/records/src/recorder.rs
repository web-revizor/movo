//! A running recording: the microphone («Я») and the PC's sound («Вони»), each on its own thread through a `Track`;
//! `draft.md` rewritten every few seconds; stop ends both at the same clock time.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use audio::Msg;
use texts::tr;

use crate::folder::{Record, State, write_atomic};
use crate::track::{Draft, Track};

/// Seconds since the recording started.
pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;

pub struct Stream {
    pub rate: u32,
    pub rx: Receiver<audio::Msg>,
    pub draft: Box<dyn Draft + Send>,
}

struct Shared {
    stop: AtomicBool,
    stop_at: Mutex<f64>,
    me: Mutex<String>,
    them: Mutex<String>,
}

pub struct Recorder {
    rec: Record,
    shared: Arc<Shared>,
    clock: Clock,
    streams: Vec<JoinHandle<Result<(String, f64), String>>>,
    writer: JoinHandle<()>,
}

const TICK: Duration = Duration::from_millis(100);
pub const DRAFT_EVERY: Duration = Duration::from_secs(5);

/// One stream until stop: packets to the track, silence by the clock while none come or after the device is gone.
fn run_stream(s: Stream, wav: PathBuf, clock: Clock, sh: Arc<Shared>, me: bool) -> Result<(String, f64), String> {
    let mut t = Track::new(&wav, if s.rate == 0 { 16000 } else { s.rate }, s.draft)?;
    let mut open = s.rate != 0;
    let mut shown = Instant::now();
    let text = if me { &sh.me } else { &sh.them };
    while !sh.stop.load(Ordering::SeqCst) {
        if open {
            match s.rx.recv_timeout(TICK) {
                Ok(Msg::Audio(x)) => t.push(&x, clock())?,
                Ok(Msg::Lost(_)) | Err(RecvTimeoutError::Disconnected) => open = false,
                Err(RecvTimeoutError::Timeout) => t.idle(clock())?,
            }
        } else {
            std::thread::sleep(TICK);
            t.idle(clock())?;
        }
        if shown.elapsed() >= Duration::from_millis(200) {
            if let Ok(mut g) = text.lock() {
                g.clear();
                g.push_str(t.text());
            }
            shown = Instant::now();
        }
    }
    if open {
        while let Ok(Msg::Audio(x)) = s.rx.try_recv() {
            t.push(&x, clock())?;
        }
    }
    let at = sh.stop_at.lock().map_or(0.0, |g| *g);
    let written = t.seconds().max(at);
    Ok((t.finish(at)?, written))
}

fn draft_text(rec: &Record, seconds: f64, me: &str, them: &str) -> String {
    let folder = rec.dir.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
    format!(
        "# {} ({})

**{}:** {me}

**{}:** {them}
",
        crate::markdown::title(rec.meta.app.as_deref(), &folder, seconds),
        tr("чернетка"),
        tr("Я"),
        tr("Вони")
    )
}

impl Recorder {
    pub fn start(rec: Record, me: Stream, them: Stream, clock: Clock) -> Result<Recorder, String> {
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            stop_at: Mutex::new(0.0),
            me: Mutex::new(String::new()),
            them: Mutex::new(String::new()),
        });
        let mut streams = vec![];
        for (s, name, is_me) in [(me, "me.wav", true), (them, "them.wav", false)] {
            let (wav, c, sh) = (rec.dir.join(name), clock.clone(), shared.clone());
            let h = std::thread::Builder::new()
                .name(format!("record-{}", if is_me { "me" } else { "them" }))
                .spawn(move || run_stream(s, wav, c, sh, is_me))
                .map_err(|e| e.to_string())?;
            streams.push(h);
        }
        let (r, sh, c) = (rec.clone(), shared.clone(), clock.clone());
        let writer = std::thread::Builder::new()
            .name("record-draft".into())
            .spawn(move || {
                let mut last = Instant::now();
                while !sh.stop.load(Ordering::SeqCst) {
                    std::thread::sleep(TICK);
                    if last.elapsed() >= DRAFT_EVERY {
                        let (me, them) = (sh.me.lock().map(|g| g.clone()).unwrap_or_default(), sh.them.lock().map(|g| g.clone()).unwrap_or_default());
                        let _ = write_atomic(&r.dir.join("draft.md"), draft_text(&r, c(), &me, &them).as_bytes());
                        last = Instant::now();
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Recorder { rec, shared, clock, streams, writer })
    }

    /// The latest draft texts («Я», «Вони»).
    pub fn draft(&self) -> (String, String) {
        let get = |m: &Mutex<String>| m.lock().map(|g| g.clone()).unwrap_or_default();
        (get(&self.shared.me), get(&self.shared.them))
    }

    /// Ends both streams at the clock's time; meta: state Processing, duration.
    pub fn stop(self) -> Result<Record, String> {
        let Recorder { mut rec, shared, clock, streams, writer } = self;
        if let Ok(mut g) = shared.stop_at.lock() {
            *g = clock();
        }
        shared.stop.store(true, Ordering::SeqCst);
        let mut done = vec![];
        for h in streams {
            done.push(h.join().map_err(|_| "a recording thread failed".to_string())?);
        }
        let _ = writer.join();
        let (me, them) = (done[0].as_ref().map_err(|e| e.clone())?, done[1].as_ref().map_err(|e| e.clone())?);
        let seconds = me.1.max(them.1);
        write_atomic(&rec.dir.join("draft.md"), draft_text(&rec, seconds, &me.0, &them.0).as_bytes())?;
        rec.meta.duration_s = seconds;
        rec.meta.audio = true;
        rec.meta.state = State::Processing;
        rec.save_meta()?;
        Ok(rec)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    struct Fixed(&'static str);
    impl Draft for Fixed {
        fn push(&mut self, _: &[f32]) -> Option<String> {
            Some(self.0.to_string())
        }
        fn finish(self: Box<Self>) -> String {
            self.0.to_string()
        }
    }

    fn root(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("movo-recorder-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn clock() -> (Arc<Mutex<f64>>, Clock) {
        let t = Arc::new(Mutex::new(0.0));
        let c = t.clone();
        (t, Arc::new(move || *c.lock().unwrap()))
    }

    fn secs(p: &std::path::Path) -> f64 {
        crate::wav::read(p).unwrap().len() as f64 / 16000.0
    }

    fn start(name: &str) -> (std::path::PathBuf, std::sync::mpsc::Sender<audio::Msg>, std::sync::mpsc::Sender<audio::Msg>, Arc<Mutex<f64>>, Recorder) {
        let r = root(name);
        let rec = crate::folder::create(&r, std::time::SystemTime::now()).unwrap();
        let (me_tx, me_rx) = channel();
        let (them_tx, them_rx) = channel();
        let (t, c) = clock();
        let me = Stream { rate: 16000, rx: me_rx, draft: Box::new(Fixed("моє")) };
        let them = Stream { rate: 16000, rx: them_rx, draft: Box::new(Fixed("їхнє")) };
        (r, me_tx, them_tx, t, Recorder::start(rec, me, them, c).unwrap())
    }

    #[test]
    fn recorder_writes_both_wavs_same_length() {
        let (r, me, _them, t, rec) = start("same");
        for _ in 0..100 {
            me.send(audio::Msg::Audio(vec![0.1; 320])).unwrap(); // 2 s in 20 ms blocks
        }
        *t.lock().unwrap() = 2.0;
        let done = rec.stop().unwrap();
        assert!((secs(&done.dir.join("me.wav")) - 2.0).abs() < 0.02);
        assert!((secs(&done.dir.join("them.wav")) - 2.0).abs() < 0.02, "loopback sent nothing: silence filled");
        let _ = std::fs::remove_dir_all(&r);
    }

    #[test]
    fn lost_microphone_keeps_recording() {
        let (r, me, them, t, rec) = start("lost");
        for _ in 0..50 {
            me.send(audio::Msg::Audio(vec![0.1; 320])).unwrap();
            them.send(audio::Msg::Audio(vec![0.1; 320])).unwrap();
        }
        me.send(audio::Msg::Lost("unplugged".into())).unwrap();
        drop(me);
        for _ in 0..100 {
            them.send(audio::Msg::Audio(vec![0.1; 320])).unwrap();
        }
        *t.lock().unwrap() = 3.0;
        let done = rec.stop().unwrap();
        assert!((secs(&done.dir.join("me.wav")) - 3.0).abs() < 0.02);
        assert!((secs(&done.dir.join("them.wav")) - 3.0).abs() < 0.02);
        let _ = std::fs::remove_dir_all(&r);
    }

    #[test]
    fn stop_sets_processing_and_duration() {
        let (r, _me, _them, t, rec) = start("meta");
        *t.lock().unwrap() = 1.5;
        let done = rec.stop().unwrap();
        assert_eq!(done.meta.state, State::Processing);
        assert!((done.meta.duration_s - 1.5).abs() < 0.02);
        assert_eq!(crate::folder::list(&r)[0], done);
        let _ = std::fs::remove_dir_all(&r);
    }

    #[test]
    fn draft_file_has_both_texts() {
        let (r, me, them, t, rec) = start("draft");
        me.send(audio::Msg::Audio(vec![0.1; 320])).unwrap();
        them.send(audio::Msg::Audio(vec![0.1; 320])).unwrap();
        *t.lock().unwrap() = 0.5;
        let done = rec.stop().unwrap();
        let d = std::fs::read_to_string(done.dir.join("draft.md")).unwrap();
        assert!(d.starts_with("# ") && d.contains("(чернетка)"), "{d}");
        assert!(d.contains("**Я:** моє") && d.contains("**Вони:** їхнє"), "{d}");
        let _ = std::fs::remove_dir_all(&r);
    }

    #[test]
    fn draft_shows_while_recording() {
        let (r, me, _them, _t, rec) = start("live");
        me.send(audio::Msg::Audio(vec![0.1; 320])).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while rec.draft().0.is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(rec.draft().0, "моє");
        rec.stop().unwrap();
        let _ = std::fs::remove_dir_all(&r);
    }
}
