//! The settings window (one fixed size): sections in a sidebar, each change saved by itself, a new button learned inside it. Only the
//! window: the program fills a `Form`, gets it back after each change and runs the learning itself. Every function runs on the
//! UI thread (Slint's).

use std::cell::RefCell;
use std::rc::Rc;

use slint::winit_030::{WinitWindowAccessor, winit};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use window_place::Place;

slint::include_modules!();

mod accent;
mod compare;
mod agents;
mod people;
mod summary;
mod summary_rules;
mod summary_server;
mod data_folder;
pub mod look;
mod dictations;
mod swaps;
mod track;
mod unsure;
pub mod whatsnew;

pub use agents::{AgentsAction, AgentsView, Allowed, agents, agents_copied};
pub use dictations::{dictation_copied, dictations};
pub use summary::{SummaryAction, SummaryChange, SummaryLine, SummaryPart, SummaryPoint, SummaryState, SummaryView, summary};
pub use summary_rules::{SummaryRule, SummaryRulesView, summary_rules};
pub use summary_server::{OWN_TAB, ServerAction, ServerBusy, ServerPlace, ServerQuestion, ServerView, TypedKey, server_question, summary_server};
pub use data_folder::{DataAction, DataState, DataView, data_folder};
pub use swaps::replacements;
pub use unsure::{WordAnswer, WordAsk, WordForm, WordMark};
pub use people::{Contact, Contacts, PeopleAction, people};

/// What the window shows and gives back. Indices point into the lists; `position`: 0 top left, 1 top centre, 2 top
/// right, 3 bottom left, 4 bottom centre, 5 bottom right; `theme`: 0 as Windows, 1 light, 2 dark.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Form {
    /// the button as the settings file stores it, and as people read it
    pub trigger: String,
    pub trigger_label: String,
    pub esc_cancels: bool,
    /// save each dictation's audio and text (diagnostics)
    pub keep_dictations: bool,
    /// press lengths up to which a press is a click (start, then stop with the next one), as labels
    pub click_list: Vec<String>,
    pub click: usize,
    /// shortest recordings that are kept, as labels
    pub shortest_list: Vec<String>,
    pub shortest: usize,
    pub langs: Vec<String>,
    pub lang: usize,
    pub trailing_space: bool,
    /// the text follows the field around the caret; off: the three settings beside it apply
    pub fit_text: bool,
    /// the first letter's choices (as heard, capital, small) and the chosen one
    pub text_starts: Vec<String>,
    pub text_start: usize,
    /// the end's choices (as heard, period, no period) and the chosen one
    pub text_ends: Vec<String>,
    pub text_end: usize,
    pub paragraphs: bool,
    pub emoji: bool,
    pub emoji_places: Vec<String>,
    pub emoji_place: usize,
    /// the last dictations are kept: on the page «Диктовки» and the last one on the clipboard
    pub remember: bool,
    /// what other programs play during a dictation
    pub music_list: Vec<String>,
    pub music: usize,
    pub auto_gain: bool,
    pub devices: Vec<String>,
    pub device: usize,
    pub mic_only: bool,
    pub beep: bool,
    pub overlay: bool,
    pub position: usize,
    pub theme: usize,
    /// the pill's size, % (70..=160), its distance from the top or bottom screen edge and from the left or right one,
    /// logical pixels (0..=600)
    pub size: usize,
    pub margin: usize,
    pub side_margin: usize,
    /// of the pill's glass background, % (50 = usual)
    pub transparency: usize,
    pub autostart: bool,
    /// the work area of the screen the pill shows on, logical pixels (0: a usual 1920 × 1040)
    pub screen_w: f32,
    pub screen_h: f32,
    /// the program's language: 0 as Windows, 1 Ukrainian, 2 English
    pub ui_lang: usize,
    /// `look::BRAND` or `look::WINDOWS`
    pub look: usize,
    pub records_offer: bool,
    pub records_speakers: bool,
    pub records_drop_echo: bool,
    pub records_keep_audio: bool,
    /// recognize both sides while recording (the pill's text)
    pub records_live_text: bool,
    /// what a record can be saved as: (extension, name in the menu); `record_format` is the one «Зберегти» uses now
    pub record_formats: Vec<(String, String)>,
    pub record_format: usize,
    pub records_delete_on_uninstall: bool,
    /// the catalog id of the model that writes a record's text (Моделі: «Використовувати для записів»)
    pub records_model: String,
    /// the records' language choices: «Як для диктування» first, then the model's; the chosen one
    pub records_langs: Vec<String>,
    pub records_lang: usize,
    /// recognition threads: «Авто», then the numbers
    pub threads_list: Vec<String>,
    pub threads: usize,
    /// faster, usual, more accurate
    pub speeds: Vec<String>,
    pub speed: usize,
    pub check_updates: bool,
    pub auto_update: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowState {
    Done,
    Recording,
    Processing,
    Failed,
    Stopped,
    /// queued behind the record in its pass
    Waiting,
}

/// A record in the list; `key`: its folder name; `retry`: its audio is there to process again.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub key: String,
    pub when: String,
    pub title: String,
    pub meta: String,
    pub state: RowState,
    pub retry: bool,
    /// how far its pass is, while it runs
    pub percent: Option<u8>,
    /// ids of its people and its categories (`Contacts`)
    pub people: Vec<u32>,
    pub categories: Vec<u32>,
}

/// The record in its pass, as the card under the sections shows it: its title, how far it is, the time left ("" not
/// known yet) and how many records wait after it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PassCard {
    pub key: String,
    pub title: String,
    pub percent: u8,
    pub left: String,
    pub waiting: usize,
}

/// One line of a record's text; `color`: 0 the user, 1.. the speakers, -1 the other side as one voice; `speaker`: the
/// key of its `Speaker`.
#[derive(Clone, Debug, PartialEq)]
pub struct TextLine {
    pub time: String,
    pub start: f32,
    pub end: f32,
    pub who: String,
    pub color: i32,
    pub text: String,
    pub speaker: String,
    /// the search finds it
    pub hit: bool,
    /// its words Movo is not sure of, and those corrected, in order
    pub words: Vec<WordMark>,
}

/// Someone heard in a record, shown as a chip that renames them; `key` is stable («me», «them», «speaker:1» …),
/// `name` the one shown now, `color` as in `TextLine`; `person`: who of the `Contacts` it is, `named`: the name was given
/// to them.
#[derive(Clone, Debug, PartialEq)]
pub struct Speaker {
    pub key: String,
    pub name: String,
    pub color: i32,
    pub person: Option<u32>,
    pub named: bool,
}

/// A word or a run of them in two texts compared.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Same,
    Removed,
    Added,
}

/// What another pass did with a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LineChange {
    Same,
    Edited,
    Added,
    Removed,
}

/// A line of two texts compared; `color` as in `TextLine`, `before`: who said it in the old text and that color, when
/// the new one gives it to another speaker. A run of `parts` that are not `Same` is one correction.
#[derive(Clone, Debug, PartialEq)]
pub struct CompareLine {
    pub time: String,
    pub start: f32,
    pub end: f32,
    pub who: String,
    pub color: i32,
    pub before: Option<(String, i32)>,
    pub change: LineChange,
    pub parts: Vec<(Mark, String)>,
}

/// What of a compared line stays as in the old text: who says it, and its corrections by number.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinePick {
    /// its place in `CompareView::lines`
    pub line: usize,
    pub speaker: bool,
    pub corrections: Vec<usize>,
}

/// Which of two compared texts stays; `Some`: the new one with these picks of the old one.
#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    Old,
    New,
    Some(Vec<LinePick>),
}

/// The text of another pass beside the record's: how the passes differ («Модель: … → …»), how much changed, the lines.
#[derive(Clone, Debug, PartialEq)]
pub struct CompareView {
    pub how: String,
    pub counts: String,
    pub lines: Vec<CompareLine>,
}

