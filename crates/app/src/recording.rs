//! Recording a conversation from the app: the phases (dictation is paused while a recording runs or is processed),
//! the devices and recorder of the running one, and a worker that runs the clean pass of stopped and interrupted
//! records one at a time at below-normal priority.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use audio::{Feed, device};

use texts::{tr, trf};

use crate::calls::App;
use crate::records_pass::{LiveDraft, NoDraft, Paths};
use crate::settings::Settings;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Recording,
    Processing,
}

/// The phase transitions, apart from devices.
#[derive(Debug)]
pub struct Phases(Phase);

impl Phases {
    pub fn new() -> Phases {
        Phases(Phase::Idle)
    }

    pub fn get(&self) -> Phase {
        self.0
    }

    /// Only from Idle.
    pub fn start(&mut self) -> Result<(), String> {
        match self.0 {
            Phase::Idle => {
                self.0 = Phase::Recording;
                Ok(())
            }
            Phase::Recording => Err(tr("Запис уже триває").into()),
            Phase::Processing => Err(tr("Попередній запис ще обробляється").into()),
        }
    }

    /// Recording → Processing; false (nothing to do) in any other phase.
    pub fn stop(&mut self) -> bool {
        let was = self.0 == Phase::Recording;
        if was {
            self.0 = Phase::Processing;
        }
        was
    }

    /// Processing → Idle.
    pub fn passed(&mut self) {
        if self.0 == Phase::Processing {
            self.0 = Phase::Idle;
        }
    }

    pub fn dictation_allowed(&self) -> bool {
        self.0 == Phase::Idle
    }
}

impl Default for Phases {
    fn default() -> Phases {
        Phases::new()
    }
}

/// A running recording: the microphone of the settings and the PC's sound into `rec`.
pub struct Active {
    recorder: records::Recorder,
    mic_feed: Arc<Feed>,
    out_feed: Arc<Feed>,
    _mic: device::Stream,
    _out: audio::Capture,
    started: Instant,
    /// when either side was last heard
    heard: std::cell::Cell<Instant>,
    /// the ticker runs while this is true
    ticking: Arc<AtomicBool>,
    /// both sides are recognized live (the pill shows their lines)
    text: bool,
}

/// Both sides start now: what either stream kept from before is dropped (else one side starts early and the two
/// tracks are out of step by the time its stream was open before the start).
fn begin_both(mic: &Feed, out: &Feed) -> ((u32, std::sync::mpsc::Receiver<audio::Msg>), (u32, std::sync::mpsc::Receiver<audio::Msg>)) {
    (mic.begin_timed(), out.begin_timed())
}

/// The longest recording: its pass holds the whole audio in memory (about 550 MB per hour of recording).
pub const MAX_LENGTH: Duration = Duration::from_secs(3 * 60 * 60);

/// A level (RMS) above this is someone talking, not a quiet room.
const HEARD: f32 = 0.008;

fn limit_reached(started: Instant, now: Instant) -> bool {
    now.saturating_duration_since(started) >= MAX_LENGTH
}

/// Called about 5 times a second while a recording runs (the pill's update).
pub type Tick = Arc<dyn Fn() + Send + Sync>;

