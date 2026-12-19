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
    /// why a side stopped recording, until `problem` reports it
    problems: Mutex<[Option<String>; 2]>,
    loss: Mutex<[Option<f64>; 2]>,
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
fn run_stream(s: Stream, wav: PathBuf, clock: Clock, origin: Option<Instant>, sh: Arc<Shared>, me: bool) -> Result<(String, f64), String> {
    let mut t = Track::new(&wav, if s.rate == 0 { 16000 } else { s.rate }, s.draft)?;
    let mut open = s.rate != 0;
    let mut shown = Instant::now();
    let text = if me { &sh.me } else { &sh.them };
    let side = usize::from(!me);
    let lost = |at, reason| {
        if let Ok(mut loss) = sh.loss.lock() {
            loss[side].get_or_insert(at);
        }
        if let Ok(mut problems) = sh.problems.lock() {
            problems[side].get_or_insert(reason);
        }
    };
    let packet = |t: &mut Track, m| match m {
        Msg::Audio(x) => t.push(&x, clock()).map(|()| true),
        Msg::TimedAudio(x, at) => {
            let captured = origin.map_or_else(
                || clock(),
                |t| at.checked_duration_since(t).map_or_else(|| -t.duration_since(at).as_secs_f64(), |d| d.as_secs_f64()),
            );
            t.push_at(&x, captured).map(|()| true)
        }
        Msg::Lost(reason) => {
            lost(t.seconds(), reason);
            Ok(false)
        }
    };
    while !sh.stop.load(Ordering::SeqCst) {
        if open {
            match s.rx.recv_timeout(TICK) {
                Ok(m) => open = packet(&mut t, m)?,
                Err(RecvTimeoutError::Disconnected) => {
                    if !sh.stop.load(Ordering::SeqCst) {
                        lost(t.seconds(), tr("Звуковий пристрій від’єднався").into());
                    }
                    open = false;
                }
                Err(RecvTimeoutError::Timeout) if origin.is_none() => t.idle(clock())?,
                Err(RecvTimeoutError::Timeout) => {}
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
        while let Ok(m) = s.rx.try_recv() {
            if !packet(&mut t, m)? {
                break;
            }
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
        Self::start_streams(rec, me, them, clock, None)
    }

    pub fn start_at(rec: Record, me: Stream, them: Stream, origin: Instant) -> Result<Recorder, String> {
        Self::start_streams(rec, me, them, Arc::new(move || origin.elapsed().as_secs_f64()), Some(origin))
    }

    fn start_streams(rec: Record, me: Stream, them: Stream, clock: Clock, origin: Option<Instant>) -> Result<Recorder, String> {
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            stop_at: Mutex::new(0.0),
            me: Mutex::new(String::new()),
            them: Mutex::new(String::new()),
            problems: Mutex::new([None, None]),
            loss: Mutex::new([None, None]),
        });
        let mut streams = vec![];
        for (s, name, is_me) in [(me, "me.wav", true), (them, "them.wav", false)] {
            let (wav, c, sh) = (rec.dir.join(name), clock.clone(), shared.clone());
            let h = std::thread::Builder::new()
                .name(format!("record-{}", if is_me { "me" } else { "them" }))
                .spawn(move || {
                    let r = run_stream(s, wav, c.clone(), origin, sh.clone(), is_me);
                    if let Err(e) = &r {
                        let side = usize::from(!is_me);
                        if let Ok(mut problems) = sh.problems.lock() {
                            problems[side].get_or_insert_with(|| e.clone());
                        }
                        if let Ok(mut loss) = sh.loss.lock() {
                            loss[side].get_or_insert_with(|| c());
                        }
                    }
                    r
                })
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

    /// A side that stopped recording, and why; each one is reported once.
    pub fn problem(&self) -> Option<String> {
        self.shared.problems.lock().ok()?.iter_mut().enumerate().find_map(|(side, reason)| {
            reason.take().map(|reason| format!("{}: {reason}", if side == 0 { tr("Мікрофон") } else { tr("Звук комп’ютера") }))
        })
    }

    /// Ends both streams at the clock's time; meta: state Processing, duration. A side that failed keeps what it wrote
    /// (the pass reads what it can), so the record always goes on to its pass.
    pub fn stop(self) -> Result<Record, String> {
        self.stop_with(|| {})
    }

    pub fn stop_with(self, disconnect: impl FnOnce()) -> Result<Record, String> {
        let Recorder { mut rec, shared, clock, streams, writer } = self;
        let at = clock();
        if let Ok(mut g) = shared.stop_at.lock() {
            *g = at;
        }
        shared.stop.store(true, Ordering::SeqCst);
        disconnect();
        let done: Vec<Result<(String, f64), String>> =
            streams.into_iter().map(|h| h.join().unwrap_or_else(|_| Err("a recording thread failed".into()))).collect();
        let _ = writer.join();
        let text = |i: usize| done[i].as_ref().map_or(String::new(), |d| d.0.clone());
        let seconds = done.iter().flatten().map(|d| d.1).fold(at, f64::max);
        write_atomic(&rec.dir.join("draft.md"), draft_text(&rec, seconds, &text(0), &text(1)).as_bytes())?;
        let loss = shared.loss.lock().map_or([None, None], |times| *times);
        rec.update_meta(|m| {
            m.duration_s = seconds;
            m.audio = true;
            m.state = State::Processing;
            m.capture_loss = loss;
        })?;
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
        assert_eq!(done.meta.capture_loss, [Some(1.0), None]);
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

    #[test]
    fn names_given_while_recording_survive_stop() {
        let (r, _me, _them, t, rec) = start("names");
        // the window renames «Я» on its own copy of the record, read from disk
        let mut page = crate::folder::list(&r).remove(0);
        crate::view::rename(&mut page, "me", "Оля").unwrap();
        *t.lock().unwrap() = 0.5;
        rec.stop().unwrap();
        let back = crate::folder::list(&r).remove(0);
        assert_eq!(back.meta.names.get("me").map(String::as_str), Some("Оля"), "the stop saved its older copy over the name");
        let _ = std::fs::remove_dir_all(&r);
    }

    #[test]
    fn one_side_failing_still_leaves_the_record_for_its_pass() {
        let r = root("side");
        let rec = crate::folder::create(&r, std::time::SystemTime::now()).unwrap();
        std::fs::create_dir(rec.dir.join("me.wav")).unwrap(); // the microphone's file cannot be written
        let (me_tx, me_rx) = channel();
        let (them_tx, them_rx) = channel();
        let (t, c) = clock();
        let me = Stream { rate: 16000, rx: me_rx, draft: Box::new(Fixed("моє")) };
        let them = Stream { rate: 16000, rx: them_rx, draft: Box::new(Fixed("їхнє")) };
        let running = Recorder::start(rec, me, them, c).unwrap();
        for _ in 0..50 {
            let _ = me_tx.send(audio::Msg::Audio(vec![0.1; 320]));
            them_tx.send(audio::Msg::Audio(vec![0.1; 320])).unwrap();
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let mut problem = None;
        while problem.is_none() && std::time::Instant::now() < deadline {
            problem = running.problem();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(problem.is_some_and(|p| p.contains("me.wav")), "the failure is known while recording");
        assert_eq!(running.problem(), None, "and reported once");
        *t.lock().unwrap() = 1.0;
        let done = running.stop();
        let back = crate::folder::list(&r).remove(0);
        assert!(done.is_ok(), "the whole record was reported failed: {done:?}");
        assert_eq!(back.meta.state, State::Processing, "the record is left for the next start instead of its pass now");
        assert!((secs(&back.dir.join("them.wav")) - 1.0).abs() < 0.02);
        let _ = std::fs::remove_dir_all(&r);
    }
}