/// A record's page.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordView {
    pub key: String,
    pub title: String,
    /// the title is an agent's
    pub title_by_agent: bool,
    /// «Сьогодні, 11:00 · 32 хв»
    pub meta: String,
    /// the program or the imported file it is made from, when the title does not say it ("": none)
    pub from: String,
    /// a line above the text (the draft is shown, recognition failed); empty: none
    pub note: String,
    /// the note is news, gone after «Гаразд»
    pub note_news: bool,
    /// still recording or processing: it cannot be deleted
    pub busy: bool,
    /// processing now: it can be stopped
    pub stoppable: bool,
    /// not in work and its audio there (its own or the imported file): it can be processed again
    pub retry: bool,
    /// its own audio is in its folder: «Видалити лише аудіо»
    pub audio: bool,
    pub playback_duration: f32,
    /// made from an imported file: no «Я», the question counts everyone
    pub imported: bool,
    /// the voices its last pass was asked for; 0: found by the pass
    pub voices: u32,
    pub speakers: Vec<Speaker>,
    /// the search its lines are marked for ("": none)
    pub found: String,
    pub lines: Vec<TextLine>,
    /// its categories, and whether they were given to it by hand
    pub categories: Vec<u32>,
    pub own_categories: bool,
    /// Відомості: (what, its value), only what is known
    pub details: Vec<(String, String)>,
    /// another pass's text waits for the user to choose one
    pub compare: Option<CompareView>,
    /// what is asked about the words marked in `lines`
    pub asks: Vec<WordAsk>,
}

/// A model on its own disk: what Моделі shows for it and what can be done with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelState {
    /// ships with the program
    BuiltIn,
    /// not downloaded; `percent` > 0: a download cut short, which goes on from there
    Missing,
    Downloading,
    Ready,
    /// a file is gone or changed: download it again
    Broken,
}

/// One model in Моделі.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelInfo {
    /// catalog id
    pub id: String,
    pub name: String,
    /// what it is for, in a line
    pub about: String,
    /// «Українська», «Українська, англійська й російська»
    pub languages: String,
    /// «640 МБ»
    pub size: String,
    /// «до 1,2 ГБ»
    pub memory: String,
    pub license: String,
    pub license_url: String,
    /// who made it, one line each («Базова модель: NVIDIA»), and «Модель змінено…» notes
    pub credits: Vec<String>,
    pub state: ModelState,
    /// of the download (Downloading, or a Missing one cut short)
    pub percent: f32,
    /// what went wrong with its last download, in the user's words; empty: nothing
    pub problem: String,
    /// a record is being processed with it: it cannot be deleted now
    pub in_use: bool,
    /// it can write records' text
    pub records: bool,
    /// it can write summaries
    pub summaries: bool,
    /// it picks the emoji of dictation
    pub emoji: bool,
    /// it is a file of the user's own: its path, "" not chosen yet
    pub own: Option<String>,
}

/// The phase of the conversation recording, for the section's button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordPhase {
    Idle,
    Recording,
    Processing,
}

#[derive(Clone, Copy, Debug)]
pub enum PlaybackAction {
    Toggle,
    Seek(f32),
    Skip(i32),
    FromLine(f32),
    Speed(usize),
    Leave,
}

pub struct PlaybackView {
    pub key: String,
    pub position: f32,
    pub playing: bool,
    pub speed: i32,
    pub error: String,
}

/// What the window asks of the program.
pub struct Hooks {
    /// the file that remembers where the window was closed, to open it there; None: always as at first
    pub place: Option<std::path::PathBuf>,
    /// something changed: the whole form, a moment after
    pub save: Box<dyn Fn(Form)>,
    /// Змінити…: start listening for a new button; answer with `learn_text` and `learned`
    pub learn: Box<dyn Fn()>,
    /// stop listening (Скасувати, or the window closed while listening)
    pub learn_cancel: Box<dyn Fn()>,
    /// show the pill as the form has it (`Some`), or as saved again (`None`): while the Пігулка section is open
    pub preview: Box<dyn Fn(Option<Form>)>,
    /// Записати розмову / Зупинити запис
    pub record_toggle: Box<dyn Fn()>,
    /// a row clicked: answer with `record_page`
    pub record_open: Box<dyn Fn(String)>,
    pub record_playback: Box<dyn Fn(String, PlaybackAction)>,
    pub record_copy: Box<dyn Fn(String)>,
    /// (record key, index in `Form::record_formats`), from its page or its row in the list: answer with
    /// `save_dialog`, then `record_saved` and `record_format`
    pub record_save: Box<dyn Fn(String, usize)>,
    /// confirmed by a second click, on the record's page or in its row
    pub record_delete: Box<dyn Fn(String)>,
    /// delete only a record's audio (asked once more on its page): answer with `record_page`
    pub record_delete_audio: Box<dyn Fn(String)>,
    /// stop a record's processing (its page or row): answer with `records` / `record_page` once it has stopped
    pub record_stop: Box<dyn Fn(String)>,
    /// (record key, voices of the other side; 0: found by the pass): process a record again; answer with `records` /
    /// `record_page`
    pub record_retry: Box<dyn Fn(String, u32)>,
    /// (record key, what stays) of the two texts compared on its page: answer with `records` / `record_page`
    pub record_choose: Box<dyn Fn(String, Choice)>,
    /// (record key, what is asked) on the summary's tab: answer with `summary`
    pub summary: Box<dyn Fn(String, SummaryAction)>,
    /// how summaries are made and which are by themselves: answer later, outside the call, with `summary_rules`
    pub summary_rule: Box<dyn Fn(SummaryRule)>,
    /// the model chosen for summaries, and a file of the user's own for them: answer later with `models`
    pub summary_model: Box<dyn Fn(String)>,
    pub summary_file: Box<dyn Fn(std::path::PathBuf)>,
    /// asked on the page of the server for summaries: answer later, outside the call, with `summary_server`
    pub summary_server: Box<dyn Fn(ServerAction)>,
    /// an audio or video file chosen after Імпортувати: answer with `records` and the new record's `record_page`
    pub record_import: Box<dyn Fn(std::path::PathBuf)>,
    /// (record key, speaker key, new name trimmed; empty: back to the usual name): answer later, outside the call,
    /// with `record_page`; the window shows a non-empty name at once
    pub record_rename: Box<dyn Fn(String, String, String)>,
    /// (record key, its new name trimmed; empty: back to its program's): answer later, outside the call, with
    /// `records` and `record_page`; the window shows a non-empty name at once
    pub record_retitle: Box<dyn Fn(String, String)>,
    /// people and categories changed, or given to a record: answer later, outside the call
    pub people: Box<dyn Fn(PeopleAction)>,
    /// what agents may open changed: answer later, outside the call
    pub agents: Box<dyn Fn(AgentsAction)>,
    /// copy the dictation with this id: answer with `dictation_copied`
    pub dictation_copy: Box<dyn Fn(i32)>,
    /// the words written the user's way: the whole list after a change, kept at once
    pub replacements: Box<dyn Fn(texts::swap::Replacements)>,
    /// (record key, what the user said of words Movo is not sure of)
    pub record_words: Box<dyn Fn(String, WordAnswer)>,
    /// the record's name before an agent's: answer later, outside the call, with `records` and `record_page`
    pub record_title_back: Box<dyn Fn(String)>,
    /// «Гаразд» on the record's news: answer later, outside the call, with `record_page`
    pub record_note_seen: Box<dyn Fn(String)>,
    /// the model chosen for the records, kept at once
    pub records_model: Box<dyn Fn(String)>,
    /// what is typed in the search over the list, once typing pauses ("": no search): answer with `records_found`,
    /// and with `record_page` marking what it finds in the open record
    pub record_search: Box<dyn Fn(String)>,
    /// Перевірити оновлення: answer with `update_state` as the look goes
    pub update_check: Box<dyn Fn()>,
    /// Що нового / Оновити… of a downloaded version: its notes with Оновити й перезапустити
    pub update_notes: Box<dyn Fn()>,
    /// Оновити й перезапустити
    pub update_apply: Box<dyn Fn()>,
    /// the program's page (new versions, source, licences)
    pub open_site: Box<dyn Fn()>,
    /// the folder saved dictations go to
    pub open_dictations: Box<dyn Fn()>,
    /// the data folder in Система: answer with `data_folder`
    pub data: Box<dyn Fn(DataAction)>,
    /// Моделі (a model's catalog id): download it, cancel its download, delete it (asked once more in the window);
    /// answer with `models`
    pub model_download: Box<dyn Fn(String)>,
    pub model_cancel: Box<dyn Fn(String)>,
    pub model_delete: Box<dyn Fn(String)>,
    /// a model's licence or source page (always https)
    pub open_link: Box<dyn Fn(String)>,
}