impl Active {
    /// `app`: the program whose call is recorded (its sound only where Windows allows, else the whole PC's).
    pub fn begin(mut rec: records::Record, s: &Settings, model: &Path, tick: Option<Tick>, app: Option<&App>) -> Result<Active, String> {
        let (mic_feed, out_feed) = (Arc::new(Feed::default()), Arc::new(Feed::default()));
        let (mic, _) = device::open(s.input_device.as_deref(), mic_feed.clone()).map_err(|e| trf("Мікрофон не відкрився: {}", &[&e]))?;
        let process = app.and_then(|a| a.exe.as_deref()).filter(|_| audio::process_loopback_supported()).and_then(|exe| {
            let pid = *crate::procs::roots(&crate::procs::list(), exe).first()?;
            audio::open_process_loopback(pid, out_feed.clone()).ok()
        });
        let (out, source) = match process {
            Some((p, _)) => (audio::Capture::Process(p), "process"),
            None => (
                audio::Capture::Device(device::open_loopback(out_feed.clone()).map_err(|e| trf("Звук комп'ютера не записується: {}", &[&e]))?.0),
                "endpoint",
            ),
        };
        rec.update_meta(|m| {
            m.source = source.into();
            m.app = app.map(|a| a.name.clone());
        })?;
        let half = (s.cpu_threads() / 2).max(1);
        let draft = || -> Result<Box<dyn records::Draft + Send>, String> {
            Ok(if s.records_live_text { Box::new(LiveDraft::start(s, model, half, true)?) } else { Box::new(NoDraft) })
        };
        let (d1, d2) = (draft()?, draft()?);
        let t0 = Instant::now();
        let ((me_rate, me_rx), (them_rate, them_rx)) = begin_both(&mic_feed, &out_feed);
        let recorder = records::Recorder::start_at(
            rec,
            records::Stream { rate: me_rate, rx: me_rx, draft: d1 },
            records::Stream { rate: them_rate, rx: them_rx, draft: d2 },
            t0,
        )?;
        let ticking = Arc::new(AtomicBool::new(true));
        if let Some(tick) = tick {
            let on = ticking.clone();
            std::thread::Builder::new()
                .name("record-tick".into())
                .spawn(move || {
                    while on.load(Ordering::SeqCst) {
                        tick();
                        std::thread::sleep(Duration::from_millis(200));
                    }
                })
                .map_err(|e| e.to_string())?;
        }
        Ok(Active { recorder, mic_feed, out_feed, _mic: mic, _out: out, started: Instant::now(), heard: Instant::now().into(), ticking, text: s.records_live_text })
    }

    /// What the pill shows now.
    pub fn conversation(&self) -> pill::Conversation {
        let (me, them) = self.recorder.draft();
        pill::Conversation { seconds: self.started.elapsed().as_secs(), me_level: self.mic_feed.level(), them_level: self.out_feed.level(), me, them, text: self.text }
    }

    /// How long neither side was heard (looked at on each tick).
    pub fn quiet_for(&self) -> Duration {
        if self.mic_feed.level().max(self.out_feed.level()) > HEARD {
            self.heard.set(Instant::now());
        }
        self.heard.get().elapsed()
    }

    /// A side that stopped recording, and why (each once).
    pub fn problem(&self) -> Option<String> {
        self.recorder.problem()
    }

    /// Stops both streams; the record is left in state Processing for the pass.
    pub fn end(self) -> Result<records::Record, String> {
        self.ticking.store(false, Ordering::SeqCst);
        self.recorder.stop_with(|| {
            self.mic_feed.end();
            self.out_feed.end();
        })
    }
}

/// Runs the clean pass of records one at a time on its own thread at below-normal priority; a queued or running
/// pass can be stopped.
pub struct Passes {
    tx: Sender<PathBuf>,
    /// the records queued or in their pass, each with its stop
    queued: Arc<Mutex<std::collections::HashMap<PathBuf, Arc<AtomicBool>>>>,
    running: Running,
}

/// The record in its pass now and how far it is.
pub type Running = Arc<Mutex<Option<(PathBuf, records::Shown)>>>;

/// How far a pass is, told by the pass at most a few times a second.
pub type Tell = Box<dyn Fn(records::Shown) + Send + Sync>;

/// How a pass ended.
#[derive(Clone, Debug, PartialEq)]
pub enum PassEnd {
    /// the record's title
    Done(String),
    /// by the user: the draft is shown, the audio kept
    Stopped,
    /// why
    Failed(String),
}

/// What a finished pass reports: the record folder and how it ended.
pub type PassDone = Box<dyn Fn(PathBuf, PassEnd) + Send>;

/// The pass of one record folder, stopped early once its flag is set, telling how far it is.
type PassWork = Box<dyn Fn(&Path, Arc<AtomicBool>, Tell) -> PassEnd + Send>;

