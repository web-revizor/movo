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
use crate::offers::{self, Offers};
use crate::recording::{PassEnd, Phase, Records};
use crate::records_ui;
use crate::models_ui;
use crate::settings::{PARAGRAPH_MODEL, Settings};
use crate::updates;
use crate::whatsnew;
use crate::settings_form::{self, Lists};
use crate::tray::{Icon, Item, Tray};
use crate::win;
use input::{LearnEvent, LearnLine};
use pill::{Pill, PillHandle};
use texts::{tr, trf};
use settings_window::whatsnew::WhatsNew;
use settings_window::{Form, Hooks, RecordPhase, Update};

enum Event {
    Input(Input, f64),
    Done(Outcome),
    Menu(usize),
    /// Зберегти in the settings window, with the lists its choices point into
    Save(Box<Form>, Lists),
    /// the settings window asks to listen for a new button
    LearnStart,
    LearnCancel,
    /// listening ended: the new button, none, or why it failed
    Learned(Result<Option<Trigger>, String>),
    /// how the looking for a new version goes
    Update(updates::Status),
    /// a day has passed since this version was offered: say it once more if it is still waiting
    UpdateRemind(String),
    /// a conversation record's clean pass ended: its folder, its title or why it failed
    RecordDone(PathBuf, PassEnd),
    /// the pill's stop of a conversation recording
    RecordStop,
    /// the user dropped the recording pill there (`Settings::records_pill_at`)
    PillMoved(f32, f32),
    /// a recording runs: the pill shows it anew
    RecordTick,
    /// the settings window asks about a record, by its folder name
    RecordOpen(String),
    RecordCopy(String),
    /// (record key, index in `records_ui::formats`)
    RecordSave(String, usize),
    /// a record was saved in this format: «Зберегти» uses it from now on
    RecordFormat(usize),
    RecordDelete(String),
    /// delete only a record's audio
    RecordDeleteAudio(String),
    /// stop a record's processing; process a failed or stopped one again
    RecordStopPass(String),
    /// (record key, voices of the other side; 0: found by the pass)
    RecordRetry(String, u32),
    /// a file chosen to import
    RecordImport(PathBuf),
    /// (record key, speaker key, name)
    RecordRename(String, String, String),
    /// a program took or released the microphone
    Call(crate::calls::Change),
    /// the call prompt's answer (true: Записати)
    Offer(bool),
}

/// The tray menu's lines, by the id their choice reports.
const SETTINGS: usize = 0;
const NEW_BUTTON: usize = 1;
const QUIT: usize = 2;
const UPDATE: usize = 3;
const RECORD: usize = 4;
/// a click on «Запис готовий»: not a menu line
const OPEN_RECORD: usize = 5;
/// «Оновити й перезапустити» in the «Що нового» window: not a menu line
const UPDATE_NOW: usize = 6;
/// «Перевірити оновлення» in the settings window: not a menu line (checks post its WM_COMMAND, id + 1)
const UPDATE_CHECK: usize = 7;
/// «Перевірити оновлення» in the menu: the same, with the window opened to show how it goes
const UPDATE_LOOK: usize = 8;

/// How long a downloaded version waits before it is offered once more.
const REMIND_AFTER: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);
/// The page «Сторінка Movo» opens.
const SITE: &str = "https://github.com/web-revizor/movo";

/// Where updates stand, for the settings window (each newly opened one gets it too).
static UPDATE_VIEW: Mutex<Update> = Mutex::new(Update::Idle);

fn show_update(u: Update) {
    if let Ok(mut g) = UPDATE_VIEW.lock() {
        *g = u.clone();
    }
    pill::on_ui(move || settings_window::update_state(env!("CARGO_PKG_VERSION"), &u));
}

fn open_site() {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, w};
    // SAFETY: plain call with strings that outlive it.
    unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(SITE), None, None, SW_SHOWNORMAL);
    }
}

/// A web page in the browser (a model's licence); https only.
fn open_link(url: &str) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, w};
    if !url.starts_with("https://") {
        return;
    }
    // SAFETY: plain call with strings that outlive it.
    unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(url), None, None, SW_SHOWNORMAL);
    }
}

fn open_dictations() {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, w};
    let dir = crate::keep::folder(true).unwrap_or_else(crate::keep::default_dir);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("{}: {e}", dir.display());
        return;
    }
    // SAFETY: plain call with strings that outlive it.
    unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(dir.as_os_str()), None, None, SW_SHOWNORMAL);
    }
}

fn now() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}


struct Live {
    s: Settings,
    feed: Arc<Feed>,
    mic: Mic<device::Stream>,
    /// the device id the open stream uses
    opened: Arc<Mutex<Option<String>>>,
    /// the microphone the stream opens (None: the Windows default)
    device_name: Arc<Mutex<Option<String>>>,
    rec: Recognizer,
    listener: Option<Listener>,
    tray: Tray,
    pill: Option<PillHandle>,
    cancel: Arc<AtomicBool>,
    recording: bool,
    records: Records,
    /// where pastes that did not reach the target are logged
    paste_log: PathBuf,
}