/// Where this copy's updates stand, as the window shows them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Update {
    /// a copy that does not update itself (a dev build, the plain portable folder)
    Unavailable,
    Idle,
    Checking,
    Downloading(String),
    Latest,
    Failed,
    /// downloaded
    Ready(String),
    /// there, not downloaded
    Found(String),
    /// there, its download failed
    NotDownloaded(String),
    /// downloaded and asked for: installed once the running work ends
    Waiting(String),
}

impl Update {
    /// The window's `update-kind` and `update-version`.
    fn kind(&self) -> (i32, &str) {
        match self {
            Update::Unavailable => (0, ""),
            Update::Idle => (1, ""),
            Update::Checking => (2, ""),
            Update::Downloading(v) => (3, v),
            Update::Latest => (4, ""),
            Update::Failed => (5, ""),
            Update::Ready(v) => (6, v),
            Update::Found(v) => (7, v),
            Update::NotDownloaded(v) => (8, v),
            Update::Waiting(v) => (9, v),
        }
    }
}

struct Open {
    ui: SettingsWindow,
    form: Form,
    hooks: Hooks,
    previewing: bool,
    /// the record whose page is open
    record: Option<String>,
    compare: Option<CompareView>,
    picks: compare::Picks,
    compare_rows: Rc<VecModel<CompareRow>>,
    // kept and changed in place, so a refresh of the open record keeps what is on screen (scroll, a name being typed)
    speakers: Rc<VecModel<RecordSpeaker>>,
    lines: Rc<VecModel<RecordLine>>,
    /// every record, as `records` gave them; the list shows those the search found (`found`), all when none runs
    rows: Vec<Row>,
    found: Option<std::collections::HashSet<String>>,
    people: people::State,
    agents: AgentsView,
    dictations: dictations::State,
    swaps: swaps::State,
    unsure: unsure::State,
    summary: summary::State,
    summary_rules: SummaryRulesView,
    /// what the question before sending is about (`ServerQuestion::of`)
    server_asked: String,
    data: DataView,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
    static PREVIEW_DUE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static ICON_TIMER: slint::Timer = slint::Timer::default();
    static DONE_TIMER: slint::Timer = slint::Timer::default();
    static SAVE_TIMER: slint::Timer = slint::Timer::default();
}

/// How long a setting rests before it is saved.
const SAVE_AFTER: std::time::Duration = std::time::Duration::from_millis(250);

fn save(o: &mut Open) {
    SAVE_TIMER.with(slint::Timer::stop);
    let f = read(&o.ui, &o.form);
    (o.hooks.save)(f.clone());
    o.form = f;
}

/// Set by checks: the window opens without taking the focus.
const QUIET_WINDOWS: &str = "MOVO_QUIET_WINDOWS";

/// Once the native window exists (a little after show(), when the event loop has run; looked for every 20 ms, up to
/// 2 s): it takes the focus — opened from the tray, the tray's flyout keeps it otherwise, stays open and covers the
/// window — and gets the exe's own icon resource (ordinal 1) for the taskbar, which Slint does not set (a build without
/// that resource, the examples, keeps Windows' default).
fn when_made(ui: &SettingsWindow) {
    use winit::platform::windows::{IconExtWindows, WindowExtWindows};
    let icon = winit::window::Icon::from_resource(1, None).ok();
    let focus = std::env::var_os(QUIET_WINDOWS).is_none();
    let (w, tries) = (ui.as_weak(), std::cell::Cell::new(0));
    ICON_TIMER.with(|timer| {
        timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(20), move || {
            tries.set(tries.get() + 1);
            let made = w.upgrade().and_then(|ui| {
                ui.window().with_winit_window(|w: &winit::window::Window| {
                    accent::follow(w);
                    look::frame(w, ui.global::<Wear>().get_dark());
                    if let Some(i) = &icon {
                        w.set_taskbar_icon(Some(i.clone()));
                    }
                    if focus {
                        w.focus_window();
                    }
                })
            });
            if made.is_some() || tries.get() >= 100 {
                ICON_TIMER.with(slint::Timer::stop);
            }
        });
    });
}

/// A key pressed after the button that had the keyboard went away would reach nothing: Slint leaves the keyboard nowhere.
/// Before each key the window is asked by one no keyboard has whether keys arrive; if not, the open dialog or the page gets them.
fn keep_keyboard(ui: &SettingsWindow) {
    use slint::platform::WindowEvent;
    use slint::private_unstable_api::re_exports::WindowInner;
    // an open menu has the keyboard, outside the page
    if !WindowInner::from_pub(ui.window()).active_popups().is_empty() {
        return;
    }
    ui.set_heard(false);
    ui.window().dispatch_event(WindowEvent::KeyReleased { text: ui.get_probe() });
    if !ui.get_heard() {
        ui.invoke_keep_keys();
    }
}

fn follow_keys(ui: &SettingsWindow) {
    use winit::event::{ElementState, WindowEvent};
    ui.set_probe("\u{E000}".into());
    let w = ui.as_weak();
    ui.window().on_winit_window_event(move |_, e| {
        if let (WindowEvent::KeyboardInput { event, is_synthetic: false, .. }, Some(ui)) = (e, w.upgrade())
            && event.state == ElementState::Pressed
        {
            keep_keyboard(&ui);
        }
        slint::winit_030::EventResult::Propagate
    });
}

/// The Кнопка section (`page` in settings.slint: 0 Записи, 1 Кнопка, …).
const BUTTON_PAGE: i32 = 1;

