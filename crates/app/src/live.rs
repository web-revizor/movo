//! The dictation app: tray icon, trigger hooks, microphone, recognition thread, paste. One thread (this one) handles
//! every event in order through the `Controller`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use audio::beep::{START_HZ, STOP_HZ, beep};
use audio::{Feed, Mic, device};
use input::{Input, Listener, Signal, Trigger};

use crate::autostart::{self, RunValue};
use crate::control::{Controller, Outcome, Parts, Rules, Show};
use crate::recognizer::{Job, Recognizer};
use crate::record_playback::Player;
use crate::offers::{self, Offers};
use crate::recording::{PassEnd, Phase, Records};
use crate::records_search::Search;
use crate::records_ui;
use crate::summaries::Summaries;
use crate::{summary_model, summary_rules, summary_server, summary_ui};
use crate::agents_ui;
use crate::people_ui;
use crate::models_ui;
use crate::replacements;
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
use settings_window::{AgentsAction, Choice, DataAction, DataState, Form, Hooks, PeopleAction, PlaybackAction, RecordPhase, ServerAction, SummaryAction, SummaryRule, Update, WordAnswer};

enum Event {
    Input(Input, f64),
    Done(Outcome),
    Menu(usize),
    /// a setting changed in the settings window: its form, with the lists its choices point into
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
    /// a moment to see whether a downloaded version can be installed by itself
    UpdateTick,
    /// ... and no window of Movo is open
    UpdateFree,
    /// a conversation record's clean pass ended: its folder, its title or why it failed
    RecordDone(PathBuf, PassEnd),
    /// the pill's stop of a conversation recording
    RecordStop,
    /// the user dropped the recording pill there (`Settings::records_pill_at`)
    PillMoved(f32, f32),
    /// a recording runs: the pill shows it anew
    RecordTick,
    /// a record's pass began, ended or got further
    RecordProgress,
    /// the settings window asks about a record, by its folder name
    RecordOpen(String),
    RecordPlayback(String, PlaybackAction),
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
    /// (record key, whether another pass's text stays)
    RecordChoose(String, Choice),
    /// asked on the tab of a record's summary (record key)
    Summary(String, SummaryAction),
    SummaryRule(SummaryRule),
    /// the model chosen for summaries; a file of the user's own for them
    SummaryModel(String),
    SummaryFile(PathBuf),
    /// asked about the server for summaries, and what came of it
    Server(ServerAction),
    ServerCame(Box<crate::server_ui::Came>),
    /// a summary began, ended or got further; a model came or went
    SummaryProgress,
    /// a file chosen to import
    RecordImport(PathBuf),
    /// (record key, speaker key, name)
    RecordRename(String, String, String),
    /// (record key, the record's own name)
    RecordRetitle(String, String),
    /// people and categories changed or given to a record
    People(PeopleAction),
    /// what agents may open changed
    Agents(AgentsAction),
    /// copy the dictation with this id
    DictationCopy(i32),
    /// the words written the user's way: the whole list after a change
    Replacements(texts::swap::Replacements),
    /// (record key, what the user said of words Movo is not sure of)
    RecordWords(String, WordAnswer),
    /// a record's name before an agent's
    RecordTitleBack(String),
    /// the user has seen that a record processed again has the same text
    RecordSameSeen(String),
    /// the model chosen for the records
    RecordsModel(String),
    /// another program (movo-cli) changed a record
    RecordsChanged,
    /// typed in the search over the records ("": no search)
    RecordSearch(String),
    /// (search id, keys of the records it found)
    RecordFound(u64, Vec<String>),
    /// a program took or released the microphone
    Call(crate::calls::Change),
    /// the call prompt's answer (true: Записати)
    Offer(bool),
    /// asked about the data folder in Система
    Data(DataAction),
    /// the copy of a data move ended
    DataCopied(Result<(), crate::data_move::Failed>),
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
const OPEN: usize = 9;
/// clicks on notices about a section: not menu lines
const OPEN_PEOPLE: usize = 10;
const OPEN_AGENTS: usize = 11;
const OPEN_SWAPS: usize = 12;
/// emoji on or off: a menu line, and the pill's button
const EMOJI: usize = 13;
/// remembering the last dictations on or off: a menu line, and the pill's button
const REMEMBER: usize = 14;

/// What the menu shows of the emoji setting.
static EMOJI_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static REMEMBER_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// How long a downloaded version waits before it is offered once more.
const REMIND_AFTER: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);
/// A downloaded version installs by itself once nothing was dictated or recorded for this long.
const QUIET: std::time::Duration = std::time::Duration::from_secs(5 * 60);
const QUIET_LOOK: std::time::Duration = std::time::Duration::from_secs(30);

/// A newer version on offer.
struct Offered {
    v: updates::Version,
    /// downloaded
    ready: Option<updates::Ready>,
}

impl Offered {
    fn view(&self) -> Update {
        let v = self.v.version.clone();
        if self.ready.is_some() { Update::Ready(v) } else { Update::Found(v) }
    }
}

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


/// Beside the settings, a file of its own: the window's place changes far more often than they do.
const WINDOW_PLACE: &str = "window.txt";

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
    summaries: Summaries,
    server: crate::server_ui::Panel,
    /// a summary the user asked for and has not agreed yet to send: the record's folder, detailed or not
    asked_for: Option<(PathBuf, bool)>,
    player: Player,
    /// who speaks in each record, for the agents' rules
    heard: std::cell::RefCell<agents_ui::Heard>,
    search: Search,
    /// the record whose page was opened last
    shown: Option<String>,
    /// what the records list is searched for now ("": nothing)
    query: String,
    /// where pastes that did not reach the target are logged
    paste_log: PathBuf,
    /// runs while the setting is on
    emoji: Option<crate::emoji::Emoji>,
    music: crate::music::Music,
    /// a program is in a call, its silent moments included
    in_call: bool,
    /// where the settings window was closed
    window_place: PathBuf,
}

fn tip(s: &Settings) -> String {
    match Trigger::parse(&s.trigger) {
        Ok(t) => trf("Диктування: утримуйте {}", &[&t.describe()]),
        Err(_) => tr("Диктування").into(),
    }
}

impl Parts for Live {
    fn start(&mut self) -> Result<(), String> {
        self.pause_playback();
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
        self.music.begin(if self.in_call { crate::music::MODES[0] } else { &self.s.music });
        Ok(())
    }

