//! The dictation app: tray icon, trigger hooks, microphone, recognition thread, paste. One thread (this one) handles
//! every event in order through the `Controller`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use audio::beep::{START_HZ, STOP_HZ, beep};
use audio::{Feed, Mic, device};
use input::{Input, Listener, Signal, Trigger};

use crate::autostart::{self, RunValue};
use crate::control::{Controller, Outcome, Parts, Rules, Show};
use crate::recognizer::{Job, Recognizer};
use crate::settings::Settings;
use crate::tray::{Icon, Item, Tray};
use crate::win;
use pill::{Pill, PillHandle};

enum Event {
    Input(Input, f64),
    Done(Outcome),
    Menu(usize),
    /// the learning window closed
    Learned,
}

fn now() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

const MENU: [&str; 5] = ["Змінити кнопку…", "Звук запису", "Мікрофон лише під час запису", "Запускати з Windows", "Вийти"];

struct Live {
    s: Settings,
    feed: Arc<Feed>,
    mic: Mic<device::Stream>,
    /// the device id the open stream uses
    opened: Arc<Mutex<Option<String>>>,
    rec: Recognizer,
    listener: Option<Listener>,
    tray: Tray,
    pill: Option<PillHandle>,
    cancel: Arc<AtomicBool>,
    recording: bool,
}

fn tip(s: &Settings) -> String {
    match Trigger::parse(&s.trigger) {
        Ok(t) => format!("Диктування: утримуй {}", t.describe()),
        Err(_) => "Диктування".into(),
    }
}

impl Parts for Live {
    fn start(&mut self) -> Result<(), String> {
        let default_moved = self.s.input_device.is_none()
            && self.mic.is_open()
            && device::default_id().is_some_and(|d| self.opened.lock().ok().and_then(|o| o.clone()).is_some_and(|o| o != d));
        let opened = if self.feed.lost() || default_moved { self.mic.reopen(true) } else { self.mic.sync(true) };
        opened.map_err(|e| format!("Мікрофон не відкрився: {e}"))?;
        let (rate, audio) = self.feed.begin();
        self.cancel = Arc::new(AtomicBool::new(false));
        self.rec.submit(Job { rate, audio, cancel: self.cancel.clone(), langs: self.s.langs().iter().map(|l| l.to_string()).collect(), beam: self.s.beam, gain: self.s.auto_gain });
        self.recording = true;
        if let Some(l) = &self.listener {
            l.set_recording(true);
        }
        if self.s.beep {
            beep(START_HZ);
        }
        self.tray.set(Icon::Recording, "Диктування: запис");
        Ok(())
    }

    fn stop(&mut self, cancel: bool) {
        if cancel {
            self.cancel.store(true, Ordering::SeqCst);
        }
        self.feed.end();
        self.recording = false;
        let _ = self.mic.sync(false);
        if let Some(l) = &self.listener {
            l.set_recording(false);
        }
        if self.s.beep {
            beep(STOP_HZ);
        }
        self.tray.set(Icon::Idle, &tip(&self.s));
    }

    fn paste(&mut self, text: &str) -> Result<(), String> {
        input::paste::paste(text)
    }

    fn show(&mut self, s: Show) {
        let Some(p) = &self.pill else {
            // no pill: a failure shows in the tray tooltip
            if let Show::Failure(m) = s {
                self.tray.set(Icon::Idle, &format!("{} — {m}", tip(&self.s)));
            }
            return;
        };
        match s {
            Show::Recording => p.recording(),
            Show::Processing => p.processing(),
            Show::Success => p.success(),
            Show::Failure(m) => p.failure(&m),
            Show::Cancelled => p.cancelled(),
        }
    }
}