/// Shows the window with `form`, or brings the open one to the front (`form` is then ignored). `learn_now`: start
/// learning a new button right away (the program has none yet, or "Змінити кнопку…" was chosen).
pub fn open(form: Form, hooks: Hooks, learn_now: bool) -> Result<(), String> {
    let shown = OPEN.with(|o| o.borrow().as_ref().map(|o| o.ui.as_weak()));
    if let Some(w) = shown {
        if let Some(ui) = w.upgrade() {
            if std::env::var_os(QUIET_WINDOWS).is_none() {
                // a minimized window does not take the focus
                ui.window().set_minimized(false);
                ui.window().with_winit_window(|w: &winit::window::Window| w.focus_window());
            }
            if learn_now && !ui.get_learning() {
                ui.invoke_learn();
            }
        }
        return Ok(());
    }
    let ui = SettingsWindow::new().map_err(|e| texts::trf("Налаштування: {}", &[&e]))?;
    select_language();
    look::settings(&ui);
    follow_keys(&ui);
    fill(&ui, &form);
    ui.on_learn(|| {
        with(|o| {
            // learning shows on the Кнопка section: the first start and the tray's «Змінити кнопку…» open there
            o.ui.set_page(BUTTON_PAGE);
            o.ui.set_learning(true);
            o.ui.set_learn_key("".into());
            o.ui.set_presses(0);
            o.ui.set_learn_text(texts::tr("Крок 1 з 2: натисніть кнопку миші чи клавішу, якою хочете диктувати.").into());
            (o.hooks.learn)();
        });
    });
    ui.on_learn_cancel(|| {
        with(|o| {
            o.ui.set_learning(false);
            (o.hooks.learn_cancel)();
        });
    });
    // a slider dragged or several switches in a row: saved once, when it rests
    ui.on_edited(|| {
        SAVE_TIMER.with(|t| t.start(slint::TimerMode::SingleShot, SAVE_AFTER, || {
            with(save);
        }));
    });
    // runs inside the setters of other callbacks: once, after them
    ui.on_pill_look(|| {
        if PREVIEW_DUE.replace(true) {
            return;
        }
        slint::Timer::single_shot(std::time::Duration::ZERO, || {
            PREVIEW_DUE.set(false);
            with(|o| {
                if o.ui.get_page() == 4 && o.ui.get_overlay() {
                    o.previewing = true;
                    (o.hooks.preview)(Some(read(&o.ui, &o.form)));
                } else if o.previewing {
                    o.previewing = false;
                    (o.hooks.preview)(None);
                }
            });
        });
    });
    ui.on_update_check(|| {
        with(|o| (o.hooks.update_check)());
    });
    ui.on_update_notes(|| {
        with(|o| (o.hooks.update_notes)());
    });
    ui.on_update_apply(|| {
        with(|o| (o.hooks.update_apply)());
    });
    ui.on_open_site(|| {
        with(|o| (o.hooks.open_site)());
    });
    ui.on_open_dictations(|| {
        with(|o| (o.hooks.open_dictations)());
    });
    ui.on_record_toggle(|| {
        with(|o| (o.hooks.record_toggle)());
    });
    ui.on_record_show(|key| {
        with(|o| (o.hooks.record_open)(key.into()));
    });
    let on_record = |f: fn(&Hooks) -> &dyn Fn(String)| {
        move || {
            with(|o| {
                if let Some(k) = o.record.clone().filter(|_| o.ui.get_record_open()) {
                    f(&o.hooks)(k);
                }
            });
        }
    };
    ui.on_record_copy(on_record(|h| &h.record_copy));
    ui.on_model_download(|id| {
        with(|o| (o.hooks.model_download)(id.into()));
    });
    ui.on_model_cancel(|id| {
        with(|o| (o.hooks.model_cancel)(id.into()));
    });
    ui.on_open_link(|url| {
        if url.starts_with("https://") {
            with(|o| (o.hooks.open_link)(url.into()));
        }
    });
    ui.on_model_delete(|id| {
        with(|o| {
            o.ui.set_confirm_model_delete(false);
            (o.hooks.model_delete)(id.into());
        });
    });
    ui.on_record_save(|key, format| {
        with(|o| (o.hooks.record_save)(key.into(), format.max(0) as usize));
    });
    ui.on_record_delete(|key| {
        with(|o| {
            o.ui.set_confirm_delete(false);
            (o.hooks.record_delete)(key.into());
        });
    });
    ui.on_record_delete_audio(|key| {
        with(|o| {
            o.ui.set_confirm_audio(false);
            (o.hooks.record_delete_audio)(key.into());
        });
    });
    ui.on_record_stop(|key| {
        with(|o| (o.hooks.record_stop)(key.into()));
    });
    ui.on_record_retry(|key, voices| {
        with(|o| (o.hooks.record_retry)(key.into(), voices.max(0) as u32));
    });
    ui.on_record_choose(|key, new| {
        with(|o| (o.hooks.record_choose)(key.into(), if new { Choice::New } else { Choice::Old }));
    });
    ui.on_record_choose_picked(|key| {
        with(|o| (o.hooks.record_choose)(key.into(), Choice::Some(o.picks.list())));
    });
    ui.on_compare_filter(|| {
        with(|o| show_compare(o, true));
    });
    ui.on_compare_pick_line(|line, old| {
        with(|o| {
            if let Some(l) = o.compare.as_ref().and_then(|c| c.lines.get(line as usize)) {
                o.picks.line(line as usize, l, old);
            }
            show_compare(o, true);
        });
    });
    ui.on_compare_pick_part(|line, part| {
        with(|o| {
            if let Ok(n) = part.parse() {
                o.picks.correction(line as usize, n);
            }
            show_compare(o, true);
        });
    });
    ui.on_record_import(|| {
        let Some(file) = open_dialog(texts::tr("Імпортувати розмову"), texts::tr("Аудіо та відео"), IMPORT_TYPES) else { return };
        with(|o| (o.hooks.record_import)(file));
    });
    ui.on_record_rename(|speaker, name| {
        with(|o| {
            let Some(record) = o.record.clone().filter(|_| o.ui.get_record_open()) else { return };
            let name = name.trim().to_string();
            if o.speakers.iter().all(|s| s.key != speaker || s.name == name.as_str()) {
                return;
            }
            // the usual name is the program's to give back
            if !name.is_empty() {
                name_speaker(o, &speaker, &name);
            }
            (o.hooks.record_rename)(record, speaker.into(), name);
        });
    });
    ui.on_record_retitle(|name| {
        with(|o| {
            let Some(record) = o.record.clone().filter(|_| o.ui.get_record_open()) else { return };
            let name = name.trim().to_string();
            if o.ui.get_record_title() == name.as_str() {
                return;
            }
            if !name.is_empty() {
                o.ui.set_record_title(name.as_str().into());
            }
            (o.hooks.record_retitle)(record, name);
        });
    });
    ui.on_records_search(|q| {
        with(|o| (o.hooks.record_search)(q.trim().to_string()));
    });
    people::connect(&ui);
    agents::connect(&ui);
    let dictations = dictations::State::default();
    dictations::connect(&ui, &dictations);
    swaps::connect(&ui);
    unsure::connect(&ui);
    summary::connect(&ui);
    summary_rules::connect(&ui);
    summary_server::connect(&ui);
    data_folder::connect(&ui);
    ui.on_summary_model_chosen(|id| {
        with(|o| (o.hooks.summary_model)(id.into()));
    });
    ui.on_summary_file_asked(|| {
        let Some(file) = open_dialog(texts::tr("Модель для підсумків"), texts::tr("Моделі GGUF"), "*.gguf") else { return };
        with(|o| (o.hooks.summary_file)(file));
    });
    ui.on_record_note_seen(|key| {
        with(|o| (o.hooks.record_note_seen)(key.into()));
    });
    ui.on_records_model_chosen(|id| {
        with(|o| (o.hooks.records_model)(id.into()));
    });
    ui.on_record_title_back(|key| {
        with(|o| (o.hooks.record_title_back)(key.into()));
    });
    ui.on_playback_toggle(|| ask_playback(PlaybackAction::Toggle));
    ui.on_playback_seek(|s| ask_playback(PlaybackAction::Seek(s)));
    ui.on_playback_skip(|s| ask_playback(PlaybackAction::Skip(s)));
    ui.on_playback_from_line(|s| ask_playback(PlaybackAction::FromLine(s)));
    ui.on_playback_speed_selected(|i| ask_playback(PlaybackAction::Speed(i.max(0) as usize)));
    ui.on_playback_leave(|key| {
        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
            with(|o| (o.hooks.record_playback)(key.into(), PlaybackAction::Leave));
        });
    });
    let (speakers, lines) = (Rc::new(VecModel::default()), Rc::new(VecModel::default()));
    ui.set_record_speakers(ModelRc::from(speakers.clone()));
    ui.set_record_lines(ModelRc::from(lines.clone()));
    let l: Rc<VecModel<RecordLine>> = lines.clone();
    // asked while the window is drawn, so it reads the lines only
    ui.on_playback_line_at(move |at| track::line_at(l.iter(), at));
    let l = lines.clone();
    let w = ui.as_weak();
    ui.on_playback_step(move |by| {
        if let Some(ui) = w.upgrade()
            && let Some(at) = track::step(l.iter(), ui.get_playback_position(), by)
        {
            ask_playback(PlaybackAction::Seek(at));
        }
    });
    ui.window().on_close_requested(|| {
        close();
        slint::CloseRequestResponse::HideWindow
    });
    if let Some(p) = hooks.place.as_deref().and_then(Place::load).map(Place::fitted) {
        let w = ui.window();
        w.set_position(slint::PhysicalPosition::new(p.x, p.y));
        w.set_size(slint::LogicalSize::new(p.width, p.height));
        w.set_maximized(p.maximized);
    }
    ui.show().map_err(|e| texts::trf("Налаштування: {}", &[&e]))?;
    when_made(&ui);
    let compare_rows: Rc<VecModel<CompareRow>> = Default::default();
    ui.set_compare_rows(compare_rows.clone().into());
    OPEN.with(|o| *o.borrow_mut() = Some(Open { ui, form, hooks, previewing: false, record: None, compare: None, picks: Default::default(), compare_rows, speakers, lines, rows: vec![], found: None, people: Default::default(), agents: Default::default(), dictations, swaps: Default::default(), unsure: Default::default(), summary: Default::default(), summary_rules: Default::default(), server_asked: String::new(), data: Default::default() }));
    people(Contacts::default());
    // a new window has no search: one typed in a window closed since no longer holds
    with(|o| (o.hooks.record_search)(String::new()));
    if learn_now && let Some(w) = with(|o| o.ui.as_weak()) && let Some(ui) = w.upgrade() {
        ui.invoke_learn();
    }
    Ok(())
}