impl Passes {
    /// `moved`: the running pass got further (see `running`).
    pub fn start(settings: Arc<Mutex<Settings>>, paths: Paths, done: PassDone, moved: Tick) -> Result<Passes, String> {
        let pass = move |dir: &Path, stop: Arc<AtomicBool>, tell: Tell| -> Result<PassEnd, String> {
            let mut rec = records::open(dir, std::time::SystemTime::now())?;
            let s = settings.lock().map_err(|e| e.to_string())?.clone();
            if crate::records_pass::run(&mut rec, &s, &paths, stop, tell)? == records::Ended::Stopped {
                return Ok(PassEnd::Stopped);
            }
            let folder = dir.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
            Ok(PassEnd::Done(records::heading(&rec.meta, &folder, rec.meta.duration_s)))
        };
        Passes::with(Box::new(move |dir, stop, tell| pass(dir, stop, tell).unwrap_or_else(PassEnd::Failed)), done, moved)
    }

    /// The worker running `work` per queued folder; a pass that panics fails its record and the worker goes on.
    fn with(work: PassWork, done: PassDone, moved: Tick) -> Result<Passes, String> {
        let (tx, rx) = channel::<PathBuf>();
        let queued: Arc<Mutex<std::collections::HashMap<PathBuf, Arc<AtomicBool>>>> = Arc::default();
        let mine = queued.clone();
        let running: Running = Arc::default();
        let now = running.clone();
        std::thread::Builder::new()
            .name("record-pass".into())
            .spawn(move || {
                below_normal();
                for dir in rx {
                    let stop = mine.lock().ok().and_then(|q| q.get(&dir).cloned()).unwrap_or_default();
                    if let Ok(mut n) = now.lock() {
                        *n = Some((dir.clone(), records::Shown::default()));
                    }
                    moved();
                    let tell: Tell = {
                        let (now, moved, dir) = (now.clone(), moved.clone(), dir.clone());
                        Box::new(move |shown| {
                            if let Ok(mut n) = now.lock()
                                && let Some((d, s)) = n.as_mut()
                                && *d == dir
                            {
                                *s = shown;
                            }
                            moved();
                        })
                    };
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&dir, stop, tell))).unwrap_or_else(|_| {
                        if let Ok(mut rec) = records::open(&dir, std::time::SystemTime::now()) {
                            let _ = rec.pass_left(records::State::Failed);
                        }
                        PassEnd::Failed(tr("Не вдалося обробити запис").into())
                    });
                    if let Ok(mut q) = mine.lock() {
                        q.remove(&dir);
                    }
                    if let Ok(mut n) = now.lock() {
                        *n = None;
                    }
                    moved();
                    done(dir, r);
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Passes { tx, queued, running })
    }

    /// Queues the pass of `dir`; false when it is queued or in its pass already.
    pub fn add(&self, dir: PathBuf) -> bool {
        let Ok(mut q) = self.queued.lock() else { return false };
        if q.contains_key(&dir) {
            return false;
        }
        q.insert(dir.clone(), Arc::default());
        drop(q);
        self.tx.send(dir).is_ok()
    }

    /// A pass is queued or running.
    pub fn busy(&self) -> bool {
        self.queued.lock().is_ok_and(|q| !q.is_empty())
    }

    /// Stops the pass of `dir`, running or still waiting; false when it is neither.
    pub fn stop(&self, dir: &Path) -> bool {
        self.queued.lock().ok().and_then(|q| q.get(dir).map(|s| s.store(true, Ordering::SeqCst))).is_some()
    }

    /// The record in its pass and how far it is, and the records waiting for theirs.
    pub fn now(&self) -> (Option<(PathBuf, records::Shown)>, Vec<PathBuf>) {
        let running = self.running.lock().ok().and_then(|n| n.clone());
        let waiting = self
            .queued
            .lock()
            .map(|q| q.keys().filter(|d| running.as_ref().is_none_or(|(r, _)| r != *d)).cloned().collect())
            .unwrap_or_default();
        (running, waiting)
    }
}