fn tip(s: &Settings) -> String {
    match Trigger::parse(&s.trigger) {
        Ok(t) => trf("Диктування: утримуйте {}", &[&t.describe()]),
        Err(_) => tr("Диктування").into(),
    }
}

impl Parts for Live {
    fn start(&mut self) -> Result<(), String> {
        let default_moved = self.s.input_device.is_none()
            && self.mic.is_open()
            && device::default_id().is_some_and(|d| self.opened.lock().ok().and_then(|o| o.clone()).is_some_and(|o| o != d));
        let opened = if self.feed.lost() || default_moved { self.mic.reopen(true) } else { self.mic.sync(true) };
        opened.map_err(|e| trf("Мікрофон не відкрився: {}", &[&e]))?;
        let (rate, audio) = self.feed.begin();
        self.cancel = Arc::new(AtomicBool::new(false));
        self.rec.submit(Job { rate, audio, cancel: self.cancel.clone(), langs: self.s.langs_for_job(), beam: self.s.beam, threads: self.s.cpu_threads(), gain: self.s.auto_gain, paragraphs: self.s.paragraphs, keep: crate::keep::folder(self.s.keep_dictations) });
        self.recording = true;
        if let Some(l) = &self.listener {
            l.set_recording(true);
        }
        if self.s.beep {
            beep(START_HZ);
        }
        self.tray.set(Icon::Recording, tr("Диктування: запис"));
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

    fn around(&mut self) -> Option<input::caret::Around> {
        input::caret::read()
    }

    fn paste(&mut self, text: &str) -> Result<input::paste::Pasted, String> {
        let r = input::paste::paste(text);
        if r != Ok(input::paste::Pasted::Done) {
            crate::paste_log::add(&self.paste_log, &crate::paste_log::now(), &input::paste::last_trace());
        }
        r
    }

    fn show(&mut self, s: Show) {
        let Some(p) = self.pill.as_ref().filter(|_| self.s.overlay) else {
            // no pill: a failure shows in the tray tooltip
            if let Show::Failure(m) | Show::OnClipboard(m) = s {
                self.tray.set(Icon::Idle, &format!("{} — {m}", tip(&self.s)));
            }
            return;
        };
        match s {
            Show::Recording => p.recording(),
            Show::Processing => p.processing(),
            Show::Success => p.success(),
            Show::Failure(m) => p.failure(&m),
            Show::OnClipboard(m) => p.on_clipboard(&m),
            Show::Cancelled => p.cancelled(),
        }
    }
}

/// Watches the trigger; its signals become events.
fn listen(s: &Settings, tx: &Sender<Event>) -> Result<Listener, String> {
    let t = Trigger::parse(&s.trigger).map_err(|e| trf("Кнопка «{}»: {}", &[&s.trigger, &e]))?;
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

pub fn run(exe: &Path, settings_path: &Path) -> Result<(), String> {
    if !win::single_instance(settings_path) {
        return Err(tr("Movo вже запущено (значок в області сповіщень). Спершу закрийте його: клацніть значок правою кнопкою → Вийти.").into());
    }
    let dir = settings_path.parent().unwrap_or(Path::new(".")).to_path_buf();
    models_ui::init(&dir);
    let (mut s, bad) = Settings::load(settings_path)?;
    texts::set(texts::from_setting(&s.ui_language));
    if !bad.is_empty() {
        win::warning_box(&bad.join("\n"));
    }
    if !settings_path.exists() {
        s.save(settings_path)?;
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
    // made even with the pill off: switched on in the settings, it shows without a restart
    let pill = {
        let (f, stop, cancel) = (feed.clone(), tx.clone(), tx.clone());
        Some(Pill::start(
            Box::new(move || f.level()),
            pill_look(&s),
            move || {
                let _ = stop.send(Event::Input(Input::Stop, now()));
            },
            move || {
                let _ = cancel.send(Event::Input(Input::Cancel, now()));
            },
        )?)
    };
    let conversation_stop = tx.clone();
    Pill::on_conversation_stop(move || {
        let _ = conversation_stop.send(Event::RecordStop);
    });
    let moved = tx.clone();
    Pill::on_conversation_moved(move |x, y| {
        let _ = moved.send(Event::PillMoved(x, y));
    });
    let answer = tx.clone();
    Pill::on_offer(move |yes| {
        let _ = answer.send(Event::Offer(yes));
    });
    let call = Mutex::new(tx.clone());
    crate::calls::start(move |ch| {
        if let Ok(t) = call.lock() {
            let _ = t.send(Event::Call(ch));
        }
    });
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
    let model = s.model_path(&dir, exe.parent().unwrap_or(Path::new(".")));
    let rec = Recognizer::start(
        &model,
        &model.with_file_name(PARAGRAPH_MODEL),
        s.cpu_threads(),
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
    let device_name = Arc::new(Mutex::new(s.input_device.clone()));
    let (f, o, name) = (feed.clone(), opened.clone(), device_name.clone());
    let mic = Mic::new(
        Box::new(move || {
            let n = name.lock().map(|g| g.clone()).unwrap_or_default();
            let (stream, id) = device::open(n.as_deref(), f.clone())?;
            if let Ok(mut g) = o.lock() {
                *g = id;
            }
            Ok(stream)
        }),
        s.mic_only_recording,
    );

    let (pass_tx, tick_tx) = (Mutex::new(tx.clone()), Mutex::new(tx.clone()));
    let records = Records::start(
        &s,
        &model,
        &dir,
        Box::new(move |d, r| {
            if let Ok(t) = pass_tx.lock() {
                let _ = t.send(Event::RecordDone(d, r));
            }
        }),
        Arc::new(move || {
            if let Ok(t) = tick_tx.lock() {
                let _ = t.send(Event::RecordTick);
            }
        }),
    )?;
    let phase = records.view();
    // the version a downloaded update brings, offered in the menu
    let offer: Arc<Mutex<Option<String>>> = Arc::default();
    let shown = offer.clone();
    let items = Box::new(move || {
        let (record, busy) = match phase.lock().map_or(Phase::Idle, |g| *g) {
            Phase::Idle => (tr("Записати розмову"), false),
            Phase::Recording => (tr("Зупинити запис"), false),
            Phase::Processing => (tr("Обробляється запис…"), true),
        };
        let mut lines = vec![
            (RECORD, record.to_string(), busy),
            (SETTINGS, tr("Налаштування…").to_string(), false),
            (NEW_BUTTON, tr("Змінити кнопку…").to_string(), false),
        ];
        if let Some(v) = shown.lock().ok().and_then(|g| g.clone()) {
            lines.push((UPDATE, trf("Оновити до {}…", &[&v]), false));
        } else if UPDATE_VIEW.lock().is_ok_and(|u| !matches!(*u, Update::Unavailable)) {
            lines.push((UPDATE_LOOK, tr("Перевірити оновлення").to_string(), false));
        }
        lines.push((QUIT, tr("Вийти").to_string(), false));
        lines.into_iter().map(|(id, label, disabled)| Item { id, label, checked: false, disabled }).collect()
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
    // no button yet (first start): the settings window opens to learn one
    let listener = if s.trigger.is_empty() { None } else { Some(listen(&s, &tx)?) };
    let rules = Rules::of(&s);
    let first = s.trigger.is_empty();
    let mut c = Controller::new(
        Live { s, feed, mic, opened, device_name, rec, listener, tray, pill, cancel: Arc::new(AtomicBool::new(false)), recording: false, records, paste_log: dir.join(crate::paste_log::FILE) },
        rules,
    );
    if let Err(e) = c.parts.mic.sync(false) {
        c.parts.show(Show::Failure(trf("Мікрофон не відкрився: {}", &[&e])));
    }
    if first {
        open_settings(&c, &run_value, &cmd, &tx, true);
    }
    if !first {
        c.parts.tray.notice(tr("Диктування запущено"), &tip(&c.parts.s));
    }
    if c.parts.records.passing() {
        c.parts.tray.set(Icon::Idle, tr("Movo: обробляється запис"));
        c.parts.tray.notice(tr("Запис розмови"), tr("Обробляю запис, перерваний минулого разу. Коли текст буде готовий, з'явиться сповіщення"));
    }
    // the first start of a newer version shows what changed since the one seen last
    let current = env!("CARGO_PKG_VERSION");
    if c.parts.s.last_seen_version != current {
        if let Some(w) = whatsnew::due(&c.parts.s.last_seen_version, !first, current).and_then(|from| whatsnew::after(&from, current, texts::current())) {
            show_whatsnew(w, None, None, false);
        }
        c.parts.s.last_seen_version = current.into();
        save_one(settings_path, |s| s.last_seen_version = current.into());
    }
    let found = tx.clone();
    let looking = updates::start(c.parts.s.auto_update, move |s| {
        let _ = found.send(Event::Update(s));
    });
    if !looking.available() {
        show_update(Update::Unavailable);
    }
    events(&mut c, rx, tx, settings_path, &run_value, &cmd, offer, &looking);
    c.parts.records.quit();
    pill::on_ui(settings_window::close);
    pill::on_ui(settings_window::whatsnew::close);
    c.parts.listener = None;
    c.parts.mic.close();
    Ok(())
}

/// Opens the settings window (or brings the open one to the front) on the UI thread.
fn open_settings(c: &Controller<Live>, rv: &RunValue, cmd: &str, tx: &Sender<Event>, learn_now: bool) {
    let (mut form, lists) = settings_form::form(&c.parts.s, &c.parts.rec.langs, &device::list(), rv.is_on(cmd));
    (form.screen_w, form.screen_h) = pill::work_area();
    let tx = tx.clone();
    // the pill previews the form's look; the rest of the settings do not change what it shows
    let (base, pill, preview_lists) = (c.parts.s.clone(), c.parts.pill.clone(), lists.clone());
    let ask = |make: fn(String) -> Event, tx: &Sender<Event>| -> Box<dyn Fn(String) + Send> {
        let tx = tx.clone();
        Box::new(move |key| {
            let _ = tx.send(make(key));
        })
    };
    let (open, copy, delete) = (ask(Event::RecordOpen, &tx), ask(Event::RecordCopy, &tx), ask(Event::RecordDelete, &tx));
    let (stop, delete_audio) = (ask(Event::RecordStopPass, &tx), ask(Event::RecordDeleteAudio, &tx));
    let (toggle, rename, save, retry, import) = (tx.clone(), tx.clone(), tx.clone(), tx.clone(), tx.clone());
    let (check, notes, apply) = (tx.clone(), tx.clone(), tx.clone());
    pill::on_ui(move || {
        let (a, b, d) = (tx.clone(), tx.clone(), tx);
        let hooks = Hooks {
            // the lists travel with this window's hooks: an open window keeps its own
            save: Box::new(move |f| {
                let _ = a.send(Event::Save(Box::new(f), lists.clone()));
            }),
            learn: Box::new(move || {
                let _ = b.send(Event::LearnStart);
            }),
            learn_cancel: Box::new(move || {
                let _ = d.send(Event::LearnCancel);
            }),
            preview: Box::new(move |f| {
                if let Some(p) = &pill {
                    p.preview(f.map(|f| {
                        let mut s = base.clone();
                        settings_form::apply(&f, &preview_lists, &mut s);
                        pill_look(&s)
                    }));
                }
            }),
            record_toggle: Box::new(move || {
                let _ = toggle.send(Event::Menu(RECORD));
            }),
            record_open: open,
            record_copy: copy,
            record_save: Box::new(move |key, format| {
                let _ = save.send(Event::RecordSave(key, format));
            }),
            record_delete: delete,
            record_delete_audio: delete_audio,
            record_stop: stop,
            record_retry: Box::new(move |key, voices| {
                let _ = retry.send(Event::RecordRetry(key, voices));
            }),
            record_import: Box::new(move |file| {
                let _ = import.send(Event::RecordImport(file));
            }),
            record_rename: Box::new(move |key, speaker, name| {
                let _ = rename.send(Event::RecordRename(key, speaker, name));
            }),
            update_check: Box::new(move || {
                let _ = check.send(Event::Menu(UPDATE_CHECK));
            }),
            update_notes: Box::new(move || {
                let _ = notes.send(Event::Menu(UPDATE));
            }),
            update_apply: Box::new(move || {
                let _ = apply.send(Event::Menu(UPDATE_NOW));
            }),
            open_site: Box::new(open_site),
            open_dictations: Box::new(open_dictations),
            model_download: Box::new(|id| models_ui::start(&id)),
            model_cancel: Box::new(|id| models_ui::cancel(&id)),
            model_delete: Box::new(|id| models_ui::delete(&id)),
            open_link: Box::new(|url| open_link(&url)),
        };
        if let Err(e) = settings_window::open(form, hooks, learn_now) {
            win::error_box(&e);
        }
        if let Ok(u) = UPDATE_VIEW.lock() {
            settings_window::update_state(env!("CARGO_PKG_VERSION"), &u);
        }
    });
    refresh_records(c);
}

/// The records list (and the open record's page) in the settings window, as they are now.
fn refresh_records(c: &Controller<Live>) {
    let list = records::list(c.parts.records.root());
    let rows = records_ui::rows(&list, records::today());
    let phase = match c.parts.records.phase() {
        Phase::Idle => RecordPhase::Idle,
        Phase::Recording => RecordPhase::Recording,
        Phase::Processing => RecordPhase::Processing,
    };
    // a pass holds its model: Моделі shows which one cannot be deleted now
    models_ui::refresh();
    pill::on_ui(move || {
        settings_window::records(&rows, phase);
        if let Some(key) = settings_window::shown_record() {
            // a deleted record's page goes back to the list
            settings_window::record_page(list.iter().find(|r| records_ui::key(r) == key).map(|r| records_ui::page(r, records::today())));
        }
    });
}

/// The settings window asked about a record.
fn record_asked(c: &mut Controller<Live>, ev: Event, tx: &Sender<Event>) {
    let root = c.parts.records.root().to_path_buf();
    match ev {
        Event::RecordOpen(key) => {
            let view = records_ui::find(&root, &key).map(|r| records_ui::page(&r, records::today()));
            pill::on_ui(move || settings_window::record_page(view));
        }
        Event::RecordCopy(key) => {
            if let Some(r) = records_ui::find(&root, &key) {
                let r = input::paste::put(&[input::paste::text_item(&records::render(&r, true))], false);
                if let Err(e) = &r {
                    c.parts.tray.notice(tr("Не вдалося скопіювати"), e);
                }
                let ok = r.is_ok();
                pill::on_ui(move || settings_window::record_copied(ok));
            }
        }
        Event::RecordRename(key, speaker, name) => {
            if let Some(mut r) = records_ui::find(&root, &key)
                && let Err(e) = records::rename(&mut r, &speaker, &name)
            {
                c.parts.tray.notice(tr("Не вдалося перейменувати"), &e);
            }
            refresh_records(c);
        }
        Event::RecordSave(key, asked) => {
            let formats = records_ui::formats();
            let Some((ext, _)) = formats.get(asked).cloned() else { return };
            // the asked format first in the dialog; a type picked there decides
            let mut types = formats.clone();
            types.rotate_left(asked);
            let tx = tx.clone();
            pill::on_ui(move || {
                let Some(r) = records_ui::find(&root, &key) else { return };
                let Some(path) = settings_window::save_dialog(&records_ui::file_name(&r, &ext), &types) else { return };
                let used = records_ui::format_of(&path, asked);
                match records::export(&r, &path, formats[used].0 == "txt") {
                    Ok(()) => {
                        settings_window::record_saved();
                        settings_window::record_format(used);
                        let _ = tx.send(Event::RecordFormat(used));
                    }
                    Err(e) => win::error_box(&trf("Не вдалося зберегти: {}", &[&e])),
                }
            });
        }
        Event::RecordDelete(key) => {
            if let Some(r) = records_ui::find(&root, &key)
                && let Err(e) = records::delete(&root, &r)
            {
                c.parts.tray.notice(tr("Не вдалося видалити запис"), &e);
            }
            refresh_records(c);
        }
        Event::RecordDeleteAudio(key) => {
            if let Some(mut r) = records_ui::find(&root, &key)
                && let Err(e) = records::delete_audio(&mut r)
            {
                c.parts.tray.notice(tr("Не вдалося видалити аудіо"), &e);
            }
            refresh_records(c);
        }
        // the window changes when the pass ends (record_done)
        Event::RecordStopPass(key) => {
            if let Some(r) = records_ui::find(&root, &key) {
                c.parts.records.stop_pass(&r.dir);
            }
        }
        Event::RecordRetry(key, voices) => {
            if let Some(r) = records_ui::find(&root, &key)
                && let Err(e) = c.parts.records.retry(&r.dir, voices)
            {
                c.parts.tray.notice(tr("Не вдалося знову обробити запис"), &e);
            }
            refresh_records(c);
        }
        Event::RecordImport(file) => match c.parts.records.import(&file) {
            Ok(dir) => {
                refresh_records(c);
                // the new record's page, shown as being prepared until its pass ends
                let view = records::open(&dir, std::time::SystemTime::now()).ok().map(|r| records_ui::page(&r, records::today()));
                pill::on_ui(move || settings_window::record_page(view));
            }
            Err(e) => {
                let msg = trf("Не вдалося імпортувати «{}»: {}", &[&file.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()), &e]);
                pill::on_ui(move || win::error_box(&msg));
            }
        },
        _ => {}
    }
}

/// What the settings window says while listening for a new button when a press can't be taken.
fn learn_text(line: &LearnLine) -> Option<String> {
    match line {
        LearnLine::Event(_) | LearnLine::Step(LearnEvent::Done(_) | LearnEvent::Candidate { .. }) => None,
        LearnLine::Step(LearnEvent::TooMany(n)) => Some(trf("{} кнопки одночасно — оберіть одну (можна разом із Ctrl, Alt, Shift чи Win)", &[n])),
        LearnLine::Step(LearnEvent::Typing(p)) => {
            Some(trf("{} потрібна для набору тексту — оберіть іншу або додайте Ctrl, Alt чи Win", &[&input::trigger::part_label(*p)]))
        }
    }
}

/// The settings now in force for everything running.
fn apply_live(c: &mut Controller<Live>, new: Settings, tx: &Sender<Event>) {
    let old = std::mem::replace(&mut c.parts.s, new);
    let s = c.parts.s.clone();
    texts::set(texts::from_setting(&s.ui_language));
    c.rules = Rules::of(&s);
    if !s.trigger.is_empty() && (s.trigger != old.trigger || s.esc_cancels != old.esc_cancels || c.parts.listener.is_none()) {
        c.parts.listener = None; // the old hooks go first
        match listen(&s, tx) {
            Ok(l) => c.parts.listener = Some(l),
            Err(e) => win::error_box(&e),
        }
    }
    let rec = c.parts.recording;
    if s.input_device != old.input_device {
        if let Ok(mut g) = c.parts.device_name.lock() {
            *g = s.input_device.clone();
        }
        if c.parts.mic.is_open() {
            let _ = c.parts.mic.reopen(rec);
            c.parts.feed.clear_preroll();
        }
    }
    if s.mic_only_recording != old.mic_only_recording {
        c.parts.mic.only_recording = s.mic_only_recording;
        let _ = c.parts.mic.sync(rec);
        if !c.parts.mic.is_open() {
            c.parts.feed.clear_preroll(); // audio from before the switch must not start the next recording
        }
    }
    if let Some(p) = &c.parts.pill {
        p.configure(pill_look(&s));
    }
    if !rec {
        c.parts.tray.set(Icon::Idle, &tip(&s));
    }
}

/// Opens «Що нового» (or shows the open one with `w`) on the UI thread. Before an update: `phase` makes it wait while
/// a record runs, `tx` gets Оновити й перезапустити.
fn show_whatsnew(w: WhatsNew, phase: Option<Arc<Mutex<Phase>>>, tx: Option<Sender<Event>>, focus: bool) {
    pill::on_ui(move || {
        let hooks = settings_window::whatsnew::Hooks {
            busy: Box::new(move || phase.as_ref().is_some_and(|p| p.lock().is_ok_and(|g| *g != Phase::Idle))),
            update: Box::new(move || {
                if let Some(t) = &tx {
                    let _ = t.send(Event::Menu(UPDATE_NOW));
                }
            }),
        };
        if let Err(e) = settings_window::whatsnew::open(w, hooks, focus) {
            win::error_box(&e);
        }
    });
}

/// The tray's update line: the version offered, or none.
fn offer_line(offer: &Mutex<Option<String>>, version: Option<String>) {
    if let Ok(mut g) = offer.lock() {
        *g = version;
    }
}

#[allow(clippy::too_many_arguments)] // the run's parts, each used here
fn events(c: &mut Controller<Live>, rx: Receiver<Event>, tx: Sender<Event>, path: &Path, rv: &RunValue, cmd: &str, offer: Arc<Mutex<Option<String>>>, looking: &updates::Updates) {
    let mut ready: Option<updates::Ready> = None;
    // found while updating is off: kept for when it is turned on again
    let mut parked: Option<updates::Ready> = None;
    // the person asked for the look in progress: what it finds is offered even with updating off
    let mut asked = false;
    // set while listening for a new button: stops it
    let mut learning: Option<Arc<AtomicBool>> = None;
    let mut page_at = Instant::now();
    // the record the last «Запис готовий» was about
    let mut done: Option<String> = None;
    let mut offers = Offers::default();
    for ev in rx {
        if c.parts.records.phase() != Phase::Recording {
            offers.recording_ended();
        }
        match ev {
            Event::Input(i, t) => {
                // dictation is paused while a conversation is recorded or processed
                if learning.is_none() && c.parts.records.dictation_allowed() {
                    c.input(i, t);
                }
            }
            Event::Done(o) => c.done(o),
            Event::Menu(i @ (SETTINGS | NEW_BUTTON)) => open_settings(c, rv, cmd, &tx, i == NEW_BUTTON),
            Event::Menu(RECORD) => {
                let app = if c.parts.records.phase() == Phase::Idle && c.is_idle() { offers.manual() } else { None };
                record_menu(c, app.as_ref());
            }
            Event::Menu(OPEN_RECORD) => {
                if let Some(key) = done.clone() {
                    open_settings(c, rv, cmd, &tx, false);
                    pill::on_ui(settings_window::show_records);
                    let _ = tx.send(Event::RecordOpen(key));
                }
            }
            Event::PillMoved(x, y) => {
                c.parts.s.records_pill_at = Some((x, y));
                save_one(path, |s| s.records_pill_at = Some((x, y)));
            }
            Event::RecordStop => {
                if c.parts.records.phase() == Phase::Recording {
                    record_menu(c, None);
                }
            }
            Event::RecordTick => {
                if let (Some(p), Some(now)) = (c.parts.pill.as_ref().filter(|_| c.parts.s.overlay), c.parts.records.conversation()) {
                    p.conversation(now);
                }
                if let Some(e) = c.parts.records.problem() {
                    c.parts.tray.notice(tr("Запис розмови"), &trf("Частину розмови не вдається записати: {}", &[&e]));
                }
                if offers.due(Instant::now()) && c.parts.records.phase() == Phase::Recording {
                    record_menu(c, None);
                }
                if c.parts.records.too_long(Instant::now()) && c.parts.records.phase() == Phase::Recording {
                    record_menu(c, None);
                    c.parts.tray.notice(tr("Запис розмови"), tr("Запис зупинено, бо він тривав 3 години. Якщо розмова ще йде, почніть новий запис."));
                }
                // the list's row and an open page follow the draft, rewritten on disk as often
                if page_at.elapsed() >= records::DRAFT_EVERY {
                    page_at = Instant::now();
                    refresh_records(c);
                }
            }
            ev @ (Event::RecordOpen(_) | Event::RecordCopy(_) | Event::RecordSave(..) | Event::RecordDelete(_) | Event::RecordDeleteAudio(_) | Event::RecordStopPass(_) | Event::RecordRetry(..) | Event::RecordImport(_) | Event::RecordRename(..)) => {
                record_asked(c, ev, &tx);
            }
            Event::RecordFormat(i) => {
                if let Some(ext) = crate::settings::RECORD_FORMATS.get(i).filter(|e| **e != c.parts.s.records_format) {
                    c.parts.s.records_format = ext.to_string();
                    save_one(path, |s| s.records_format = ext.to_string());
                }
            }
            Event::Call(ch) => {
                let may = may_offer(c);
                show_offers(c, offers.change(ch, may, Instant::now()));
            }
            Event::Offer(yes) => {
                let may = may_offer(c);
                let (app, show) = offers.answered(yes, may);
                show_offers(c, show);
                if let Some(app) = app
                    && c.parts.records.phase() == Phase::Idle
                {
                    record_menu(c, Some(&app));
                }
            }
            Event::RecordDone(dir, r) => {
                done = dir.file_name().map(|n| n.to_string_lossy().into_owned());
                record_done(c, &dir, r);
            }
            Event::Menu(UPDATE) => {
                if let Some(r) = &ready {
                    let w = whatsnew::before(r.notes(), env!("CARGO_PKG_VERSION"), &r.version, texts::current());
                    show_whatsnew(w, Some(c.parts.records.view()), Some(tx.clone()), true);
                }
            }
            Event::Menu(UPDATE_NOW) => {
                // never in the middle of a recording; the line stays for later
                if let Some(r) = &ready
                    && c.is_idle()
                    && c.parts.records.phase() == Phase::Idle
                {
                    match updates::apply_after_exit(r) {
                        Ok(()) => break,
                        Err(e) => win::error_box(&trf("Не вдалося оновити: {}", &[&e])),
                    }
                }
            }
            Event::Menu(i @ (UPDATE_CHECK | UPDATE_LOOK)) => {
                if i == UPDATE_LOOK {
                    open_settings(c, rv, cmd, &tx, false);
                    pill::on_ui(settings_window::show_about);
                }
                if let Some(r) = parked.take() {
                    // found earlier with updating off (the looking has stopped): offered now that it was asked for
                    offer_line(&offer, Some(r.version.clone()));
                    show_update(Update::Ready(r.version.clone()));
                    ready = Some(r);
                } else if let Some(r) = &ready {
                    show_update(Update::Ready(r.version.clone()));
                } else if UPDATE_VIEW.lock().is_ok_and(|u| matches!(*u, Update::Checking | Update::Downloading(_))) {
                    asked = true; // the look in progress answers
                } else {
                    asked = true;
                    show_update(Update::Checking);
                    looking.check_now();
                }
            }
            Event::Menu(_) => break,
            Event::Update(updates::Status::Ready(r)) => {
                if c.parts.s.auto_update || asked {
                    offer_line(&offer, Some(r.version.clone()));
                    // asked in the open window: it says so there, no notice on top
                    if !asked {
                        c.parts.tray.notice_click(tr("Є нова версія Movo"), &trf("Версія {}: натисніть, щоб побачити, що нового.", &[&r.version]), Some(UPDATE));
                    }
                    show_update(Update::Ready(r.version.clone()));
                    let (remind, v) = (tx.clone(), r.version.clone());
                    let _ = std::thread::Builder::new().name("update-remind".into()).spawn(move || {
                        std::thread::sleep(REMIND_AFTER);
                        let _ = remind.send(Event::UpdateRemind(v));
                    });
                    ready = Some(r);
                } else {
                    parked = Some(r);
                }
                asked = false;
            }
            Event::Update(s) => {
                let shown = match s {
                    updates::Status::Checking => Update::Checking,
                    updates::Status::Downloading(v) => Update::Downloading(v),
                    updates::Status::Latest => Update::Latest,
                    updates::Status::Failed(e) => {
                        eprintln!("updates: {e}");
                        Update::Failed
                    }
                    updates::Status::Ready(_) => continue, // the arm above
                };
                if matches!(shown, Update::Latest | Update::Failed) {
                    asked = false;
                }
                show_update(shown);
            }
            Event::UpdateRemind(v) => {
                if ready.as_ref().is_some_and(|r| r.version == v) {
                    c.parts.tray.notice_click(tr("Нова версія Movo чекає"), &trf("Версія {} готова: натисніть, щоб оновити.", &[&v]), Some(UPDATE));
                }
            }
            Event::LearnStart => {
                if learning.is_some() {
                    continue;
                }
                if !c.is_idle() {
                    pill::on_ui(|| settings_window::learned(None)); // not in the middle of a recording
                    continue;
                }
                c.parts.listener = None; // the old button must not start a recording while a new one is learned
                let stop = Arc::new(AtomicBool::new(false));
                learning = Some(stop.clone());
                let tx = tx.clone();
                std::thread::spawn(move || {
                    let r = input::learn(2, None, &stop, |line| {
                        if let LearnLine::Step(LearnEvent::Candidate { trigger, count }) = line {
                            let (label, n) = (trigger.describe(), *count);
                            pill::on_ui(move || settings_window::learn_press(&label, n));
                        } else if let Some(t) = learn_text(line) {
                            pill::on_ui(move || settings_window::learn_text(&t));
                        }
                    });
                    let _ = tx.send(Event::Learned(r));
                });
            }
            Event::LearnCancel => {
                if let Some(stop) = &learning {
                    stop.store(true, Ordering::SeqCst);
                }
            }
            Event::Learned(r) => {
                learning = None;
                if !c.parts.s.trigger.is_empty() {
                    match listen(&c.parts.s, &tx) {
                        Ok(l) => c.parts.listener = Some(l),
                        Err(e) => win::error_box(&e),
                    }
                }
                let button = match r {
                    Ok(t) => t.map(|t| (t.to_string(), t.describe())),
                    Err(e) => {
                        win::error_box(&e);
                        None
                    }
                };
                pill::on_ui(move || settings_window::learned(button));
            }
            Event::Save(f, lists) => {
                let mut new = c.parts.s.clone();
                settings_form::apply(&f, &lists, &mut new);
                save_one(path, |s| settings_form::apply(&f, &lists, s));
                if f.autostart != rv.is_on(cmd) {
                    let r = if f.autostart { rv.enable(cmd) } else { rv.disable(cmd) };
                    if let Err(e) = r {
                        win::error_box(&e);
                    }
                }
                let relabel = new.ui_language != c.parts.s.ui_language;
                // the first button saved starts dictation, so it gets the notice a start with a button gets
                let started = c.parts.s.trigger.is_empty() && !new.trigger.is_empty();
                apply_live(c, new, &tx);
                c.parts.records.settings_changed(&c.parts.s);
                looking.set(c.parts.s.auto_update);
                // a found update is offered only while updating is on
                if c.parts.s.auto_update {
                    if let Some(r) = parked.take() {
                        offer_line(&offer, Some(r.version.clone()));
                        show_update(Update::Ready(r.version.clone()));
                        ready = Some(r);
                    }
                } else if let Some(r) = ready.take() {
                    offer_line(&offer, None);
                    show_update(Update::Idle);
                    parked = Some(r);
                }
                if started {
                    c.parts.tray.notice(tr("Диктування запущено"), &tip(&c.parts.s));
                }
                if relabel {
                    // the window's own texts follow by themselves; the lists the program made are made again
                    let (f, _) = settings_form::form(&c.parts.s, &c.parts.rec.langs, &device::list(), rv.is_on(cmd));
                    pill::on_ui(move || settings_window::language_changed(f));
                    models_ui::refresh();
                }
            }
        }
    }
}

/// The call prompt may show: Movo is idle, the setting is on and the pill can show it.
fn may_offer(c: &Controller<Live>) -> bool {
    c.parts.s.records_offer && c.parts.pill.is_some() && c.is_idle() && c.parts.records.phase() == Phase::Idle
}

fn show_offers(c: &Controller<Live>, what: Vec<offers::Do>) {
    let Some(p) = &c.parts.pill else { return };
    for d in what {
        match d {
            offers::Do::Show(app) => p.offer(&app.name),
            offers::Do::Hide => p.offer_end(),
        }
    }
}

/// «Записати розмову» / «Зупинити запис» from the tray; `app`: the call to record (the prompt's, or the one call now).
fn record_menu(c: &mut Controller<Live>, app: Option<&crate::calls::App>) {
    if c.parts.records.phase() == Phase::Idle && !c.is_idle() {
        c.parts.tray.notice(tr("Запис розмови"), tr("Спершу завершіть диктування"));
        return;
    }
    let r = c.parts.records.toggle_for(app);
    if c.parts.records.phase() != Phase::Recording
        && let Some(p) = &c.parts.pill
    {
        p.conversation_end();
    }
    refresh_records(c);
    match r {
        Ok(Phase::Recording) => c.parts.tray.set(Icon::Recording, tr("Movo: запис розмови")),
        Ok(Phase::Processing) => c.parts.tray.set(Icon::Idle, tr("Movo: обробляється запис")),
        Ok(Phase::Idle) => c.parts.tray.set(Icon::Idle, &tip(&c.parts.s)),
        Err(e) => {
            c.parts.tray.set(Icon::Idle, &tip(&c.parts.s));
            c.parts.tray.notice(tr("Запис не вдався"), &e);
        }
    }
}

/// A record's pass ended: a notice, and dictation back when it was the current recording.
fn record_done(c: &mut Controller<Live>, dir: &Path, r: PassEnd) {
    c.parts.records.finished(dir);
    // a dictation or a recording keeps its own tray state
    if c.parts.records.phase() != Phase::Recording && !c.parts.recording {
        if c.parts.records.passing() {
            c.parts.tray.set(Icon::Idle, tr("Movo: обробляється запис"));
        } else {
            c.parts.tray.set(Icon::Idle, &tip(&c.parts.s));
        }
    }
    refresh_records(c);
    match r {
        PassEnd::Done(title) => c.parts.tray.notice_click(tr("Запис готовий"), &title, Some(OPEN_RECORD)),
        // not tried again on its own: the click opens the record, where «Обробити ще раз» is
        PassEnd::Failed(e) => c.parts.tray.notice_click(tr("Запис не вдався"), &e, Some(OPEN_RECORD)),
        // the user stopped it: nothing to tell
        PassEnd::Stopped => {}
    }
}

/// Changes one setting in the file as it is now (a hand edit made meanwhile is kept).
fn save_one(path: &Path, change: impl FnOnce(&mut Settings)) {
    let saved = Settings::load(path).and_then(|(mut s, _)| {
        change(&mut s);
        s.save(path)
    });
    if let Err(e) = saved {
        win::error_box(&trf("Не вдалося зберегти налаштування: {}", &[&e]));
    }
}

/// How the pill shows, from the settings.
fn pill_look(s: &Settings) -> pill::Look {
    pill::Look {
        position: s.overlay_position.clone(),
        theme: s.overlay_theme.clone(),
        size: s.overlay_size as f32 / 100.0,
        margin: s.overlay_margin as f32,
        side: s.overlay_side_margin as f32,
        transparency: s.overlay_transparency as f32 / 100.0,
        conv_at: s.records_pill_at,
    }
}

pub fn settings_path(exe: &Path) -> PathBuf {
    crate::settings::dir_for(exe.parent().unwrap_or(Path::new("."))).join(crate::settings::FILE)
}
