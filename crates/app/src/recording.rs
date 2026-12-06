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
use crate::records_pass::{LiveDraft, Paths};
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
            Phase::Recording => Err(tr("Запис уже йде").into()),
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
    /// the ticker runs while this is true
    ticking: Arc<AtomicBool>,
}

/// Both sides start now: what either stream kept from before is dropped (else one side starts early and the two
/// tracks are out of step by the time its stream was open before the start).
fn begin_both(mic: &Feed, out: &Feed) -> ((u32, std::sync::mpsc::Receiver<audio::Msg>), (u32, std::sync::mpsc::Receiver<audio::Msg>)) {
    mic.clear_preroll();
    out.clear_preroll();
    (mic.begin(), out.begin())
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
        let out = match process {
            Some((p, _)) => {
                rec.meta.source = "process".into();
                audio::Capture::Process(p)
            }
            None => {
                rec.meta.source = "endpoint".into();
                audio::Capture::Device(device::open_loopback(out_feed.clone()).map_err(|e| trf("Звук комп'ютера не записується: {}", &[&e]))?.0)
            }
        };
        rec.meta.app = app.map(|a| a.name.clone());
        rec.save_meta()?;
        let half = (s.threads / 2).max(1);
        let (d1, d2) = (LiveDraft::start(s, model, half, true)?, LiveDraft::start(s, model, half, true)?);
        let ((me_rate, me_rx), (them_rate, them_rx)) = begin_both(&mic_feed, &out_feed);
        let t0 = Instant::now();
        let recorder = records::Recorder::start(
            rec,
            records::Stream { rate: me_rate, rx: me_rx, draft: Box::new(d1) },
            records::Stream { rate: them_rate, rx: them_rx, draft: Box::new(d2) },
            Arc::new(move || t0.elapsed().as_secs_f64()),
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
        Ok(Active { recorder, mic_feed, out_feed, _mic: mic, _out: out, started: Instant::now(), ticking })
    }

    /// What the pill shows now.
    pub fn conversation(&self) -> pill::Conversation {
        let (me, them) = self.recorder.draft();
        pill::Conversation { seconds: self.started.elapsed().as_secs(), me_level: self.mic_feed.level(), them_level: self.out_feed.level(), me, them }
    }

    /// Stops both streams; the record is left in state Processing for the pass.
    pub fn end(self) -> Result<records::Record, String> {
        self.ticking.store(false, Ordering::SeqCst);
        self.mic_feed.end();
        self.out_feed.end();
        self.recorder.stop()
    }
}

/// Runs the clean pass of records one at a time on its own thread at below-normal priority.
pub struct Passes(Sender<PathBuf>);

/// What a finished pass reports: the record folder and its title, or why it failed.
pub type PassDone = Box<dyn Fn(PathBuf, Result<String, String>) + Send>;

impl Passes {
    pub fn start(settings: Arc<Mutex<Settings>>, paths: Paths, done: PassDone) -> Result<Passes, String> {
        let (tx, rx) = channel::<PathBuf>();
        std::thread::Builder::new()
            .name("record-pass".into())
            .spawn(move || {
                below_normal();
                for dir in rx {
                    let r = (|| {
                        let mut rec = records::open(&dir, std::time::SystemTime::now())?;
                        let s = settings.lock().map_err(|e| e.to_string())?.clone();
                        crate::records_pass::run(&mut rec, &s, &paths)?;
                        let folder = dir.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
                        Ok(records::title(rec.meta.app.as_deref(), &folder, rec.meta.duration_s))
                    })();
                    done(dir, r);
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Passes(tx))
    }

    pub fn add(&self, dir: PathBuf) {
        let _ = self.0.send(dir);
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
    pub fn start(s: &Settings, model: &Path, dir: &Path, done: PassDone, tick: Tick) -> Result<Records, String> {
        let settings = Arc::new(Mutex::new(s.clone()));
        let passes = Passes::start(settings.clone(), Paths::find(model, dir), done)?;
        let root = records::root();
        for r in records::list(&root).into_iter().rev().filter(records::Record::unfinished) {
            passes.add(r.dir);
        }
        Ok(Records { phases: Phases::new(), view: Arc::new(Mutex::new(Phase::Idle)), active: None, current: None, passes, settings, root, model: model.to_path_buf(), tick })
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

    /// The records folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// What the pill shows while a recording runs.
    pub fn conversation(&self) -> Option<pill::Conversation> {
        self.active.as_ref().map(Active::conversation)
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
}