/// Watches the trigger; its signals become events.
fn listen(s: &Settings, tx: &Sender<Event>) -> Result<Listener, String> {
    let t = Trigger::parse(&s.trigger).map_err(|e| format!("Кнопка «{}»: {e}", s.trigger))?;
    let (l, rx) = input::listen(t, s.esc_cancels)?;
    let tx = tx.clone();
    std::thread::Builder::new()
        .name("signals".into())
        .spawn(move || {
            for sig in rx {
                let i = match sig {
                    Signal::Press => Input::Press,
                    Signal::Release => Input::Release,
                    Signal::Cancel => Input::Cancel,
                };
                if tx.send(Event::Input(i, now())).is_err() {
                    break;
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(l)
}

/// Runs the learning window and waits for it.
fn learn_button(exe: &Path) {
    let _ = std::process::Command::new(exe).arg("--learn").status();
}

pub fn run(exe: &Path, settings_path: &Path) -> Result<(), String> {
    if !win::single_instance() {
        return Err("Диктування вже запущене (значок у треї). Спершу закрий його: правий клік → Вийти.".into());
    }
    let dir = settings_path.parent().unwrap_or(Path::new(".")).to_path_buf();
    let (mut s, bad) = Settings::load(settings_path);
    if !bad.is_empty() {
        win::warning_box(&bad.join("\n"));
    }
    if !settings_path.exists() {
        s.save(settings_path)?;
    }
    if s.trigger.is_empty() {
        learn_button(exe);
        s = Settings::load(settings_path).0;
        if s.trigger.is_empty() {
            return Ok(()); // the learning window was closed: nothing to listen for
        }
    }
    let run_value = RunValue::real();
    let cmd = autostart::command_for(exe);
    if dir == exe.parent().unwrap_or(Path::new("")) {
        // a dev build (settings in the repository root) never touches the user's start-with-Windows value
        let _ = run_value.refresh(&cmd);
    }

    pill::select_backend()?;
    let (tx, rx) = channel::<Event>();
    let close_tx = tx.clone();
    let feed = Arc::new(Feed::default());
    let pill = if s.overlay {
        let (f, stop, cancel) = (feed.clone(), tx.clone(), tx.clone());
        Some(Pill::start(
            Box::new(move || f.level()),
            &s.overlay_position,
            &s.overlay_theme,
            move || {
                let _ = stop.send(Event::Input(Input::Stop, now()));
            },
            move || {
                let _ = cancel.send(Event::Input(Input::Cancel, now()));
            },
        )?)
    } else {
        None
    };
    let failed: Arc<Mutex<Option<String>>> = Arc::default();
    let (fail, exe2, path2) = (failed.clone(), exe.to_path_buf(), settings_path.to_path_buf());
    let control = std::thread::Builder::new()
        .name("control".into())
        .spawn(move || {
            if let Err(e) = control(s, dir, feed, pill, tx, rx, &exe2, &path2, run_value, cmd)
                && let Ok(mut f) = fail.lock()
            {
                *f = Some(e);
            }
            pill::quit();
        })
        .map_err(|e| e.to_string())?;
    pill::run(move || {
        let _ = close_tx.send(Event::Menu(crate::tray::CLOSED));
    })?;
    let _ = control.join();
    match failed.lock().ok().and_then(|mut f| f.take()) {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// Everything but the pill, on its own thread; returns when the user chooses Вийти.
#[allow(clippy::too_many_arguments)]
fn control(
    s: Settings,
    dir: PathBuf,
    feed: Arc<Feed>,
    pill: Option<PillHandle>,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    exe: &Path,
    settings_path: &Path,
    run_value: RunValue,
    cmd: String,
) -> Result<(), String> {
    let done = Mutex::new(tx.clone());
    let p2 = pill.clone();
    let rec = Recognizer::start(
        &s.model_path(&dir),
        s.threads,
        &s.langs(),
        Box::new(move |sure, draft| {
            if let Some(p) = &p2 {
                p.text(sure, draft);
            }
        }),
        Box::new(move |o| {
            if let Ok(t) = done.lock() {
                let _ = t.send(Event::Done(o));
            }
        }),
    )?;

    let opened = Arc::new(Mutex::new(None));
    let (f, o, name) = (feed.clone(), opened.clone(), s.input_device.clone());
    let mic = Mic::new(
        Box::new(move || {
            let (stream, id) = device::open(name.as_deref(), f.clone())?;
            if let Ok(mut g) = o.lock() {
                *g = id;
            }
            Ok(stream)
        }),
        s.mic_only_recording,
    );

    let shared = Arc::new(Mutex::new((s.beep, s.mic_only_recording)));
    let sh = shared.clone();
    let (rv, c) = (RunValue::real(), cmd.clone());
    let items = Box::new(move || {
        let (beep, mic_only) = sh.lock().map(|g| *g).unwrap_or_default();
        let checks = [false, beep, mic_only, rv.is_on(&c), false];
        MENU.iter().zip(checks).map(|(l, checked)| Item { label: l.to_string(), checked }).collect()
    });
    let menu_tx = Mutex::new(tx.clone());
    let tray = Tray::start(
        Icon::Idle,
        &tip(&s),
        items,
        Box::new(move |i| {
            if let Ok(t) = menu_tx.lock() {
                let _ = t.send(Event::Menu(i));
            }
        }),
    )?;
    let listener = listen(&s, &tx)?;
    let rules = Rules { click_seconds: s.click_seconds, min_seconds: s.min_seconds, trailing_space: s.trailing_space };
    let mut c = Controller::new(
        Live { s, feed, mic, opened, rec, listener: Some(listener), tray, pill, cancel: Arc::new(AtomicBool::new(false)), recording: false },
        rules,
    );
    if let Err(e) = c.parts.mic.sync(false) {
        c.parts.show(Show::Failure(format!("Мікрофон не відкрився: {e}")));
    }
    events(&mut c, rx, tx, exe, settings_path, &shared, &run_value, &cmd);
    c.parts.listener = None;
    c.parts.mic.close();
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn events(c: &mut Controller<Live>, rx: Receiver<Event>, tx: Sender<Event>, exe: &Path, path: &Path, shared: &Mutex<(bool, bool)>, rv: &RunValue, cmd: &str) {
    let learning = Arc::new(AtomicBool::new(false));
    for ev in rx {
        match ev {
            Event::Input(i, t) => {
                if !learning.load(Ordering::SeqCst) {
                    c.input(i, t);
                }
            }
            Event::Done(o) => c.done(o),
            Event::Menu(0) => {
                if !c.is_idle() || learning.swap(true, Ordering::SeqCst) {
                    continue;
                }
                c.parts.listener = None; // the old button must not start a recording while a new one is learned
                let (exe, tx) = (exe.to_path_buf(), tx.clone());
                std::thread::spawn(move || {
                    learn_button(&exe);
                    let _ = tx.send(Event::Learned);
                });
            }
            Event::Learned => {
                learning.store(false, Ordering::SeqCst);
                let s = Settings::load(path).0;
                c.parts.s.trigger = s.trigger;
                match listen(&c.parts.s, &tx) {
                    Ok(l) => c.parts.listener = Some(l),
                    Err(e) => win::error_box(&e),
                }
                let t = tip(&c.parts.s);
                c.parts.tray.set(Icon::Idle, &t);
            }
            Event::Menu(1) => {
                let on = !c.parts.s.beep;
                c.parts.s.beep = on;
                save_one(path, |s| s.beep = on);
            }
            Event::Menu(2) => {
                let on = !c.parts.s.mic_only_recording;
                c.parts.s.mic_only_recording = on;
                save_one(path, |s| s.mic_only_recording = on);
                c.parts.mic.only_recording = on;
                let rec = c.parts.recording;
                let _ = c.parts.mic.sync(rec);
                if !c.parts.mic.is_open() {
                    c.parts.feed.clear_preroll(); // audio from before the switch must not start the next recording
                }
            }
            Event::Menu(3) => {
                let r = if rv.is_on(cmd) { rv.disable(cmd) } else { rv.enable(cmd) };
                if let Err(e) = r {
                    win::error_box(&e);
                }
            }
            Event::Menu(_) => break,
        }
        if let Ok(mut g) = shared.lock() {
            *g = (c.parts.s.beep, c.parts.s.mic_only_recording);
        }
    }
}

/// Changes one setting in the file as it is now (a hand edit made meanwhile is kept).
fn save_one(path: &Path, change: impl FnOnce(&mut Settings)) {
    let (mut s, _) = Settings::load(path);
    change(&mut s);
    if let Err(e) = s.save(path) {
        win::error_box(&format!("Не вдалося зберегти налаштування: {e}"));
    }
}

pub fn settings_path(exe: &Path) -> PathBuf {
    crate::settings::dir_for(exe.parent().unwrap_or(Path::new("."))).join(crate::settings::FILE)
}