/// Conversation records in the app: the phase, the running recording, the pass worker; records left unfinished by
/// an earlier run are queued for their pass at start.
pub struct Records {
    phases: Phases,
    view: Arc<Mutex<Phase>>,
    active: Option<Active>,
    /// the record of the user's current recording (its pass ends the Processing phase)
    current: Option<PathBuf>,
    passes: Passes,
    settings: Arc<Mutex<Settings>>,
    root: PathBuf,
    model: PathBuf,
    tick: Tick,
}

impl Records {
    pub fn start(s: &Settings, model: &Path, dir: &Path, done: PassDone, tick: Tick, moved: Tick) -> Result<Records, String> {
        let settings = Arc::new(Mutex::new(s.clone()));
        let passes = Passes::start(settings.clone(), Paths::find(model, dir), done, moved)?;
        let root = records::root();
        for mut r in records::list(&root).into_iter().rev() {
            if r.unfinished() {
                passes.add(r.dir);
            } else {
                let _ = r.discard_finished_audio();
            }
        }
        Ok(Records { phases: Phases::new(), view: Arc::new(Mutex::new(Phase::Idle)), active: None, current: None, passes, settings, root, model: model.to_path_buf(), tick })
    }

    /// A record's pass is queued or running (the user's last recording, or one an earlier run left).
    pub fn passing(&self) -> bool {
        self.passes.busy()
    }

    /// The record in its pass and how far it is, and the records waiting for theirs.
    pub fn passes_now(&self) -> (Option<(PathBuf, records::Shown)>, Vec<PathBuf>) {
        self.passes.now()
    }

    /// The phase as the tray menu reads it.
    pub fn view(&self) -> Arc<Mutex<Phase>> {
        self.view.clone()
    }

    pub fn phase(&self) -> Phase {
        self.phases.get()
    }

    fn show(&self) {
        if let Ok(mut g) = self.view.lock() {
            *g = self.phases.get();
        }
    }

    /// Idle: starts a recording (of `app`'s call, if given); Recording: stops it and queues its pass. The new phase.
    pub fn toggle_for(&mut self, app: Option<&App>) -> Result<Phase, String> {
        let r = match self.phases.get() {
            Phase::Idle => self.begin(app),
            Phase::Recording => self.end(),
            Phase::Processing => Err(tr("Попередній запис ще обробляється").into()),
        };
        self.show();
        r.map(|()| self.phases.get())
    }

    fn begin(&mut self, app: Option<&App>) -> Result<(), String> {
        self.phases.start()?;
        let s = self.settings.lock().map_err(|e| e.to_string())?.clone();
        let started = records::create(&self.root, std::time::SystemTime::now()).and_then(|rec| {
            let dir = rec.dir.clone();
            match Active::begin(rec, &s, &self.model, Some(self.tick.clone()), app) {
                Ok(a) => Ok((a, dir)),
                Err(e) => {
                    let _ = std::fs::remove_dir_all(&dir); // nothing was recorded
                    Err(e)
                }
            }
        });
        match started {
            Ok((a, dir)) => {
                self.active = Some(a);
                self.current = Some(dir);
                Ok(())
            }
            Err(e) => {
                self.phases = Phases::new();
                Err(e)
            }
        }
    }

    fn end(&mut self) -> Result<(), String> {
        if !self.phases.stop() {
            return Ok(());
        }
        let Some(a) = self.active.take() else { return Ok(()) };
        match a.end() {
            Ok(rec) => {
                self.passes.add(rec.dir);
                Ok(())
            }
            Err(e) => {
                // the files stay (state recording): the next start finishes them
                self.phases.passed();
                self.current = None;
                Err(e)
            }
        }
    }

    /// A pass ended; true when it was the user's current recording (the phase goes back to Idle).
    pub fn finished(&mut self, dir: &Path) -> bool {
        let mine = self.current.as_deref() == Some(dir);
        if mine {
            self.current = None;
            self.phases.passed();
            self.show();
        }
        mine
    }

    pub fn dictation_allowed(&self) -> bool {
        self.phases.dictation_allowed()
    }

    /// Stops the pass of the record `dir`, running or waiting; false when it has none.
    pub fn stop_pass(&self, dir: &Path) -> bool {
        self.passes.stop(dir)
    }