/// A speaker's new name at once on their chip and in the text.
fn name_speaker(o: &Open, key: &str, name: &str) {
    for i in 0..o.speakers.row_count() {
        if let Some(s) = o.speakers.row_data(i).filter(|s| s.key == key) {
            o.speakers.set_row_data(i, RecordSpeaker { name: name.into(), ..s });
        }
    }
    for i in 0..o.lines.row_count() {
        if let Some(l) = o.lines.row_data(i).filter(|l| l.speaker == key) {
            o.lines.set_row_data(i, RecordLine { who: name.into(), ..l });
        }
    }
}

fn ask_playback(action: PlaybackAction) {
    with(|o| {
        if o.ui.get_playback_visible() && let Some(key) = &o.record {
            (o.hooks.record_playback)(key.clone(), action);
        }
    });
}

pub fn record_playback(view: PlaybackView) {
    with(|o| {
        if o.record.as_deref() == Some(&view.key) {
            o.ui.set_playback_position(view.position);
            o.ui.set_playback_playing(view.playing);
            o.ui.set_playback_rate(view.speed);
            o.ui.set_playback_error(view.error.into());
        }
    });
}

/// The window's own texts in the program's language (`texts::current`).
fn select_language() {
    // the window's texts are bundled into it: there is always a language to select
    let _ = slint::select_bundled_translation(texts::slint_code(texts::current()));
}

/// The program's language changed: the window's texts follow; the lists the program made are taken from `f`, made
/// again in the new language (the choices in the window stay).
pub fn language_changed(f: Form) {
    select_language();
    with(|o| {
        o.ui.set_langs(strings(&f.langs));
        o.ui.set_devices(strings(&f.devices));
        o.ui.set_threads_list(strings(&f.threads_list));
        o.ui.set_speeds(strings(&f.speeds));
        o.ui.set_click_list(strings(&f.click_list));
        o.ui.set_text_starts(strings(&f.text_starts));
        o.ui.set_text_ends(strings(&f.text_ends));
        o.ui.set_emoji_places(strings(&f.emoji_places));
        o.ui.set_music_list(strings(&f.music_list));
        o.ui.set_shortest_list(strings(&f.shortest_list));
        people::language_changed(o);
        o.form.langs = f.langs;
        o.form.devices = f.devices;
        o.form.threads_list = f.threads_list;
        o.form.speeds = f.speeds;
        o.form.click_list = f.click_list;
        o.form.text_starts = f.text_starts;
        o.form.text_ends = f.text_ends;
        o.form.emoji_places = f.emoji_places;
        o.form.music_list = f.music_list;
        o.form.shortest_list = f.shortest_list;
    });
}

/// Whether the window is open.
/// This copy's version and where its updates stand, in the open window (Про програму, and the bar at the bottom once a
/// new version is ready); call it again after `open`.
pub fn update_state(version: &str, u: &Update) {
    with(|o| {
        let (kind, v) = u.kind();
        o.ui.set_app_version(version.into());
        o.ui.set_update_kind(kind);
        o.ui.set_update_version(v.into());
    });
}

/// Whether it starts with Windows, when Windows did not take what was asked.
pub fn autostart(on: bool) {
    with(|o| {
        o.ui.set_autostart(on);
        o.form.autostart = on;
    });
}

/// Emoji switched on or off from the menu or the pill.
pub fn emoji(on: bool) {
    with(|o| {
        o.ui.set_emoji(on);
        o.form.emoji = on;
    });
}

/// Remembering dictations switched on or off from the menu or the pill.
pub fn remember(on: bool) {
    with(|o| {
        o.ui.set_remember(on);
        o.form.remember = on;
    });
}

pub fn is_open() -> bool {
    OPEN.with(|o| o.borrow().is_some())
}

/// While learning: a press that can't be taken, and why; the presses start over.
pub fn learn_text(text: &str) {
    with(|o| {
        o.ui.set_learn_text(text.into());
        o.ui.set_learn_key("".into());
        o.ui.set_presses(0);
    });
}

/// While learning: `label` was pressed, `presses` times in a row (the key goes down, a dot lights).
pub fn learn_press(label: &str, presses: usize) {
    with(|o| {
        o.ui.set_learn_key(label.into());
        o.ui.set_presses(presses as i32);
        o.ui.set_learn_text(texts::tr("Крок 2 з 2: натисніть ту саму кнопку ще раз, щоб підтвердити.").into());
        o.ui.set_key_down(true);
    });
    slint::Timer::single_shot(std::time::Duration::from_millis(140), || {
        with(|o| o.ui.set_key_down(false));
    });
}

/// Learning ended: `Some((trigger, label))` is the new button, saved at once; `None`: nothing chosen.
pub fn learned(button: Option<(String, String)>) {
    with(|o| {
        o.ui.set_learning(false);
        if let Some((t, label)) = button {
            o.ui.set_presses(2);
            o.form.trigger = t;
            o.ui.set_trigger_label(label.into());
            save(o);
        }
    });
}

/// The records list and the recording phase.
pub fn records(rows: &[Row], phase: RecordPhase) {
    with(|o| {
        o.rows = rows.to_vec();
        show_rows(o);
        people::show_records_of(o);
        agents::show(o);
        o.ui.set_record_phase(match phase {
            RecordPhase::Idle => 0,
            RecordPhase::Recording => 1,
            RecordPhase::Processing => 2,
        });
    });
}

/// The records the search found, by key, in any order (None: no search, the whole list).
pub fn records_found(keys: Option<Vec<String>>) {
    with(|o| {
        o.found = keys.map(|k| k.into_iter().collect());
        show_rows(o);
    });
}

fn show_rows(o: &Open) {
    let model: Vec<RecordRow> = o
        .rows
        .iter()
        .filter(|r| o.found.as_ref().is_none_or(|f| f.contains(&r.key)) && o.people.shows(r))
        .map(|r| RecordRow {
            key: r.key.as_str().into(),
            when: r.when.as_str().into(),
            title: r.title.as_str().into(),
            meta: r.meta.as_str().into(),
            state: match r.state {
                RowState::Done => 0,
                RowState::Recording => 1,
                RowState::Processing => 2,
                RowState::Failed => 3,
                RowState::Stopped => 4,
                RowState::Waiting => 5,
            },
            retry: r.retry,
            percent: r.percent.map_or(-1, i32::from),
            people: o.people.names(r).into(),
            tags: o.people.tags(&r.categories),
        })
        .collect();
    o.ui.set_records_hidden((o.rows.len() - model.len()) as i32);
    o.ui.set_records(ModelRc::new(VecModel::from(model)));
}

/// The card of the record in its pass (None: no pass runs); its row in the list shows the same percent.
pub fn pass_card(card: Option<PassCard>) {
    with(|o| {
        let c = card.unwrap_or_default();
        o.ui.set_pass_key(c.key.as_str().into());
        o.ui.set_pass_title(c.title.as_str().into());
        o.ui.set_pass_percent(i32::from(c.percent));
        o.ui.set_pass_left(c.left.as_str().into());
        o.ui.set_pass_waiting(c.waiting as i32);
        for r in o.rows.iter_mut().filter(|r| r.key == c.key) {
            r.percent = Some(c.percent);
        }
        let rows = o.ui.get_records();
        for i in 0..rows.row_count() {
            if let Some(mut r) = rows.row_data(i)
                && r.key == c.key.as_str()
                && r.percent != i32::from(c.percent)
            {
                r.percent = i32::from(c.percent);
                rows.set_row_data(i, r);
            }
        }
    });
}

/// «Сервер для підсумків» among the models.
const SERVER_ROW: &str = "server";