    fn stop(&mut self, cancel: bool) {
        if cancel {
            self.cancel.store(true, Ordering::SeqCst);
        }
        self.feed.end();
        self.recording = false;
        self.music.end();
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

    fn emoji(&mut self, text: &str) -> Option<String> {
        if self.emoji.as_ref().is_none_or(|e| e.gone()) {
            self.emoji = emoji_helper(&self.s);
        }
        self.emoji.as_mut()?.pick(text)
    }

    fn paste(&mut self, text: &str) -> Result<input::paste::Pasted, String> {
        if self.s.remember_dictations {
            crate::last::add(text);
            show_dictations();
        }
        let r = input::paste::paste(text, self.s.remember_dictations);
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

impl Live {
    fn show_playback(&self) {
        let view = self.player.view();
        pill::on_ui(move || settings_window::record_playback(view));
    }

    fn pause_playback(&mut self) {
        if self.player.active() {
            self.player.pause();
            self.show_playback();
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

/// `updated`: started after an update the person asked for, so the window opens.
pub fn run(exe: &Path, settings_path: &Path, updated: bool, moved: bool) -> Result<(), String> {
    if !win::single_instance(settings_path) {
        return Err(tr("Movo вже запущено (значок в області сповіщень). Спершу закрийте його: клацніть значок правою кнопкою → Вийти.").into());
    }
    let dir = settings_path.parent().unwrap_or(Path::new(".")).to_path_buf();
    let (mut s, bad) = Settings::load(settings_path)?;
    records::place::choose(s.data());
    // what a finished move left: removed before anything is loaded from it
    let left = !s.data_old.is_empty() && {
        let rest = crate::data_move::remove_old(&s.data_old, &crate::data_move::parts(&dir));
        s.data_old.clone_from(&rest);
        let empty = rest.is_empty();
        save_one(settings_path, move |x| x.data_old = rest);
        !empty
    };
    models_ui::init(&dir);
    summary_model::set(&s.summary_model, &s.summary_file);
    summary_server::set(&s.summary_server);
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
    let emoji = tx.clone();
    Pill::on_emoji(move || {
        let _ = emoji.send(Event::Menu(EMOJI));
    });
    let remember = tx.clone();
    Pill::on_remember(move || {
        let _ = remember.send(Event::Menu(REMEMBER));
    });
    let dropped = tx.clone();
    Pill::on_conversation_moved(move |x, y| {
        let _ = dropped.send(Event::PillMoved(x, y));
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
            if let Err(e) = control(s, dir, feed, pill, tx, rx, &exe2, &path2, run_value, cmd, updated, moved.then_some(left))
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

fn line(id: usize, label: &str) -> Item {
    Item { id, label: label.into(), ..Default::default() }
}

/// Every way of switching the memory of dictations comes here; off: the kept ones are forgotten at once.
fn set_remember(on: bool) {
    REMEMBER_ON.store(on, Ordering::Relaxed);
    if !on {
        crate::last::clear();
    }
}

/// The open settings window shows the kept dictations as they are now.
fn show_dictations() {
    pill::on_ui(|| settings_window::dictations(crate::last::list()));
}

/// The menu's lines about dictation. `emoji`: on or off, None without their model.
fn dictation_lines(emoji: Option<bool>, remember: bool) -> Vec<Item> {
    let mut lines = vec![];
    if let Some(on) = emoji {
        lines.push(Item { gap: true, checked: on, ..line(EMOJI, tr("Емодзі в диктуванні")) });
    }
    lines.push(Item { gap: emoji.is_none(), checked: remember, ..line(REMEMBER, tr("Запам'ятовувати диктовки")) });
    lines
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
    updated: bool,
    // started to finish a data move: whether its old folder is still there
    moved: Option<bool>,
) -> Result<(), String> {
    let look = settings_form::look(&s);
    pill::on_ui(move || settings_window::look::wear(look));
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

    let (pass_tx, tick_tx, moved_tx) = (Mutex::new(tx.clone()), Mutex::new(tx.clone()), Mutex::new(tx.clone()));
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
        Arc::new(move || {
            if let Ok(t) = moved_tx.lock() {
                let _ = t.send(Event::RecordProgress);
            }
        }),
    )?;
    let (summary_tx, models_tx) = (Mutex::new(tx.clone()), tx.clone());
    let summaries = Summaries::start(
        Settings::models_store(&dir),
        Box::new(records.quiet()),
        Arc::new(move || {
            if let Ok(t) = summary_tx.lock() {
                let _ = t.send(Event::SummaryProgress);
            }
        }),
    )?;
    let seen_tx = tx.clone();
    summary_server::on_seen(move |address, m| {
        let _ = seen_tx.send(Event::ServerCame(Box::new(crate::server_ui::Came::own(address, m))));
    });
    models_ui::on_changed(move || {
        let _ = models_tx.send(Event::SummaryProgress);
    });
    let found_tx = Mutex::new(tx.clone());
    let search = Search::start(move |id, keys| {
        if let Ok(t) = found_tx.lock() {
            let _ = t.send(Event::RecordFound(id, keys));
        }
    });
    let changed_tx = tx.clone();
    records::on_changed(move || changed_tx.send(Event::RecordsChanged).is_ok());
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
            Item { main: true, ..line(OPEN, tr("Відкрити Movo")) },
            Item { disabled: busy, ..line(RECORD, record) },
        ];
        let emoji = models_ui::emoji_ready().then(|| EMOJI_ON.load(Ordering::Relaxed));
        lines.extend(dictation_lines(emoji, REMEMBER_ON.load(Ordering::Relaxed)));
        lines.push(Item { gap: true, ..line(SETTINGS, tr("Налаштування…")) });
        lines.push(line(NEW_BUTTON, tr("Змінити кнопку…")));
        if let Some(v) = shown.lock().ok().and_then(|g| g.clone()) {
            lines.push(line(UPDATE, &trf("Оновити до {}…", &[&v])));
        } else if UPDATE_VIEW.lock().is_ok_and(|u| !matches!(*u, Update::Unavailable)) {
            lines.push(line(UPDATE_LOOK, tr("Перевірити оновлення")));
        }
        lines.push(Item { gap: true, ..line(QUIT, tr("Вийти")) });
        lines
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
    set_remember(s.remember_dictations);
    let mut c = Controller::new(
        Live { emoji: emoji_helper(&s), music: crate::music::Music::start(&dir), in_call: false, s, feed, mic, opened, device_name, rec, listener, tray, pill, cancel: Arc::new(AtomicBool::new(false)), recording: false, records, summaries, server: Default::default(), asked_for: None, player: Player::default(), heard: Default::default(), search, shown: None, query: String::new(), paste_log: dir.join(crate::paste_log::FILE), window_place: dir.join(WINDOW_PLACE) },
        rules,
    );
    c.swaps = replacements::dictation(dir_of(&c.parts.window_place));
    if let Err(e) = c.parts.mic.sync(false) {
        c.parts.show(Show::Failure(trf("Мікрофон не відкрився: {}", &[&e])));
    }
    if first || updated || moved.is_some() {
        open_settings(&c, &run_value, &cmd, &tx, first);
    }
    if moved.is_some() {
        pill::on_ui(settings_window::show_system);
    }
    if !first {
        c.parts.tray.notice(tr("Диктування запущено"), &tip(&c.parts.s), Some(SETTINGS));
    }
    if c.parts.records.passing() {
        c.parts.tray.set(Icon::Idle, tr("Movo: обробляється запис"));
        c.parts.tray.notice(tr("Запис розмови"), tr("Обробляю запис, перерваний минулого разу. Коли текст буде готовий, з'явиться сповіщення"), Some(OPEN));
    }
    // the first start of a newer version shows what changed since the one seen last
    let current = env!("CARGO_PKG_VERSION");
    if c.parts.s.last_seen_version != current {
        if let Some(w) = whatsnew::due(&c.parts.s.last_seen_version, !first, current).and_then(|from| whatsnew::after(&from, current, texts::current())) {
            show_whatsnew(w, None, None, false, false);
        }
        c.parts.s.last_seen_version = current.into();
        save_one(settings_path, |s| s.last_seen_version = current.into());
    }
    let found = tx.clone();
    let looking = updates::start(c.parts.s.check_updates, c.parts.s.installs_updates(), move |s| {
        let _ = found.send(Event::Update(s));
    });
    if !looking.available() {
        show_update(Update::Unavailable);
    }
    events(&mut c, rx, tx, settings_path, &run_value, &cmd, offer, &looking, moved);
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
    let (choose, toggle, rename, save, retry, import) = (tx.clone(), tx.clone(), tx.clone(), tx.clone(), tx.clone(), tx.clone());
    let (retitle, search, people, agents, swaps) = (tx.clone(), tx.clone(), tx.clone(), tx.clone(), tx.clone());
    let (words, dictation) = (tx.clone(), tx.clone());
    let title_back = ask(Event::RecordTitleBack, &tx);
    let (same_seen, records_model) = (ask(Event::RecordSameSeen, &tx), ask(Event::RecordsModel, &tx));
    let (playback, summary, summary_file, summary_rule) = (tx.clone(), tx.clone(), tx.clone(), tx.clone());
    let summary_model = ask(Event::SummaryModel, &tx);
    let server_tx = tx.clone();
    let summary_server = Box::new(move |a| {
        let _ = server_tx.send(Event::Server(a));
    });
    let (check, notes, apply, data_tx) = (tx.clone(), tx.clone(), tx.clone(), tx.clone());
    let place = Some(c.parts.window_place.clone());
    let written = replacements::load(dir_of(&c.parts.window_place));
    pill::on_ui(move || {
        let (a, b, d) = (tx.clone(), tx.clone(), tx);
        let hooks = Hooks {
            place,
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
            record_playback: Box::new(move |key, action| {
                let _ = playback.send(Event::RecordPlayback(key, action));
            }),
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
            record_choose: Box::new(move |key, choice| {
                let _ = choose.send(Event::RecordChoose(key, choice));
            }),
            summary: Box::new(move |key, action| {
                let _ = summary.send(Event::Summary(key, action));
            }),
            summary_rule: Box::new(move |rule| {
                let _ = summary_rule.send(Event::SummaryRule(rule));
            }),
            summary_model,
            summary_file: Box::new(move |file| {
                let _ = summary_file.send(Event::SummaryFile(file));
            }),
            summary_server,
            record_import: Box::new(move |file| {
                let _ = import.send(Event::RecordImport(file));
            }),
            record_rename: Box::new(move |key, speaker, name| {
                let _ = rename.send(Event::RecordRename(key, speaker, name));
            }),
            record_retitle: Box::new(move |key, name| {
                let _ = retitle.send(Event::RecordRetitle(key, name));
            }),
            people: Box::new(move |action| {
                let _ = people.send(Event::People(action));
            }),
            agents: Box::new(move |action| {
                let _ = agents.send(Event::Agents(action));
            }),
            dictation_copy: Box::new(move |id| {
                let _ = dictation.send(Event::DictationCopy(id));
            }),
            replacements: Box::new(move |list| {
                let _ = swaps.send(Event::Replacements(list));
            }),
            record_words: Box::new(move |key, answer| {
                let _ = words.send(Event::RecordWords(key, answer));
            }),
            record_title_back: title_back,
            record_note_seen: same_seen,
            records_model,
            record_search: Box::new(move |query| {
                let _ = search.send(Event::RecordSearch(query));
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
            data: Box::new(move |a| {
                let _ = data_tx.send(Event::Data(a));
            }),
            model_download: Box::new(|id| models_ui::start(&id)),
            model_cancel: Box::new(|id| models_ui::cancel(&id)),
            model_delete: Box::new(|id| models_ui::delete(&id)),
            open_link: Box::new(|url| open_link(&url)),
        };
        if let Err(e) = settings_window::open(form, hooks, learn_now) {
            win::error_box(&e);
        }
        settings_window::replacements(written);
        settings_window::dictations(crate::last::list());
        crate::data_ui::show_again();
        if let Ok(u) = UPDATE_VIEW.lock() {
            settings_window::update_state(env!("CARGO_PKG_VERSION"), &u);
        }
    });
    show_server(c);
    refresh_records(c);
}

/// The passes as the records list shows them.
fn passes_now(c: &Controller<Live>) -> records_ui::PassesNow {
    let (running, waiting) = c.parts.records.passes_now();
    records_ui::PassesNow { running, waiting }
}

/// The folder a settings file is in.
fn dir_of(file: &Path) -> &Path {
    file.parent().unwrap_or(Path::new("."))
}

/// The user's people; one whose file cannot be read shows nobody (a change then says what is wrong with it).
fn book(root: &std::path::Path) -> records::Book {
    records::Book::load(root).unwrap_or_default()
}

/// The page of a record with its summary; put into the window by `show_page` on the UI thread.
type Page = Option<(settings_window::RecordView, settings_window::SummaryView)>;

fn page(c: &Controller<Live>, r: Option<&records::Record>, book: &records::Book) -> Page {
    let known = replacements::known(dir_of(&c.parts.window_place));
    r.map(|r| (records_ui::page(r, records::today(), &c.parts.query, book, known.as_deref()), summary_view(c, r)))
}

fn summary_view(c: &Controller<Live>, r: &records::Record) -> settings_window::SummaryView {
    summary_ui::view(r, c.parts.summaries.stage(&r.dir), writes_summaries(c))
}

/// There is something to write summaries with.
fn writes_summaries(c: &Controller<Live>) -> bool {
    if !summary_model::BUILT_IN {
        return c.parts.s.summary_server.target().is_some();
    }
    summary_model::pick(&Settings::models_store(dir_of(&c.parts.window_place))).is_some()
}

/// The summary of a record the rules want, when it has none.
fn summary_by_itself(c: &Controller<Live>, r: &records::Record) {
    if !summary_model::BUILT_IN {
        return;
    }
    let root = c.parts.records.root();
    if summary_rules::wants(root, r) && summary_rules::lacks(r) && writes_summaries(c) {
        c.parts.summaries.add_auto(r.dir.clone(), summary_rules::detailed(root));
    }
}

/// Ends those begun by themselves that the rules do not want any more.
fn drop_unwanted(c: &Controller<Live>) {
    for dir in c.parts.summaries.autos() {
        if records::open(&dir, std::time::SystemTime::now()).is_ok_and(|r| !summary_rules::wants(c.parts.records.root(), &r)) {
            c.parts.summaries.drop_auto(&dir);
        }
    }
}

fn show_page(p: Page) {
    let (page, summary) = p.unzip();
    settings_window::record_page(page);
    if let Some(s) = summary {
        settings_window::summary(s);
    }
}

/// Asks where to put a record's text or summary and writes it there with `write`; the format it was saved in is the one
/// offered from then on. `asked`: its number, `named`: the file's name for an extension.
fn save_file(
    root: &Path,
    key: String,
    asked: usize,
    tx: &Sender<Event>,
    named: fn(&records::Record, &str) -> String,
    write: fn(&records::Record, &Path, bool) -> Result<(), String>,
) {
    let formats = records_ui::formats();
    let Some((ext, _)) = formats.get(asked).cloned() else { return };
    // the asked format first in the dialog; a type picked there decides
    let mut types = formats.clone();
    types.rotate_left(asked);
    let (root, tx) = (root.to_path_buf(), tx.clone());
    pill::on_ui(move || {
        let failed = |e: String| win::error_box(&trf("Не вдалося зберегти: {}", &[&e]));
        let r = match there(&root, &key) {
            Ok(r) => r,
            Err(e) => return failed(e),
        };
        let Some(path) = settings_window::save_dialog(&named(&r, &ext), &types) else { return };
        let used = records_ui::format_of(&path, asked);
        // the record as it is now, not as before the dialog
        match there(&root, &key).and_then(|r| write(&r, &path, formats[used].0 == "txt")) {
            Ok(()) => {
                settings_window::record_saved();
                settings_window::record_format(used);
                let _ = tx.send(Event::RecordFormat(used));
            }
            Err(e) => failed(e),
        }
    });
}

/// The record to save; gone: what to say of it.
fn there(root: &Path, key: &str) -> Result<records::Record, String> {
    records_ui::find(root, key).ok_or_else(|| tr("Запису вже немає").to_string())
}

/// The summary of the open record as it is now, without the rest of its page.
fn refresh_summary(c: &Controller<Live>) {
    let Some(r) = c.parts.shown.as_ref().and_then(|key| records_ui::find(c.parts.records.root(), key)) else { return };
    let view = summary_view(c, &r);
    pill::on_ui(move || settings_window::summary(view));
}

fn refresh_summary_rules(c: &Controller<Live>) {
    let view = summary_rules::view(c.parts.records.root(), writes_summaries(c));
    pill::on_ui(move || settings_window::summary_rules(view));
}

/// The records list (and the open record's page) in the settings window, as they are now, with the card of the
/// pass; returns the card shown. A search running is asked again: the records may have changed.
fn refresh_records(c: &Controller<Live>) -> Option<settings_window::PassCard> {
    let query = c.parts.query.clone();
    let searching = !query.is_empty();
    if searching {
        c.parts.search.ask(c.parts.records.root(), &query);
    } else {
        c.parts.search.forget();
    }
    let list = records::list(c.parts.records.root());
    let now = passes_now(c);
    let book = book(c.parts.records.root());
    let rows = records_ui::rows(&list, records::today(), &now, &book);
    let agents = agents_ui::view(c.parts.records.root(), &list, &book, &mut c.parts.heard.borrow_mut());
    let card = records_ui::card(&list, &now);
    let shown = card.clone();
    let phase = match c.parts.records.phase() {
        Phase::Idle => RecordPhase::Idle,
        Phase::Recording => RecordPhase::Recording,
        Phase::Processing => RecordPhase::Processing,
    };
    // a pass holds its model: Моделі shows which one cannot be deleted now
    models_ui::refresh();
    let rules = summary_rules::view(c.parts.records.root(), writes_summaries(c));
    let open = page(c, c.parts.shown.as_ref().and_then(|key| list.iter().find(|r| records_ui::key(r) == *key)), &book);
    pill::on_ui(move || {
        if !searching {
            settings_window::records_found(None);
        }
        settings_window::people(people_ui::contacts(&book));
        settings_window::summary_rules(rules);
        settings_window::records(&rows, phase);
        settings_window::agents(agents);
        settings_window::pass_card(shown);
        // a deleted record's page goes back to the list; one opened meanwhile gets its own page
        if let Some(key) = settings_window::shown_record()
            && open.as_ref().is_none_or(|(p, _)| p.key == key)
        {
            show_page(open);
        }
    });
    card
}

/// The settings window asked about a record.
fn record_asked(c: &mut Controller<Live>, ev: Event, tx: &Sender<Event>) {
    let root = c.parts.records.root().to_path_buf();
    match ev {
        Event::RecordOpen(key) => {
            c.parts.player.new_record(&key);
            c.parts.shown = Some(key.clone());
            let view = page(c, records_ui::find(&root, &key).as_ref(), &book(&root));
            pill::on_ui(move || show_page(view));
        }
        Event::RecordPlayback(key, PlaybackAction::Leave) => {
            if c.parts.player.is_for(&key) {
                c.parts.pause_playback();
            }
        }
        Event::RecordPlayback(key, action) => {
            if c.is_idle() && c.parts.records.phase() != Phase::Recording
                && let Some(r) = records_ui::find(&root, &key).filter(records::Record::can_play)
            {
                c.parts.player.action(&r, action);
                c.parts.show_playback();
            } else {
                refresh_records(c);
            }
        }
        Event::RecordCopy(key) => {
            if let Some(r) = records_ui::find(&root, &key) {
                let r = input::paste::put(&[input::paste::text_item(&records::render(&r, true))], false);
                if let Err(e) = &r {
                    c.parts.tray.notice(tr("Не вдалося скопіювати"), e, Some(OPEN));
                }
                let ok = r.is_ok();
                pill::on_ui(move || settings_window::record_copied(ok));
            }
        }
        Event::RecordRename(key, speaker, name) => {
            if let Some(mut r) = records_ui::find(&root, &key)
                && let Err(e) = records::rename(&mut r, &speaker, &name)
            {
                c.parts.tray.notice(tr("Не вдалося перейменувати"), &e, Some(OPEN));
            }
            refresh_records(c);
        }
        Event::People(action) => {
            let record = summary_rules::record_of(&action).map(str::to_string);
            if let Err(e) = people_ui::change(&root, action.clone()).and_then(|()| summary_rules::follow(&root, &action)) {
                c.parts.tray.notice(tr("Не вдалося зберегти зміни"), &e, Some(OPEN_PEOPLE));
            }
            drop_unwanted(c);
            if let Some(r) = record.and_then(|key| records_ui::find(&root, &key)) {
                summary_by_itself(c, &r);
            }
            refresh_records(c);
        }
        Event::Agents(action @ (AgentsAction::CopyCommand | AgentsAction::CopySettings | AgentsAction::CopyPrompt)) => {
            let Some(text) = agents_ui::to_copy(&action) else { return };
            match input::paste::put(&[input::paste::text_item(&text)], false) {
                Ok(_) => pill::on_ui(move || {
                    settings_window::agents_copied(match action {
                        AgentsAction::CopyCommand => 1,
                        AgentsAction::CopySettings => 2,
                        _ => 3,
                    });
                }),
                Err(e) => c.parts.tray.notice(tr("Не вдалося скопіювати"), &e, Some(OPEN_AGENTS)),
            }
        }
        Event::Agents(action) => {
            if let Err(e) = agents_ui::change(&root, &action) {
                c.parts.tray.notice(tr("Не вдалося зберегти зміни"), &e, Some(OPEN_AGENTS));
            }
            refresh_records(c);
        }
        Event::Replacements(list) => {
            if let Err(e) = replacements::save(dir_of(&c.parts.window_place), &list) {
                c.parts.tray.notice(tr("Не вдалося зберегти зміни"), &e, Some(OPEN_SWAPS));
            }
            c.swaps = replacements::dictation(dir_of(&c.parts.window_place));
            // what is asked about in the open record depends on them
            if c.parts.shown.is_some() {
                refresh_records(c);
            }
        }
        Event::RecordWords(key, answer) => {
            let answer = match answer {
                WordAnswer::Write { keys, write } => records::doubts::Answer::Write { keys, write },
                WordAnswer::Leave(keys) => records::doubts::Answer::Leave(keys),
                WordAnswer::Back(key) => records::doubts::Answer::Back(key),
            };
            if let Some(r) = records_ui::find(&root, &key)
                && let Err(e) = records::doubts::answer(&r, &answer)
            {
                c.parts.tray.notice(tr("Не вдалося виправити запис"), &e, Some(OPEN));
            }
            refresh_records(c);
        }
        Event::RecordSameSeen(key) => {
            if let Some(mut r) = records_ui::find(&root, &key)
                && let Err(e) = records::same_seen(&mut r)
            {
                c.parts.tray.notice(tr("Не вдалося зберегти зміни"), &e, Some(OPEN));
            }
            refresh_records(c);
        }
        Event::RecordTitleBack(key) => {
            if let Some(mut r) = records_ui::find(&root, &key)
                && let Err(e) = records::title_back(&mut r)
            {
                c.parts.tray.notice(tr("Не вдалося перейменувати"), &e, Some(OPEN));
            }
            refresh_records(c);
        }
        Event::RecordsChanged => {
            refresh_records(c);
        }
        Event::RecordRetitle(key, name) => {
            if let Some(mut r) = records_ui::find(&root, &key)
                && let Err(e) = records::retitle(&mut r, &name)
            {
                c.parts.tray.notice(tr("Не вдалося перейменувати"), &e, Some(OPEN));
            }
            refresh_records(c);
        }
        Event::RecordSave(key, asked) => {
            save_file(&root, key, asked, tx, |r, ext| records_ui::file_name(r, "", ext), records::export);
        }
        Event::RecordDelete(key) => {
            c.parts.player.depart(&key);
            if let Some(r) = records_ui::find(&root, &key)
                && let Err(e) = {
                    c.parts.summaries.stop(&r.dir);
                    records::delete(&root, &r)
                }
            {
                c.parts.tray.notice(tr("Не вдалося видалити запис"), &e, Some(OPEN));
            }
            refresh_records(c);
        }
        Event::RecordDeleteAudio(key) => {
            c.parts.player.depart(&key);
            if let Some(mut r) = records_ui::find(&root, &key)
                && let Err(e) = records::delete_audio(&mut r)
            {
                c.parts.tray.notice(tr("Не вдалося видалити аудіо"), &e, Some(OPEN));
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
                c.parts.tray.notice(tr("Не вдалося знову обробити запис"), &e, Some(OPEN));
            }
            refresh_records(c);
        }
        Event::Summary(key, action) => {
            if let Some(r) = records_ui::find(&root, &key) {
                match action {
                    SummaryAction::Make(detailed) if summary_model::BUILT_IN => c.parts.summaries.add(r.dir, detailed.unwrap_or_else(|| summary_rules::detailed(&root))),
                    SummaryAction::Make(detailed) => {
                        let detailed = detailed.unwrap_or(false);
                        if let Some(q) = crate::server_ui::question(&c.parts.s.summary_server) {
                            c.parts.asked_for = Some((r.dir, detailed));
                            pill::on_ui(move || settings_window::server_question(q));
                            return;
                        }
                        c.parts.summaries.add(r.dir, detailed);
                    }
                    SummaryAction::Stop => c.parts.summaries.stop(&r.dir),
                    SummaryAction::Save(asked) => {
                        if summary_ui::savable(&summary_view(c, &r)) {
                            save_file(&root, key, asked, tx, |r, ext| records_ui::file_name(r, tr("підсумок"), ext), summary_ui::export);
                        }
                        return;
                    }
                    SummaryAction::Copy => {
                        let Some(text) = summary_ui::text(&r) else { return };
                        let put = input::paste::put(&[input::paste::text_item(&text)], false);
                        if let Err(e) = &put {
                            c.parts.tray.notice(tr("Не вдалося скопіювати"), e, Some(OPEN));
                        }
                        let ok = put.is_ok();
                        pill::on_ui(move || settings_window::record_copied(ok));
                        return;
                    }
                    action => {
                        if let Err(e) = summary_ui::change(&r, action) {
                            c.parts.tray.notice(tr("Не вдалося зберегти зміни"), &e, Some(OPEN));
                        }
                    }
                }
            }
            refresh_summary(c);
        }
        Event::SummaryRule(rule) => {
            if let Err(e) = summary_rules::change(&root, rule) {
                c.parts.tray.notice(tr("Не вдалося зберегти зміни"), &e, Some(OPEN));
            }
            drop_unwanted(c);
            refresh_summary_rules(c);
            refresh_summary(c);
        }
        Event::RecordChoose(key, choice) => {
            if c.parts.player.is_for(&key) {
                c.parts.pause_playback();
            }
            if let Some(mut r) = records_ui::find(&root, &key) {
                let done = match choice {
                    Choice::New => records::take(&mut r),
                    Choice::Old => records::drop_new(&r),
                    Choice::Some(picks) => {
                        let picks: Vec<_> = picks.into_iter().map(|p| records::Pick { change: p.line, speaker: p.speaker, corrections: p.corrections }).collect();
                        records::take_some(&mut r, &picks)
                    }
                };
                if let Err(e) = done {
                    c.parts.tray.notice(tr("Не вдалося зберегти вибір"), &e, Some(OPEN));
                }
            }
            refresh_records(c);
        }
        Event::RecordImport(file) => match c.parts.records.import(&file) {
            Ok(dir) => {
                c.parts.player.new_record("");
                refresh_records(c);
                // the new record's page, shown as being prepared until its pass ends
                let r = records::open(&dir, std::time::SystemTime::now()).ok();
                c.parts.shown = r.as_ref().map(records_ui::key);
                let view = page(c, r.as_ref(), &book(&root));
                pill::on_ui(move || show_page(view));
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

fn emoji_helper(s: &Settings) -> Option<crate::emoji::Emoji> {
    EMOJI_ON.store(s.emoji, std::sync::atomic::Ordering::Relaxed);
    if !s.emoji {
        return None;
    }
    crate::emoji::Emoji::start(s.cpu_threads())
}

/// The settings now in force for everything running.
/// `learning` a new button: the old one stays off, it is listened to again after that.
fn apply_live(c: &mut Controller<Live>, new: Settings, learning: bool, tx: &Sender<Event>) {
    let old = std::mem::replace(&mut c.parts.s, new);
    let s = c.parts.s.clone();
    texts::set(texts::from_setting(&s.ui_language));
    c.rules = Rules::of(&s);
    set_remember(s.remember_dictations);
    show_dictations();
    if s.emoji != old.emoji {
        c.parts.emoji = emoji_helper(&s);
    }
    if !learning && !s.trigger.is_empty() && (s.trigger != old.trigger || s.esc_cancels != old.esc_cancels || c.parts.listener.is_none()) {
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
fn show_whatsnew(w: WhatsNew, phase: Option<Arc<Mutex<Phase>>>, tx: Option<Sender<Event>>, by_itself: bool, focus: bool) {
    pill::on_ui(move || {
        let hooks = settings_window::whatsnew::Hooks {
            stand: Box::new(move || {
                let view = UPDATE_VIEW.lock().map_or(Update::Idle, |g| g.clone());
                settings_window::whatsnew::Stand {
                    busy: phase.as_ref().is_some_and(|p| p.lock().is_ok_and(|g| *g != Phase::Idle)),
                    downloading: matches!(view, Update::Downloading(_)),
                    waiting: matches!(view, Update::Waiting(_)),
                    failed: matches!(view, Update::NotDownloaded(_)),
                    by_itself,
                }
            }),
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

/// Nothing runs that a restart would break.
fn free(c: &Controller<Live>) -> bool {
    c.is_idle() && c.parts.records.phase() == Phase::Idle && !c.parts.records.passing() && !c.parts.summaries.busy() && !crate::data_ui::copying()
}

/// Has the update applied; true: the program must end now.
fn install(r: &updates::Ready, asked: bool) -> bool {
    match updates::apply_after_exit(r, asked) {
        Ok(()) => true,
        Err(e) if asked => {
            win::error_box(&trf("Не вдалося оновити: {}", &[&e]));
            false
        }
        Err(e) => {
            eprintln!("updates: {e}");
            false
        }
    }
}

/// The tray's update line: the version offered, or none.
fn offer_line(offer: &Mutex<Option<String>>, version: Option<String>) {
    if let Ok(mut g) = offer.lock() {
        *g = version;
    }
}

#[allow(clippy::too_many_arguments)] // the run's parts, each used here
fn events(c: &mut Controller<Live>, rx: Receiver<Event>, tx: Sender<Event>, path: &Path, rv: &RunValue, cmd: &str, offer: Arc<Mutex<Option<String>>>, looking: &updates::Updates, moved: Option<bool>) {
    let mut data = crate::data_ui::Data::new(dir_of(&c.parts.window_place));
    data.show(moved.map_or(DataState::Idle, DataState::Moved));
    // a newer version on offer; `hidden`: found while looking was turned off since, kept for when it is on again
    let mut offered: Option<Offered> = None;
    let mut hidden = false;
    let mut had_emoji = models_ui::emoji_ready();
    // Оновити й перезапустити was pressed: installed as soon as it is downloaded and no work runs
    let mut wanted = false;
    let mut ticking = false;
    let mut used_at = Instant::now();
    // the person asked for the look in progress: what it finds is offered even with looking off
    let mut asked = false;
    // set while listening for a new button: stops it
    let mut learning: Option<Arc<AtomicBool>> = None;
    let mut page_at = Instant::now();
    // the record the last «Запис готовий» was about
    let mut done: Option<String> = None;
    // the card of the pass as last shown: a pass that only got further changes just its numbers
    let mut pass_card: Option<settings_window::PassCard> = None;
    let mut offers = Offers::default();
    loop {
        // before the wait: the last event may have made Movo free, and none has to follow it
        let copied = tx.clone();
        data.tick(free(c) && !models_ui::downloading(), move |r| {
            let _ = copied.send(Event::DataCopied(r));
        });
        let ev = if c.parts.player.active() {
            match rx.recv_timeout(std::time::Duration::from_millis(120)) {
                Ok(event) => event,
                Err(RecvTimeoutError::Timeout) => {
                    c.parts.player.poll();
                    c.parts.show_playback();
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        } else {
            let Ok(event) = rx.recv() else { break };
            event
        };
        if c.parts.records.phase() != Phase::Recording {
            show_offers(c, offers.recording_ended());
        }
        if !c.is_idle() || c.parts.records.phase() != Phase::Idle {
            used_at = Instant::now();
        }
        match ev {
            Event::Input(i, t) => {
                used_at = Instant::now();
                // dictation is paused while a conversation is recorded or processed, and while data moves
                if learning.is_none() && c.parts.records.dictation_allowed() && !crate::data_ui::copying() {
                    c.input(i, t);
                }
            }
            Event::Done(o) => c.done(o),
            Event::Menu(i @ (OPEN | SETTINGS | NEW_BUTTON | OPEN_PEOPLE | OPEN_AGENTS | OPEN_SWAPS)) => {
                open_settings(c, rv, cmd, &tx, i == NEW_BUTTON);
                match i {
                    OPEN => pill::on_ui(settings_window::show_records),
                    SETTINGS => pill::on_ui(settings_window::show_settings),
                    OPEN_PEOPLE => pill::on_ui(settings_window::show_people),
                    OPEN_AGENTS => pill::on_ui(settings_window::show_agents),
                    OPEN_SWAPS => pill::on_ui(settings_window::show_swaps),
                    _ => {}
                }
            }
            Event::Menu(RECORD) if crate::data_ui::copying() && c.parts.records.phase() == Phase::Idle => {
                c.parts.tray.notice(tr("Запис розмови"), tr("Movo переносить дані. Записати розмову можна буде, щойно перенесення закінчиться."), Some(SETTINGS));
            }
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
            Event::Menu(EMOJI) => {
                let on = !c.parts.s.emoji;
                save_one(path, |s| s.emoji = on);
                let mut new = c.parts.s.clone();
                new.emoji = on;
                apply_live(c, new, learning.is_some(), &tx);
                pill::on_ui(move || settings_window::emoji(on));
            }
            Event::Menu(REMEMBER) => {
                let on = !c.parts.s.remember_dictations;
                save_one(path, |s| s.remember_dictations = on);
                let mut new = c.parts.s.clone();
                new.remember_dictations = on;
                apply_live(c, new, learning.is_some(), &tx);
                pill::on_ui(move || settings_window::remember(on));
            }
            Event::DictationCopy(id) => match crate::last::copy(id) {
                Some(Ok(())) => pill::on_ui(move || settings_window::dictation_copied(id)),
                Some(Err(e)) => {
                    eprintln!("copy: {e}");
                    c.parts.tray.notice(tr("Не вдалося скопіювати"), tr("Буфер обміну зайняла інша програма"), None);
                }
                None => {}
            },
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
                    c.parts.tray.notice(tr("Запис розмови"), &trf("Частину розмови не вдається записати: {}", &[&e]), Some(OPEN));
                }
                if let Some(quiet) = c.parts.records.quiet_for() {
                    show_offers(c, offers.quiet(quiet));
                }
                if c.parts.records.too_long(Instant::now()) && c.parts.records.phase() == Phase::Recording {
                    record_menu(c, None);
                    c.parts.tray.notice(tr("Запис розмови"), tr("Запис зупинено, бо він тривав 3 години. Якщо розмова ще йде, почніть новий запис."), Some(OPEN));
                }
                // the list's row and an open page follow the draft, rewritten on disk as often
                if page_at.elapsed() >= records::DRAFT_EVERY {
                    page_at = Instant::now();
                    refresh_records(c);
                }
            }
            Event::RecordProgress => {
                let now = passes_now(c);
                match (&now.running, &mut pass_card) {
                    (Some((dir, shown)), Some(card)) if dir.file_name().is_some_and(|n| n.to_string_lossy() == card.key) => {
                        (card.percent, card.left, card.waiting) = (shown.percent, records_ui::left(shown.left_s), now.waiting.len());
                        let card = card.clone();
                        pill::on_ui(move || settings_window::pass_card(Some(card)));
                    }
                    // a pass began or ended: rows change their state
                    _ => pass_card = refresh_records(c),
                }
            }
            Event::SummaryProgress => {
                refresh_summary(c);
                refresh_summary_rules(c);
                // the emoji's model came or went
                if models_ui::emoji_ready() != had_emoji {
                    had_emoji = !had_emoji;
                    c.parts.emoji = emoji_helper(&c.parts.s);
                    if let Some(p) = &c.parts.pill {
                        p.configure(pill_look(&c.parts.s));
                    }
                }
            }
            Event::RecordSearch(query) => {
                c.parts.query = query;
                refresh_records(c);
            }
            Event::RecordFound(id, keys) => {
                if c.parts.search.newest(id) {
                    pill::on_ui(move || settings_window::records_found(Some(keys)));
                }
            }
            ev @ (Event::RecordOpen(_) | Event::RecordPlayback(..) | Event::RecordCopy(_) | Event::RecordSave(..) | Event::RecordDelete(_) | Event::RecordDeleteAudio(_) | Event::RecordStopPass(_) | Event::RecordRetry(..) | Event::Summary(..) | Event::SummaryRule(_) | Event::RecordChoose(..) | Event::RecordImport(_) | Event::RecordRename(..) | Event::RecordRetitle(..) | Event::People(_) | Event::Agents(_) | Event::Replacements(_) | Event::RecordWords(..) | Event::RecordTitleBack(_) | Event::RecordSameSeen(_) | Event::RecordsChanged) => {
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
                show_offers(c, offers.change(ch, may));
                c.parts.in_call = offers.in_call();
            }
            Event::Offer(_) if crate::data_ui::copying() => {}
            Event::Data(a) => {
                let next = match a {
                    DataAction::Pick(to) => {
                        data.pick(to);
                        crate::data_ui::Next::Nothing
                    }
                    DataAction::Back => {
                        data.pick(records::place::usual());
                        crate::data_ui::Next::Nothing
                    }
                    DataAction::Move => {
                        let copied = tx.clone();
                        data.go(free(c) && !models_ui::downloading(), move |r| {
                            let _ = copied.send(Event::DataCopied(r));
                        });
                        crate::data_ui::Next::Nothing
                    }
                    DataAction::Use => data.use_there(),
                    DataAction::Stop => {
                        data.stop();
                        crate::data_ui::Next::Nothing
                    }
                    DataAction::Open => {
                        open_folder(&records::place::data());
                        crate::data_ui::Next::Nothing
                    }
                    DataAction::Seen => {
                        data.seen();
                        crate::data_ui::Next::Nothing
                    }
                };
                if moved_away(c, path, next) {
                    break;
                }
            }
            Event::DataCopied(r) => {
                let next = data.copied(r);
                if moved_away(c, path, next) {
                    break;
                }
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
                if let Some(o) = offered.as_ref().filter(|_| !hidden) {
                    let w = whatsnew::before(&o.v.notes, env!("CARGO_PKG_VERSION"), &o.v.version, texts::current());
                    let by_itself = c.parts.s.installs_updates() && c.parts.s.update_tried != o.v.version;
                    show_whatsnew(w, Some(c.parts.records.view()), Some(tx.clone()), by_itself, true);
                }
            }
            Event::Menu(UPDATE_NOW) => match &offered {
                Some(o) if !hidden => match updates::press(o.ready.is_some(), free(c), wanted) {
                    updates::Press::Install => {
                        if o.ready.as_ref().is_some_and(|r| install(r, true)) {
                            break;
                        }
                        wanted = false;
                        show_update(o.view());
                    }
                    // `UpdateTick` presses again
                    updates::Press::Wait => {
                        wanted = true;
                        show_update(Update::Waiting(o.v.version.clone()));
                    }
                    updates::Press::Nothing => {}
                    updates::Press::Download => {
                        wanted = true;
                        show_update(Update::Downloading(o.v.version.clone()));
                        looking.download();
                    }
                },
                _ => {}
            },
            Event::UpdateTick => {
                let by_itself = |o: &Offered| c.parts.s.installs_updates() && c.parts.s.update_tried != o.v.version;
                let quiet = if std::env::var_os(updates::SOURCE_ENV).is_some() { QUIET_LOOK / 10 } else { QUIET };
                if let Some(o) = offered.as_ref().filter(|o| !hidden && o.ready.is_some()) {
                    if wanted {
                        let _ = tx.send(Event::Menu(UPDATE_NOW));
                    } else if by_itself(o) && free(c) && !offers.in_call() && used_at.elapsed() >= quiet {
                        let tx = tx.clone();
                        pill::on_ui(move || {
                            if !settings_window::is_open() && !settings_window::whatsnew::is_open() {
                                let _ = tx.send(Event::UpdateFree);
                            }
                        });
                    }
                }
            }
            Event::UpdateFree => {
                if let Some(r) = offered.as_ref().filter(|_| !hidden).and_then(|o| o.ready.as_ref())
                    && free(c)
                {
                    let v = r.version.version.clone();
                    c.parts.s.update_tried = v.clone();
                    save_one(path, |s| s.update_tried = v);
                    if install(r, false) {
                        break;
                    }
                }
            }
            Event::Menu(i @ (UPDATE_CHECK | UPDATE_LOOK)) => {
                if i == UPDATE_LOOK {
                    open_settings(c, rv, cmd, &tx, false);
                    pill::on_ui(settings_window::show_about);
                }
                if let Some(o) = &offered {
                    // found earlier, maybe with looking off since: offered now that it was asked for
                    hidden = false;
                    offer_line(&offer, Some(o.v.version.clone()));
                    if !wanted {
                        show_update(o.view());
                    }
                } else if UPDATE_VIEW.lock().is_ok_and(|u| matches!(*u, Update::Checking | Update::Downloading(_))) {
                    asked = true; // the look in progress answers
                } else {
                    asked = true;
                    show_update(Update::Checking);
                    looking.check_now();
                }
            }
            Event::Menu(_) => break,
            Event::Update(updates::Status::Checking | updates::Status::Latest | updates::Status::Failed(_)) if offered.is_some() => {}
            Event::Update(updates::Status::Checking) => show_update(Update::Checking),
            Event::Update(updates::Status::Latest) => {
                asked = false;
                show_update(Update::Latest);
            }
            Event::Update(updates::Status::Failed(e)) => {
                eprintln!("updates: {e}");
                asked = false;
                show_update(Update::Failed);
            }
            Event::Update(updates::Status::Downloading(v)) => show_update(Update::Downloading(v.version)),
            Event::Update(updates::Status::NotDownloaded(e)) => {
                eprintln!("updates: {e}");
                wanted = false;
                asked = false;
                if let Some(o) = offered.as_ref().filter(|_| !hidden) {
                    show_update(Update::NotDownloaded(o.v.version.clone()));
                } else {
                    show_update(Update::Failed);
                }
            }
            Event::Update(s @ (updates::Status::Found(_) | updates::Status::Ready(_))) => {
                let o = match s {
                    updates::Status::Ready(r) => Offered { v: r.version.clone(), ready: Some(r) },
                    updates::Status::Found(v) => Offered { v, ready: None },
                    _ => continue,
                };
                let version = o.v.version.clone();
                let new = offered.as_ref().is_none_or(|old| old.v != o.v);
                hidden = !(c.parts.s.check_updates || asked || wanted);
                if o.ready.is_some() && !ticking {
                    ticking = true;
                    let tick = tx.clone();
                    let _ = std::thread::Builder::new().name("update-tick".into()).spawn(move || {
                        while tick.send(Event::UpdateTick).is_ok() {
                            std::thread::sleep(if std::env::var_os(updates::SOURCE_ENV).is_some() { QUIET_LOOK / 30 } else { QUIET_LOOK });
                        }
                    });
                }
                if !hidden {
                    offer_line(&offer, Some(version.clone()));
                    show_update(o.view());
                    if new {
                        // asked in the open window: it says so there; one that installs by itself says so after
                        if !asked && !(c.parts.s.installs_updates() && c.parts.s.update_tried != version) {
                            c.parts.tray.notice(tr("Є нова версія Movo"), &trf("Версія {}: натисніть, щоб побачити, що нового.", &[&version]), Some(UPDATE));
                        }
                        let remind = tx.clone();
                        let _ = std::thread::Builder::new().name("update-remind".into()).spawn(move || {
                            std::thread::sleep(REMIND_AFTER);
                            let _ = remind.send(Event::UpdateRemind(version));
                        });
                    }
                }
                offered = Some(o);
                asked = false;
                if wanted {
                    let _ = tx.send(Event::Menu(UPDATE_NOW));
                }
            }
            Event::UpdateRemind(v) => {
                if !hidden && offered.as_ref().is_some_and(|o| o.v.version == v) {
                    c.parts.tray.notice(tr("Нова версія Movo чекає"), &trf("Версія {}: натисніть, щоб оновити.", &[&v]), Some(UPDATE));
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
            Event::RecordsModel(id) => {
                save_one(path, |s| s.records_model.clone_from(&id));
                c.parts.s.records_model = id;
                c.parts.records.settings_changed(&c.parts.s);
            }
            Event::Server(a) => {
                let agreed = matches!(a, ServerAction::Agree(_));
                let did = c.parts.server.act(a, &mut c.parts.s.summary_server);
                server_did(c, did, path, &tx);
                if agreed && let Some((dir, detailed)) = c.parts.asked_for.take() && c.parts.s.summary_server.agreed() {
                    c.parts.summaries.add(dir, detailed);
                    refresh_summary(c);
                }
            }
            Event::ServerCame(came) => {
                let did = c.parts.server.came(*came, &mut c.parts.s.summary_server);
                server_did(c, did, path, &tx);
            }
            Event::SummaryModel(id) => {
                save_one(path, |s| s.summary_model.clone_from(&id));
                c.parts.s.summary_model = id;
                summary_model::set(&c.parts.s.summary_model, &c.parts.s.summary_file);
                models_ui::refresh();
            }
            Event::SummaryFile(file) => {
                if !summary_model::is_gguf(&file) {
                    models_ui::tell(summary_model::OWN, tr("Це не модель GGUF. Виберіть інший файл."));
                    continue;
                }
                let file = file.display().to_string();
                save_one(path, |s| (s.summary_model, s.summary_file) = (summary_model::OWN.into(), file.clone()));
                (c.parts.s.summary_model, c.parts.s.summary_file) = (summary_model::OWN.into(), file);
                summary_model::set(&c.parts.s.summary_model, &c.parts.s.summary_file);
                models_ui::tell(summary_model::OWN, "");
                // the program that runs it, when it is not here yet
                models_ui::start(summary_model::OWN);
                refresh_summary(c);
                refresh_summary_rules(c);
            }
            Event::Save(f, lists) => {
                let mut new = c.parts.s.clone();
                settings_form::apply(&f, &lists, &mut new);
                save_one(path, |s| settings_form::apply(&f, &lists, s));
                if f.autostart != rv.is_on(cmd) {
                    let r = if f.autostart { rv.enable(cmd) } else { rv.disable(cmd) };
                    if let Err(e) = r {
                        win::error_box(&e);
                        // else every later change would try it again
                        let on = rv.is_on(cmd);
                        pill::on_ui(move || settings_window::autostart(on));
                    }
                }
                if new.look != c.parts.s.look {
                    let look = settings_form::look(&new);
                    pill::on_ui(move || settings_window::look::wear(look));
                }
                let relabel = new.ui_language != c.parts.s.ui_language;
                // the first button saved starts dictation, so it gets the notice a start with a button gets
                let started = c.parts.s.trigger.is_empty() && !new.trigger.is_empty();
                apply_live(c, new, learning.is_some(), &tx);
                c.parts.records.settings_changed(&c.parts.s);
                let installs = c.parts.s.installs_updates();
                looking.set(c.parts.s.check_updates, installs);
                // a found version is offered only while looking is on
                if let Some(o) = &offered {
                    if hidden == c.parts.s.check_updates {
                        hidden = !hidden;
                        offer_line(&offer, (!hidden).then(|| o.v.version.clone()));
                        show_update(if hidden {
                            Update::Idle
                        } else if wanted && o.ready.is_some() {
                            Update::Waiting(o.v.version.clone())
                        } else {
                            o.view()
                        });
                    }
                    if installs && o.ready.is_none() {
                        looking.download();
                    }
                }
                if started {
                    c.parts.tray.notice(tr("Диктування запущено"), &tip(&c.parts.s), Some(SETTINGS));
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

fn show_offers(c: &mut Controller<Live>, what: Vec<offers::Do>) {
    for d in what {
        if d == offers::Do::Stop {
            if c.parts.records.phase() == Phase::Recording {
                record_menu(c, None);
            }
            continue;
        }
        let Some(p) = &c.parts.pill else { continue };
        match d {
            offers::Do::Show(app) => p.offer(&app.name),
            offers::Do::AskOver(minutes) => p.ask_over(minutes),
            offers::Do::Hide => p.offer_end(),
            offers::Do::Stop => {}
        }
    }
}

/// «Записати розмову» / «Зупинити запис» from the tray; `app`: the call to record (the prompt's, or the one call now).
fn record_menu(c: &mut Controller<Live>, app: Option<&crate::calls::App>) {
    if c.parts.records.phase() == Phase::Idle && !c.is_idle() {
        // no click: a window over the field would take the text being dictated
        c.parts.tray.notice(tr("Запис розмови"), tr("Спершу завершіть диктування"), None);
        return;
    }
    if c.parts.records.phase() == Phase::Idle {
        c.parts.pause_playback();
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
            c.parts.tray.notice(tr("Запис не вдався"), &e, Some(OPEN));
        }
    }
}

/// A record's pass ended: a notice, and dictation back when it was the current recording.
fn record_done(c: &mut Controller<Live>, dir: &Path, r: PassEnd) {
    c.parts.records.finished(dir);
    // the audio goes after the pass unless it is kept: the player goes with it
    if let Ok(r) = records::open(dir, std::time::SystemTime::now())
        && !r.can_play()
    {
        c.parts.player.depart(&records_ui::key(&r));
    }
    // a dictation or a recording keeps its own tray state
    if c.parts.records.phase() != Phase::Recording && !c.parts.recording {
        if c.parts.records.passing() {
            c.parts.tray.set(Icon::Idle, tr("Movo: обробляється запис"));
        } else {
            c.parts.tray.set(Icon::Idle, &tip(&c.parts.s));
        }
    }
    if let (PassEnd::Done(_), Ok(r)) = (&r, records::open(dir, std::time::SystemTime::now())) {
        summary_by_itself(c, &r);
    }
    refresh_records(c);
    match r {
        PassEnd::Done(title) if records::open(dir, std::time::SystemTime::now()).is_ok_and(|r| records::is_waiting(&r)) => {
            c.parts.tray.notice(tr("Новий текст готовий"), &title, Some(OPEN_RECORD));
        }
        PassEnd::Done(title) => c.parts.tray.notice(tr("Запис готовий"), &title, Some(OPEN_RECORD)),
        // not tried again on its own: the click opens the record, where «Обробити ще раз» is
        PassEnd::Failed(e) => c.parts.tray.notice(tr("Запис не вдався"), &e, Some(OPEN_RECORD)),
        // the user stopped it: nothing to tell
        PassEnd::Stopped => {}
    }
}

/// Changes one setting in the file as it is now (a hand edit made meanwhile is kept).
/// Saves where the data is now and starts Movo again; true: this process must end.
fn moved_away(c: &mut Controller<Live>, path: &Path, next: crate::data_ui::Next) -> bool {
    let crate::data_ui::Next::Restart { data_dir, old } = next else { return false };
    c.parts.s.data_dir.clone_from(&data_dir);
    c.parts.s.data_old.clone_from(&old);
    save_one(path, move |s| {
        s.data_dir = data_dir;
        s.data_old = old;
    });
    match std::env::current_exe().map_err(|e| e.to_string()).and_then(|exe| crate::data_ui::restart(&exe)) {
        Ok(()) => {}
        Err(e) => win::error_box(&trf("Дані перенесено, але Movo не вдалося запустити знову: {}. Запустіть його самі.", &[&e])),
    }
    true
}

fn open_folder(dir: &Path) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, w};
    let _ = std::fs::create_dir_all(dir);
    // SAFETY: plain call with strings that outlive it.
    unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(dir.as_os_str()), None, None, SW_SHOWNORMAL);
    }
}

/// Does what an action on the page of the server for summaries led to, and shows it.
fn server_did(c: &mut Controller<Live>, did: crate::server_ui::Did, path: &Path, tx: &Sender<Event>) {
    let now = c.parts.s.summary_server.clone();
    summary_server::set(&now);
    if did.stop {
        c.parts.summaries.stop_all();
    }
    if did.save {
        save_one(path, |s| s.summary_server = now);
        refresh_summary(c);
    }
    if let Some(job) = did.job {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Event::ServerCame(Box::new(job.run())));
        });
    }
    show_server(c);
}

fn show_server(c: &Controller<Live>) {
    if !summary_model::BUILT_IN {
        let view = c.parts.server.view(&c.parts.s.summary_server);
        pill::on_ui(move || settings_window::summary_server(view));
    }
}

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
        emoji: models_ui::emoji_ready().then_some(s.emoji),
        remember: Some(s.remember_dictations),
    }
}

pub fn settings_path(exe: &Path) -> PathBuf {
    crate::settings::dir_for(exe.parent().unwrap_or(Path::new("."))).join(crate::settings::FILE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_gone_while_its_file_is_chosen_is_told() {
        let root = std::env::temp_dir().join(format!("movo-gone-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let r = records::create(&root, std::time::SystemTime::now()).unwrap();
        let key = records_ui::key(&r);
        assert!(there(&root, &key).is_ok());
        std::fs::remove_dir_all(&r.dir).unwrap();
        assert_eq!(there(&root, &key).unwrap_err(), "Запису вже немає");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn dictations_are_forgotten_once_remembering_is_switched_off() {
        set_remember(true);
        crate::last::add("Папка \"C:\\нова\" & «Ціна»");
        let shown = crate::last::list();
        assert_eq!(shown.len(), 1);
        // another setting changed: still on
        set_remember(true);
        assert_eq!(crate::last::list(), shown);
        set_remember(false);
        assert_eq!(crate::last::copy(shown[0].0), None, "a button still on the screen copies nothing");
        set_remember(true);
        assert_eq!(crate::last::list(), []);
    }

    #[test]
    fn the_menu_switches_the_memory_of_dictations() {
        for (emoji, ids) in [(None, &[REMEMBER][..]), (Some(true), &[EMOJI, REMEMBER])] {
            for remember in [false, true] {
                let lines = dictation_lines(emoji, remember);
                assert_eq!(lines.iter().map(|l| l.id).collect::<Vec<_>>(), ids);
                assert!(lines[0].gap && lines.iter().filter(|l| l.gap).count() == 1);
                assert_eq!(lines.last().map(|l| l.checked), Some(remember));
            }
        }
    }
}