    /// Queues another pass of a record that still has its audio (failed, stopped or done) with `voices` on the other
    /// side (0: found by the pass); a recording's audio stays after it.
    pub fn retry(&self, dir: &Path, voices: u32) -> Result<(), String> {
        // shown as processing at once; a crash before the pass queues it again at the next start
        records::open(dir, std::time::SystemTime::now())?.process_again(voices)?;
        self.passes.add(dir.to_path_buf());
        Ok(())
    }

    /// A new record made from the audio file `file`, queued for its pass; its folder. A file Windows cannot decode is
    /// refused before any record is made.
    pub fn import(&self, file: &Path) -> Result<PathBuf, String> {
        audio::decode::probe(file).map_err(|e| crate::records_pass::import_error(file, &e))?;
        let rec = records::import(&self.root, file, std::time::SystemTime::now())?;
        self.passes.add(rec.dir.clone());
        Ok(rec.dir)
    }

    /// The records folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// What the pill shows while a recording runs.
    pub fn conversation(&self) -> Option<pill::Conversation> {
        self.active.as_ref().map(Active::conversation)
    }

    /// How long neither side of the running recording was heard.
    pub fn quiet_for(&self) -> Option<Duration> {
        self.active.as_ref().map(Active::quiet_for)
    }

    /// A side of the running recording that stopped recording, and why (each once).
    pub fn problem(&self) -> Option<String> {
        self.active.as_ref()?.problem()
    }

    /// The running recording has reached MAX_LENGTH.
    pub fn too_long(&self, now: Instant) -> bool {
        self.active.as_ref().is_some_and(|a| limit_reached(a.started, now))
    }

    pub fn settings_changed(&self, s: &Settings) {
        if let Ok(mut g) = self.settings.lock() {
            *g = s.clone();
        }
    }

    /// Movo quits: a running recording is closed on disk and finished at the next start.
    pub fn quit(&mut self) {
        if let Some(a) = self.active.take() {
            let _ = a.end();
        }
    }
}

/// Movo is being uninstalled: the downloaded models beside `settings` go with it (a later install can download them
/// again), and the records under `root` too when the settings ask for it. The number of records deleted.
pub fn on_uninstall(settings: &Path, root: &Path) -> Result<usize, String> {
    if let Some(dir) = settings.parent() {
        let store = Settings::models_store(dir);
        for m in catalog::all().iter().filter(|m| !m.built_in) {
            let _ = store.delete(m);
        }
        let _ = std::fs::remove_dir(&store.dir); // only when empty
    }
    let (s, _) = Settings::load(settings)?;
    if s.records_delete_on_uninstall { records::delete_all(root) } else { Ok(0) }
}

fn below_normal() {
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
    // SAFETY: the pseudo handle of this thread.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
}

#[cfg(test)]
mod tests {
    #[test]
    fn both_sides_start_together_without_what_came_before() {
        let (mic, out) = (audio::Feed::default(), audio::Feed::default());
        mic.reset(16000);
        out.reset(48000);
        mic.audio(&[0.1; 1600]);
        out.audio(&[0.1; 4800]); // the loopback was open 0.1 s before the start
        let ((mr, mrx), (or, orx)) = super::begin_both(&mic, &out);
        assert_eq!((mr, or), (16000, 48000));
        assert_eq!(mrx.try_iter().count(), 0);
        assert_eq!(orx.try_iter().count(), 0, "the PC's sound from before the start would put «Вони» early");
    }

    use super::*;