/// Моделі as they are now, and the room the downloaded ones take («677 МБ»).
pub fn models(list: &[ModelInfo], total: &str, summary_model: &str) {
    with(|o| {
        o.ui.set_summary_model(summary_model.into());
        o.ui.set_summary_model_first(list.iter().find(|m| m.summaries).map(|m| m.id.as_str().into()).unwrap_or_default());
        let emoji = list.iter().find(|m| m.emoji);
        o.ui.set_emoji_model(emoji.map(|m| m.id.as_str().into()).unwrap_or_default());
        o.ui.set_emoji_ready(emoji.is_some_and(|m| m.state == ModelState::Ready));
        let rows: Vec<ModelRow> = list
            .iter()
            .map(|m| ModelRow {
                id: m.id.as_str().into(),
                name: m.name.as_str().into(),
                about: m.about.as_str().into(),
                languages: m.languages.as_str().into(),
                size: m.size.as_str().into(),
                memory: m.memory.as_str().into(),
                license: m.license.as_str().into(),
                license_url: m.license_url.as_str().into(),
                credits: strings(&m.credits),
                state: match m.state {
                    ModelState::BuiltIn => 0,
                    ModelState::Missing => 1,
                    ModelState::Downloading => 2,
                    ModelState::Ready => 3,
                    ModelState::Broken => 4,
                },
                percent: m.percent,
                problem: m.problem.as_str().into(),
                in_use: m.in_use,
                records: m.records,
                summaries: m.summaries,
                own: m.own.is_some(),
                file: m.own.as_deref().unwrap_or_default().into(),
            })
            .collect();
        // the open model stays open
        let open: SharedString = o.ui.get_model_open();
        if open != SERVER_ROW && rows.iter().all(|r| r.id != open) {
            o.ui.set_model_open(rows.first().map(|r| r.id.clone()).unwrap_or_default());
        }
        o.ui.set_models(ModelRc::new(VecModel::from(rows)));
        o.ui.set_models_total(total.into());
    });
}

fn show_compare(o: &Open, keep: bool) {
    if let Some(c) = &o.compare {
        update(&o.compare_rows, compare::rows(&c.lines, &o.picks, o.ui.get_compare_only()), keep);
        let n = o.picks.count(&c.lines);
        o.ui.set_compare_picked(n.label().into());
        o.ui.set_compare_mixed(n.mixed());
        o.ui.set_compare_all_old(n.all_old());
    }
}

/// Opens (or refreshes) a record's page; `None`: back to the list. Refreshing the open record keeps the scroll
/// position (or keeps following the end of the text when it was there), a name being typed and the delete question.
pub fn record_page(view: Option<RecordView>) {
    let jump = with(|o| match view {
        Some(v) => {
            let same = o.record.as_deref() == Some(v.key.as_str()) && o.ui.get_record_open();
            let follow = same && o.ui.get_record_at_bottom();
            if !same {
                o.ui.set_confirm_delete(false);
                o.ui.set_confirm_audio(false);
                o.ui.set_confirm_retry(false);
                o.ui.set_details_open(false);
                o.ui.set_record_editing("".into());
                o.ui.set_record_done(false);
                o.ui.set_record_scroll(0.0);
                o.ui.set_playback_position(0.0);
                o.ui.set_playback_playing(false);
                o.ui.set_playback_rate(0);
                o.ui.set_playback_error("".into());
                summary::leave(o);
            }
            o.ui.set_record_title(v.title.as_str().into());
            o.ui.set_record_title_by_agent(v.title_by_agent);
            o.ui.set_record_meta(v.meta.as_str().into());
            o.ui.set_record_from(v.from.as_str().into());
            o.ui.set_record_note(v.note.as_str().into());
            o.ui.set_record_note_news(v.note_news);
            o.ui.set_record_busy(v.busy);
            o.ui.set_record_stoppable(v.stoppable);
            o.ui.set_record_can_retry(v.retry);
            o.ui.set_record_has_audio(v.audio);
            o.ui.set_playback_duration(v.playback_duration);
            o.ui.set_record_imported(v.imported);
            o.ui.set_record_voices(v.voices as i32);
            if !same {
                o.ui.set_compare_only(true);
            }
            // the rows of a comparison just answered stay while it fades
            if v.compare.is_some() && (!same || o.compare != v.compare) {
                // a name changed elsewhere leaves the picks as they are
                let keep = same && compare::same_parts(o.compare.as_ref(), v.compare.as_ref());
                if !keep {
                    o.picks = Default::default();
                }
                o.compare.clone_from(&v.compare);
                let c = v.compare.as_ref();
                o.ui.set_compare_how(c.map_or("", |c| &c.how).into());
                o.ui.set_compare_counts(c.map_or("", |c| &c.counts).into());
                show_compare(o, keep);
            }
            o.ui.set_comparing(v.compare.is_some());
            let details: Vec<RecordDetail> = v.details.iter().map(|(l, d)| RecordDetail { label: l.as_str().into(), value: d.as_str().into() }).collect();
            o.ui.set_record_details(ModelRc::new(VecModel::from(details)));
            if !v.audio {
                o.ui.set_confirm_audio(false); // the audio is gone already
            }
            if !v.retry {
                o.ui.set_confirm_retry(false);
            }
            // opened by a row's «process again»: its question shows at once
            if o.ui.get_retry_pending() == v.key.as_str() {
                o.ui.set_retry_pending("".into());
                if v.retry {
                    o.ui.invoke_record_ask_retry();
                }
            }
            let speakers = v.speakers.iter().map(|s| RecordSpeaker {
                key: s.key.as_str().into(),
                name: s.name.as_str().into(),
                color: s.color,
                person: s.person.unwrap_or(0) as i32,
                named: s.named,
            });
            update(&o.speakers, speakers.collect(), same);
            let lines = v.lines.iter().map(|l| RecordLine {
                time: l.time.as_str().into(),
                start: l.start,
                end: l.end,
                who: l.who.as_str().into(),
                color: l.color,
                text: l.text.as_str().into(),
                speaker: l.speaker.as_str().into(),
                hit: l.hit,
                words: unsure::pieces(&l.text, &l.words),
            });
            let lines: Vec<_> = lines.collect();
            o.ui.set_playback_parts(ModelRc::new(VecModel::from(track::parts(&lines, v.playback_duration))));
            update(&o.lines, lines, same);
            unsure::record(o, &v, same);
            // another record or another search: back to its first match; the same one refreshed keeps the match shown
            let hits: Vec<i32> = v.lines.iter().enumerate().filter(|(_, l)| l.hit).map(|(i, _)| i as i32).collect();
            let new_search = !same || o.ui.get_record_found() != v.found.as_str();
            let at = if new_search { 0 } else { o.ui.get_record_hit_at().clamp(0, (hits.len() as i32 - 1).max(0)) };
            let jump = new_search && !hits.is_empty();
            o.ui.set_record_found(v.found.as_str().into());
            o.ui.set_record_hits(ModelRc::new(VecModel::from(hits)));
            o.ui.set_record_hit_at(at);
            if jump {
                o.ui.global::<Summary>().set_open(false); // the match is in the text
            }
            if same && o.ui.get_record_editing() != "title" && !o.speakers.iter().any(|s| s.key == o.ui.get_record_editing()) {
                o.ui.set_record_editing("".into());
            }
            o.ui.set_record_key(v.key.as_str().into());
            let v_key = v.key;
            o.record = Some(v_key.clone());
            o.ui.set_record_open(true);
            if o.ui.get_coming() == v_key.as_str() {
                // here too: on Записи already, the page does not change
                o.ui.set_coming("".into());
                o.ui.set_page(0);
            }
            people::record(o, &v.categories, v.own_categories);
            o.ui.set_record_growing(follow && !jump);
            jump
        }
        None => {
            o.ui.set_record_open(false);
            o.ui.set_confirm_delete(false);
            o.ui.set_confirm_retry(false);
            o.ui.set_retry_pending("".into());
            o.ui.set_record_editing("".into());
            o.ui.set_record_done(false);
            o.record = None;
            // the one asked for from another page is there no more: the list without it
            if !o.ui.get_coming().is_empty() {
                o.ui.set_coming("".into());
                o.ui.set_page(0);
            }
            false
        }
    });
    if jump.unwrap_or_default() {
        // once the new lines are laid out
        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
            with(|o| o.ui.invoke_record_show_hit());
        });
    }
}

/// A model made equal to `rows`; `keep`: rows that did not change stay as they are (in place, nothing redrawn).
fn update<T: Clone + PartialEq + 'static>(model: &VecModel<T>, rows: Vec<T>, keep: bool) {
    if !keep {
        model.set_vec(rows);
        return;
    }
    let mut rows = rows.into_iter();
    for i in 0..model.row_count() {
        match rows.next() {
            Some(r) => {
                if model.row_data(i).as_ref() != Some(&r) {
                    model.set_row_data(i, r);
                }
            }
            None => {
                while model.row_count() > i {
                    model.remove(model.row_count() - 1);
                }
                return;
            }
        }
    }
    model.extend(rows);
}