    #[test]
    fn uninstall_deletes_records_only_when_the_setting_says_so() {
        let dir = std::env::temp_dir().join(format!("movo-uninstall-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (settings, root) = (dir.join("settings.json"), dir.join("records"));
        let rec = records::create(&root, std::time::SystemTime::now()).unwrap();
        let models = dir.join("models");
        std::fs::create_dir_all(models.join("parakeet-uk")).unwrap();
        for f in ["tokens.txt", "encoder.int8.onnx.part", "ready.json"] {
            std::fs::write(models.join("parakeet-uk").join(f), b"x").unwrap();
        }
        std::fs::create_dir_all(models.join("mine")).unwrap();
        assert_eq!(on_uninstall(&settings, &root), Ok(0), "no settings file: the records stay");
        assert!(!models.join("parakeet-uk").exists() && models.join("mine").is_dir(), "the downloaded model goes, nothing else");
        std::fs::remove_dir(models.join("mine")).unwrap();
        std::fs::write(&settings, r#"{"records_delete_on_uninstall": false}"#).unwrap();
        assert_eq!(on_uninstall(&settings, &root), Ok(0));
        assert!(rec.dir.is_dir());
        std::fs::write(&settings, r#"{"records_delete_on_uninstall": true}"#).unwrap();
        assert_eq!(on_uninstall(&settings, &root), Ok(1));
        assert!(!root.exists() && settings.is_file(), "the settings stay as before");
        assert!(!models.exists(), "the emptied models folder goes too");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_recording_stops_after_three_hours() {
        let t = Instant::now();
        assert_eq!(MAX_LENGTH, Duration::from_secs(3 * 60 * 60));
        assert!(!limit_reached(t, t));
        assert!(!limit_reached(t, t + MAX_LENGTH - Duration::from_secs(1)));
        assert!(limit_reached(t, t + MAX_LENGTH));
        assert!(limit_reached(t, t + MAX_LENGTH * 2), "a tick that came late still stops it");
    }

    #[test]
    fn start_only_from_idle() {
        let mut p = Phases::new();
        assert!(p.start().is_ok());
        assert_eq!(p.get(), Phase::Recording);
        assert!(p.start().is_err(), "a second recording while one runs");
    }

    #[test]
    fn stop_twice_is_one_stop() {
        let mut p = Phases::new();
        assert!(!p.stop(), "nothing to stop");
        p.start().unwrap();
        assert!(p.stop());
        assert!(!p.stop(), "the second stop does nothing");
        assert_eq!(p.get(), Phase::Processing);
        p.passed();
        assert_eq!(p.get(), Phase::Idle);
    }

    #[test]
    fn dictation_paused_while_recording_and_processing() {
        let mut p = Phases::new();
        assert!(p.dictation_allowed());
        p.start().unwrap();
        assert!(!p.dictation_allowed());
        p.stop();
        assert!(!p.dictation_allowed());
        p.passed();
        assert!(p.dictation_allowed());
    }

    #[test]
    fn start_refused_while_processing() {
        let mut p = Phases::new();
        p.start().unwrap();
        p.stop();
        assert!(p.start().is_err());
        assert_eq!(p.get(), Phase::Processing);
    }

    #[test]
    fn passed_outside_processing_changes_nothing() {
        let mut p = Phases::new();
        p.passed();
        assert_eq!(p.get(), Phase::Idle);
        p.start().unwrap();
        p.passed(); // a recovered record finished while a new one records
        assert_eq!(p.get(), Phase::Recording);
    }

    #[test]
    fn a_pass_that_panics_fails_its_record_and_the_next_one_runs() {
        let root = std::env::temp_dir().join(format!("movo-passes-panic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let bad = records::create(&root, std::time::SystemTime::now()).unwrap();
        let good = records::create(&root, std::time::SystemTime::now()).unwrap();
        let (tx, rx) = channel();
        let done: PassDone = Box::new(move |d, r| {
            let _ = tx.send((d, matches!(r, PassEnd::Done(_))));
        });
        let b = bad.dir.clone();
        let passes = Passes::with(Box::new(move |dir: &Path, _, _| if dir == b { panic!("broken file") } else { PassEnd::Done("T".into()) }), done, Arc::new(|| {})).unwrap();
        passes.add(bad.dir.clone());
        passes.add(good.dir.clone());
        let first = rx.recv_timeout(Duration::from_secs(10));
        let second = rx.recv_timeout(Duration::from_secs(10));
        let state = records::list(&root).into_iter().find(|r| r.dir == bad.dir).map(|r| r.meta.state);
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(first, Ok((bad.dir.clone(), false)));
        assert_eq!(second, Ok((good.dir.clone(), true)));
        assert_eq!(state, Some(records::State::Failed), "not queued again at every start");
    }

    #[test]
    fn stop_reaches_the_running_pass_and_a_waiting_one() {
        let (a, b) = (PathBuf::from("a"), PathBuf::from("b"));
        let (tx, rx) = channel();
        let (began_tx, began) = channel();
        let done: PassDone = Box::new(move |d, r| {
            let _ = tx.send((d, r));
        });
        // a pass runs until it is stopped (at most 10 s), then says whether it was
        let work: PassWork = Box::new(move |dir: &Path, stop: Arc<AtomicBool>, tell: Tell| {
            tell(records::Shown { percent: 40, left_s: Some(90) });
            let _ = began_tx.send(dir.to_path_buf());
            let end = Instant::now() + Duration::from_secs(10);
            while !stop.load(Ordering::SeqCst) && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(5));
            }
            if stop.load(Ordering::SeqCst) { PassEnd::Stopped } else { PassEnd::Done("T".into()) }
        });
        let moves = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let m = moves.clone();
        let passes = Passes::with(work, done, Arc::new(move || {
            m.fetch_add(1, Ordering::SeqCst);
        }))
        .unwrap();
        assert!(passes.add(a.clone()) && passes.add(b.clone()));
        assert!(!passes.add(b.clone()), "a record waiting already is not queued twice");
        assert!(passes.busy());
        assert_eq!(began.recv_timeout(Duration::from_secs(5)), Ok(a.clone()));
        assert_eq!(passes.now(), (Some((a.clone(), records::Shown { percent: 40, left_s: Some(90) })), vec![b.clone()]), "the running one and how far, the other waits");
        assert!(moves.load(Ordering::SeqCst) >= 2, "the window was told when the pass began and when it moved");
        assert!(passes.stop(&b), "the waiting one");
        assert!(passes.stop(&a), "the running one");
        assert!(!passes.stop(Path::new("c")), "one never queued");
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok((a, PassEnd::Stopped)));
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok((b.clone(), PassEnd::Stopped)));
        assert!(!passes.busy(), "nothing left once both ended");
        assert_eq!(passes.now(), (None, vec![]), "and nothing runs");
        // passed (or stopped) once, it can be queued again
        assert!(passes.add(b));
    }

    /// Needs the speech model: `MOVO_TEST_MODEL=<file> cargo test -p movo -- --ignored`.
    #[test]
    #[ignore]
    fn pass_worker_goes_on_after_a_record_it_cannot_read() {
        let model = PathBuf::from(std::env::var("MOVO_TEST_MODEL").unwrap_or_else(|_| "../../models/en-ru-uk.tzf".into()));
        let root = std::env::temp_dir().join(format!("movo-passes-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        // a record whose me.wav has a 4-byte fmt chunk, then an ordinary one
        let bad = records::create(&root, std::time::SystemTime::now()).unwrap();
        std::fs::write(bad.dir.join("me.wav"), b"RIFF\x18\0\0\0WAVEfmt \x04\0\0\0\x01\0\x01\0data\0\0\0\0").unwrap();
        let good = records::create(&root, std::time::SystemTime::now()).unwrap();
        let mut w = records::WavWriter::create(&good.dir.join("me.wav")).unwrap();
        w.write(&[0.0; 16000]).unwrap();
        w.finish().unwrap();
        let (tx, rx) = channel();
        let done: PassDone = Box::new(move |d, r| {
            let _ = tx.send((d, matches!(r, PassEnd::Done(_))));
        });
        let mut s = Settings::default();
        s.records_speakers = false;
        let passes = Passes::start(Arc::new(Mutex::new(s)), Paths::beside(&model), done, Arc::new(|| {})).unwrap();
        passes.add(bad.dir.clone());
        passes.add(good.dir.clone());
        let first = rx.recv_timeout(Duration::from_secs(120));
        let second = rx.recv_timeout(Duration::from_secs(120));
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(first, Ok((bad.dir.clone(), false)), "the unreadable record is reported failed");
        assert_eq!(second, Ok((good.dir.clone(), true)), "the next record still gets its pass");
    }
}