/// After Копіювати: `ok` shows «Скопійовано» for a moment (a failure is the program's to report).
pub fn record_copied(ok: bool) {
    if ok {
        record_done(1);
    }
}

/// After a record was saved: «Збережено у файл» for a moment (on its page).
pub fn record_saved() {
    record_done(2);
}

/// The format «Зберегти» uses from now on (the last one a record was saved in).
pub fn record_format(i: usize) {
    with(|o| {
        o.ui.set_record_format(i as i32);
        show_formats(&o.ui, &o.form, i);
    });
}

fn record_done(kind: i32) {
    with(|o| {
        o.ui.set_record_done_kind(kind);
        o.ui.set_record_done(true);
    });
    DONE_TIMER.with(|t| {
        t.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(1600), || {
            with(|o| o.ui.set_record_done(false));
        })
    });
}

/// Brings the open window to the Записи section (the tray's «Відкрити Movo», a click on «Запис готовий»).
pub fn show_records() {
    with(|o| {
        o.ui.set_records_settings(false);
        o.ui.set_page(0);
    });
}

/// Brings the open window to the Люди section.
pub fn show_people() {
    with(|o| o.ui.set_page(8));
}

/// Brings the open window to the Агенти section.
pub fn show_agents() {
    with(|o| o.ui.set_page(9));
}

/// Brings the open window to the Заміни section.
pub fn show_swaps() {
    with(|o| o.ui.set_page(10));
}

/// Brings the open window to the settings; a section of them already shown stays.
pub fn show_settings() {
    with(|o| {
        if o.ui.get_page() == 0 {
            o.ui.set_page(BUTTON_PAGE);
        }
    });
}

/// Brings the open window to the Система section.
pub fn show_system() {
    with(|o| o.ui.set_page(5));
}

/// Brings the open window to the Про програму section, which says how the look for updates goes.
pub fn show_about() {
    with(|o| o.ui.set_page(6));
}

/// The record whose page is open now.
pub fn shown_record() -> Option<String> {
    with(|o| o.record.clone().filter(|_| o.ui.get_record_open())).flatten()
}

/// Saving a record: the file the person chose (None: cancelled), owned by the window when it is open. `types`:
/// (extension, name) of each file type offered, the first one chosen at the start. Runs a modal dialog on the UI
/// thread.
pub fn save_dialog(name: &str, types: &[(String, String)]) -> Option<std::path::PathBuf> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{FileSaveDialog, IFileSaveDialog, SIGDN_FILESYSPATH};
    use windows::core::{HSTRING, PCWSTR};
    let owner = owner();
    let (first, _) = types.first()?;
    // the strings live until the dialog is gone
    let names: Vec<(HSTRING, HSTRING)> = types.iter().map(|(e, n)| (HSTRING::from(n.as_str()), HSTRING::from(format!("*.{e}")))).collect();
    let filters: Vec<COMDLG_FILTERSPEC> =
        names.iter().map(|(n, s)| COMDLG_FILTERSPEC { pszName: PCWSTR(n.as_ptr()), pszSpec: PCWSTR(s.as_ptr()) }).collect();
    let ext = HSTRING::from(first.as_str());
    // SAFETY: COM calls on this thread with values that outlive them; the returned string is freed once.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED); // already initialised by the window: fine
        let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetFileTypes(&filters).ok()?;
        d.SetFileTypeIndex(1).ok()?;
        d.SetDefaultExtension(&ext).ok()?;
        d.SetFileName(&HSTRING::from(name)).ok()?;
        d.Show(owner).ok()?;
        let item = d.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        path.map(std::path::PathBuf::from)
    }
}

/// The open window's own handle, to own a dialog.
fn owner() -> Option<windows::Win32::Foundation::HWND> {
    with(|o| handle(&o.ui)).flatten()
}

fn handle(ui: &SettingsWindow) -> Option<windows::Win32::Foundation::HWND> {
    ui.window()
        .with_winit_window(|ww: &winit::window::Window| {
            use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            match ww.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(h)) => Some(windows::Win32::Foundation::HWND(h.hwnd.get() as *mut _)),
                _ => None,
            }
        })
        .flatten()
}

/// The audio and video files an import offers first (any other file can be chosen too).
pub const IMPORT_TYPES: &str = "*.mp3;*.m4a;*.aac;*.wav;*.flac;*.wma;*.ogg;*.oga;*.opus;*.mp4;*.m4v;*.mov;*.wmv;*.webm;*.mkv;*.3gp;*.amr";

/// The file the person chose, of `types` first (None: cancelled). Runs a modal dialog on the UI
/// thread, owned by the window.
fn open_dialog(title: &str, kind: &str, types: &str) -> Option<std::path::PathBuf> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{FileOpenDialog, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, IFileOpenDialog, SIGDN_FILESYSPATH};
    use windows::core::{HSTRING, PCWSTR};
    let owner = owner();
    // the strings live until the dialog is gone
    let names = [
        (HSTRING::from(kind), HSTRING::from(types)),
        (HSTRING::from(texts::tr("Усі файли")), HSTRING::from("*.*")),
    ];
    let filters: Vec<COMDLG_FILTERSPEC> =
        names.iter().map(|(n, s)| COMDLG_FILTERSPEC { pszName: PCWSTR(n.as_ptr()), pszSpec: PCWSTR(s.as_ptr()) }).collect();
    // SAFETY: COM calls on this thread with values that outlive them; the returned string is freed once.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED); // already initialised by the window: fine
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetFileTypes(&filters).ok()?;
        d.SetFileTypeIndex(1).ok()?;
        d.SetTitle(&HSTRING::from(title)).ok()?;
        let opts = d.GetOptions().ok()?;
        d.SetOptions(opts | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM).ok()?;
        d.Show(owner).ok()?;
        let item = d.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        path.map(std::path::PathBuf::from)
    }
}

/// The folder the person chose (None: cancelled). A modal dialog on the UI thread, owned by the window.
fn open_folder(title: &str) -> Option<std::path::PathBuf> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
    use windows::Win32::UI::Shell::{FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};
    use windows::core::HSTRING;
    let owner = owner();
    // SAFETY: COM calls on this thread with values that outlive them; the returned string is freed once.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetTitle(&HSTRING::from(title)).ok()?;
        let opts = d.GetOptions().ok()?;
        d.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        d.Show(owner).ok()?;
        let item = d.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        path.map(std::path::PathBuf::from)
    }
}

/// Closes the window without saving; stops learning if it runs.
pub fn close() {
    let open = OPEN.with(|o| o.borrow_mut().take());
    if let Some(mut o) = open {
        swaps::flush(&o);
        if SAVE_TIMER.with(slint::Timer::running) {
            save(&mut o);
        }
        if let Some(key) = &o.record {
            (o.hooks.record_playback)(key.clone(), PlaybackAction::Leave);
        }
        if o.ui.get_learning() {
            (o.hooks.learn_cancel)();
        }
        if o.previewing {
            (o.hooks.preview)(None);
        }
        if let Some(f) = &o.hooks.place
            && let Some(p) = handle(&o.ui).and_then(Place::of)
        {
            let _ = p.save(f); // not remembered: it opens where it did the last time
        }
        let _ = o.ui.hide();
        // dropped after the event that closed it has finished
        slint::Timer::single_shot(std::time::Duration::ZERO, move || drop(o));
    }
}

fn with<R>(f: impl FnOnce(&mut Open) -> R) -> Option<R> {
    OPEN.with(|o| o.borrow_mut().as_mut().map(f))
}

fn strings(v: &[String]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(v.iter().map(SharedString::from).collect::<Vec<_>>()))
}

/// What a record can be saved as, for the menu beside «Зберегти»; the one used now is marked.
fn show_formats(ui: &SettingsWindow, f: &Form, now: usize) {
    let entry = |(i, (_, name)): (usize, &(String, String))| MenuEntry { id: i.to_string().into(), text: name.as_str().into(), chosen: i == now, ..Default::default() };
    ui.set_record_formats(ModelRc::new(f.record_formats.iter().enumerate().map(entry).collect::<VecModel<_>>()));
}

fn fill(ui: &SettingsWindow, f: &Form) {
    ui.set_trigger_label(f.trigger_label.as_str().into());
    ui.set_esc_cancels(f.esc_cancels);
    ui.set_keep_dictations(f.keep_dictations);
    ui.set_click_list(strings(&f.click_list));
    ui.set_click(f.click as i32);
    ui.set_shortest_list(strings(&f.shortest_list));
    ui.set_shortest(f.shortest as i32);
    ui.set_langs(strings(&f.langs));
    ui.set_lang(f.lang as i32);
    ui.set_trailing_space(f.trailing_space);
    ui.set_fit_text(f.fit_text);
    ui.set_text_starts(strings(&f.text_starts));
    ui.set_text_start(f.text_start as i32);
    ui.set_text_ends(strings(&f.text_ends));
    ui.set_text_end(f.text_end as i32);
    ui.set_paragraphs(f.paragraphs);
    ui.set_emoji(f.emoji);
    ui.set_emoji_places(strings(&f.emoji_places));
    ui.set_emoji_place(f.emoji_place as i32);
    ui.set_remember(f.remember);
    ui.set_music_list(strings(&f.music_list));
    ui.set_music(f.music as i32);
    ui.set_auto_gain(f.auto_gain);
    ui.set_devices(strings(&f.devices));
    ui.set_device(f.device as i32);
    ui.set_mic_only(f.mic_only);
    ui.set_beep(f.beep);
    ui.set_overlay(f.overlay);
    ui.set_position(f.position as i32);
    ui.set_theme(f.theme as i32);
    ui.set_size(f.size as i32);
    ui.set_margin(f.margin as i32);
    ui.set_side_margin(f.side_margin as i32);
    ui.set_transparency(f.transparency as i32);
    ui.set_autostart(f.autostart);
    ui.set_ui_lang(f.ui_lang as i32);
    ui.set_look(f.look as i32);
    ui.set_records_offer(f.records_offer);
    ui.set_records_speakers(f.records_speakers);
    ui.set_records_drop_echo(f.records_drop_echo);
    ui.set_records_keep_audio(f.records_keep_audio);
    ui.set_records_live_text(f.records_live_text);
    show_formats(ui, f, f.record_format);
    ui.set_record_format_exts(strings(&f.record_formats.iter().map(|(e, _)| e.clone()).collect::<Vec<_>>()));
    ui.set_record_format(f.record_format as i32);
    ui.set_records_delete_on_uninstall(f.records_delete_on_uninstall);
    ui.set_records_model(f.records_model.as_str().into());
    ui.set_records_langs(strings(&f.records_langs));
    ui.set_records_lang(f.records_lang as i32);
    ui.set_threads_list(strings(&f.threads_list));
    ui.set_threads(f.threads as i32);
    ui.set_speeds(strings(&f.speeds));
    ui.set_speed(f.speed as i32);
    ui.set_check_updates(f.check_updates);
    ui.set_auto_update(f.auto_update);
    let (sw, sh) = screen(f);
    ui.set_screen_w(sw);
    ui.set_screen_h(sh);
}

fn read(ui: &SettingsWindow, f: &Form) -> Form {
    Form {
        trigger: f.trigger.clone(),
        trigger_label: ui.get_trigger_label().into(),
        esc_cancels: ui.get_esc_cancels(),
        keep_dictations: ui.get_keep_dictations(),
        click_list: f.click_list.clone(),
        click: ui.get_click().max(0) as usize,
        shortest_list: f.shortest_list.clone(),
        shortest: ui.get_shortest().max(0) as usize,
        langs: f.langs.clone(),
        lang: ui.get_lang().max(0) as usize,
        trailing_space: ui.get_trailing_space(),
        fit_text: ui.get_fit_text(),
        text_starts: f.text_starts.clone(),
        text_start: ui.get_text_start().max(0) as usize,
        text_ends: f.text_ends.clone(),
        text_end: ui.get_text_end().max(0) as usize,
        paragraphs: ui.get_paragraphs(),
        emoji: ui.get_emoji(),
        emoji_places: f.emoji_places.clone(),
        emoji_place: ui.get_emoji_place().max(0) as usize,
        remember: ui.get_remember(),
        music_list: f.music_list.clone(),
        music: ui.get_music().max(0) as usize,
        auto_gain: ui.get_auto_gain(),
        devices: f.devices.clone(),
        device: ui.get_device().max(0) as usize,
        mic_only: ui.get_mic_only(),
        beep: ui.get_beep(),
        overlay: ui.get_overlay(),
        position: ui.get_position().max(0) as usize,
        theme: ui.get_theme().max(0) as usize,
        size: ui.get_size().max(0) as usize,
        margin: ui.get_margin().max(0) as usize,
        side_margin: ui.get_side_margin().max(0) as usize,
        transparency: ui.get_transparency().max(0) as usize,
        autostart: ui.get_autostart(),
        ui_lang: ui.get_ui_lang().max(0) as usize,
        look: ui.get_look().max(0) as usize,
        records_offer: ui.get_records_offer(),
        records_speakers: ui.get_records_speakers(),
        records_drop_echo: ui.get_records_drop_echo(),
        records_keep_audio: ui.get_records_keep_audio(),
        records_live_text: ui.get_records_live_text(),
        record_formats: f.record_formats.clone(),
        record_format: ui.get_record_format().max(0) as usize,
        records_delete_on_uninstall: ui.get_records_delete_on_uninstall(),
        records_model: ui.get_records_model().into(),
        records_langs: f.records_langs.clone(),
        records_lang: ui.get_records_lang().max(0) as usize,
        threads_list: f.threads_list.clone(),
        threads: ui.get_threads().max(0) as usize,
        speeds: f.speeds.clone(),
        speed: ui.get_speed().max(0) as usize,
        check_updates: ui.get_check_updates(),
        auto_update: ui.get_auto_update(),
        screen_w: f.screen_w,
        screen_h: f.screen_h,
    }
}

fn screen(f: &Form) -> (f32, f32) {
    if f.screen_w > 0.0 && f.screen_h > 0.0 { (f.screen_w, f.screen_h) } else { (1920.0, 1040.0) }
}


/// The window as drawn now (RGBA, physical pixels), for checks.
pub fn snapshot() -> Option<(u32, u32, Vec<u8>)> {
    OPEN.with(|o| {
        let o = o.borrow();
        let buf = o.as_ref()?.ui.window().take_snapshot().ok()?;
        Some((buf.width(), buf.height(), buf.as_bytes().to_vec()))
    })
}

/// For checks: the window's own handle to drive it like a person would.
pub fn with_window<R>(f: impl FnOnce(&SettingsWindow) -> R) -> Option<R> {
    // not borrowed while `f` runs: it may set off the window's own callbacks
    let ui = OPEN.with(|o| o.borrow().as_ref().map(|o| o.ui.as_weak()))?.upgrade()?;
    Some(f(&ui))
}

#[cfg(test)]
mod tests {
    /// Lines of a window's source that make a row which hides text or settings behind an arrow or «Додатково».
    fn fold_outs(slint: &str) -> Vec<&str> {
        let arrow = |l: &str| l.contains("commands:") && l.contains("? \"M ") && l.contains(": \"M ");
        let words = ["Додатково", "Докладніше", "Детальніше", "Показати більше", "Показати ще", "▸", "▾", "▶", "▼"];
        slint.lines().filter(|l| arrow(l) || (l.contains('"') && words.iter().any(|w| l.contains(w)))).map(str::trim).collect()
    }

    #[test]
    fn nothing_is_folded_away() {
        assert_eq!(fold_outs("commands: root.open ? \"M 2 4 L 6 8\" : \"M 4 2 L 8 6\";").len(), 1);
        assert_eq!(fold_outs("text: @tr(\"Додатково\");").len(), 1);
        let mut seen = 0;
        for krate in ["settings-window", "pill"] {
            let ui = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(krate).join("ui");
            for f in std::fs::read_dir(ui).unwrap().map(|f| f.unwrap().path()).filter(|f| f.extension().is_some_and(|e| e == "slint")) {
                let found = std::fs::read_to_string(&f).unwrap();
                assert_eq!(fold_outs(&found), Vec::<&str>::new(), "{}: show it, or drop it", f.display());
                seen += 1;
            }
        }
        assert!(seen > 5);
    }
}
