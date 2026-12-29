//! Shows the settings window with sample values.
//!
//! cargo run --release -p settings-window --example show                 the window to click through
//! cargo run --release -p settings-window --example show -- --check <folder>
//!   goes through every section, learning and the saving by itself, reports PASS / FAIL lines and saves each state as
//!   <name>.rgba (8-byte header: width, height as u32 LE; then RGBA rows) for tools/rgba_to_png.py.
//! cargo run --release -p settings-window --example show -- --record <folder>
//!   plays a tour for the promo video with pointer events sent into the window, starting from neutral values (no
//!   button chosen yet). --tour settings (default): learn a button, move and resize the pill, Save; --tour records:
//!   three finished records, open the newest, rename a speaker. For the updates video: --tour text (switch on «Підлаштовувати
//!   текст під поле»), retry (a record processed again with two voices besides the user's), update (the bar of a ready
//!   version, Що нового), whatsnew (the «Що нового» window before updating 1.2.4 → 1.2.6, from the changelog; its
//!   frames are that window's). Each frame at 30 fps
//!   is saved as <folder>/NNNN.rgba (same format as --check), and the pointer track as <folder>/cursor.json; then
//!   <folder>/done is written. tools/window_record.py drives it. MOVO_TOUR_DEBUG=1 prints each frame that fell more than
//!   50 ms behind the 30 fps clock.
//! cargo run --release -p settings-window --example show -- --screen <folder>
//!   for screenshots from the screen (tools/screen_shots.py): the window on screen at 200,150 and active; shows each
//!   README state in turn, writes <folder>/<name>.ready and waits for <folder>/<name>.done; then exits.
//! cargo run --release -p settings-window --example show -- --keys
//!   real clicks, then real keys: see examples/show/after_click.rs
//! cargo run --release -p settings-window --example show -- --pages <folder>
//! cargo run --release -p settings-window --example show -- --moves <folder>
//!   every page and every state of a record's page at three widths: see examples/show/pages.rs
//! --lang en   the window in English (pictures named <name>-en)
//! --look brand   the window in the brand's look (without this: as Windows)
//! --theme light|dark   the window in that theme (as Windows has it without this)
#![windows_subsystem = "console"]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use texts::swap::{Replacements, Swap};
use settings_window::{DataAction, DataFolder, DataState, DataView, Dictations, Swaps, Unsure, Summary, SummaryAction, SummaryChange, SummaryLine, SummaryPart, SummaryPoint, SummaryRule, OWN_TAB, ServerAction, ServerBusy, ServerQuestion, ServerView, SummaryRules, SummaryRulesView, SummaryServer, SummaryState, SummaryView, Agents, AgentsAction, AgentsView, Allowed, Contact, Contacts, Form, Hooks, People, PeopleAction};

use slint::platform::Key;
use slint::{ComponentHandle, Model};
use slint::winit_030::WinitWindowAccessor;

#[path = "show/after_click.rs"]
mod after_click;
#[path = "show/pages.rs"]
mod pages;
#[path = "show/moves.rs"]
mod moves;

/// The messages Windows sends when its accent colour or a setting changes, and what the window shows after them.
mod accent {
    use slint::ComponentHandle;
    use slint::private_unstable_api::ensure_context;
    use slint::winit_030::WinitWindowAccessor;
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmGetWindowAttribute, DwmSetWindowAttribute};
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_DWMCOLORIZATIONCOLORCHANGED, WM_SETTINGCHANGE};

    pub fn now() -> u32 {
        ensure_context().unwrap().accent_color().as_argb_encoded()
    }

    pub fn tell(argb: u32) {
        if let Some(w) = window() {
            // SAFETY: the open window of this thread.
            unsafe { SendMessageW(w, WM_DWMCOLORIZATIONCOLORCHANGED, Some(WPARAM(argb as usize)), Some(LPARAM(0))) };
        }
    }

    pub fn window() -> Option<HWND> {
        match settings_window::with_window(|ui| ui.window().with_winit_window(|w: &slint::winit_030::winit::window::Window| w.window_handle().map(|h| h.as_raw()))) {
            Some(Some(Ok(RawWindowHandle::Win32(h)))) => Some(HWND(h.hwnd.get() as *mut _)),
            _ => None,
        }
    }

    /// Whether the title bar is dark.
    pub fn dark_frame() -> Option<bool> {
        let mut on = windows::core::BOOL::default();
        // SAFETY: the open window of this thread, and a value of the size told.
        unsafe { DwmGetWindowAttribute(window()?, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw mut on).cast(), size_of_val(&on) as u32) }.ok()?;
        Some(on.as_bool())
    }

    /// The title bar given the other theme past the window, as winit does when a setting of Windows changes, and the
    /// message about that change.
    pub fn frame_changed_past_the_window() {
        if let (Some(w), Some(dark)) = (window(), dark_frame()) {
            let on = windows::core::BOOL::from(!dark);
            // SAFETY: the open window of this thread, and a value of the size told.
            unsafe {
                let _ = DwmSetWindowAttribute(w, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const on).cast(), size_of_val(&on) as u32);
                SendMessageW(w, WM_SETTINGCHANGE, None, None);
            }
        }
    }

    /// Clearly orange points of the window.
    pub fn orange() -> usize {
        let px = settings_window::snapshot().map(|s| s.2).unwrap_or_default();
        px.as_chunks::<4>().0.iter().filter(|p| p[0] > p[1].saturating_add(40) && p[1] > p[2].saturating_add(40)).count()
    }
}

/// The README states one by one, each held until the screenshot tool says it is taken.
fn screen_states(dir: std::path::PathBuf, suffix: &'static str) {
    use settings_window::with_window as w;
    const SMALL: (f32, f32) = (960.0, 600.0);
    // from 1440 wide the pages lay out side by side; with its frame it fits a 1920 × 1080 screen above the taskbar
    const WIDE: (f32, f32) = (1440.0, 800.0);
    // (name, page, listening for a new button, window)
    const STATES: [(&str, i32, bool, (f32, f32)); 8] = [
        ("records", 0, false, WIDE),
        ("button", 1, false, SMALL),
        ("text", 2, false, SMALL),
        ("microphone", 3, false, SMALL),
        ("pill", 4, false, (1440.0, 640.0)),
        ("system", 5, false, SMALL),
        ("button-learning", 1, true, SMALL),
        ("summary", 0, false, WIDE),
    ];
    let at = Rc::new(RefCell::new((0usize, false)));
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(100), move || {
        let (i, waiting) = *at.borrow();
        let Some(&(name, page, learning, (width, height))) = STATES.get(i) else {
            let _ = slint::quit_event_loop();
            return;
        };
        let file = |ext: &str| dir.join(format!("{name}{suffix}.{ext}"));
        if !waiting {
            size(width, height);
            if page == 0 {
                show_records_with(2);
                show_talk();
            }
            if page == 0 {
                settings_window::summary(summary_view(SummaryState::Ready { outdated: false, same: false }, 7));
                w(|ui| ui.global::<Summary>().set_open(name == "summary"));
            }
            if name == "text" {
                show_models(None);
            }
            settings_window::summary_server(cloud_server());
            w(|ui| ui.set_page(page));
            if learning {
                w(|ui| ui.invoke_learn());
                settings_window::learn_press("Миша X1", 1);
            }
            // a moment for the window to draw the new state
            let (ready, drawn) = (file("ready"), file("rgba"));
            slint::Timer::single_shot(Duration::from_millis(900), move || {
                if let Some((w, h, px)) = settings_window::snapshot() {
                    let _ = std::fs::write(drawn, [&w.to_le_bytes()[..], &h.to_le_bytes()[..], &px[..]].concat());
                }
                let _ = std::fs::write(ready, b"");
            });
            *at.borrow_mut() = (i, true);
        } else if file("done").exists() {
            *at.borrow_mut() = (i + 1, false);
        }
    });
    slint::run_event_loop_until_quit().unwrap();
}

fn sample() -> Form {
    let cap = |s: &str| s.chars().take(1).flat_map(char::to_uppercase).chain(s.chars().skip(1)).collect::<String>();
    let (uk, en) = (texts::tr("українська"), texts::tr("англійська"));
    // seconds as the program labels them: «0,3 с», «0.3 s»
    let secs = |n: &str| texts::trf("{} с", &[&if texts::current() == texts::Lang::Uk { n.replace('.', ",") } else { n.into() }]);
    Form {
        trigger: "mouse:x2".into(),
        trigger_label: texts::tr("Бокова кнопка миші X2 (Вперед)").into(),
        esc_cancels: true,
        keep_dictations: false,
        click_list: ["0.2", "0.3", "0.5", "0.8"].map(secs).to_vec(),
        click: 1,
        shortest_list: ["0.1", "0.3", "0.5", "1.0"].map(secs).to_vec(),
        shortest: 1,
        langs: vec![cap(uk), cap(en), cap(&texts::trf("{} й {}", &[&uk, &en]))],
        lang: 0,
        trailing_space: true,
        fit_text: true,
        text_starts: ["Як розпізнано", "Автоматично", "Велика", "Маленька"].map(|v| texts::tr(v).to_string()).to_vec(),
        text_start: 0,
        text_ends: ["Як розпізнано", "Автоматично", "Крапка", "Без крапки"].map(|v| texts::tr(v).to_string()).to_vec(),
        text_end: 0,
        paragraphs: false,
        emoji: true,
        emoji_places: ["Після речень", "У кінці"].map(|v| texts::tr(v).to_string()).to_vec(),
        emoji_place: 0,
        remember: true,
        music_list: ["Не чіпати", "Робити тихішою", "Ставити на паузу"].map(|v| texts::tr(v).to_string()).to_vec(),
        music: 2,
        auto_gain: true,
        devices: vec!["Як у Windows".into(), "Гарнітура (USB)".into()],
        device: 0,
        mic_only: true,
        beep: false,
        overlay: true,
        position: 4,
        theme: 0,
        size: 100,
        margin: 140,
        side_margin: 30,
        transparency: 50,
        autostart: true,
        screen_w: 1920.0,
        screen_h: 1040.0,
        look: LOOK.get(),
        ui_lang: 0,
        records_offer: true,
        records_speakers: true,
        records_drop_echo: true,
        records_keep_audio: false,
        records_live_text: false,
        record_formats: vec![("md".into(), "Markdown (.md)".into()), ("txt".into(), "Текст (.txt)".into())],
        record_format: 0,
        records_delete_on_uninstall: false,
        records_model: "tinyasr".into(),
        records_langs: vec![texts::tr("Як для диктування").into(), cap(uk), cap(en)],
        records_lang: 0,
        threads_list: ["Авто", "1", "2", "3", "4", "5", "6", "7", "8"].map(String::from).to_vec(),
        threads: 4,
        speeds: ["Швидше", "Звичайно", "Точніше"].map(String::from).to_vec(),
        speed: 1,
        check_updates: true,
        auto_update: true,
    }
}

fn record_hooks(asked: Rc<RefCell<Vec<String>>>) -> Hooks {
    let (r1, r2, r3, r4, r5, r6) = (asked.clone(), asked.clone(), asked.clone(), asked.clone(), asked.clone(), asked.clone());
    let (r7, r8, r9, u1, u2, u3) = (asked.clone(), asked.clone(), asked.clone(), asked.clone(), asked.clone(), asked.clone());
    let (sum, playback, choose, people, form) = (asked.clone(), asked.clone(), asked.clone(), asked.clone(), asked.clone());
    let (server, rule, writer, dat, dictation) = (asked.clone(), asked.clone(), asked.clone(), asked.clone(), asked.clone());
    let (words, swaps, agents, back, seen, chosen) = (asked.clone(), asked.clone(), asked.clone(), asked.clone(), asked.clone(), asked.clone());
    let (m1, m2, m3, m4, t1, s1) = (asked.clone(), asked.clone(), asked.clone(), asked.clone(), asked.clone(), asked);
    Hooks {
        place: None,
        save: Box::new(move |f| {
            LOOK_SAVED.set(Some(f.look));
            form.borrow_mut().push(format!("form audio {} speakers {}", f.records_keep_audio, f.records_speakers));
        }),
        update_check: Box::new(move || u1.borrow_mut().push("update check".into())),
        update_notes: Box::new(move || u2.borrow_mut().push("update notes".into())),
        update_apply: Box::new(move || u3.borrow_mut().push("update apply".into())),
        record_toggle: Box::new(move || r1.borrow_mut().push("toggle".into())),
        record_open: Box::new(move |k| {
            r2.borrow_mut().push(format!("open {k}"));
            // the program answers later, never inside the call
            // (for the card of a processing its step does)
            if k != PASSING {
                slint::Timer::single_shot(Duration::ZERO, move || settings_window::record_page(Some(settings_window::RecordView { key: k, ..record_view(4) })));
            }
        }),
        record_copy: Box::new(move |k| r3.borrow_mut().push(format!("copy {k}"))),
        record_playback: Box::new(move |key, action| {
            if !matches!(action, settings_window::PlaybackAction::Leave) {
                playback.borrow_mut().push(format!("playback {key} {action:?}"));
            }
        }),
        record_save: Box::new(move |k, f| r4.borrow_mut().push(format!("save {k} {f}"))),
        record_delete: Box::new(move |k| r5.borrow_mut().push(format!("delete {k}"))),
        record_rename: Box::new(move |k, s, n| r6.borrow_mut().push(format!("rename {k} {s} [{n}]"))),
        record_retitle: Box::new(move |k, n| t1.borrow_mut().push(format!("retitle {k} [{n}]"))),
        agents: Box::new(move |a| agents.borrow_mut().push(format!("agents {a:?}"))),
        dictation_copy: Box::new(move |id| dictation.borrow_mut().push(format!("copy dictation {id}"))),
        record_words: Box::new(move |k, a| words.borrow_mut().push(format!("words {k} {a:?}"))),
        replacements: Box::new(move |r| swaps.borrow_mut().push(format!("replacements {r:?}"))),
        record_note_seen: Box::new(move |k| seen.borrow_mut().push(format!("note seen {k}"))),
        records_model: Box::new(move |id| chosen.borrow_mut().push(format!("records model {id}"))),
        record_title_back: Box::new(move |k| back.borrow_mut().push(format!("title back {k}"))),
        people: Box::new(move |a| people.borrow_mut().push(format!("people {a:?}"))),
        record_search: Box::new(move |q| s1.borrow_mut().push(format!("search [{q}]"))),
        record_stop: Box::new(move |k| r7.borrow_mut().push(format!("stop {k}"))),
        record_retry: Box::new(move |k, n| r8.borrow_mut().push(format!("retry {k} {n}"))),
        record_choose: Box::new(move |k, what| choose.borrow_mut().push(format!("choose {k} {what:?}"))),
        summary: Box::new(move |k, a| sum.borrow_mut().push(format!("summary {k} {a:?}"))),
        summary_rule: Box::new(move |r| rule.borrow_mut().push(format!("rule {r:?}"))),
        summary_model: Box::new(move |id| writer.borrow_mut().push(format!("summary model {id}"))),
        summary_server: Box::new(move |a| server.borrow_mut().push(format!("server {a:?}"))),
        data: Box::new(move |a| dat.borrow_mut().push(format!("data {a:?}"))),
        record_delete_audio: Box::new(move |k| r9.borrow_mut().push(format!("delete audio {k}"))),
        model_download: Box::new(move |id| m1.borrow_mut().push(format!("download {id}"))),
        model_cancel: Box::new(move |id| m2.borrow_mut().push(format!("cancel {id}"))),
        model_delete: Box::new(move |id| m3.borrow_mut().push(format!("delete model {id}"))),
        open_link: Box::new(move |url| m4.borrow_mut().push(format!("link {url}"))),
        ..quiet_hooks()
    }
}

fn quiet_hooks() -> Hooks {
    Hooks {
        place: None,
        save: Box::new(|_| {}),
        learn: Box::new(|| {}),
        learn_cancel: Box::new(|| {}),
        preview: Box::new(|_| {}),
        record_toggle: Box::new(|| {}),
        record_open: Box::new(|_| {}),
        record_playback: Box::new(|_, _| {}),
        record_copy: Box::new(|_| {}),
        record_save: Box::new(|_, _| {}),
        record_delete: Box::new(|_| {}),
        record_rename: Box::new(|_, _, _| {}),
        record_retitle: Box::new(|_, _| {}),
        people: Box::new(|_| {}),
        agents: Box::new(|_| {}),
        dictation_copy: Box::new(|_| {}),
        replacements: Box::new(|_| {}),
        record_words: Box::new(|_, _| {}),
        record_title_back: Box::new(|_| {}),
        record_note_seen: Box::new(|_| {}),
        records_model: Box::new(|_| {}),
        record_search: Box::new(|_| {}),
        record_stop: Box::new(|_| {}),
        record_retry: Box::new(|_, _| {}),
        record_import: Box::new(|_| {}),
        record_choose: Box::new(|_, _| {}),
        summary: Box::new(|_, _| {}),
        summary_rule: Box::new(|_| {}),
        summary_model: Box::new(|_| {}),
        summary_file: Box::new(|_| {}),
        summary_server: Box::new(|_| {}),
        record_delete_audio: Box::new(|_| {}),
        update_check: Box::new(|| {}),
        update_notes: Box::new(|| {}),
        update_apply: Box::new(|| {}),
        open_site: Box::new(|| {}),
        open_dictations: Box::new(|| {}),
        data: Box::new(|_| {}),
        model_download: Box::new(|_| {}),
        model_cancel: Box::new(|_| {}),
        model_delete: Box::new(|_| {}),
        open_link: Box::new(|_| {}),
    }
}

/// Моделі as the program shows them: the built-in one and Parakeet UK, not downloaded, downloading or ready.
fn show_models(percent: Option<f32>) {
    use settings_window::{ModelInfo, ModelState};
    use texts::tr;
    let en = texts::current() == texts::Lang::En;
    let mb = |n: u32| format!("{n} {}", if en { "MB" } else { "МБ" });
    let parakeet_state = match percent {
        None => ModelState::Missing,
        Some(p) if p < 100.0 => ModelState::Downloading,
        Some(_) => ModelState::Ready,
    };
    settings_window::models(
        &[
            ModelInfo {
                id: "tinyasr".into(),
                name: "tinyasr".into(),
                about: tr("Диктування й записи розмов").into(),
                languages: if en { "Ukrainian, English and Russian" } else { "Українська, англійська й російська" }.into(),
                size: mb(37),
                memory: texts::trf("{} МБ, для записів від {} МБ", &[&100, &400]),
                license: "GPL-3.0".into(),
                license_url: "https://github.com/dkaraush/tinyasr/blob/main/LICENSE".into(),
                credits: vec![if en { "Author: dkaraush" } else { "Автор: dkaraush" }.into()],
                state: ModelState::BuiltIn,
                percent: 0.0,
                problem: String::new(),
                in_use: false,
                records: true,
                summaries: false,
                emoji: false,
                own: None,
            },
            ModelInfo {
                id: "emotions-small".into(),
                name: "Multilingual Emotions Small".into(),
                about: tr("Емодзі в диктуванні").into(),
                languages: if en { "Ukrainian and English" } else { "Українська й англійська" }.into(),
                size: mb(289),
                memory: texts::trf("до {} МБ", &[&400]),
                license: "Apache 2.0".into(),
                license_url: "https://example.com".into(),
                credits: vec![format!("{}: Horizon Labs", tr("Автор"))],
                state: if percent.is_some_and(|p| p < 100.0) { ModelState::Missing } else { ModelState::Ready },
                percent: 0.0,
                problem: String::new(),
                in_use: false,
                records: false,
                summaries: false,
                emoji: true,
                own: None,
            },
            ModelInfo {
                id: "parakeet-uk".into(),
                name: "Parakeet UK".into(),
                about: tr("Текст записів розмов").into(),
                languages: if en { "Ukrainian" } else { "Українська" }.into(),
                size: mb(640),
                memory: texts::trf("{}–{} ГБ", &[&1, &2]),
                license: "CC BY 4.0".into(),
                license_url: "https://creativecommons.org/licenses/by/4.0/".into(),
                credits: vec![
                    format!("{}: NVIDIA", tr("Базова модель")),
                    format!("{}: ihnatov-yuri", tr("Українська версія")),
                    format!("{}: byte24", tr("Стиснена збірка")),
                    tr("Модель змінено: її стиснено, щоб вона працювала на звичайному комп'ютері.").into(),
                    tr("Збірку зробив не автор моделі.").into(),
                ],
                state: parakeet_state,
                percent: percent.unwrap_or(0.0),
                problem: String::new(),
                in_use: false,
                records: true,
                summaries: false,
                emoji: false,
                own: None,
            },
        ],
        &mb(if percent == Some(100.0) { 677 } else { 37 }),
        "",
    );
}

/// The two that write summaries, both ready; the first is used.
fn language_models() {
    use settings_window::{ModelInfo, ModelState};
    use texts::tr;
    let one = |id: &str, name: &str, own: Option<&str>| ModelInfo {
        id: id.into(),
        name: name.into(),
        about: tr("Підсумки записів розмов. Працює на відеокарті").into(),
        languages: tr("Багато мов, зокрема українська й англійська").into(),
        size: "2,6".into(),
        memory: texts::trf("{} ГБ відеопам’яті", &[&3]),
        license: "Apache 2.0".into(),
        license_url: "https://example.com".into(),
        credits: vec!["llama.cpp".into()],
        state: ModelState::Ready,
        percent: 100.0,
        problem: String::new(),
        in_use: false,
        records: false,
        summaries: true,
        emoji: false,
        own: own.map(str::to_string),
    };
    settings_window::models(&[one("qwen3.5-4b", "Qwen3.5 4B", None), one("gguf", tr("Свій файл моделі"), Some(r"D:\Моделі\my-model-Q4_K_M.gguf"))], "5,2", "qwen3.5-4b");
}

const OPENED: &str = "2026-12-05_16-30-00";

/// Agents with something open, by each kind of rule.
fn agents_on() -> AgentsView {
    AgentsView {
        on: true,
        categories: vec![(1, Allowed::Name), (2, Allowed::Read)],
        people: vec![(5, Allowed::Read)],
        limits: vec![(3, Allowed::Nothing), (2, Allowed::Read)],
        open: vec![(OPENED.into(), Allowed::Name), ("2026-12-05_10-00-00".into(), Allowed::Read)],
        can_connect: true,
    }
}

/// The sections checked at both sizes.
const SECTIONS: [i32; 11] = [0, 8, 9, 1, 2, 10, 3, 4, 5, 7, 6];

/// Where «Збірку» of the sixth line of `record_view`, scrolled to its end, is in a window 960 × 600.
/// The corrected word of `unsure_view`, and a place in the first line beside it.
const MARK_AT: (f32, f32) = (675.0, 177.0);
const BESIDE_MARK: (f32, f32) = (720.0, 177.0);
const WORD_AT: (f32, f32) = (780.0, 263.0);

/// The rows of «Заміни»: the variants and the right word.
fn swap_rows() -> Vec<(Vec<String>, String)> {
    settings_window::with_window(|ui| ui.global::<Swaps>().get_rows().iter().map(|r| (r.heard.iter().map(Into::into).collect(), r.write.into())).collect()).unwrap_or_default()
}

/// The window's size in logical pixels, as the user would drag it.
fn size(width: f32, height: f32) {
    settings_window::with_window(|ui| ui.window().set_size(slint::LogicalSize::new(width, height)));
}

/// Sample records: one recording now, one processing, one done with its audio, one stopped and one failed (these three
/// can be processed again).
fn show_records() {
    show_records_with(32);
}

/// The same, the done one `minutes` long.
fn show_records_with(minutes: u32) {
    use settings_window::{RecordPhase, Row, RowState};
    use texts::{tr, trf};
    let row = |key: &str, when: String, title: &str, meta: String, state| Row { key: key.into(), when, title: title.into(), meta, state, retry: matches!(state, RowState::Done | RowState::Failed | RowState::Stopped), percent: None, people: vec![], categories: vec![] };
    let with = |r: Row, people: &[u32], categories: &[u32]| Row { people: people.into(), categories: categories.into(), ..r };
    // in the words the program writes them in the window's language (records::view)
    let (today, yesterday) = (|t: &str| trf("Сьогодні, {}", &[&t]), |t: &str| trf("Вчора, {}", &[&t]));
    let meta = |parts: &[String]| parts.join(" · ");
    let talk = tr("Розмова");
    settings_window::records(
        &[
            row("2026-12-06_14-05-00", today("14:05"), talk, trf("{} хв", &[&12]), RowState::Recording),
            row("2026-12-06_11-00-00", today("11:00"), "Zoom", meta(&[trf("{} хв", &[&48]), trf("{} учасники", &[&4])]), RowState::Processing),
            with(row(OPENED, yesterday("16:30"), "Teams", meta(&[trf("{} хв", &[&minutes]), trf("{} учасники", &[&3]), tr("є аудіо").to_string()]), RowState::Done), &[4, 6], &[1]),
            with(row("2026-12-05_10-00-00", yesterday("10:00"), "Telegram", String::new(), RowState::Stopped), &[5], &[2]),
            with(row("2026-12-04_09-00-00", format!("4 {}", tr("грудня")), talk, String::new(), RowState::Failed), &[7], &[1, 2]),
        ],
        RecordPhase::Recording,
    );
}

/// The first `points` lines of the open sample record's summary.
fn summary_view(state: SummaryState, points: usize) -> SummaryView {
    let en = texts::current() == texts::Lang::En;
    let point = |part: SummaryPart, at: usize, uk: &str, e: &str, who: &str, note: (&str, &str), line: usize| {
        let note = if en { note.1 } else { note.0 };
        SummaryLine::Point(SummaryPoint {
            part,
            at,
            text: if en { e } else { uk }.into(),
            note: note.into(),
            who: who.into(),
            due: note.split(" · ").nth(1).unwrap_or_default().into(),
            time: if line > 0 { format!("00:00:{:02}", 4 + line * 6) } else { String::new() },
            line: (line > 0).then_some(line),
        })
    };
    use SummaryPart::{About, Decisions, Tasks};
    let head = |uk: &str, e: &str| SummaryLine::Heading(if en { e } else { uk }.into());
    let lines = [
        head("Головне", "Main points"),
        point(About, 0, "Обговорили, що лишилося до випуску в четвер, і розподілили роботу.", "What is left before the release on Thursday, and who does it.", "", ("", ""), 0),
        head("Рішення", "Decisions"),
        point(Decisions, 0, "Випуск у четвер.", "The release is on Thursday.", "", ("", ""), 2),
        head("Завдання", "Tasks"),
        point(Tasks, 0, "Підготувати тексти сторінки завантаження.", "Write the texts of the download page.", "speaker:1", ("Сергій · до четверга", "James · before Thursday"), 3),
        point(Tasks, 1, "Зробити нові знімки екрана і надіслати їх Сергієві.", "Take new screenshots and send them to James.", "speaker:2", ("Олена · завтра зранку", "Emma · tomorrow morning"), 6),
    ];
    let kept = matches!(state, SummaryState::Ready { .. } | SummaryState::Choose);
    let speakers = [("speaker:1", "Сергій", "James"), ("speaker:2", "Олена", "Emma")].map(|(k, uk, e)| (k.to_string(), if en { e } else { uk }.to_string()));
    SummaryView { key: OPENED.into(), state, lines: lines.into_iter().take(points).collect(), kept, speakers: speakers.into(), changes: vec![], by: String::new() }
}

/// Made again: a point the same, one corrected by the user, one only new, one only old.
fn summary_choice() -> SummaryView {
    let en = texts::current() == texts::Lang::En;
    let t = |uk: &str, e: &str| if en { e } else { uk }.to_string();
    let side = |uk: &str, e: &str, nuk: &str, ne: &str| Some((t(uk, e), t(nuk, ne)));
    let changes = vec![
        SummaryChange { heading: Some(t("Рішення", "Decisions")), same: true, old: side("Випуск у четвер.", "The release is on Thursday.", "", ""), new: side("Випуск у четвер.", "The release is on Thursday.", "", ""), keeps_old: false },
        SummaryChange { heading: Some(t("Завдання", "Tasks")), same: false, old: side("Підготувати тексти сторінки завантаження й новин.", "Write the texts of the download and news pages.", "Сергій · до четверга", "James · before Thursday"), new: side("Підготувати тексти сторінки.", "Write the texts of the page.", "Сергій", "James"), keeps_old: true },
        SummaryChange { heading: None, same: false, old: None, new: side("Надіслати новини підписникам.", "Send the news to the subscribers.", "Олена", "Emma"), keeps_old: false },
        SummaryChange { heading: None, same: false, old: side("Зробити нові знімки екрана.", "Take new screenshots.", "Олена", "Emma"), new: None, keeps_old: false },
    ];
    SummaryView { changes, ..summary_view(SummaryState::Choose, 7) }
}

fn show_talk() {
    settings_window::record_page(Some(talk_view()));
    settings_window::record_playback(settings_window::PlaybackView { key: OPENED.into(), position: 24.0, playing: true, speed: 0, error: String::new() });
}

/// That record's page; its people are put into the window's list.
fn talk_view() -> settings_window::RecordView {
    use settings_window::{Speaker, TextLine};
    let en = texts::current() == texts::Lang::En;
    let names = if en { ["Me", "Emma", "James"] } else { ["Я", "Олена", "Сергій"] };
    let said: [(usize, &str); 15] = if en {
        [
            (0, "Hi everyone! Can you all hear me? Let's start with the release."),
            (1, "The build is done, and the installer was tested on two machines."),
            (0, "Great. What's left before Thursday?"),
            (2, "The download page texts. I'll take care of that."),
            (1, "And the screenshots: the old ones still show last month's menu."),
            (0, "Can you take new ones tomorrow?"),
            (1, "Yes, in the morning. I'll send them to James before lunch."),
            (2, "Then the page is ready by the evening."),
            (0, "What about the translation? Has anyone read the English texts?"),
            (2, "Not yet. I'd like somebody else to look at them too."),
            (1, "Send them to me, I'll read them tonight."),
            (0, "Good. So on Wednesday we check everything once more."),
            (2, "At eleven, as usual?"),
            (0, "At eleven. I'll write down who does what and share it."),
            (1, "Thanks, talk to you tomorrow!"),
        ]
    } else {
        [
            (0, "Добрий день! Усі на зв'язку? Почнімо з релізу."),
            (1, "Збірку закінчили, інсталятор перевірили на двох машинах."),
            (0, "Чудово. Що лишилося до четверга?"),
            (2, "Тексти на сторінці завантаження. Я візьму це на себе."),
            (1, "І знімки екрана: на старих ще минуле меню."),
            (0, "Зможеш зробити нові завтра?"),
            (1, "Так, зранку. Надішлю Сергієві до обіду."),
            (2, "Тоді сторінка буде готова до вечора."),
            (0, "А що з перекладом? Англійські тексти хтось перечитав?"),
            (2, "Ще ні. Хотілося б, щоб на них глянув ще хтось."),
            (1, "Надішли мені, прочитаю сьогодні ввечері."),
            (0, "Добре. Тоді в середу ще раз усе перевіряємо."),
            (2, "Об одинадцятій, як завжди?"),
            (0, "Об одинадцятій. Я запишу, хто що робить, і поділюся."),
            (1, "Дякую, до завтра!"),
        ]
    };
    let person = |id, name: &str| Contact { id, name: name.into(), categories: vec![1] };
    settings_window::people(Contacts { categories: vec![(1, texts::tr("Робота").into()), (2, texts::tr("Дім").into())], people: vec![person(6, names[1]), person(4, names[2])] });
    const KEYS: [&str; 3] = ["me", "speaker:1", "speaker:2"];
    let lines = said
        .iter()
        .enumerate()
        .map(|(i, &(who, text))| {
            let s = 4 + i * 6;
            TextLine { time: format!("00:{:02}:{:02}", s / 60, s % 60), start: s as f32, end: (s + 5) as f32, who: names[who].into(), color: who as i32, text: text.into(), speaker: KEYS[who].into(), hit: false, words: vec![] }
        })
        .collect();
    let speakers = [None, Some(6), Some(4)].into_iter().enumerate().map(|(i, person)| Speaker { key: KEYS[i].into(), name: names[i].into(), color: i as i32, person, named: person.is_some() }).collect();
    settings_window::RecordView {
        speakers,
        lines,
        meta: format!("{} · {}", texts::trf("Вчора, {}", &[&"16:30"]), texts::trf("{} хв", &[&2])),
        playback_duration: 96.0,
        details: vec![(texts::tr("Обробка тривала").into(), texts::trf("{} с", &[&14])), (texts::tr("Модель").into(), "Parakeet".into()), (texts::tr("Голоси").into(), "3".into())],
        ..record_view(0)
    }
}

fn show_rows_of_unsure() {
    settings_window::replacements(Ok(Default::default()));
    settings_window::record_page(Some(unsure_view(false)));
}

/// The talk with words Movo is not sure of; `fixed`: after the first answer.
fn unsure_view(fixed: bool) -> settings_window::RecordView {
    use settings_window::{WordAsk, WordForm, WordMark};
    let mut v = talk_view();
    v.key = "unsure".into();
    let en = texts::current() == texts::Lang::En;
    let texts = if en {
        ["Look, the client wants a simple лендос, one page.", "Good. Do we put it on versell again?", "Yes, on the same site as the last time.", "If Lindows is simple, I'll be done by Friday."]
    } else {
        ["Дивись, клієнт хоче звичайний лендос, одна сторінка.", "Добре. Викладаємо знову на верцель?", "Так, на той самий сайт, що й минулого разу.", "Якщо Lindows простий, то до п'ятниці встигну."]
    };
    let second = if en { "versell" } else { "верцель" };
    let every = if en { "on" } else { "на" };
    for (l, t) in v.lines.iter_mut().zip(texts) {
        l.text = t.into();
    }
    let mut mark = |line: usize, heard: &str, key: &str, ask: Option<usize>| {
        let l = &mut v.lines[line];
        let i = l.text.find(heard).unwrap();
        let (mut range, mut group) = (i..i + heard.len(), ask);
        if fixed && ask == Some(0) {
            l.text.replace_range(range.clone(), "лендінг");
            (range, group) = (i..i + "лендінг".len(), None);
        }
        l.words.push(WordMark { range, key: key.into(), heard: heard.into(), at: l.start + 2.0, ask: group.map(|g| g - usize::from(fixed)) });
    };
    mark(0, "лендос", "a", Some(0));
    mark(1, second, "b", Some(1));
    mark(2, every, "d", Some(2));
    mark(3, "Lindows", "c", Some(0));
    let form = |heard: &str, keys: &[&str], everyday| WordForm { heard: heard.into(), keys: keys.iter().map(|k| k.to_string()).collect(), everyday };
    v.asks = vec![
        WordAsk { forms: vec![form("лендос", &["a"], false), form("lindos", &["e"], false), form("Lindows", &["c"], false)], at: 6.0, known: None, above: true },
        WordAsk { forms: vec![form(second, &["b"], false)], at: 12.0, known: Some("Vercel".into()), above: true },
        WordAsk { forms: vec![form(every, &["d"], true)], at: 18.0, known: None, above: false },
    ];
    if fixed {
        v.asks.remove(0);
    }
    v
}

/// The people of the sample records.
fn contacts() -> Contacts {
    let person = |id, name: &str, categories: &[u32]| Contact { id, name: name.into(), categories: categories.into() };
    Contacts {
        categories: vec![(1, texts::tr("Робота").into()), (2, texts::tr("Дім").into()), (3, "О’Ніл \"C:\\Нова\"".into())],
        people: vec![person(4, "Андрій", &[1]), person(5, "Мама", &[2]), person(6, "Олена", &[1]), person(7, "Сергій", &[1, 2, 3])],
    }
}

/// The records listed now, by key.
fn listed() -> Vec<String> {
    settings_window::with_window(|ui| ui.get_records().iter().map(|r| r.key.to_string()).collect()).unwrap_or_default()
}

fn changes(asked: &RefCell<Vec<String>>) -> Vec<String> {
    asked.borrow().iter().filter(|a| a.starts_with("people")).cloned().collect()
}

fn people_ask(a: PeopleAction) -> String {
    format!("people {a:?}")
}

const PASSING: &str = "2026-12-06_11-00-00";

/// The records with one in its pass, `percent` of it done, and one waiting after it.
fn show_queue(percent: u8) {
    use settings_window::{PassCard, RecordPhase, Row, RowState};
    use texts::{tr, trf};
    let row = |key: &str, when: String, title: &str, state, percent| Row { key: key.into(), when, title: title.into(), meta: String::new(), state, retry: false, percent, people: vec![], categories: vec![] };
    let today = |t: &str| trf("Сьогодні, {}", &[&t]);
    settings_window::records(
        &[
            row("2026-12-06_14-05-00", today("14:05"), tr("Розмова"), RowState::Recording, None),
            row(PASSING, today("11:00"), "Zoom", RowState::Processing, Some(42)),
            row("2026-12-06_10-00-00", today("10:00"), "Telegram", RowState::Waiting, None),
        ],
        RecordPhase::Recording,
    );
    settings_window::pass_card(Some(PassCard { key: PASSING.into(), title: "Zoom".into(), percent, left: trf("ще ≈ {} хв", &[&7]), waiting: 1 }));
}

/// The open record with its first `n` lines (a record still recording grows).
fn record_view(n: usize) -> settings_window::RecordView {
    use settings_window::{Speaker, TextLine};
    let who = |key: &str| match key {
        "me" => ("Я", 0),
        "speaker:1" => ("Мовець 1", 1),
        _ => ("Мовець 2", 2),
    };
    let said = [
        ("me", "Добрий день, усі на зв'язку? Тоді почнімо з релізу."),
        ("speaker:1", "Так, чути добре. Збірку вчора закінчили, інсталятор перевірили на двох машинах."),
        ("me", "Чудово. Що лишилося до четверга?"),
        ("speaker:2", "Тексти на сторінці завантаження і знімки екрана. Я візьму це на себе."),
    ];
    let lines = (0..n)
        .map(|i| {
            let (key, text) = said[i % said.len()];
            let (name, color) = who(key);
            let s = 4 + i * 7;
            TextLine { time: format!("00:{:02}:{:02}", s / 60, s % 60), start: s as f32, end: (s + 5) as f32, who: name.into(), color, text: text.into(), speaker: key.into(), hit: false, words: vec![] }
        })
        .collect();
    let speakers = ["me", "speaker:1", "speaker:2"].map(|k| Speaker { key: k.into(), name: who(k).0.into(), color: who(k).1, person: None, named: false });
    settings_window::RecordView {
        key: OPENED.into(),
        title: "Teams".into(),
        meta: format!("{} · {}", texts::trf("Вчора, {}", &[&"16:30"]), texts::trf("{} хв", &[&32])),
        from: String::new(),
        note: String::new(),
        note_news: false,
        busy: false,
        stoppable: false,
        // its audio is kept (the row says so)
        retry: true,
        audio: true,
        playback_duration: 0.0,
        imported: false,
        voices: 0,
        speakers: speakers.into(),
        found: String::new(),
        lines,
        details: vec![(texts::tr("Обробка тривала").into(), texts::trf("{} хв {} с", &[&3, &20])), (texts::tr("Модель").into(), "Parakeet".into()), (texts::tr("Голоси").into(), "3".into())],
        compare: None,
        asks: vec![],
        categories: vec![1],
        own_categories: false,
        title_by_agent: false,
    }
}

/// The open record with another pass's text waiting beside its own.
fn compare_view() -> settings_window::RecordView {
    use settings_window::Mark::{Added, Removed, Same};
    let line = |s: usize, who: &str, color, before: Option<&str>, parts: &[(settings_window::Mark, &str)]| settings_window::CompareLine {
        time: format!("00:{:02}:{:02}", s / 60, s % 60),
        start: s as f32,
        end: (s + 4) as f32,
        who: who.into(),
        color,
        before: before.map(|w| (w.into(), 1)),
        change: match parts {
            [(Added, _)] => settings_window::LineChange::Added,
            [(Removed, _)] => settings_window::LineChange::Removed,
            _ if before.is_some() || parts.iter().any(|p| p.0 != Same) => settings_window::LineChange::Edited,
            _ => settings_window::LineChange::Same,
        },
        parts: parts.iter().map(|(m, t)| (*m, t.to_string())).collect(),
    };
    let mut v = record_view(12);
    v.playback_duration = 120.0;
    v.compare = Some(settings_window::CompareView {
        how: format!("{}: tinyasr → Parakeet UK", texts::tr("Модель")),
        counts: [texts::trf("Виправлено: {}", &[&3]), texts::trf("інший мовець: {}", &[&1]), texts::trf("додано: {}", &[&1]), texts::trf("прибрано: {}", &[&1])].join(" · "),
        lines: vec![
            line(4, "Я", 0, None, &[(Same, "Добрий день, усі на зв'язку? Тоді почнімо з релізу.")]),
            line(11, "Мовець 1", 1, None, &[(Same, "Так, чути добре. Збірку вчора закінчили, інсталятор"), (Removed, "перевірив"), (Added, "перевірили"), (Same, "на двох"), (Removed, "машин."), (Added, "машинах.")]),
            line(14, "Я", 0, None, &[(Removed, "Збірку вчора закінчили, інсталятор.")]),
            line(18, "Я", 0, None, &[(Same, "Чудово. Що лишилося до четверга?")]),
            line(25, "Мовець 2", 2, Some("Мовець 1"), &[(Same, "Тексти на сторінці завантаження і знімки екрана. Я візьму це на себе.")]),
            line(33, "Мовець 1", 1, None, &[(Same, "Я допоможу зі знімками, у мене є чистий"), (Removed, "вікно."), (Added, "Windows у C:\\VM_1 *тут*.")]),
            line(38, "Я", 0, None, &[(Added, "Добре, домовились.")]),
            line(44, "Мовець 2", 2, None, &[(Same, "Ще питання щодо перекладу: англійські тексти хтось перечитає?")]),
            line(52, "Я", 0, None, &[(Same, "Надішліть мені, перечитаю сьогодні ввечері.")]),
            line(64, "Мовець 1", 1, None, &[(Same, "Стара версія пропонує"), (Removed, "нового разу"), (Added, "нову одразу"), (Same, "після запуску.")]),
        ],
    });
    v
}

/// The open record with `n` lines as a search for `query` (lower case, ' as the apostrophe) marks them.
fn found_view(n: usize, query: &str) -> settings_window::RecordView {
    let mut v = record_view(n);
    for l in &mut v.lines {
        l.hit = l.text.to_lowercase().replace(['’', 'ʼ'], "'").contains(query);
    }
    v.found = query.into();
    v
}

fn key(k: Key) -> String {
    slint::SharedString::from(k).into()
}

/// What renaming asked of the program.
fn retitles(asked: &RefCell<Vec<String>>) -> Vec<String> {
    asked.borrow().iter().filter(|a| a.starts_with("retitle")).cloned().collect()
}

/// Everything asked but the searches (a new window starts with one of its own).
fn deeds(asked: &RefCell<Vec<String>>) -> Vec<String> {
    asked.borrow().iter().filter(|a| !a.starts_with("search")).cloned().collect()
}

fn searches(asked: &RefCell<Vec<String>>) -> Vec<String> {
    asked.borrow().iter().filter(|a| a.starts_with("search")).cloned().collect()
}

fn renames(asked: &RefCell<Vec<String>>) -> Vec<String> {
    asked.borrow().iter().filter(|a| a.starts_with("rename")).cloned().collect()
}

thread_local! {
    /// the look the windows here open in (`--look`), and the one last saved
    static LOOK: std::cell::Cell<usize> = const { std::cell::Cell::new(settings_window::look::WINDOWS) };
    static LOOK_SAVED: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// Keys typed into the window's focused field, as a person would.
fn keys(texts: &[&str]) {
    use slint::platform::WindowEvent;
    settings_window::with_window(|ui| {
        for t in texts {
            ui.window().dispatch_event(WindowEvent::KeyPressed { text: (*t).into() });
            ui.window().dispatch_event(WindowEvent::KeyReleased { text: (*t).into() });
        }
    });
}

/// A place in a window 960 × 600 as each look has it.
fn spot(windows: (f32, f32), brand: (f32, f32)) -> (f32, f32) {
    if LOOK.get() == settings_window::look::BRAND { brand } else { windows }
}

/// A click at the place the look has.
fn click_in(windows: (f32, f32), brand: (f32, f32)) {
    let (x, y) = spot(windows, brand);
    click(x, y);
}

/// A click at a place of the window.
fn click(x: f32, y: f32) {
    use slint::platform::{PointerEventButton, WindowEvent};
    let (position, button) = (slint::LogicalPosition::new(x, y), PointerEventButton::Left);
    settings_window::with_window(|ui| {
        ui.window().dispatch_event(WindowEvent::PointerMoved { position });
        ui.window().dispatch_event(WindowEvent::PointerPressed { position, button });
        ui.window().dispatch_event(WindowEvent::PointerReleased { position, button });
    });
}

/// `text` pressed with `modifier` held.
fn chord(modifier: Key, text: &str) {
    use slint::platform::WindowEvent;
    let m = slint::SharedString::from(modifier);
    settings_window::with_window(|ui| {
        ui.window().dispatch_event(WindowEvent::KeyPressed { text: m.clone() });
        ui.window().dispatch_event(WindowEvent::KeyPressed { text: text.into() });
        ui.window().dispatch_event(WindowEvent::KeyReleased { text: text.into() });
        ui.window().dispatch_event(WindowEvent::KeyReleased { text: m });
    });
}

fn main() {
    let check: Option<std::path::PathBuf> = std::env::args().skip_while(|a| a != "--check").nth(1).map(Into::into);
    let record: Option<std::path::PathBuf> = std::env::args().skip_while(|a| a != "--record").nth(1).map(Into::into);
    let screen: Option<std::path::PathBuf> = std::env::args().skip_while(|a| a != "--screen").nth(1).map(Into::into);
    let tour_name: String = std::env::args().skip_while(|a| a != "--tour").nth(1).unwrap_or_else(|| "settings".into());
    let by_keys = std::env::args().any(|a| a == "--keys");
    let pages: Option<std::path::PathBuf> = std::env::args().skip_while(|a| a != "--pages").nth(1).map(Into::into);
    let moves: Option<std::path::PathBuf> = std::env::args().skip_while(|a| a != "--moves").nth(1).map(Into::into);
    let quiet = check.is_some() || record.is_some() || by_keys || pages.is_some() || moves.is_some();
    if quiet {
        // SAFETY: set before any other thread starts.
        unsafe { std::env::set_var("MOVO_QUIET_WINDOWS", "1") };
    }
    let on_screen = screen.is_some();
    if by_keys {
        after_click::own_clipboard();
    }
    let english = !by_keys && std::env::args().skip_while(|a| a != "--lang").nth(1).is_some_and(|l| l == "en");
    texts::set(if english { texts::Lang::En } else { texts::Lang::Uk });
    // the brand's look instead of the one as Windows
    let brand = std::env::args().skip_while(|a| a != "--look").nth(1).is_some_and(|l| l == "brand");
    let look = if brand { settings_window::look::BRAND } else { settings_window::look::WINDOWS };
    let light = std::env::args().skip_while(|a| a != "--theme").nth(1).map(|t| t == "light");
    let title = |_: bool| "Movo";
    let suffix = if english { "-en" } else { "" };
    // the check never takes the focus from whoever uses the computer: off screen, not activated
    slint::BackendSelector::new()
        .renderer_name("software".into())
        .with_winit_window_attributes_hook(move |a| {
            use slint::winit_030::winit::{dpi::PhysicalPosition, window::Theme};
            let a = a.with_theme(light.map(|l| if l { Theme::Light } else { Theme::Dark }));
            if quiet {
                a.with_active(false).with_position(PhysicalPosition::new(-32000, -32000))
            } else if on_screen {
                a.with_position(PhysicalPosition::new(200, 150))
            } else {
                a
            }
        })
        .select()
        .unwrap();
    settings_window::look::wear(look);
    LOOK.set(look);
    let saved: Rc<RefCell<Vec<Form>>> = Rc::default();
    let learns = Rc::new(RefCell::new((0, 0)));
    // what the pill preview was asked: Some(position) or None
    let previews: Rc<RefCell<Vec<Option<usize>>>> = Rc::default();
    let (s2, l2, l3, p2) = (saved.clone(), learns.clone(), learns.clone(), previews.clone());
    // what the Записи section asked of the program
    let asked: Rc<RefCell<Vec<String>>> = Rc::default();
    let first_run: Rc<RefCell<Vec<String>>> = Rc::default();
    let all_asked = first_run.clone();
    let interactive = !quiet && screen.is_none();
    // the tour starts as on a first run: no button chosen yet
    // (the later tours, for the updates video, start from a chosen button; «text» with the text not fitted yet)
    let form = match (record.is_some(), tour_name.as_str()) {
        (true, "settings" | "records") => Form { trigger: "".into(), trigger_label: "".into(), ..sample() },
        (true, "text") => Form { fit_text: false, ..sample() },
        _ => sample(),
    };
    settings_window::open(
        form,
        Hooks {
            save: Box::new(move |f| {
                println!("saved: {f:?}");
                s2.borrow_mut().push(f);
            }),
            learn: Box::new(move || {
                l2.borrow_mut().0 += 1;
                if interactive {
                    // a stand-in for the real listening: a button "pressed" after 2 s
                    slint::Timer::single_shot(Duration::from_millis(1200), || settings_window::learn_press("Миша X1", 1));
                    slint::Timer::single_shot(Duration::from_millis(2000), || settings_window::learn_press("Миша X1", 2));
                    slint::Timer::single_shot(Duration::from_millis(2400), || settings_window::learned(Some(("mouse:x1".into(), "Миша X1".into()))));
                }
            }),
            learn_cancel: Box::new(move || l3.borrow_mut().1 += 1),
            preview: Box::new(move |f| {
                if interactive {
                    println!("preview: {:?}", f.as_ref().map(|f| (f.position, f.margin, f.size, f.transparency, f.theme)));
                }
                p2.borrow_mut().push(f.map(|f| f.position));
            }),
            ..if tour_name == "records" {
                // the promo opens the newest record of its list
                Hooks { record_open: Box::new(|_| slint::Timer::single_shot(Duration::ZERO, || settings_window::record_page(Some(tour::newest_view())))), ..record_hooks(first_run) }
            } else {
                record_hooks(first_run)
            }
        },
        false,
    )
    .unwrap();
    if let Some(dir) = record {
        return tour::record(dir, &tour_name);
    }
    if let Some(dir) = screen {
        return screen_states(dir, suffix);
    }
    if let Some(dir) = pages {
        return pages::run(dir, suffix);
    }
    if let Some(dir) = moves {
        return moves::run(dir);
    }
    if by_keys {
        return after_click::run(all_asked);
    }
    let Some(dir) = check else {
        slint::run_event_loop_until_quit().unwrap();
        return;
    };
    let whatsnew = whatsnew_check::Check::new(dir.clone(), suffix);
    let fails = Rc::new(RefCell::new(Vec::<String>::new()));
    let shot = {
        let fails = fails.clone();
        move |name: &str| {
            // nothing cut on the right: every state saved is also checked for width
            if settings_window::with_window(|ui| ui.get_fits()) == Some(false) {
                println!("FAIL {name}: the content is larger than the window");
                fails.borrow_mut().push(format!("{name}: larger than the window"));
            }
            if let Some((w, h, px)) = settings_window::snapshot() {
                let mut b = w.to_le_bytes().to_vec();
                b.extend(h.to_le_bytes());
                b.extend(px);
                let _ = std::fs::write(dir.join(format!("{name}{suffix}.rgba")), b);
            }
        }
    };
    let ok = {
        let fails = fails.clone();
        move |good: bool, what: &str| {
            println!("{} {what}", if good { "PASS" } else { "FAIL" });
            if !good {
                fails.borrow_mut().push(what.into());
            }
        }
    };
    let step = Rc::new(RefCell::new(0));
    // ticks a step waited for its condition (at most 20, 6 s; then it goes on and its checks fail)
    let waited = std::cell::Cell::new(0);
    let scrolled = std::cell::Cell::new(0.0);
    let heard_at = |position| settings_window::PlaybackView { key: OPENED.into(), position, playing: true, speed: 1, error: String::new() };
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(450), move || {
        let i = *step.borrow();
        *step.borrow_mut() += 1;
        use settings_window::with_window as w;
        if i == 0 {
            // the Текст section's picture shows the fixed choices too; they have come by then
            w(|ui| ui.set_fit_text(false));
        }
        if i == 2 {
            w(|ui| ui.set_fit_text(true));
        }
        match i {
            0 => { w(|ui| ui.set_page(1)); }
            // the picture before the next section: that one shows at once
            1..=5 => {
                shot(["button", "text", "microphone", "pill", "system"][i as usize - 1]);
                if i < 5 {
                    w(|ui| ui.set_page(i + 1));
                }
            }
            6 => {
                ok(*previews.borrow() == [Some(4), None], "the Пігулка section shows the pill, leaving it hides it");
                w(|ui| ui.set_page(1));
                ok(saved.borrow().is_empty(), "looking through the sections saves nothing");
                w(|ui| ui.invoke_learn());
                settings_window::learn_press("Миша X1", 1);
            }
            7 => {
                // Windows says its accent colour changed: told to this window alone, with no setting touched
                let ok = ok.clone();
                let was = accent::now();
                let before = accent::orange();
                accent::tell(0x00FF_8C00);
                slint::Timer::single_shot(Duration::from_millis(150), move || {
                    if brand {
                        ok(accent::orange() == before, "the brand's look keeps its own accent");
                    } else {
                        ok(before == 0 && accent::orange() > 50, "the open window takes the new accent colour of Windows");
                    }
                    accent::tell(was);
                });
            }
            8 => {
                shot("button-learning");
                ok(learns.borrow().0 == 1, "Змінити… asks the program to listen");
                ok(w(|ui| ui.get_learn_key() == "Миша X1" && ui.get_presses() == 1) == Some(true), "the key shows the pressed button and one dot");
                settings_window::learned(Some(("mouse:x1".into(), "Миша X1".into())));
            }
            9 => {
                ok(w(|ui| ui.get_trigger_label() == "Миша X1" && !ui.get_learning()) == Some(true), "the new button shows");
                ok(saved.borrow().len() == 1 && saved.borrow()[0].trigger == "mouse:x1", "and is saved at once");
                w(|ui| {
                    ui.set_beep(true);
                    ui.set_click(2);
                    ui.set_text_start(2);
                    ui.set_text_end(1);
                    ui.set_shortest(0);
                    ui.set_page(4);
                    // the top left spot, then both distances
                    ui.invoke_pick(0);
                    ui.set_margin(60);
                    ui.set_side_margin(50);
                    ui.set_size(130);
                    ui.set_transparency(70);
                    ui.invoke_edited();
                    ui.invoke_edited();
                });
                ok(saved.borrow().len() == 1, "a slider being dragged is not saved at each step");
            }
            10 => {
                let s = saved.borrow().clone();
                let f = s.get(1);
                ok(s.len() == 2, "several changes in a row are saved once, when they rest");
                ok(f.is_some_and(|f| f.records_offer && f.records_speakers && f.records_drop_echo && !f.records_keep_audio && f.record_format == 0 && !f.records_delete_on_uninstall && f.threads == 4 && f.speed == 1 && f.check_updates && f.auto_update), "the records settings come back as given");
                ok(f.is_some_and(|f| f.trigger == "mouse:x1" && f.beep && f.position == 0 && f.size == 130 && f.margin == 60 && f.side_margin == 50 && f.transparency == 70 && f.esc_cancels && f.lang == 0 && f.click == 2 && f.shortest == 0 && f.text_start == 2 && f.text_end == 1), "with the new button and the changed values");
                ok(previews.borrow().last() == Some(&Some(0)), "the pill preview follows the chosen spot");
                ok(
                    w(|ui| ui.window().with_winit_window(|ww: &slint::winit_030::winit::window::Window| {
                        ww.is_resizable() && ww.enabled_buttons().contains(slint::winit_030::winit::window::WindowButtons::MAXIMIZE)
                    })) == Some(Some(true)),
                    "the window can be resized and made full screen from its title bar",
                );
                ok(w(|ui| {
                    let s = ui.window().size();
                    let k = ui.window().scale_factor();
                    ((s.width as f32 / k).round(), (s.height as f32 / k).round())
                }) == Some((960.0, 600.0)), "it opens at 960 × 600 at any screen scale");
                w(|ui| {
                    ui.set_beep(false);
                    ui.invoke_edited();
                });
                settings_window::close();
                ok(saved.borrow().len() == 3 && !saved.borrow()[2].beep, "a change made right before closing is saved");
                ok(previews.borrow().last() == Some(&None), "closing the window hides the preview");
                settings_window::open(sample(), quiet_hooks(), true).unwrap();
            }
            11 => {
                ok(w(|ui| ui.get_learning() && ui.get_page() == 1) == Some(true), "opened for a new button: learning starts by itself on the Кнопка section");
                ok(w(|ui| ui.window().with_winit_window(|ww: &slint::winit_030::winit::window::Window| ww.title())) == Some(Some(title(english).into())), "the window's texts are in the chosen language");
                // the language changed while the window is open
                texts::set(if english { texts::Lang::Uk } else { texts::Lang::En });
                settings_window::language_changed(Form {
                    langs: vec!["L".into()],
                    devices: vec!["D".into()],
                    threads_list: vec!["T".into()],
                    speeds: vec!["S".into()],
                    ..sample()
                });
            }
            12 => {
                ok(w(|ui| ui.window().with_winit_window(|ww: &slint::winit_030::winit::window::Window| ww.title())) == Some(Some(title(!english).into())), "a new language shows at once in the open window");
                ok(w(|ui| ui.get_langs().row_count() == 1 && ui.get_devices().row_data(0).is_some_and(|d| d == "D")) == Some(true), "and its lists are made again");
                ok(w(|ui| ui.get_threads_list().row_data(0).is_some_and(|t| t == "T") && ui.get_speeds().row_data(0).is_some_and(|s| s == "S")) == Some(true), "the speed lists too");
                settings_window::close();
                texts::set(if english { texts::Lang::En } else { texts::Lang::Uk });
                settings_window::open(sample(), record_hooks(asked.clone()), false).unwrap();
                w(|ui| ui.set_page(0));
                settings_window::people(contacts());
                show_records();
            }
            13 => {
                shot("records");
                ok(w(|ui| ui.get_records().row_count() == 5 && ui.get_record_phase() == 1) == Some(true), "the list shows the records and the recording now");
                w(|ui| ui.invoke_record_toggle());
                w(|ui| ui.invoke_record_show(OPENED.into()));
            }
            14 => {
                // the answer comes after a step that was drawn slowly
                if w(|ui| ui.get_record_open()) != Some(true) && waited.get() < 20 {
                    waited.set(waited.get() + 1);
                    *step.borrow_mut() -= 1;
                    return;
                }
                waited.set(0);
                shot("record");
                ok(deeds(&asked) == ["toggle".to_string(), format!("open {OPENED}")], "the button and a row reach the program, the row by its key");
                ok(w(|ui| ui.get_record_open() && ui.get_record_lines().row_count() == 4) == Some(true), "the record's page opens with its lines");
                ok(settings_window::shown_record().as_deref() == Some(OPENED), "the program knows which record is open");
                ok(
                    w(|ui| ui.get_record_speakers().iter().map(|s| (s.key.to_string(), s.name.to_string(), s.color)).collect::<Vec<_>>())
                        == Some(vec![("me".into(), "Я".into(), 0), ("speaker:1".into(), "Мовець 1".into(), 1), ("speaker:2".into(), "Мовець 2".into(), 2)]),
                    "a chip for each speaker, in their colours",
                );
                // a chip clicked
                w(|ui| ui.set_record_editing("speaker:1".into()));
            }
            15 => {
                shot("record-person");
                let picks = w(|ui| ui.global::<People>().get_picks().iter().map(|p| (p.kind, p.id)).collect::<Vec<_>>());
                ok(w(|ui| ui.get_picking()) == Some(true) && picks == Some(vec![(0, 4), (0, 5), (0, 6), (0, 7)]), "a speaker's chip opens the list of people");
                keys(&[&key(Key::Return)]);
                ok(w(|ui| ui.get_record_editing().is_empty()) == Some(true) && changes(&asked).is_empty(), "Enter with nothing typed changes nothing");
                w(|ui| ui.set_record_editing("speaker:1".into()));
            }
            16 => {
                keys(&["о", "л", "е", "н", "а", &key(Key::Return)]);
                ok(changes(&asked) == [people_ask(PeopleAction::Assign { record: OPENED.into(), speaker: "speaker:1".into(), person: Some(6) })], "Enter takes the person found");
                ok(
                    w(|ui| ui.get_record_speakers().row_data(1).is_some_and(|s| s.name == "Олена") && ui.get_record_lines().row_data(1).is_some_and(|l| l.who == "Олена")) == Some(true),
                    "their name shows at once on the chip and in the text",
                );
                ok(w(|ui| ui.get_record_lines().row_data(3).is_some_and(|l| l.who == "Мовець 2")) == Some(true), "other speakers' lines keep their names");
                w(|ui| ui.set_record_editing("speaker:2".into()));
            }
            17 => {
                let category = texts::tr("Робота").to_lowercase();
                keys(&category.chars().map(|c| c.to_string()).collect::<Vec<_>>().iter().map(String::as_str).collect::<Vec<_>>());
                shot("record-person-category");
                let picks = w(|ui| ui.global::<People>().get_picks().iter().map(|p| (p.kind, p.id)).collect::<Vec<_>>());
                ok(picks == Some(vec![(0, 4), (0, 6), (0, 7), (1, 0)]), "a category finds its people");
                keys(&[&key(Key::DownArrow), &key(Key::DownArrow), &key(Key::Return)]);
                ok(changes(&asked).last() == Some(&people_ask(PeopleAction::Assign { record: OPENED.into(), speaker: "speaker:2".into(), person: Some(7) })), "the arrows go through them");
                w(|ui| ui.set_record_editing("speaker:2".into()));
            }
            18 => {
                keys(&["Б", "о", " ", "\"", "\\", "’", &key(Key::Return)]);
                ok(changes(&asked).last() == Some(&people_ask(PeopleAction::Name { record: OPENED.into(), speaker: "speaker:2".into(), name: "Бо \"\\’".into() })), "a name nobody has is a new person");
                w(|ui| ui.set_record_editing("me".into()));
            }
            19 => {
                shot("record-rename");
                ok(w(|ui| ui.get_record_edit_text() == "Я") == Some(true), "the user's own chip turns into a field with the name");
                keys(&["Б", "о", "г", "д", "а", "н"]);
                // what the field leaving its focus or another chip clicked does
                w(|ui| ui.invoke_record_finish_rename(true));
                ok(renames(&asked) == [format!("rename {OPENED} me [Богдан]")], "leaving a field keeps what was typed");
                // a record still recording: the program refreshes its page with more lines
                settings_window::record_page(Some(record_view(30)));
                w(|ui| ui.invoke_record_copy());
                settings_window::record_copied(true);
            }
            20 => {
                shot("record-copied");
                ok(w(|ui| ui.get_record_done() && ui.get_record_done_kind() == 1) == Some(true), "Скопійовано shows after Копіювати");
                ok(w(|ui| ui.get_record_lines().row_count() == 30 && ui.get_record_at_bottom() && ui.get_record_scroll() < 0.0) == Some(true), "the whole text was in view: a refresh follows its end");
                w(|ui| {
                    ui.set_record_scroll(-120.0);
                    ui.set_record_edit_text("".into());
                    ui.set_record_editing("me".into());
                });
            }
            21 => {
                // the field is made (and takes the focus) when the window next updates: typed into only then
                if w(|ui| ui.get_record_edit_text().is_empty()) != Some(false) && waited.get() < 20 {
                    waited.set(waited.get() + 1);
                    *step.borrow_mut() -= 1;
                    return;
                }
                keys(&["Т", "а"]);
                settings_window::record_page(Some(record_view(34)));
            }
            22 => {
                ok(w(|ui| ui.get_record_scroll() == -120.0) == Some(true), "a refresh keeps the place in the text");
                ok(w(|ui| ui.get_record_editing() == "me" && ui.get_record_edit_text() == "Та") == Some(true), "a refresh keeps a name being typed");
                keys(&[&key(Key::Escape)]);
                w(|ui| ui.invoke_record_follow());
            }
            23 => {
                ok(renames(&asked).len() == 1, "Esc after a refresh asks nothing");
                ok(w(|ui| ui.get_record_at_bottom()) == Some(true), "scrolled to the end");
                settings_window::record_page(Some(record_view(40)));
            }
            24 => {
                ok(w(|ui| ui.get_record_lines().row_count() == 40 && ui.get_record_at_bottom() && ui.get_record_scroll() < -120.0) == Some(true), "at the end, new lines come into view");
                w(|ui| ui.set_confirm_delete(true));
            }
            25 => {
                ok(w(|ui| !ui.get_record_done()) == Some(true), "Скопійовано fades after a moment");
                settings_window::record_page(Some(record_view(40)));
                ok(w(|ui| ui.get_confirm_delete()) == Some(true), "a refresh keeps the delete question");
                settings_window::record_copied(false);
                ok(w(|ui| !ui.get_record_done()) == Some(true), "a failed copy shows nothing");
                // the page's Зберегти: the open record in the format it shows
                ok(w(|ui| ui.get_record_key() == OPENED && ui.get_record_format() == 0) == Some(true), "the page knows its record and the save format");
                w(|ui| ui.invoke_record_save(ui.get_record_key(), ui.get_record_format()));
                settings_window::record_saved();
                settings_window::record_format(1);
                ok(w(|ui| ui.get_record_format() == 1) == Some(true), "Зберегти follows the format a record was last saved in");
            }
            26 => {
                ok(w(|ui| ui.get_record_done() && ui.get_record_done_kind() == 2) == Some(true), "Збережено у файл shows after Зберегти як…");
                shot("record-delete");
                w(|ui| ui.invoke_record_delete(ui.get_record_key()));
                let acts: Vec<String> = deeds(&asked)[2..].iter().filter(|a| !a.starts_with("rename") && !a.starts_with("people")).cloned().collect();
                ok(acts == [format!("copy {OPENED}"), format!("save {OPENED} 0"), format!("delete {OPENED}")], "Копіювати, Зберегти як…, Видалити act on the open record");
                ok(w(|ui| !ui.get_confirm_delete()) == Some(true), "the delete question closes after the answer");
                settings_window::record_page(None);
            }
            27 => {
                ok(w(|ui| !ui.get_record_open()) == Some(true) && settings_window::shown_record().is_none(), "back to the list");
                let rows = w(|ui| ui.get_records().iter().map(|r| (r.state, r.retry)).collect::<Vec<_>>()).unwrap_or_default();
                ok(rows[2..] == [(0, true), (4, true), (3, true)], "done with audio, stopped and failed rows offer Обробити ще раз");
                // a stopped record's page: Обробити ще раз, no Зупинити обробку
                let mut v = record_view(4);
                (v.retry, v.note) = (true, "Обробку зупинено; показано чернетку.".into());
                settings_window::record_page(Some(v));
            }
            28 => {
                shot("record-stopped");
                ok(w(|ui| ui.get_record_can_retry() && !ui.get_record_stoppable() && !ui.get_record_busy()) == Some(true), "a stopped record can be processed again and deleted");
                w(|ui| ui.set_confirm_audio(true));
                ok(w(|ui| ui.invoke_go_back()) == Some(true) && w(|ui| ui.get_confirm_audio()) == Some(false), "Esc closes the audio question first");
                w(|ui| ui.invoke_record_delete_audio(ui.get_record_key()));
                ok(asked.borrow().last() == Some(&format!("delete audio {OPENED}")), "Видалити лише аудіо asks for the open record");
                // a row's Обробити ще раз: the record's page comes with the question open
                w(|ui| ui.set_retry_pending(OPENED.into()));
                let mut v = record_view(4);
                (v.retry, v.note) = (true, "Обробку зупинено; показано чернетку.".into());
                settings_window::record_page(Some(v));
                ok(w(|ui| ui.get_confirm_retry() && ui.get_retry_pending().is_empty()) == Some(true), "a row's Обробити ще раз opens the page with the question");
                w(|ui| ui.invoke_go_back());
                // Обробити ще раз asks how many voices first; Esc closes the question without asking anything
                w(|ui| ui.invoke_record_ask_retry());
                ok(w(|ui| ui.get_confirm_retry() && ui.get_retry_voices() == 0) == Some(true), "Обробити ще раз asks how many voices, Авто first");
                let n = asked.borrow().len();
                ok(w(|ui| ui.invoke_go_back()) == Some(true) && w(|ui| ui.get_confirm_retry()) == Some(false) && asked.borrow().len() == n, "Esc closes the question, nothing processed");
                w(|ui| ui.invoke_record_ask_retry());
                w(|ui| ui.set_retry_voices(3));
            }
            29 => {
                // the question unfolds (animated) before it is shot
                shot("record-retry-question");
                w(|ui| ui.invoke_record_retry(ui.get_record_key(), ui.get_retry_voices()));
                let mut v = record_view(4);
                (v.busy, v.stoppable, v.retry, v.note) = (true, true, false, "Готується остаточний текст; поки що показано чернетку.".into());
                settings_window::record_page(Some(v));
            }
            30 => {
                shot("record-processing");
                ok(w(|ui| ui.get_record_stoppable() && !ui.get_record_can_retry()) == Some(true), "a record in processing can be stopped");
                w(|ui| ui.invoke_record_stop(ui.get_record_key()));
                let n = asked.borrow().len();
                ok(asked.borrow()[n - 2..] == [format!("retry {OPENED} 3"), format!("stop {OPENED}")], "Обробити ще раз (3 voices) and Зупинити обробку ask for the open record");
                settings_window::record_page(None);
                w(|ui| ui.set_records_settings(true));
            }
            31 => {
                shot("records-settings");
                ok(w(|ui| ui.get_records_settings() && ui.get_records_offer() && ui.get_page() == 0) == Some(true), "Налаштування opens the recording settings over the list");
                // the third switch, Зберігати аудіо
                click_in((750.0, 305.0), (742.0, 321.0));
                // the second tab
                click_in((if english { 269.0 } else { 254.0 }, 148.0), (if english { 284.0 } else { 271.0 }, 154.0));
            }
            32 => {
                shot("records-settings-text");
                click_in((750.0, 199.0), (742.0, 208.0));
                ok(asked.borrow().last().is_some_and(|a| a == "form audio true speakers true"), &format!("a switch there is saved by itself: {:?}", asked.borrow()));
                keys(&[&key(Key::Escape)]);
                ok(w(|ui| !ui.get_records_settings() && ui.get_page() == 0) == Some(true), "Esc closes the recording settings");
                w(|ui| ui.set_records_settings(true));
                click(20.0, 580.0);
                ok(w(|ui| !ui.get_records_settings()) == Some(true), "and so does a click outside them");
                settings_window::record_page(Some(record_view(4)));
            }
            33 => {
                ok(asked.borrow().iter().any(|a| a == "form audio true speakers false"), "the second tab has the text's switches");
                keys(&[&key(Key::Escape)]);
            }
            34 => {
                ok(w(|ui| !ui.get_record_open()) == Some(true), "Esc goes back from a record's page to the list");
                keys(&[&key(Key::Escape)]);
                ok(settings_window::is_open(), "Esc on the list itself does nothing");
                // Про програму and the bar a ready update adds to every other section
                use settings_window::Update;
                settings_window::update_state("1.2.0", &Update::Latest);
                w(|ui| ui.set_page(6));
            }
            35 => {
                use settings_window::Update;
                shot("about");
                ok(w(|ui| ui.get_app_version() == "1.2.0" && ui.get_update_kind() == 4) == Some(true), "Про програму shows the version and that it is the latest");
                w(|ui| ui.invoke_update_check());
                settings_window::update_state("1.2.0", &Update::Downloading("1.3.0".into()));
                ok(w(|ui| ui.get_update_kind() == 3 && ui.get_update_version() == "1.3.0") == Some(true), "the download of a found version shows");
                settings_window::update_state("1.2.0", &Update::NotDownloaded("1.3.0".into()));
                shot("update-not-downloaded");
                ok(w(|ui| ui.get_fits()) == Some(true), "a failed download fits beside its buttons");
                settings_window::update_state("1.2.0", &Update::Found("1.3.0".into()));
                shot("update-found");
                settings_window::update_state("1.2.0", &Update::Waiting("1.3.0".into()));
                ok(w(|ui| ui.get_update_kind() == 9 && ui.get_fits()) == Some(true), "an update that waits for the running work says so and fits");
                shot("update-waiting");
                settings_window::update_state("1.2.0", &Update::Ready("1.3.0".into()));
            }
            36 => {
                shot("about-ready");
                w(|ui| {
                    ui.invoke_update_notes();
                    ui.invoke_update_apply();
                    ui.set_page(2);
                });
            }
            37 => {
                use settings_window::Update;
                shot("update-bar");
                ok(w(|ui| ui.get_fits()) == Some(true), "the update bar fits");
                let n = asked.borrow().len();
                ok(asked.borrow()[n - 3..] == ["update check", "update notes", "update apply"], "Перевірити оновлення, Що нового and Оновити й перезапустити reach the program");
                settings_window::update_state("1.2.0", &Update::Unavailable);
                ok(w(|ui| ui.get_update_kind() == 0) == Some(true), "a copy that does not update itself says so");
                // Моделі: the built-in one and one to download
                ok(w(|ui| ui.get_emoji_ready()) == Some(false), "no emoji before their model is there");
                show_models(None);
                ok(w(|ui| ui.get_emoji_ready() && ui.get_emoji_model() == "emotions-small") == Some(true), "with their model emoji can be switched on");
                w(|ui| ui.set_page(7));
            }
            38 => {
                shot("models");
                ok(w(|ui| ui.get_models().row_count() == 3 && ui.get_model_open() == "tinyasr") == Some(true), "Моделі lists the models and shows the first");
                w(|ui| ui.set_model_open("parakeet-uk".into()));
                w(|ui| ui.invoke_model_download("parakeet-uk".into()));
                ok(asked.borrow().last().map(String::as_str) == Some("download parakeet-uk"), "Завантажити asks the program for the open model");
                show_models(Some(42.0));
            }
            39 => {
                shot("model-downloading");
                ok(w(|ui| ui.get_model_open() == "parakeet-uk") == Some(true), "a refresh keeps the open model");
                w(|ui| {
                    ui.invoke_model_cancel("parakeet-uk".into());
                    ui.invoke_open_link("https://creativecommons.org/licenses/by/4.0/".into());
                    ui.invoke_open_link("file:///c:/x".into());
                });
                let n = asked.borrow().len();
                ok(asked.borrow()[n - 2..] == ["cancel parakeet-uk", "link https://creativecommons.org/licenses/by/4.0/"], "Скасувати and the licence reach the program; only https links open");
                show_models(Some(100.0));
                w(|ui| {
                    ui.set_records_model("parakeet-uk".into());
                    ui.set_confirm_model_delete(true);
                });
            }
            40 => {
                shot("model-ready");
                ok(w(|ui| ui.invoke_go_back()) == Some(true) && w(|ui| ui.get_confirm_model_delete()) == Some(false), "Esc closes the delete question");
                w(|ui| ui.invoke_model_delete("parakeet-uk".into()));
                ok(asked.borrow().last().map(String::as_str) == Some("delete model parakeet-uk"), "Так, видалити asks the program to delete the model");
                // the progress of processing: one record in its pass, another waiting
                w(|ui| ui.set_page(0));
                show_queue(42);
            }
            41 => {
                shot("records-progress");
                ok(w(|ui| ui.get_records().iter().map(|r| (r.state, r.percent)).take(3).collect::<Vec<_>>()) == Some(vec![(1, -1), (2, 42), (5, -1)]), "the row in its pass shows how far it is, the next one waits");
                ok(w(|ui| ui.get_pass_key() == PASSING && ui.get_pass_percent() == 42 && !ui.get_pass_left().is_empty() && ui.get_pass_waiting() == 1) == Some(true), "the card shows the record in its pass, the time left and the queue");
                show_queue(57);
                ok(w(|ui| ui.get_records().row_data(1).is_some_and(|r| r.percent == 57) && ui.get_pass_percent() == 57) == Some(true), "the row and the card follow the pass");
                w(|ui| ui.set_page(5));
            }
            42 => {
                shot("progress-system");
                ok(w(|ui| ui.get_pass_key() == PASSING) == Some(true), "the card shows from every section");
                w(|ui| ui.invoke_pass_open());
                ok(w(|ui| ui.get_page() == 5) == Some(true) && asked.borrow().last() == Some(&format!("open {PASSING}")), "a click on the card asks for its record, the page stays until it is read");
                settings_window::record_page(Some(record_view(4)));
                ok(w(|ui| ui.get_page() == 5) == Some(true), "another record does not bring its page");
                let read = || settings_window::record_page(Some(settings_window::RecordView { key: PASSING.into(), ..record_view(4) }));
                read();
                ok(w(|ui| ui.get_page() == 0) == Some(true), "the record of the card comes with its page");
                w(|ui| ui.invoke_pass_open());
                read();
                ok(w(|ui| ui.get_page() == 0 && ui.get_coming().is_empty()) == Some(true), "asked for on Записи, it is waited for no more");
                w(|ui| {
                    ui.set_page(5);
                    ui.invoke_pass_open();
                });
                settings_window::record_page(None);
                ok(w(|ui| ui.get_page() == 0 && ui.get_coming().is_empty() && !ui.get_record_open()) == Some(true), "a record that is there no more leads to the list");
                settings_window::record_page(Some(record_view(4)));
                settings_window::pass_card(None);
            }
            43 => {
                ok(w(|ui| ui.get_pass_key().is_empty()) == Some(true), "no pass: no card");
                ok(w(|ui| ui.get_record_open() && ui.get_record_title() == "Teams") == Some(true), "the record of the card is open");
                // the pencil beside the record's name
                w(|ui| ui.set_record_editing("title".into()));
            }
            44 => {
                shot("record-title");
                ok(w(|ui| ui.get_record_edit_text() == "Teams") == Some(true), "the name turns into a field with the name in it");
                keys(&[&key(Key::Escape)]);
                ok(w(|ui| ui.get_record_editing().is_empty() && ui.get_record_open()) == Some(true) && retitles(&asked).is_empty(), "Esc leaves the name as it was, the page stays");
                w(|ui| ui.set_record_editing("title".into()));
            }
            45 => {
                keys(&[" ", "П", "л", "а", "н", " ", "«", "Q", "1", "»", " ", "'", "’", "\"", "\\", " ", &key(Key::Return)]);
                let given = "План «Q1» '’\"\\";
                ok(retitles(&asked) == [format!("retitle {OPENED} [{given}]")], "Enter gives the record and the trimmed name to the program");
                ok(w(|ui| ui.get_record_title() == given && ui.get_record_editing().is_empty()) == Some(true), "the new name shows at once");
                w(|ui| ui.set_record_editing("title".into()));
            }
            46 => {
                keys(&[&key(Key::Backspace)]);
                // what the field leaving its focus does
                w(|ui| ui.invoke_record_finish_rename(true));
                ok(retitles(&asked).get(1) == Some(&format!("retitle {OPENED} []")), "an emptied name asks for the program's name back");
                w(|ui| ui.set_record_editing("title".into()));
            }
            47 => {
                // a speaker's chip clicked while the name is open keeps the typed name
                keys(&["X"]);
                w(|ui| {
                    ui.invoke_record_finish_rename(true);
                    ui.set_record_editing("speaker:1".into());
                });
                ok(retitles(&asked).get(2) == Some(&format!("retitle {OPENED} [X]")) && w(|ui| ui.get_record_editing() == "speaker:1") == Some(true), "one field at a time, the other keeps what was typed");
                keys(&[&key(Key::Escape)]);
                // Відомості from the Ще menu
                w(|ui| ui.set_details_open(true));
            }
            48 => {
                shot("record-details");
                ok(w(|ui| ui.get_record_details().row_count()) == Some(3), "the details list what is known, one line each");
                ok(w(|ui| ui.invoke_go_back()) == Some(true) && w(|ui| !ui.get_details_open() && ui.get_record_open()) == Some(true), "Esc closes the details, the page stays");
                // a record whose pass was before details were kept
                settings_window::record_page(Some(settings_window::RecordView { key: PASSING.into(), details: vec![], ..record_view(2) }));
                w(|ui| ui.set_details_open(true));
            }
            49 => {
                shot("record-details-none");
                ok(w(|ui| ui.get_record_details().row_count() == 0 && ui.get_details_open()) == Some(true), "nothing known: nothing made up, a line says so");
                settings_window::record_page(Some(record_view(16)));
                ok(w(|ui| !ui.get_details_open()) == Some(true), "another record opens with its details closed");
                // the search over the list: a new window has none; Ctrl+F goes to its field
                show_records();
                ok(searches(&asked).last().is_some_and(|s| s == "search []"), "a new window tells the program no search runs");
                asked.borrow_mut().clear();
                // Ctrl and the F key as the Ukrainian layout types it
                chord(Key::Control, "а");
                keys(&["З", "В", "’", "Я", "З"]);
                ok(searches(&asked).is_empty(), "nothing is searched while typing goes on");
            }
            50 => {
                if searches(&asked).is_empty() && waited.get() < 20 {
                    waited.set(waited.get() + 1);
                    *step.borrow_mut() -= 1;
                    return;
                }
                waited.set(0);
                ok(searches(&asked) == ["search [ЗВ’ЯЗ]"], "a pause in typing asks the program to search, once");
                // the program's answer: one record found, the open one with its lines marked
                settings_window::records_found(Some(vec![OPENED.into()]));
                settings_window::record_page(Some(found_view(16, "зв'яз")));
                ok(w(|ui| ui.get_records().iter().map(|r| r.key.to_string()).collect::<Vec<_>>()) == Some(vec![OPENED.to_string()]) && w(|ui| ui.get_records_hidden()) == Some(4), "the list keeps only what the search found");
                ok(w(|ui| ui.get_record_hits().iter().collect::<Vec<_>>()) == Some(vec![0, 4, 8, 12]) && w(|ui| ui.get_record_hit_at()) == Some(0), "the lines found are marked, the first one shown");
                show_records();
                ok(w(|ui| ui.get_records().row_count()) == Some(1), "a refresh of the list keeps the search");
            }
            51 => {
                shot("records-search");
                keys(&[&key(Key::Return), &key(Key::Return), &key(Key::Return)]);
                ok(w(|ui| ui.get_record_hit_at()) == Some(3) && w(|ui| ui.get_record_scroll() < 0.0) == Some(true), "Enter goes to the next match and brings it into view");
                keys(&[&key(Key::Return)]);
                ok(w(|ui| ui.get_record_hit_at()) == Some(0), "after the last match comes the first");
                keys(&[&key(Key::Return), &key(Key::Return)]);
                settings_window::record_page(Some(found_view(17, "зв'яз")));
                ok(w(|ui| ui.get_record_hit_at()) == Some(2) && w(|ui| ui.get_record_hits().row_count()) == Some(5), "a growing text keeps the match shown");
            }
            52 => {
                shot("records-search-next");
                // nothing found: the list says so
                settings_window::records_found(Some(vec![]));
                settings_window::record_page(Some(found_view(16, "субота")));
                ok(w(|ui| ui.get_records().row_count() == 0 && ui.get_records_hidden() == 5 && ui.get_record_hits().row_count() == 0) == Some(true), "a search that finds nothing empties the list");
            }
            53 => {
                shot("records-search-none");
                asked.borrow_mut().clear();
                keys(&[&key(Key::Escape)]);
                ok(searches(&asked) == ["search []"] && w(|ui| ui.get_record_open()) == Some(true), "Esc in the field clears the search at once, the record stays open");
                settings_window::records_found(None);
                settings_window::record_page(Some(record_view(16)));
                ok(w(|ui| ui.get_records().row_count() == 5 && ui.get_records_hidden() == 0 && ui.get_record_found().is_empty()) == Some(true), "no search: the whole list, nothing marked");
                size(960.0, 600.0);
            }
            // every section in the smallest window, then at 1920 × 1080: nothing cut, each takes the whole window
            54..=76 => {
                let n = (i - 54) as usize;
                if n > 0 {
                    let page = SECTIONS[(n - 1) % SECTIONS.len()];
                    let big = n > SECTIONS.len();
                    let room = if big { 1740.0 } else { 780.0 };
                    let width = w(|ui| ui.get_page_width()).unwrap_or(0.0);
                    if big {
                        let is = w(|ui| ui.window().size().width as f32 / ui.window().scale_factor()).unwrap_or(0.0);
                        ok((is - 1920.0).abs() < 1.0, &format!("section {page} lets the window be 1920 wide: {is}"));
                    }
                    shot(&format!("size-{}-{page}", if big { "wide" } else { "min" }));
                    ok((width - room).abs() < 1.0, &format!("section {page} at {}: {width} wide", if big { "1920 × 1080" } else { "960 × 600" }));
                }
                if n < 2 * SECTIONS.len() {
                    if n == SECTIONS.len() {
                        size(1920.0, 1080.0);
                        settings_window::agents(agents_on());
                    }
                    w(|ui| ui.set_page(SECTIONS[n % SECTIONS.len()]));
                }
            }
            // the new parts at full size: the search, the details, the pass card, the name being changed
            77 => {
                w(|ui| ui.set_page(0));
                show_queue(42);
                settings_window::records_found(Some(vec![OPENED.into()]));
                settings_window::record_page(Some(found_view(16, "зв'яз")));
                w(|ui| ui.set_details_open(true));
            }
            78 => {
                shot("size-wide-records-search");
                ok(w(|ui| ui.get_details_open() && ui.get_record_hits().row_count() == 4) == Some(true), "the search and the details at 1920 × 1080");
                w(|ui| {
                    ui.set_details_open(false);
                    ui.set_record_editing("title".into());
                });
            }
            79 => {
                shot("size-wide-record-title");
                keys(&[&key(Key::Escape)]);
                settings_window::pass_card(None);
                settings_window::records_found(None);
                // full screen, as the title bar's button does
                w(|ui| ui.window().set_maximized(true));
            }
            80 => {
                shot("size-maximized");
                ok(w(|ui| ui.window().is_maximized()) == Some(true), "the window goes full screen");
                ok(w(|ui| ui.get_side() && ui.get_page_width() > 1200.0) == Some(true), "full screen: the records take the window, what is known of one beside its text");
                w(|ui| ui.window().set_maximized(false));
            }
            81 => {
                ok(w(|ui| !ui.window().is_maximized()) == Some(true), "and back");
                // what a click on a notice does: the section it is about
                let page = || w(|ui| (ui.get_page(), ui.get_records_settings()));
                w(|ui| ui.set_records_settings(true));
                settings_window::show_records();
                ok(page() == Some((0, false)), "a notice about a record leads to the list, not to the recording settings");
                settings_window::show_people();
                ok(page() == Some((8, false)), "about people: to Люди");
                settings_window::show_agents();
                ok(page() == Some((9, false)), "about agents: to Агенти");
                settings_window::show_swaps();
                ok(page() == Some((10, false)), "about replacements: to Заміни");
                settings_window::show_records();
                size(960.0, 600.0);
                use settings_window::{RecordPhase, Row, RowState};
                let mut sample = record_view(16);
                sample.meta = format!("{} · {}", texts::trf("Вчора, {}", &[&"16:30"]), texts::trf("{} хв", &[&2]));
                sample.playback_duration = 120.0;
                settings_window::records(&[Row {
                    key: sample.key.clone(), title: sample.title.clone(), when: sample.meta.clone(),
                    meta: String::new(), state: RowState::Done, retry: true, percent: None, people: vec![], categories: vec![],
                }], RecordPhase::Idle);
                settings_window::record_page(Some(sample));
            }
            82 => {
                ok(w(|ui| ui.get_playback_parts().row_count()) == Some(16), "each line has its part of the timeline");
                shot("record-playback");
                ok(w(|ui| ui.get_playback_visible()) == Some(true), "the saved record has a player");
                asked.borrow_mut().clear();
                w(|ui| {
                    ui.invoke_playback_toggle();
                    ui.invoke_playback_seek(35.0);
                    ui.invoke_playback_skip(-10);
                    ui.invoke_playback_from_line(46.0);
                    ui.invoke_playback_speed_selected(2);
                });
                ok(asked.borrow().as_slice() == [
                    format!("playback {OPENED} Toggle"),
                    format!("playback {OPENED} Seek(35.0)"),
                    format!("playback {OPENED} Skip(-10)"),
                    format!("playback {OPENED} FromLine(46.0)"),
                    format!("playback {OPENED} Speed(2)"),
                ], "the player acts on the open record");
                // At 960 × 600 the timeline spans the right-hand record card, 464 to 930 px.
                // Drag across it through the window, rather than invoking its callbacks directly.
                asked.borrow_mut().clear();
                w(|ui| {
                    use slint::LogicalPosition;
                    use slint::platform::{PointerEventButton, WindowEvent};
                    let window = ui.window();
                    let start = LogicalPosition::new(490.0, 520.0);
                    let end = LogicalPosition::new(750.0, 520.0);
                    let button = PointerEventButton::Left;
                    window.dispatch_event(WindowEvent::PointerMoved { position: start });
                    window.dispatch_event(WindowEvent::PointerPressed { position: start, button });
                    window.dispatch_event(WindowEvent::PointerMoved { position: end });
                    window.dispatch_event(WindowEvent::PointerReleased { position: end, button });
                });
                keys(&[&key(Key::LeftArrow)]);
                let captured = asked.borrow();
                let seek = captured.first().and_then(|a| a.strip_prefix(&format!("playback {OPENED} Seek(")))
                    .and_then(|s| s.strip_suffix(')')).and_then(|s| s.parse::<f32>().ok());
                ok(seek.is_some_and(|s| (73.0..=74.5).contains(&s)), "dragging the timeline seeks to the final pointer");
                let back = captured.get(1).and_then(|a| a.strip_prefix(&format!("playback {OPENED} Seek("))).and_then(|s| s.strip_suffix(')')).and_then(|s| s.parse::<f32>().ok());
                ok(back.zip(seek).is_some_and(|(b, s)| (s - b - 5.0).abs() < 0.01), "the timeline takes keyboard focus on drag, an arrow goes 5 s from there");
                drop(captured);
                settings_window::record_playback(settings_window::PlaybackView {
                    key: OPENED.into(), position: 46.5,
                    playing: true, speed: 2, error: String::new(),
                });
            }
            83 => {
                // the pointer is still over the timeline after the drag
                shot("record-playing");
                ok(w(|ui| ui.get_playback_playing() && ui.get_playback_position() == 46.5) == Some(true), "the player follows its sample position");
                ok(w(|ui| ui.get_record_scroll() < -50.0 && !ui.get_playback_away()) == Some(true), "the text glides to the line heard");
                asked.borrow_mut().clear();
                w(|ui| {
                    ui.invoke_playback_step(1);
                    ui.invoke_playback_step(-1);
                });
                ok(asked.borrow().as_slice() == [format!("playback {OPENED} Seek(53.0)"), format!("playback {OPENED} Seek(39.0)")], "the line buttons go to the lines beside");
                w(|ui| {
                    use slint::platform::WindowEvent;
                    ui.window().dispatch_event(WindowEvent::PointerScrolled { position: slint::LogicalPosition::new(750.0, 300.0), delta_x: 0.0, delta_y: 400.0 });
                });
            }
            84 => {
                ok(w(|ui| ui.get_playback_back_shown()) == Some(true), "a text scrolled away offers the way back");
                settings_window::record_playback(settings_window::PlaybackView {
                    key: OPENED.into(), position: 103.0,
                    playing: true, speed: 1, error: String::new(),
                });
            }
            85 => {
                shot("record-playing-away");
                ok(w(|ui| ui.get_record_scroll() > -5.0) == Some(true), "the text stays where the user scrolled it");
                // the button «До поточної репліки», in the middle above the player
                click(697.0, 470.0);
            }
            86 => {
                // over a line's part of the timeline: who and what
                w(|ui| ui.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(765.0, 520.0) }));
            }
            87 => {
                ok(w(|ui| !ui.get_playback_away() && ui.get_record_scroll() < -200.0) == Some(true), "the button brings the line heard back");
                shot("record-playing-back");
                asked.borrow_mut().clear();
                // any place of a line plays from it
                click(860.0, 300.0);
                ok(asked.borrow().iter().any(|a| a.contains("FromLine(")), "a click on a line plays from it");
                asked.borrow_mut().clear();
                keys(&[" "]);
                ok(asked.borrow().as_slice() == [format!("playback {OPENED} Toggle")], "and Space then pauses");
                settings_window::record_playback(heard_at(5.0));
            }
            // the text is back at its top: a click on «00:00:32», then the line at 53 s is heard, which brings the clicked
            // one halfway out of the view; a button's hint comes after half a second and goes
            89 => {
                click(860.0, 376.0);
                settings_window::record_playback(heard_at(54.0));
            }
            91 => {
                scrolled.set(w(|ui| ui.get_record_scroll()).unwrap_or_default());
                w(|ui| ui.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(739.0, 560.0) }));
            }
            94 => {
                w(|ui| ui.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(300.0, 400.0) }));
            }
            97 => {
                shot("record-playing-hint-gone");
                let (at, away) = w(|ui| (ui.get_record_scroll(), ui.get_playback_away())).unwrap_or_default();
                ok(scrolled.get() < -100.0 && at == scrolled.get() && !away, &format!("the hint gone, the text stays at the line heard: {} {at} {away}", scrolled.get()));
                let mut imported = record_view(16);
                imported.audio = false;
                imported.imported = true;
                imported.playback_duration = 1920.0;
                settings_window::record_page(Some(imported.clone()));
                ok(w(|ui| ui.get_playback_visible()) == Some(true), "an available imported file can play");
                imported.playback_duration = 0.0;
                settings_window::record_page(Some(imported));
            }
            98 => {
                ok(w(|ui| !ui.get_playback_visible()) == Some(true), "there is no player when the imported file is missing");
                settings_window::record_page(Some(compare_view()));
            }
            99 => {
                shot("record-compare");
                ok(w(|ui| ui.get_comparing() && ui.get_compare_rows().row_count() == 9) == Some(true), "the changed lines and how many others are between them");
                asked.borrow_mut().clear();
                // «Послухати» of the first changed line
                click_in((920.0, 235.0), (920.0, 239.0));
                ok(asked.borrow().as_slice() == [format!("playback {OPENED} FromLine(11.0)")], "a line can be listened to");
                let at = |position: f32, playing| settings_window::record_playback(settings_window::PlaybackView { key: OPENED.into(), position, playing, speed: 0, error: String::new() });
                at(60.0, true);
                at(11.2, true);
                let row = |i: usize| w(|ui| ui.get_compare_rows().row_data(i)).flatten().unwrap();
                // the word «перевірив», on the second row of the first changed line
                click_in((825.0, 252.0), (851.0, 257.0));
                ok(row(1).picked == 2, "a click on a correction takes the other text's words");
                click_in((825.0, 252.0), (851.0, 257.0));
                ok(row(1).picked == 0, "and a second one the new words again");
                w(|ui| ui.invoke_compare_pick_part(1, "1".into()));
                ok(row(1).picked == 2 && w(|ui| ui.get_compare_mixed()) == Some(true), "one correction of a line is taken back");
                w(|ui| {
                    ui.invoke_compare_pick_line(4, true);
                    ui.invoke_compare_pick_line(6, true);
                });
                ok(row(4).picked == 1 && row(4).who == "Мовець 1", "the speaker before");
                asked.borrow_mut().clear();
                w(|ui| ui.invoke_record_choose_picked(ui.get_record_key()));
                ok(
                    asked.borrow().as_slice()
                        == [format!("choose {OPENED} Some([LinePick {{ line: 1, speaker: false, corrections: [1] }}, LinePick {{ line: 4, speaker: true, corrections: [] }}, LinePick {{ line: 6, speaker: false, corrections: [0] }}])")],
                    "the picked changes are what is kept",
                );
                settings_window::record_page(Some(compare_view()));
                ok(row(4).picked == 1, "a refresh of the page keeps them");
                w(|ui| {
                    ui.set_compare_only(false);
                    ui.invoke_compare_filter();
                });
                asked.borrow_mut().clear();
            }
            100 => {
                shot("record-compare-all");
                ok(w(|ui| ui.get_compare_rows().row_count()) == Some(10), "every line");
                ok(asked.borrow().is_empty(), "the place the sound was at before does not stop it");
                settings_window::record_playback(settings_window::PlaybackView { key: OPENED.into(), position: 15.1, playing: true, speed: 0, error: String::new() });
                size(1400.0, 800.0);
            }
            101 => {
                shot("record-compare-wide");
                size(960.0, 600.0);
                ok(asked.borrow().as_slice() == [format!("playback {OPENED} Toggle")], "the line ends and so does the sound");
                asked.borrow_mut().clear();
                w(|ui| {
                    ui.invoke_record_choose(ui.get_record_key(), true);
                    ui.invoke_record_choose(ui.get_record_key(), false);
                });
                ok(asked.borrow().as_slice() == [format!("choose {OPENED} New"), format!("choose {OPENED} Old")], "one of the two texts is chosen");
                settings_window::record_page(Some(record_view(12)));
                ok(w(|ui| !ui.get_comparing()) == Some(true), "the choice made, the text is back");
            }
            102 => {
                shot("record-compare-after");
                settings_window::records_found(None);
                show_records();
                settings_window::record_page(Some(record_view(12)));
                w(|ui| ui.invoke_open_drop("categories".into()));
            }
            // several categories and several people at once, the list under the fields stays open
            103 => {
                shot("records-filter");
                let people = |f: &dyn Fn(&People)| w(|ui| f(&ui.global::<People>()));
                let _ = people(&|p| p.invoke_filter_category(1));
                ok(listed() == [OPENED, "2026-12-04_09-00-00"], "the records of one category");
                let _ = people(&|p| p.invoke_filter_category(2));
                ok(listed().len() == 3 && w(|ui| ui.get_drop() == "categories" && ui.get_records_hidden() == 2) == Some(true), "of two categories, the list of them still open");
                let _ = people(&|p| p.invoke_filter_category(0));
                ok(listed().len() == 5, "and those without one");
                let _ = people(&|p| p.invoke_filter_category(0));
                w(|ui| ui.invoke_open_drop("people".into()));
            }
            104 => {
                let query = texts::tr("Дім").to_lowercase();
                keys(&query.chars().map(|c| c.to_string()).collect::<Vec<_>>().iter().map(String::as_str).collect::<Vec<_>>());
                ok(w(|ui| ui.global::<People>().get_filter_people().iter().map(|p| p.id).collect::<Vec<_>>()) == Some(vec![5, 7]), "people are found by their category");
                w(|ui| {
                    ui.global::<People>().invoke_filter_person(5);
                    ui.global::<People>().invoke_filter_person(7);
                });
                ok(listed() == ["2026-12-05_10-00-00", "2026-12-04_09-00-00"], "the records with any of two people, of the categories chosen");
            }
            105 => {
                shot("records-filter-people");
                keys(&[&key(Key::Escape)]);
                ok(w(|ui| ui.get_drop().is_empty() && ui.get_record_open()) == Some(true), "Esc closes the list, the record stays");
                w(|ui| {
                    ui.global::<People>().invoke_clear_people();
                    ui.global::<People>().invoke_clear_categories();
                });
                ok(listed().len() == 5, "«Усі» show every record again");
                asked.borrow_mut().clear();
                w(|ui| ui.invoke_open_drop("record".into()));
            }
            106 => {
                shot("record-categories");
                w(|ui| ui.global::<People>().invoke_record_put(2));
                keys(&["К", "\"", "\\", &key(Key::Return)]);
                ok(
                    !changes(&asked).is_empty() && changes(&asked)[0] == people_ask(PeopleAction::Categories { record: OPENED.into(), categories: Some(vec![1, 2]) }),
                    "a category ticked joins those of the people",
                );
                keys(&[&key(Key::Escape)]);
                w(|ui| ui.set_page(8));
            }
            107 => {
                shot("people");
                let people = |f: &dyn Fn(&People)| w(|ui| f(&ui.global::<People>()));
                let _ = people(&|p| p.invoke_look(texts::tr("Робота").into()));
                ok(w(|ui| ui.global::<People>().get_list().iter().map(|p| p.id).collect::<Vec<_>>()) == Some(vec![4, 6, 7]), "Люди are found by a category too");
                let _ = people(&|p| p.invoke_look("".into()));
                let _ = people(&|p| p.invoke_show(7));
                ok(w(|ui| ui.global::<People>().get_person_records().row_count()) == Some(1), "a person has the records they are in");
                asked.borrow_mut().clear();
                let _ = people(&|p| p.invoke_put(7, 3, false));
                let _ = people(&|p| p.invoke_rename(7, " Сергій ".into()));
                let _ = people(&|p| p.invoke_rename(7, "  ".into()));
                let _ = people(&|p| p.invoke_rename(7, "Сергій \"C:\\»".into()));
                ok(changes(&asked) == [people_ask(PeopleAction::Put(7, 3, false)), people_ask(PeopleAction::Rename(7, "Сергій \"C:\\»".into()))], "only a name that changed is asked for");
            }
            108 => {
                shot("people-person");
                asked.borrow_mut().clear();
                w(|ui| ui.global::<People>().set_confirm_person(7));
                ok(w(|ui| ui.invoke_go_back()) == Some(true) && w(|ui| ui.global::<People>().get_confirm_person()) == Some(0), "Esc closes the question before deleting");
                w(|ui| ui.global::<People>().invoke_add("".into()));
                ok(changes(&asked) == [people_ask(PeopleAction::Add(texts::tr("Нова людина").into()))], "Нова людина asks for one");
                let mut more = contacts();
                more.people.push(Contact { id: 8, name: texts::tr("Нова людина").into(), categories: vec![] });
                settings_window::people(more);
                ok(w(|ui| ui.global::<People>().get_open() == 8 && ui.global::<People>().get_editing() == "person") == Some(true), "they open with the name ready to type");
            }
            109 => {
                shot("people-new");
                keys(&["І", "р", "а", &key(Key::Return)]);
                ok(changes(&asked).last() == Some(&people_ask(PeopleAction::Rename(8, "Іра".into()))), "the typed name is theirs");
                settings_window::people(contacts());
                ok(w(|ui| ui.global::<People>().get_open()) == Some(0), "a person gone is open no more");
                asked.borrow_mut().clear();
                settings_window::agents(AgentsView { can_connect: true, ..Default::default() });
                w(|ui| ui.set_page(9));
            }
            110 => {
                shot("agents-off");
                ok(w(|ui| !ui.global::<Agents>().get_on() && ui.global::<Agents>().get_records().row_count() == 0) == Some(true), "agents have no access at first");
                w(|ui| {
                    let g = ui.global::<Agents>();
                    g.invoke_switch(true);
                    g.invoke_category(1, 2);
                    g.invoke_person(5, 1);
                    g.invoke_limit(2, 2);
                    g.invoke_limit(2, 0);
                    g.invoke_copy(1);
                    g.invoke_copy(2);
                    g.invoke_copy(3);
                });
                let want = [
                    AgentsAction::On(true),
                    AgentsAction::Category(1, Allowed::Name),
                    AgentsAction::Person(5, Allowed::Read),
                    AgentsAction::Limit(2, Some(Allowed::Nothing)),
                    AgentsAction::Limit(2, None),
                    AgentsAction::CopyCommand,
                    AgentsAction::CopySettings,
                    AgentsAction::CopyPrompt,
                ];
                ok(*asked.borrow() == want.map(|a| format!("agents {a:?}")), "each choice asks for its rule");
                settings_window::agents(agents_on());
                settings_window::agents_copied(3);
            }
            111 => {
                shot("agents");
                let g = w(|ui| {
                    let g = ui.global::<Agents>();
                    (g.get_on(), g.get_records().row_count(), g.get_total(), g.get_limits().iter().map(|l| l.level).collect::<Vec<_>>())
                });
                ok(g == Some((true, 2, 5, vec![0, 1, 2])), "what is open and the limits show");
                let mut v = record_view(12);
                (v.title, v.title_by_agent) = ("Реліз 1.4: інсталятор".into(), true);
                settings_window::record_page(Some(v));
                w(|ui| ui.set_page(0));
                asked.borrow_mut().clear();
                w(|ui| ui.invoke_record_title_back(OPENED.into()));
                ok(*asked.borrow() == [format!("title back {OPENED}")], "the title before the agent's can be asked for");
                size(960.0, 600.0);
            }
            112 => {
                shot("record-title-by-agent");
                let mut v = record_view(12);
                (v.note, v.note_news) = ("Оброблено ще раз: текст не змінився. Модель: TinyASR.".into(), true);
                settings_window::record_page(Some(v));
                asked.borrow_mut().clear();
                w(|ui| {
                    ui.invoke_record_note_seen(OPENED.into());
                    ui.set_page(7);
                    ui.invoke_records_model_chosen("parakeet-uk".into());
                });
                ok(*asked.borrow() == [format!("note seen {OPENED}"), "records model parakeet-uk".into()], "Гаразд and the model for the recordings reach the program at once");
                w(|ui| ui.set_page(0));
            }
            113 => {
                shot("record-same-text");
                settings_window::replacements(Err("replacements.json".into()));
                asked.borrow_mut().clear();
                w(|ui| ui.set_page(10));
            }
            114 => {
                ok(w(|ui| ui.global::<Swaps>().get_broken() == "replacements.json") == Some(true), "a list that cannot be read is said to be so");
                shot("swaps-broken");
                settings_window::replacements(Ok(Default::default()));
                shot("swaps-none");
                w(|ui| ui.global::<Swaps>().invoke_add());
            }
            // the row has unfolded
            116 => {
                keys(&["В", "е", "р", "ц", "е", "л", "ь", ",", "v", "\"", "\\", &key(Key::Return), "п", "у", "л", &key(Key::Tab)]);
                ok(swap_rows() == [(vec!["верцель".to_string(), "v\"\\".into(), "пул".into()], String::new())], &format!("what is typed, also when the field is left, becomes variants: {:?}", swap_rows()));
                let _ = w(|ui| {
                    let g = ui.global::<Swaps>();
                    g.invoke_write(0, "Vercel".into());
                    g.invoke_unhear(0, 1);
                    g.invoke_unhear(0, 1);
                    g.set_records(false);
                    g.invoke_switched();
                    g.set_records(true);
                });
                let last = Replacements { dictation: true, records: false, ask: true, list: vec![Swap { heard: vec!["верцель".into()], write: "Vercel".into() }] };
                ok(asked.borrow().last() == Some(&format!("replacements {last:?}")), &format!("the program gets the list as it is now: {:?}", asked.borrow().last()));
                let list = |heard: &[&str], write: &str| Swap { heard: heard.iter().map(|h| h.to_string()).collect(), write: write.into() };
                settings_window::replacements(Ok(Replacements { list: vec![list(&["верцель", "версель", "вер цель"], "Vercel"), list(&["пул реквест", "пул-реквест", "пулреквест", "пул рікваст", "пуль реквест"], "pull request"), list(&["хлода"], "Claude")], ..Default::default() }));
                w(|ui| {
                    let g = ui.global::<Swaps>();
                    g.set_try_text("Хлода створила пул реквест, верцель збере <b>\"C:\\\\нова\"</b>.".into());
                    g.invoke_try("".into());
                });
            }
            117 => {
                shot("swaps");
                let shown = w(|ui| format!("{:?}", ui.global::<Swaps>().get_try_result())).unwrap_or_default();
                ok(["Claude", "pull request", "Vercel"].iter().all(|t| shown.contains(t)) && !shown.contains("верцель"), &format!("the phrase shows how it will be written: {shown}"));
                settings_window::record_page(Some(record_view(12)));
                w(|ui| {
                    ui.set_page(0);
                    ui.set_fixing(5);
                });
            }
            118 => {
                shot("record-words");
                asked.borrow_mut().clear();
                click(WORD_AT.0, WORD_AT.1);
                ok(w(|ui| ui.get_drop() == "word" && ui.get_fixing_word() == "Збірку") == Some(true) && asked.borrow().is_empty(), &format!("a click on a word asks how to write it and plays nothing: {:?}", w(|ui| (ui.get_drop(), ui.get_fixing_word()))));
            }
            119 => {
                shot("record-word");
                keys(&[&key(Key::Escape)]);
                ok(w(|ui| ui.get_drop().is_empty() && ui.get_fixing() == 5) == Some(true), "Esc closes the question first");
                ok(w(|ui| ui.invoke_go_back() && ui.get_fixing() == -1 && ui.get_record_open()) == Some(true), "then the line is as it was");
                w(|ui| ui.set_fixing(5));
                click(WORD_AT.0, WORD_AT.1);
            }
            120 => {
                keys(&["З", "\"", "\\", &key(Key::Return)]);
                ok(swap_rows().first() == Some(&(vec!["збірку".to_string()], "З\"\\".into())) && swap_rows().len() == 4, &format!("the word and how to write it are the first in the list: {:?}", swap_rows().first()));
                ok(w(|ui| ui.get_page()) == Some(10), "which opens");
                size(960.0, 600.0);
            }
            122 => {
                shot("swaps-added");
                settings_window::close();
            }
            123..=129 => whatsnew.step(i - 123, &ok),
            131 => {
                settings_window::open(sample(), record_hooks(asked.clone()), false).unwrap();
                size(960.0, 600.0);
                asked.borrow_mut().clear();
                show_records();
                show_talk();
                w(|ui| ui.set_page(0));
                ok(w(|ui| ui.global::<Summary>().get_state() == 0 && !ui.get_summing()) == Some(true), "a record without its summary's state shows its text");
                settings_window::summary(summary_view(SummaryState::None, 0));
                w(|ui| ui.global::<Summary>().set_open(true));
            }
            132 => {
                shot("record-summary-none");
                ok(w(|ui| ui.get_summing()) == Some(true), "«Підсумок» takes the place of the text");
                w(|ui| ui.global::<Summary>().invoke_make());
                ok(asked.borrow().last().is_some_and(|a| *a == format!("summary {OPENED} {:?}", SummaryAction::Make(None))), "«Зробити підсумок» asks for the open record");
                settings_window::summary(SummaryView { key: "another".into(), ..summary_view(SummaryState::Ready { outdated: false, same: false }, 7) });
                ok(w(|ui| ui.global::<Summary>().get_state()) == Some(1), "the summary of another record is not shown");
                settings_window::summary(summary_view(SummaryState::Working { text: texts::tr("Читаю розмову…").into(), percent: Some(45) }, 0));
            }
            133 => {
                shot("record-summary-reading");
                settings_window::summary(summary_view(SummaryState::Working { text: texts::tr("Пишу підсумок…").into(), percent: None }, 4));
            }
            134 => {
                shot("record-summary-writing");
                settings_window::summary(summary_view(SummaryState::Ready { outdated: false, same: false }, 7));
            }
            135 => {
                shot("record-summary");
                ok(w(|ui| ui.global::<Summary>().get_rows().row_count()) == Some(7), "every point is there");
                for (y, brand_y, detailed) in [(144.0, 164.0, false), (176.0, 200.0, true)] {
                    asked.borrow_mut().clear();
                    click_in((931.0, 109.0), (928.0, 115.0));
                    click_in((830.0, y), (830.0, brand_y));
                    let now = asked.borrow().last().cloned().unwrap_or_default();
                    ok(now == format!("summary {OPENED} {:?}", SummaryAction::Make(Some(detailed))), &format!("«Зробити ще раз» by the mouse, detailed {detailed}: {now}"));
                }
                // the buttons over the text are the summary's here, the text's on the other tab
                for (open, copied, saved) in [
                    (true, format!("summary {OPENED} {:?}", SummaryAction::Copy), format!("summary {OPENED} {:?}", SummaryAction::Save(0))),
                    (false, format!("copy {OPENED}"), format!("save {OPENED} 0")),
                ] {
                    w(|ui| ui.global::<Summary>().set_open(open));
                    asked.borrow_mut().clear();
                    click_in((847.0, 109.0), (832.0, 115.0));
                    click_in((879.0, 109.0), (870.0, 115.0));
                    ok(*asked.borrow() == [copied.clone(), saved.clone()], &format!("copying and saving by the mouse, the summary open {open}: {:?}", asked.borrow()));
                }
                w(|ui| ui.global::<Summary>().set_open(true));
                // one being made is not saved
                settings_window::summary(SummaryView { kept: true, ..summary_view(SummaryState::Working { text: String::new(), percent: Some(45) }, 7) });
                asked.borrow_mut().clear();
                click_in((879.0, 109.0), (870.0, 115.0));
                ok(asked.borrow().is_empty(), &format!("a summary being made cannot be saved: {:?}", asked.borrow()));
                settings_window::summary(summary_view(SummaryState::Ready { outdated: false, same: false }, 7));
                w(|ui| ui.invoke_summary_go(12));
            }
            136 => {
                shot("record-summary-place");
                ok(w(|ui| !ui.get_summing() && ui.get_record_mark() == 12 && ui.get_record_scroll() < 0.0) == Some(true), "a point opens the text at its line");
                w(|ui| ui.global::<Summary>().set_open(true));
                settings_window::summary(summary_view(SummaryState::Ready { outdated: true, same: false }, 7));
            }
            137 => {
                shot("record-summary-old");
                settings_window::summary(summary_view(SummaryState::Failed(texts::trf("Замало вільної відеопам’яті: потрібно {} ГБ, вільно {} ГБ. Закрийте гру чи іншу важку програму.", &[&"3,5", &"1,2"])), 0));
            }
            138 => {
                shot("record-summary-failed");
                settings_window::summary(summary_view(SummaryState::NoModel, 0));
            }
            139 => {
                shot("record-summary-no-model");
                settings_window::summary(summary_view(SummaryState::Ready { outdated: false, same: true }, 7));
                w(|ui| ui.global::<Summary>().invoke_edit(2, 1));
            }
            140 => {
                shot("record-summary-edit");
                asked.borrow_mut().clear();
                keys(&["А", " ", "\"", "\\"]);
                keys(&[&key(Key::Return)]);
                let now = asked.borrow().last().cloned().unwrap_or_default();
                ok(now.contains("Edit") && now.contains("part: Tasks, at: Some(1)") && now.contains(r#"А \"\\"#) && now.contains("speaker:2"), "Enter keeps the point as typed, with its person");
                ok(w(|ui| ui.global::<Summary>().get_editing()) == Some(false), "and closes the editor");
                w(|ui| ui.global::<Summary>().invoke_edit(1, -1));
                keys(&["х", &key(Key::Escape)]);
                ok(asked.borrow().len() == 1 && w(|ui| ui.global::<Summary>().get_editing()) == Some(false), "Esc leaves everything as it was");
                w(|ui| ui.global::<Summary>().invoke_stop());
                ok(asked.borrow().last().is_some_and(|a| a.ends_with("Stop")), "«Гаразд» after the same summary");
                settings_window::summary(summary_choice());
            }
            141 => {
                shot("record-summary-choose");
                let rows = || w(|ui| ui.global::<Summary>().get_changes().iter().map(|r| (r.n, r.heading.to_string(), r.keeps_old)).collect::<Vec<_>>()).unwrap();
                let shown = rows();
                ok(shown.iter().map(|r| r.0).collect::<Vec<_>>() == [1, 2, 3] && !shown[0].1.is_empty() && shown[1].1.is_empty(), "only what changed, under its heading");
                ok(shown[0].2 && !shown[1].2 && !shown[2].2 && w(|ui| ui.global::<Summary>().get_mixed()) == Some(true), "the user's own words are picked already");
                asked.borrow_mut().clear();
                w(|ui| {
                    ui.global::<Summary>().invoke_pick(3, true);
                    ui.global::<Summary>().invoke_choose_picked();
                    ui.global::<Summary>().invoke_choose(true);
                    ui.global::<Summary>().invoke_choose(false);
                    ui.global::<Summary>().set_only_changes(false);
                    ui.global::<Summary>().invoke_only_changes_toggled();
                });
                let want = [SummaryAction::TakePicked(vec![false, true, false, true]), SummaryAction::TakeNew, SummaryAction::KeepOld].map(|a| format!("summary {OPENED} {a:?}"));
                ok(*asked.borrow() == want, "the picks, all of the new and all of the old");
                ok(rows().len() == 4, "the same ones too");
            }
            142 => {
                shot("record-summary-choose-all");
                settings_window::record_page(Some(settings_window::RecordView { key: "next".into(), ..talk_view() }));
                ok(w(|ui| ui.global::<Summary>().get_rows().row_count() == 0 && !ui.get_summing()) == Some(true), "another record shows nothing of the last one's summary");
                w(|ui| ui.global::<Summary>().set_open(false));
                settings_window::record_page(None);
                settings_window::people(contacts());
                settings_window::summary_rules(SummaryRulesView { detailed: false, model: false, categories: vec![1], people: vec![(4, true), (5, false)] });
                w(|ui| ui.set_records_settings(true));
                // the third tab
                click_in((if english { 326.0 } else { 314.0 }, 148.0), (if english { 345.0 } else { 339.0 }, 154.0));
            }
            143 => {
                shot("records-settings-summaries");
                asked.borrow_mut().clear();
                let levels = |c: bool| w(|ui| if c { ui.global::<SummaryRules>().get_categories() } else { ui.global::<SummaryRules>().get_people() }.iter().map(|r| (r.id, r.level)).collect::<Vec<_>>()).unwrap();
                ok(levels(true).contains(&(1, 1)) && levels(true).contains(&(2, 0)) && levels(false) == [(4, 1), (5, 2), (6, 0), (7, 0)], "each rule at its category and person");
                w(|ui| {
                    ui.global::<SummaryRules>().invoke_detail(true);
                    ui.global::<SummaryRules>().invoke_category(2, 1);
                    ui.global::<SummaryRules>().invoke_person(4, 0);
                });
                let want = [SummaryRule::Detailed(true), SummaryRule::Category(2, true), SummaryRule::Person(4, None)].map(|a| format!("rule {a:?}"));
                ok(*asked.borrow() == want, "the rules asked for");
                w(|ui| ui.set_records_settings(false));
                language_models();
                w(|ui| ui.invoke_summary_models());
            }
            144 => {
                shot("models-summaries");
                ok(w(|ui| ui.get_page() == 7 && ui.get_model_open() == "qwen3.5-4b") == Some(true), "«Вибрати модель» leads to the first one that writes summaries");
                w(|ui| ui.set_model_open("gguf".into()));
            }
            145 => {
                shot("models-own-file");
                asked.borrow_mut().clear();
                w(|ui| ui.invoke_summary_model_chosen("gguf".into()));
                ok(*asked.borrow() == ["summary model gguf"], "a file of the user's own is chosen");
                w(|ui| ui.set_page(5));
                settings_window::data_folder(data_view(DataState::Idle, false));
            }
            146 => {
                shot("system-data-folder");
                ok(w(|ui| ui.global::<DataFolder>().get_path().contains("AppData") && !ui.global::<DataFolder>().get_custom()) == Some(true), "the usual folder, nothing to give back");
                settings_window::data_folder(data_view(DataState::Ask { cloud: false }, false));
            }
            147 => {
                shot("data-move-ask");
                asked.borrow_mut().clear();
                w(|ui| ui.global::<DataFolder>().invoke_go());
                ok(*asked.borrow() == [format!("data {:?}", DataAction::Move)], "«Перенести» asks for the move");
                settings_window::data_folder(data_view(DataState::Ask { cloud: true }, false));
            }
            148 => {
                shot("data-move-cloud");
                settings_window::data_folder(data_view(DataState::Found, false));
            }
            149 => {
                shot("data-move-found");
                asked.borrow_mut().clear();
                w(|ui| ui.global::<DataFolder>().invoke_use_there());
                ok(*asked.borrow() == [format!("data {:?}", DataAction::Use)], "the data found is used");
                settings_window::data_folder(data_view(DataState::Moving(42.0), false));
            }
            150 => {
                shot("data-move-progress");
                ok(w(|ui| ui.global::<DataFolder>().get_state() == 7 && ui.global::<DataFolder>().get_percent() == 42.0) == Some(true), "the copy shows how far it is");
                asked.borrow_mut().clear();
                w(|ui| ui.global::<DataFolder>().invoke_stop());
                ok(*asked.borrow() == [format!("data {:?}", DataAction::Stop)], "«Скасувати» stops the copy");
                settings_window::data_folder(data_view(DataState::Moved(false), true));
            }
            151 => {
                shot("data-moved");
                asked.borrow_mut().clear();
                w(|ui| {
                    ui.global::<DataFolder>().invoke_seen();
                    ui.global::<DataFolder>().invoke_back();
                });
                ok(*asked.borrow() == [format!("data {:?}", DataAction::Seen), format!("data {:?}", DataAction::Back)], "closed; the usual folder asked back");
                settings_window::data_folder(data_view(DataState::Failed("D:\\Movo\\records\\a.wav: Відмовлено в доступі.".into()), true));
            }
            152 => {
                shot("data-move-failed");
                settings_window::data_folder(data_view(DataState::Idle, false));
                show_rows_of_unsure();
                w(|ui| ui.set_page(0));
            }
            154 => {
                shot("record-unsure");
                asked.borrow_mut().clear();
                w(|ui| ui.global::<Unsure>().set_open(true));
            }
            156 => {
                shot("record-unsure-asked");
                keys(&["\"", "\\", "л"]);
                w(|ui| ui.global::<Unsure>().invoke_cut(true, 1));
                keys(&[&key(Key::Return)]);
                let said = asked.borrow().clone();
                let words = settings_window::WordAnswer::Write { keys: vec!["a".into(), "c".into()], write: "\"\\л".into() };
                ok(said.first().is_some_and(|a| a.ends_with(&format!("{words:?}"))) && said.last().is_some_and(|a| a.starts_with("replacements") && a.contains("лендос") && !a.contains("lindos")), &format!("Enter corrects what is left of the question and keeps it in Заміни: {said:?}"));
                ok(w(|ui| !ui.global::<Unsure>().get_note().is_empty() && !ui.global::<Unsure>().get_left().is_empty() && !ui.global::<Unsure>().get_open()) == Some(true), "the answer is told and the next question waits");
                settings_window::record_page(Some(unsure_view(true)));
            }
            158 => {
                shot("record-unsure-done");
                w(|ui| {
                    ui.global::<Unsure>().set_note("".into());
                    ui.global::<Unsure>().set_open(true);
                });
                asked.borrow_mut().clear();
                ok(w(|ui| ui.global::<Unsure>().get_top().known == "Vercel") == Some(true), "then a word like one of the user's");
            }
            160 => {
                shot("record-unsure-known");
                w(|ui| ui.global::<Unsure>().invoke_leave(true));
                ok(asked.borrow().len() == 1 && asked.borrow()[0].ends_with(&format!("{:?}", settings_window::WordAnswer::Leave(vec!["b".into()]))), &format!("«Ні» leaves the word: {:?}", asked.borrow()));
                ok(w(|ui| ui.global::<Unsure>().get_left().is_empty() && ui.global::<Unsure>().get_note().is_empty()) == Some(true), "nothing left to ask");
            }
            161 => {
                asked.borrow_mut().clear();
                click_in(MARK_AT, (677.0, 183.0));
                ok(w(|ui| ui.get_drop() == "unsure" && ui.global::<Unsure>().get_word().fixed) == Some(true) && asked.borrow().is_empty(), &format!("a click on a corrected word tells what was heard and plays nothing: {:?}", asked.borrow()));
                shot("record-unsure-word");
                w(|ui| ui.global::<Unsure>().invoke_back());
                ok(asked.borrow().len() == 1 && asked.borrow()[0].contains("Back(\"a\")"), &format!("it goes back: {:?}", asked.borrow()));
                asked.borrow_mut().clear();
                w(|ui| {
                    ui.set_drop("".into());
                    ok(ui.global::<Unsure>().invoke_pick(2, 0), "an everyday word is asked about by a click");
                    ui.set_drop("unsure".into());
                });
            }
            162 => {
                shot("record-unsure-everyday");
                w(|ui| {
                    ui.global::<Unsure>().set_word_write("на".into());
                    ui.global::<Unsure>().invoke_keep(false);
                });
                ok(asked.borrow().len() == 1 && asked.borrow()[0].contains("[\"d\"]"), &format!("and corrected here only, not in Заміни: {:?}", asked.borrow()));
                w(|ui| ui.set_drop("".into()));
            }
            // the question over the window has gone
            163 => {
                asked.borrow_mut().clear();
                click_in(BESIDE_MARK, (720.0, 191.0));
                ok(asked.borrow().iter().any(|a| a.contains("FromLine")), &format!("a click beside the word plays the line: {:?}", asked.borrow()));
                w(|ui| {
                    ui.set_remember(true);
                    ui.set_page(11);
                });
                settings_window::dictations(vec![]);
            }
            165 => {
                shot("dictations-empty");
                ok(rows_of_dictations().is_empty(), "nothing dictated yet");
                settings_window::dictations(said(1));
            }
            167 => {
                shot("dictations-one");
                ok(rows_of_dictations() == [(1, false)], "a dictation comes to the open page");
                settings_window::dictations(said(5));
            }
            169 => {
                shot("dictations");
                ok(rows_of_dictations().iter().map(|r| r.0).eq([5, 4, 3, 2, 1]), "the last five, the newest first");
                asked.borrow_mut().clear();
                click(COPY_AT.0, COPY_AT.1);
                ok(*asked.borrow() == ["copy dictation 5"], &format!("Копіювати asks for its text: {:?}", asked.borrow()));
                settings_window::dictation_copied(5);
            }
            170 => {
                shot("dictations-copied");
                ok(rows_of_dictations()[0] == (5, true), "the button says it is copied");
                settings_window::dictations(said(6));
            }
            172 => {
                shot("dictations-long");
                ok(rows_of_dictations().iter().map(|r| r.0).eq([6, 5, 4, 3, 2]), "the sixth takes the place of the first");
                ok(w(|ui| ui.global::<Dictations>().get_room()) == Some(true), "five with long ones fit the smallest window");
            }
            173 => {
                ok(rows_of_dictations()[1] == (5, false), "«Скопійовано» was there for a moment");
                w(|ui| ui.set_remember(false));
                settings_window::dictations(vec![]);
            }
            174 => {
                shot("dictations-off");
                ok(rows_of_dictations().is_empty(), "switched off: the texts are gone");
                w(|ui| ui.set_remember(true));
                size(1920.0, 1080.0);
                settings_window::dictations(said(6));
            }
            176 => {
                shot("dictations-wide");
                size(960.0, 600.0);
                show_models(None);
                settings_window::summary_server(ServerView { hide_names: true, ..Default::default() });
                w(|ui| ui.set_page(0));
                show_talk();
                settings_window::summary(summary_view(SummaryState::NoModel, 0));
                w(|ui| ui.global::<Summary>().set_open(true));
            }
            178 => {
                shot("record-summary-no-server");
                asked.borrow_mut().clear();
                w(|ui| ui.invoke_summary_models());
            }
            180 => {
                shot("models-server");
                ok(w(|ui| ui.get_page() == 7 && ui.get_model_open() == "server") == Some(true), "«Під’єднати» leads to the server for summaries");
                ok(asked.borrow().last() == Some(&page_of(0, true)), &format!("the page tells it is there: {:?}", asked.borrow()));
                asked.borrow_mut().clear();
                w(|ui| {
                    let g = ui.global::<SummaryServer>();
                    g.set_key("sk-Marker".into());
                    g.invoke_check();
                });
                let said = asked.borrow().clone();
                ok(said.len() == 1 && said[0].starts_with("server Check { tab: 0, place: Known") && !said[0].contains("Marker"), &format!("the key is given to the program and never printed: {said:?}"));
                settings_window::summary_server(ServerView { said: texts::tr("Ключ не підійшов. Перевірте, чи скопійовано його повністю.").into(), wrong: true, hide_names: true, ..Default::default() });
            }
            182 => {
                shot("models-server-refused");
                ok(w(|ui| ui.global::<SummaryServer>().get_key() == "sk-Marker") == Some(true), "a key that did not work stays to be corrected");
                settings_window::summary_server(cloud_server());
            }
            184 => {
                shot("models-server-service");
                ok(w(|ui| ui.global::<SummaryServer>().get_key().is_empty()) == Some(true), "a key that is saved leaves the window");
                asked.borrow_mut().clear();
                w(|ui| {
                    let g = ui.global::<SummaryServer>();
                    g.invoke_model_chosen(1);
                    g.invoke_names_toggled(false);
                    g.invoke_disconnect();
                });
                let want = [ServerAction::Model(1), ServerAction::HideNames(false), ServerAction::Disconnect].map(|a| format!("server {a:?}"));
                ok(*asked.borrow() == want, &format!("the model, the names and «Від’єднати» are asked for: {:?}", asked.borrow()));
                w(|ui| ui.global::<SummaryServer>().invoke_edit());
            }
            186 => {
                shot("models-server-replace-key");
                asked.borrow_mut().clear();
                settings_window::summary_server(ServerView { hide_names: true, busy: ServerBusy::Finding, find: true, ports: PORTS.into(), ..Default::default() });
                w(|ui| ui.global::<SummaryServer>().set_tab(4));
            }
            188 => {
                shot("models-server-looking");
                ok(asked.borrow().last() == Some(&page_of(4, true)), &format!("the own server's tab is told, so that the search starts: {:?}", asked.borrow()));
                settings_window::summary_server(own_servers(true));
            }
            190 => {
                shot("models-server-found");
                asked.borrow_mut().clear();
                w(|ui| ui.global::<SummaryServer>().invoke_check());
                w(|ui| {
                    let g = ui.global::<SummaryServer>();
                    g.invoke_pick("".into());
                    g.set_address("https://a.example/v1".into());
                    g.invoke_check();
                });
                let said = asked.borrow().clone();
                ok(said.len() == 2 && said[0].contains("Address(\"http://127.0.0.1:1234/v1\")") && said[1].contains("Address(\"https://a.example/v1\")"), &format!("one found, then another address: {said:?}"));
            }
            192 => {
                shot("models-server-address");
                settings_window::summary_server(own_servers(false));
            }
            194 => {
                shot("models-server-none-found");
                settings_window::summary_server(ServerView { connected: Some(OWN_TAB), name: "LM Studio".into(), local: true, models: vec!["qwen3.5-9b".into()], model: Some(0), done: true, ..own_servers(true) });
            }
            196 => {
                shot("models-server-own");
                settings_window::summary_server(ServerView { found: None, busy: ServerBusy::Finding, ..own_connected() });
                w(|ui| ui.global::<SummaryServer>().invoke_edit());
            }
            198 => {
                settings_window::summary_server(own_connected());
                asked.borrow_mut().clear();
                w(|ui| {
                    let g = ui.global::<SummaryServer>();
                    g.set_key("sk-Marker".into());
                    g.invoke_check();
                });
                let said = asked.borrow().clone();
                ok(said.len() == 1 && said[0].contains("Address(\"https://a.example/v1\")"), &format!("«Змінити» stays on the connected server when the search ends, and the key goes there: {said:?}"));
            }
            200 => {
                shot("models-server-change");
                settings_window::summary_server(many_models());
            }
            202 => click_in((775.0, 217.0), (775.0, 223.0)),
            204 => {
                shot("models-server-models");
                keys(&["S", "o", "n", "n", "e", "t"]);
            }
            206 => {
                shot("models-server-models-search");
                asked.borrow_mut().clear();
                click_in((775.0, 295.0), (775.0, 310.0));
                ok(asked.borrow().last() == Some(&format!("server {:?}", ServerAction::Model(SONNET))), &format!("what is typed narrows the list, a click takes the one that is left: {:?}", asked.borrow()));
            }
            208 => {
                ok(w(|ui| ui.global::<SummaryServer>().get_model()) == Some(SONNET as i32), "the list closes with the model chosen");
                w(|ui| ui.set_page(0));
                settings_window::summary(summary_view(SummaryState::None, 0));
                settings_window::server_question(ServerQuestion { of: "a names:false".into(), name: "OpenAI".into(), names: false, passes: false });
            }
            210 => {
                shot("record-summary-ask");
                asked.borrow_mut().clear();
                keys(&[&key(Key::Escape)]);
                ok(w(|ui| ui.global::<SummaryServer>().get_asking()) == Some(false) && asked.borrow().is_empty(), "Esc sends nothing");
                settings_window::server_question(ServerQuestion { of: "b".into(), name: "WR LLM Aggregator".into(), names: true, passes: true });
            }
            212 => {
                shot("record-summary-ask-passes");
                w(|ui| ui.global::<SummaryServer>().invoke_agree());
                ok(asked.borrow().last() == Some(&format!("server {:?}", ServerAction::Agree("b".into()))), "the yes is for what was asked");
                w(|ui| ui.global::<SummaryServer>().set_asking(false));
                settings_window::summary(SummaryView { by: "OpenAI".into(), ..summary_view(SummaryState::Ready { outdated: false, same: false }, 4) });
            }
            214 => {
                shot("record-summary-by-server");
                settings_window::summary(summary_view(SummaryState::ServerFailed(texts::trf("{} не приймає ключ. Перевірте його в налаштуваннях сервера.", &[&"OpenAI"])), 0));
            }
            216 => {
                shot("record-summary-server-failed");
                settings_window::record_page(None);
                w(|ui| ui.set_records_settings(true));
            }
            218 => {
                shot("records-settings-no-summaries");
                w(|ui| ui.set_records_settings(false));
                settings_window::record_page(Some(record_view(4)));
            }
            // the question before a record is deleted, by the keyboard alone
            220 => {
                asked.borrow_mut().clear();
                w(|ui| ui.set_confirm_delete(true));
            }
            222 => keys(&[&key(Key::Return)]),
            223 => {
                ok(w(|ui| ui.get_confirm_delete()) == Some(false) && deeds(&asked).is_empty(), "the question begins on Скасувати: Enter deletes nothing");
                w(|ui| ui.set_confirm_delete(true));
            }
            225 => keys(&[&key(Key::Escape)]),
            226 => {
                ok(w(|ui| !ui.get_confirm_delete() && ui.get_record_open()) == Some(true) && deeds(&asked).is_empty(), "Esc closes the question alone, the record stays open");
                w(|ui| ui.set_confirm_delete(true));
            }
            228 => {
                let tab = key(Key::Tab);
                keys(&[tab.as_str(); 23]);
                keys(&[&key(Key::Escape)]);
            }
            229 => {
                ok(w(|ui| !ui.get_confirm_delete() && ui.get_record_open()) == Some(true) && deeds(&asked).is_empty(), "Tab goes round inside the question");
                w(|ui| ui.set_confirm_delete(true));
            }
            231 => keys(&[&key(Key::Tab), &key(Key::Return)]),
            232 => {
                ok(deeds(&asked) == [format!("delete {OPENED}")], &format!("Видалити is the next one after Скасувати: {:?}", deeds(&asked)));
                settings_window::record_page(None);
                LOOK_SAVED.set(None);
                w(|ui| ui.set_page(5));
            }
            // the other look and back, with the window open
            234 => {
                shot("look-before");
                w(|ui| {
                    ui.set_look(1 - look as i32);
                    ui.invoke_edited();
                });
            }
            237 => {
                shot("look-other");
                ok(w(|ui| ui.global::<settings_window::Wear>().get_brand()) == Some(!brand), "the open window wears the other look at once");
                let dark = w(|ui| ui.global::<settings_window::Wear>().get_dark());
                ok(accent::dark_frame() == dark, &format!("the title bar goes with it: {:?}, dark {dark:?}", accent::dark_frame()));
                accent::frame_changed_past_the_window();
                ok(accent::dark_frame() == dark, "and stays when Windows changes a setting");
                ok(LOOK_SAVED.get() == Some(1 - look), "the look chosen is saved");
                w(|ui| {
                    ui.set_look(look as i32);
                    ui.invoke_edited();
                });
            }
            240 => {
                shot("look-back");
                ok(LOOK_SAVED.get() == Some(look), "and back");
                size(960.0, 900.0);
                w(|ui| {
                    ui.set_emoji_ready(true);
                    ui.set_emoji(false);
                    ui.set_overlay(false);
                    ui.set_page(2);
                });
            }
            242 => {
                shot("text-emoji-off");
                w(|ui| ui.set_page(4));
            }
            244 => {
                shot("pill-off");
                size(960.0, 600.0);
                w(|ui| ui.set_page(0));
            }
            // a change of the page closes the dialog
            245 => { w(|ui| ui.set_records_settings(true)); }
            247 => keys(&[&key(Key::Tab)]),
            248 => {
                shot("records-settings-keys-1");
                keys(&[&key(Key::Tab)]);
            }
            250 => {
                shot("records-settings-keys-2");
                settings_window::close();
            }
            252 => {
                ok(!settings_window::is_open(), "closed");
                let f = fails.borrow();
                println!("{}", if f.is_empty() { "all passed".to_string() } else { format!("FAILED: {f:?}") });
                std::process::exit(if f.is_empty() { 0 } else { 1 });
            }
            _ => {}
        }
    });
    slint::run_event_loop_until_quit().unwrap();
}

/// «Копіювати» of the first dictation in a window 960 × 600, on the button in both languages.
const COPY_AT: (f32, f32) = (880.0, 143.0);

/// The last five of `count` invented dictations, the newest first.
fn said(count: i32) -> Vec<(i32, String)> {
    let texts = [
        "Дякую, ти мене дуже виручила",
        "Заїду по них завтра після шостої, тільки напиши адресу",
        "Перевір, будь ласка, рахунок за грудень. Там двічі порахували доставку, а знижки немає зовсім. Якщо не помиляюся, має бути на триста гривень менше, але краще глянь сама й напиши їм до п'ятниці",
        "Зустріч переносимо на середу, о пів на третю",
        "Папка \"C:\\нова\" & «Ціна» <b>м'ята</b>",
    ];
    let long = "Слово за словом виходить дуже довгий текст, який на сторінку не вміститься. ".repeat(80);
    (1..=count).rev().take(5).map(|i| (i, texts.get(i as usize - 1).map_or(long.clone(), |t| t.to_string()))).collect()
}

/// (id, just copied) of the dictations on the page.
fn rows_of_dictations() -> Vec<(i32, bool)> {
    settings_window::with_window(|ui| ui.global::<Dictations>().get_rows().iter().map(|r| (r.id, r.copied)).collect()).unwrap_or_default()
}

const PORTS: &str = "1234, 11434, 8080, 8000";

/// What the page of the server tells: it is on the screen, on this tab, with its form.
fn page_of(tab: usize, form: bool) -> String {
    format!("server {:?}", ServerAction::Page { shown: true, tab, form })
}

/// OpenAI just connected.
fn cloud_server() -> ServerView {
    ServerView {
        connected: Some(0),
        name: "OpenAI".into(),
        has_key: true,
        models: vec!["gpt-5".into(), "gpt-5-mini".into()],
        model: Some(1),
        hide_names: true,
        said: texts::trf("{} відповідає. Можна робити підсумки.", &[&"OpenAI"]),
        done: true,
        ..Default::default()
    }
}

/// An own server elsewhere is connected, and two run on this PC.
fn own_connected() -> ServerView {
    ServerView { connected: Some(OWN_TAB), name: "a.example".into(), address: "https://a.example/v1".into(), has_key: true, models: vec!["m".into()], model: Some(0), ..own_servers(true) }
}

/// The place of the only Sonnet in `many_models`.
const SONNET: usize = 240;

/// OpenRouter with as many models as it has.
fn many_models() -> ServerView {
    let models = (0..300).map(|i| if i == SONNET { "Anthropic: Claude Sonnet 5.6".into() } else { format!("{}: Model {i}", ["OpenAI", "Google", "Qwen", "Mistral"][i % 4]) }).collect();
    ServerView { connected: Some(2), name: "OpenRouter".into(), has_key: true, models, model: Some(2), hide_names: true, done: true, ..Default::default() }
}

/// The search is over: two servers on this PC, or none.
fn own_servers(some: bool) -> ServerView {
    let row = |name: &str, port: u16, n: usize| (format!("http://127.0.0.1:{port}/v1"), name.to_string(), texts::trf("порт {} · моделей: {}", &[&port, &n]));
    let found = if some { vec![row("LM Studio", 1234, 3), row("Ollama", 11434, 1)] } else { vec![] };
    ServerView { hide_names: true, find: true, ports: PORTS.into(), found: Some(found), ..Default::default() }
}

/// The data folder as the program tells it: the usual one, or `D:\Movo` after a move.
fn data_view(state: DataState, moved: bool) -> DataView {
    let usual = if texts::current() == texts::Lang::En { "C:\\Users\\Olena\\AppData\\Roaming\\Movo" } else { "C:\\Users\\Олена\\AppData\\Roaming\\Movo" };
    let found = matches!(state, DataState::Found);
    DataView {
        path: if moved { "D:\\Movo".into() } else { usual.into() },
        custom: moved,
        to: if matches!(state, DataState::Ask { cloud: true }) { usual.replace("AppData\\Roaming", "OneDrive") } else { "D:\\Movo".into() },
        records: if found { 37 } else { 214 },
        sizes: if found { ["210 МБ".into(), "2,6 ГБ".into(), String::new(), String::new()] } else { ["1,4 ГБ".into(), "3,2 ГБ".into(), "12 МБ".into(), "4,6 ГБ".into()] },
        free: "312 ГБ".into(),
        state,
    }
}

/// The promo tours: a scripted pointer, one snapshot per frame.
mod tour {
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use slint::platform::{Key, PointerEventButton, WindowEvent};
    use slint::{ComponentHandle, LogicalPosition};

    use super::moves;

    const FPS: u32 = 30;

    /// One tour: its length, where the pointer is at a frame (window logical pixels; between two points it eases in
    /// and out), left button down / up frames, and what the program does at a frame.
    struct Script {
        length: u32,
        path: &'static [(u32, f32, f32)],
        presses: &'static [(u32, bool)],
        /// the «Що нового» window is recorded instead of the settings window
        whatsnew: bool,
        at: Box<dyn Fn(u32)>,
    }

    /// Learn a button, then move and resize the pill, Save.
    mod settings {
        pub const LENGTH: u32 = 350;
        pub const PATH: &[(u32, f32, f32)] = &[
            (0, 612.0, 440.0),
            (8, 612.0, 440.0),
            (30, 90.0, 79.0),
            (36, 90.0, 79.0),
            (58, 829.0, 46.0),
            (64, 829.0, 46.0),
            (82, 752.0, 220.0),
            (150, 752.0, 220.0),
            (172, 90.0, 194.0),
            (176, 90.0, 194.0),
            (193, 403.0, 122.0),
            (198, 403.0, 122.0),
            (220, 672.0, 349.0),
            (224, 672.0, 349.0),
            (252, 732.0, 349.0),
            (266, 702.0, 402.0),
            (270, 702.0, 402.0),
            (294, 756.0, 402.0),
            (310, 843.0, 512.0),
            (LENGTH, 843.0, 512.0),
        ];
        pub const PRESSES: &[(u32, bool)] = &[
            (32, true), (34, false),
            (60, true), (62, false),
            (174, true), (176, false),
            (195, true), (197, false),
            (222, true), (254, false),
            (268, true), (296, false),
            (312, true), (314, false),
        ];
        /// The learned button: first press, second press, learned.
        pub const LEARN: (u32, u32, u32) = (80, 106, 116);
    }

    /// The records list: open the newest record, rename a speaker.
    mod records {
        pub const LENGTH: u32 = 250;
        pub const PATH: &[(u32, f32, f32)] = &[
            (0, 612.0, 440.0),
            (10, 612.0, 440.0),
            (32, 420.0, 80.0),
            (38, 420.0, 80.0),
            (100, 420.0, 80.0),
            (120, 294.0, 106.0),
            (126, 294.0, 106.0),
            (150, 330.0, 190.0),
            (LENGTH, 330.0, 190.0),
        ];
        pub const PRESSES: &[(u32, bool)] = &[(34, true), (36, false), (122, true), (124, false)];
        /// Frames the new name is typed at, one letter each, then Enter.
        pub const TYPE_FROM: u32 = 140;
        pub const TYPE_STEP: u32 = 5;
    }

    /// Segments switched there and back: the text and the summary of a record, then two rules of Агенти.
    mod segments {
        pub const LENGTH: u32 = 225;
        pub const PATH: &[(u32, f32, f32)] = &[
            (0, 600.0, 250.0),
            (6, 600.0, 250.0),
            (22, 545.0, 113.0),
            (46, 545.0, 113.0),
            (56, 477.0, 113.0),
            (80, 477.0, 113.0),
            (98, 72.0, 129.0),
            (106, 72.0, 129.0),
            (126, 695.0, 203.0),
            (150, 695.0, 203.0),
            (162, 850.0, 203.0),
            (184, 850.0, 203.0),
            (194, 850.0, 243.0),
            (LENGTH, 850.0, 243.0),
        ];
        pub const PRESSES: &[(u32, bool)] =
            &[(26, true), (28, false), (60, true), (62, false), (102, true), (104, false), (130, true), (132, false), (164, true), (166, false), (196, true), (198, false)];
        /// The program answers the rules this much after the press is let go.
        pub const ANSWERS: [u32; 3] = [134, 168, 200];
    }

    /// Текст: switch «Підлаштовувати текст під поле» on.
    mod text {
        pub const LENGTH: u32 = 110;
        pub const PATH: &[(u32, f32, f32)] = &[(0, 560.0, 330.0), (10, 560.0, 330.0), (36, 850.0, 90.0), (LENGTH, 850.0, 90.0)];
        pub const PRESSES: &[(u32, bool)] = &[(40, true), (42, false)];
    }

    /// A record processed again: Обробити ще раз, two voices besides the user's, Обробити; processing, then the
    /// text with three speakers.
    mod retry {
        pub const LENGTH: u32 = 210;
        pub const PATH: &[(u32, f32, f32)] = &[
            (0, 560.0, 330.0),
            (8, 560.0, 330.0),
            (52, 725.0, 61.0),
            (58, 725.0, 61.0),
            (80, 536.0, 146.0),
            (86, 536.0, 146.0),
            (104, 706.0, 146.0),
            (LENGTH, 706.0, 146.0),
        ];
        pub const PRESSES: &[(u32, bool)] = &[(54, true), (56, false), (82, true), (84, false), (106, true), (108, false)];
        /// Processing from the click on Обробити, the new text at DONE.
        pub const PROCESSING: u32 = 109;
        pub const DONE: u32 = 150;
    }

    /// A new version ready: the bar at the bottom, Що нового.
    mod update {
        pub const LENGTH: u32 = 100;
        pub const PATH: &[(u32, f32, f32)] = &[(0, 560.0, 300.0), (10, 560.0, 300.0), (38, 356.0, 512.0), (LENGTH, 356.0, 512.0)];
        pub const PRESSES: &[(u32, bool)] = &[(42, true), (44, false)];
    }

    /// «Що нового» before the update: the notes scrolled down to the older version, then the pointer on Оновити й
    /// перезапустити.
    mod news {
        pub const LENGTH: u32 = 150;
        pub const PATH: &[(u32, f32, f32)] = &[(0, 240.0, 300.0), (10, 240.0, 300.0), (24, 260.0, 330.0), (90, 260.0, 330.0), (116, 366.0, 482.0), (LENGTH, 366.0, 482.0)];
        pub const PRESSES: &[(u32, bool)] = &[];
        /// The wheel turns from frame to frame, this far each.
        pub const SCROLL: (u32, u32, f32) = (28, 84, -10.0);
    }

    /// Who promised what: a word typed into the search, its line found in the open record and played.
    mod promise {
        pub const LENGTH: u32 = 130;
        pub const PATH: &[(u32, f32, f32)] = &[(0, 330.0, 74.0), (28, 330.0, 74.0), (54, 580.0, 356.0), (LENGTH, 580.0, 356.0)];
        pub const PRESSES: &[(u32, bool)] = &[(2, true), (4, false), (62, true), (64, false)];
        /// The word is typed from here, a letter every so many frames; the program answers a little after the last.
        pub const TYPE: (u32, u32) = (7, 3);
        pub const FOUND: u32 = 27;
        pub const PLAY: u32 = 63;
    }

    /// A record playing: the marked line moves on, another line is clicked, then «Мовець 1» is named from the list.
    mod talk {
        pub const LENGTH: u32 = 250;
        pub const PATH: &[(u32, f32, f32)] = &[(0, 800.0, 470.0), (40, 800.0, 470.0), (66, 624.0, 397.0), (120, 624.0, 397.0), (156, 556.0, 134.0), (172, 556.0, 134.0), (196, 552.0, 210.0), (208, 552.0, 210.0), (236, 720.0, 330.0), (LENGTH, 720.0, 330.0)];
        pub const PRESSES: &[(u32, bool)] = &[(72, true), (74, false), (164, true), (166, false), (200, true), (202, false)];
        /// Heard at the start, then from the clicked line (its number) at a frame.
        pub const FROM: f32 = 20.8;
        pub const JUMP: (u32, usize) = (74, 5);
        pub const NAMED: u32 = 202;
    }

    /// Заміни: a phrase typed into «Перевірити», the word put right under it.
    mod swaps {
        pub const LENGTH: u32 = 120;
        pub const PATH: &[(u32, f32, f32)] = &[(0, 600.0, 339.0), (LENGTH, 600.0, 339.0)];
        pub const PRESSES: &[(u32, bool)] = &[(2, true), (4, false)];
        pub const TYPE: (u32, u32) = (10, 2);
    }

    /// Люди: a new person, their name typed, a category given.
    mod people {
        pub const LENGTH: u32 = 175;
        pub const PATH: &[(u32, f32, f32)] = &[(0, 700.0, 300.0), (40, 899.0, 25.0), (78, 899.0, 25.0), (96, 502.0, 146.0), (LENGTH, 502.0, 146.0)];
        pub const PRESSES: &[(u32, bool)] = &[(44, true), (46, false), (98, true), (100, false)];
        pub const ADDED: u32 = 47;
        pub const TYPE: (u32, u32) = (56, 4);
        pub const NAMED: u32 = 82;
        pub const PUT: u32 = 101;
    }

    /// The records of one person: chosen in the list «Усі люди», which closes then.
    mod filter {
        pub const LENGTH: u32 = 160;
        pub const PATH: &[(u32, f32, f32)] = &[(0, 600.0, 300.0), (40, 374.0, 105.0), (52, 374.0, 105.0), (80, 370.0, 240.0), (96, 370.0, 240.0), (122, 330.0, 200.0), (LENGTH, 330.0, 200.0)];
        pub const PRESSES: &[(u32, bool)] = &[(44, true), (46, false), (84, true), (86, false)];
        pub const CLOSE: u32 = 102;
    }

    /// A record processed again: its progress, then both texts, one line kept as it was, the choice saved.
    mod compare {
        pub const LENGTH: u32 = 185;
        pub const PATH: &[(u32, f32, f32)] = &[(0, 700.0, 330.0), (60, 700.0, 330.0), (92, 562.0, 449.0), (108, 562.0, 449.0), (136, 868.0, 562.0), (LENGTH, 868.0, 562.0)];
        pub const PRESSES: &[(u32, bool)] = &[(98, true), (100, false), (142, true), (144, false)];
        pub const DONE: u32 = 40;
        pub const SAVED: u32 = 145;
    }

    /// Моделі: Parakeet UK downloaded (faster than in life) and used for the recordings.
    mod models {
        pub const LENGTH: u32 = 155;
        pub const PATH: &[(u32, f32, f32)] = &[(0, 640.0, 420.0), (36, 480.0, 340.0), (96, 480.0, 340.0), (108, 500.0, 340.0), (LENGTH, 500.0, 340.0)];
        pub const PRESSES: &[(u32, bool)] = &[(40, true), (42, false), (114, true), (116, false)];
        /// Downloading from, until.
        pub const LOAD: (u32, u32) = (43, 94);
        pub const USED: u32 = 117;
    }

    /// A word heard wrong: the line's pencil, the word, how to write it; «Заміни» opens with it.
    mod word {
        pub const LENGTH: u32 = 215;
        pub const PATH: &[(u32, f32, f32)] = &[(0, 700.0, 330.0), (40, 922.0, 225.0), (52, 922.0, 225.0), (74, 681.0, 243.0), (120, 681.0, 243.0), (142, 600.0, 339.0), (LENGTH, 600.0, 339.0)];
        pub const PRESSES: &[(u32, bool)] = &[(44, true), (46, false), (80, true), (82, false), (146, true), (148, false)];
        pub const TYPE: (u32, u32) = (92, 3);
        pub const ADDED: u32 = 114;
        /// Another replaced word joins the phrase to check.
        pub const MORE: (u32, u32) = (152, 2);
    }

    /// Агенти: access switched on, a category to read, one person's talks to read and name.
    mod agents {
        pub const LENGTH: u32 = 185;
        pub const PATH: &[(u32, f32, f32)] = &[(0, 700.0, 170.0), (40, 898.0, 81.0), (60, 898.0, 81.0), (92, 773.0, 192.0), (112, 773.0, 192.0), (142, 859.0, 370.0), (LENGTH, 859.0, 370.0)];
        /// «Read» sits further right than «Читати».
        pub const PATH_EN: &[(u32, f32, f32)] = &[(0, 700.0, 170.0), (40, 898.0, 81.0), (60, 898.0, 81.0), (92, 798.0, 192.0), (112, 798.0, 192.0), (142, 859.0, 370.0), (LENGTH, 859.0, 370.0)];
        pub const PRESSES: &[(u32, bool)] = &[(46, true), (48, false), (100, true), (102, false), (148, true), (150, false)];
        pub const ON: u32 = 48;
        pub const READ: u32 = 102;
        pub const NAME: u32 = 150;
    }

    /// The version the promo updates from, and to.
    const FROM: &str = "1.2.4";
    const TO: &str = "1.2.6";

    /// Letter `n` of `text` typed at `from` + `n` × `step`.
    fn type_at(f: u32, (from, step): (u32, u32), text: &str) {
        if f < from || !(f - from).is_multiple_of(step) {
            return;
        }
        if let Some(c) = text.chars().nth(((f - from) / step) as usize) {
            super::keys(&[&c.to_string()]);
        }
    }

    /// The talk of the pictures as the newest record of the list.
    fn talk() -> settings_window::RecordView {
        let mut v = super::talk_view();
        (v.key, v.title) = (NEWEST.into(), "Telegram".into());
        v.meta = format!("{} · {}", texts::trf("Сьогодні, {}", &[&"14:05"]), texts::trf("{} хв", &[&2]));
        v
    }

    fn heard(position: f32) {
        settings_window::record_playback(settings_window::PlaybackView { key: NEWEST.into(), position, playing: true, speed: 0, error: String::new() });
    }

    fn promise_script() -> Script {
        use promise::*;
        let word = if texts::current() == texts::Lang::En { "take care" } else { "візьму" };
        show_rows_with(2);
        settings_window::with_window(|ui| ui.set_page(0));
        settings_window::record_page(Some(talk()));
        let found = move || {
            let mut v = talk();
            v.lines.iter_mut().for_each(|l| l.hit = l.text.contains(word));
            v.found = word.into();
            v
        };
        let start = talk().lines[3].start;
        Script {
            length: LENGTH,
            path: PATH,
            presses: PRESSES,
            whatsnew: false,
            at: Box::new(move |f| {
                type_at(f, TYPE, word);
                if f == FOUND {
                    settings_window::records_found(Some(vec![NEWEST.into()]));
                    settings_window::record_page(Some(found()));
                }
                if f >= PLAY {
                    heard(start + (f - PLAY) as f32 / FPS as f32);
                }
            }),
        }
    }

    fn talk_script() -> Script {
        use talk::*;
        let unnamed = || {
            let mut v = talk();
            let name = texts::trf("Мовець {}", &[&1]);
            for l in v.lines.iter_mut().filter(|l| l.speaker == "speaker:1") {
                l.who.clone_from(&name);
            }
            if let Some(s) = v.speakers.iter_mut().find(|s| s.key == "speaker:1") {
                (s.name, s.person, s.named) = (name, None, false);
            }
            v
        };
        show_rows_with(2);
        settings_window::with_window(|ui| ui.set_page(0));
        settings_window::record_page(Some(unnamed()));
        let start = talk().lines[JUMP.1].start;
        Script {
            length: LENGTH,
            path: PATH,
            presses: PRESSES,
            whatsnew: false,
            at: Box::new(move |f| {
                if f == NAMED {
                    settings_window::record_page(Some(talk()));
                }
                heard(if f < JUMP.0 { FROM + f as f32 / FPS as f32 } else { start + (f - JUMP.0) as f32 / FPS as f32 });
            }),
        }
    }

    fn swaps_script() -> Script {
        use swaps::*;
        use texts::swap::{Replacements, Swap};
        let en = texts::current() == texts::Lang::En;
        let list = |heard: &[&str], write: &str| Swap { heard: heard.iter().map(|h| h.to_string()).collect(), write: write.into() };
        let rows = if en {
            vec![list(&["versell", "ver cell"], "Vercel"), list(&["pool request"], "pull request")]
        } else {
            vec![list(&["верцель", "версель"], "Vercel"), list(&["пул реквест"], "pull request")]
        };
        settings_window::replacements(Ok(Replacements { list: rows, ..Default::default() }));
        settings_window::show_swaps();
        let phrase = if en { "The site is on versell" } else { "Сайт уже на верцель" };
        Script { length: LENGTH, path: PATH, presses: PRESSES, whatsnew: false, at: Box::new(move |f| type_at(f, TYPE, phrase)) }
    }

    fn english() -> bool {
        texts::current() == texts::Lang::En
    }

    /// The people of the later tours, by name; ids 6 and 4 are those of the talk.
    fn book() -> settings_window::Contacts {
        let names = if english() { ["Alex", "Emma", "James", "Anna"] } else { ["Андрій", "Олена", "Сергій", "Мама"] };
        let person = |(id, category): (u32, u32), name: &str| settings_window::Contact { id, name: name.into(), categories: vec![category] };
        settings_window::Contacts {
            categories: vec![(1, texts::tr("Робота").into()), (2, texts::tr("Дім").into())],
            people: [(5, 1), (6, 1), (4, 1), (7, 2)].into_iter().zip(names).map(|(id, name)| person(id, name)).collect(),
        }
    }

    fn people_script() -> Script {
        use people::*;
        let name = if english() { "Olivia" } else { "Ірина" };
        settings_window::people(book());
        settings_window::show_people();
        let with = |name: &str, categories: &[u32]| {
            let mut b = book();
            b.people.push(settings_window::Contact { id: 8, name: name.into(), categories: categories.into() });
            settings_window::people(b);
        };
        Script {
            length: LENGTH,
            path: PATH,
            presses: PRESSES,
            whatsnew: false,
            at: Box::new(move |f| {
                type_at(f, TYPE, name);
                match f {
                    ADDED => with(texts::tr("Нова людина"), &[]),
                    NAMED => {
                        super::keys(&[&super::key(Key::Return)]);
                        with(name, &[]);
                    }
                    PUT => with(name, &[1]),
                    _ => {}
                }
            }),
        }
    }

    /// Finished records with their people and categories, the talk first.
    fn show_library() {
        use settings_window::{RecordPhase, Row, RowState};
        use texts::{tr, trf};
        let row = |key: &str, when: String, title: &str, min: u32, people: &[u32], category: u32| Row {
            key: key.into(),
            when,
            title: title.into(),
            meta: trf("{} хв", &[&min]),
            state: RowState::Done,
            retry: false,
            percent: None,
            people: people.into(),
            categories: vec![category],
        };
        let day = |n: u32| format!("{n} {}", tr("грудня"));
        settings_window::records(
            &[
                row(NEWEST, trf("Сьогодні, {}", &[&"14:05"]), "Telegram", 2, &[6, 4], 1),
                row("2026-12-06_16-30-00", trf("Вчора, {}", &[&"16:30"]), "Zoom", 48, &[5, 4], 1),
                row("2026-12-05_18-10-00", day(5), "Telegram", 16, &[7], 2),
                row("2026-12-04_10-00-00", day(4), "Teams", 32, &[5, 6], 1),
                row("2026-12-03_12-00-00", day(3), "Zoom", 25, &[4], 1),
            ],
            RecordPhase::Idle,
        );
    }

    fn filter_script() -> Script {
        use filter::*;
        show_library();
        settings_window::with_window(|ui| ui.set_page(0));
        settings_window::record_page(Some(talk()));
        settings_window::people(book());
        Script {
            length: LENGTH,
            path: PATH,
            presses: PRESSES,
            whatsnew: false,
            at: Box::new(|f| {
                if f == CLOSE {
                    super::keys(&[&super::key(Key::Escape)]);
                }
            }),
        }
    }

    /// The talk with the text of another pass beside its own.
    fn compared() -> settings_window::RecordView {
        use settings_window::LineChange as L;
        use settings_window::Mark::{self, Added, Removed, Same};
        let mut v = talk();
        let line = |i: usize, change: L, before: Option<usize>, parts: &[(Mark, &str)]| {
            let l = &v.lines[i];
            settings_window::CompareLine {
                time: l.time.clone(),
                start: l.start,
                end: l.end,
                who: l.who.clone(),
                color: l.color,
                before: before.map(|b| (v.lines[b].who.clone(), v.lines[b].color)),
                change,
                parts: if parts.is_empty() { vec![(if change == L::Removed { Removed } else { Same }, l.text.clone())] } else { parts.iter().map(|(m, t)| (*m, t.to_string())).collect() },
            }
        };
        let edited: &[(Mark, &str)] = if english() {
            &[(Same, "The build is done, and the"), (Removed, "installed"), (Added, "installer"), (Same, "was tested on two machines.")]
        } else {
            &[(Same, "Збірку закінчили, інсталятор"), (Removed, "перевірив"), (Added, "перевірили"), (Same, "на двох машинах.")]
        };
        let lines = vec![
            line(0, L::Same, None, &[]),
            line(1, L::Edited, None, edited),
            line(2, L::Same, None, &[]),
            line(3, L::Edited, Some(1), &[]),
            line(4, L::Removed, None, &[]),
            line(5, L::Same, None, &[]),
            line(6, L::Same, None, &[]),
        ];
        v.compare = Some(settings_window::CompareView {
            how: format!("{}: tinyasr → Parakeet UK", texts::tr("Модель")),
            counts: [texts::trf("Виправлено: {}", &[&1]), texts::trf("інший мовець: {}", &[&1]), texts::trf("прибрано: {}", &[&1])].join(" · "),
            lines,
        });
        v
    }

    fn compare_script() -> Script {
        use compare::*;
        use settings_window::{PassCard, RecordPhase, Row, RowState};
        use texts::trf;
        let at_percent = |percent: Option<u8>| {
            let row = Row {
                key: NEWEST.into(),
                when: trf("Сьогодні, {}", &[&"14:05"]),
                title: "Telegram".into(),
                meta: trf("{} хв", &[&2]),
                state: if percent.is_some() { RowState::Processing } else { RowState::Done },
                retry: false,
                percent,
                people: vec![6, 4],
                categories: vec![1],
            };
            settings_window::records(&[row], RecordPhase::Idle);
            settings_window::pass_card(percent.map(|percent| PassCard { key: NEWEST.into(), title: "Telegram".into(), percent, left: trf("ще ≈ {} хв", &[&1]), waiting: 0 }));
        };
        let busy = || {
            let mut v = talk();
            (v.busy, v.stoppable, v.retry) = (true, true, false);
            v
        };
        settings_window::with_window(|ui| ui.set_page(0));
        settings_window::people(book());
        settings_window::record_page(Some(busy()));
        at_percent(Some(40));
        Script {
            length: LENGTH,
            path: PATH,
            presses: PRESSES,
            whatsnew: false,
            at: Box::new(move |f| {
                if f < DONE {
                    at_percent(Some((40 + f * 3 / 2) as u8));
                }
                if f == DONE {
                    at_percent(None);
                    settings_window::record_page(Some(compared()));
                }
                if f == SAVED {
                    settings_window::record_page(Some(talk()));
                }
            }),
        }
    }

    fn models_script() -> Script {
        use models::*;
        super::show_models(None);
        settings_window::with_window(|ui| {
            ui.set_page(7);
            ui.set_model_open("parakeet-uk".into());
        });
        Script {
            length: LENGTH,
            path: PATH,
            presses: PRESSES,
            whatsnew: false,
            at: Box::new(|f| {
                if (LOAD.0..=LOAD.1).contains(&f) {
                    super::show_models(Some(100.0 * (f - LOAD.0) as f32 / (LOAD.1 - LOAD.0) as f32));
                }
                if f == USED {
                    settings_window::with_window(|ui| ui.set_records_model("parakeet-uk".into()));
                }
            }),
        }
    }

    fn word_script() -> Script {
        use word::*;
        use texts::swap::{Replacements, Swap};
        let mut v = talk();
        v.lines[1].text = if english() { "The build is done, the new site is on versell." } else { "Збірку закінчили, сайт уже на верцель." }.into();
        show_rows_with(2);
        settings_window::with_window(|ui| ui.set_page(0));
        settings_window::record_page(Some(v));
        let known = if english() { "pool request" } else { "пул реквест" };
        settings_window::replacements(Ok(Replacements { list: vec![Swap { heard: vec![known.into()], write: "pull request".into() }], ..Default::default() }));
        Script {
            length: LENGTH,
            path: PATH,
            presses: PRESSES,
            whatsnew: false,
            at: Box::new(|f| {
                type_at(f, TYPE, "Vercel");
                type_at(f, MORE, if english() { " and pool request" } else { " і пул реквест" });
                if f == ADDED {
                    super::keys(&[&super::key(Key::Return)]);
                }
            }),
        }
    }

    fn agents_script() -> Script {
        use agents::*;
        use settings_window::{AgentsView, Allowed};
        show_library();
        settings_window::people(book());
        let show = |on: bool, read: bool, name: bool| {
            settings_window::agents(AgentsView {
                on,
                categories: if read { vec![(1, Allowed::Read)] } else { vec![] },
                people: if name { vec![(6, Allowed::Name)] } else { vec![] },
                can_connect: true,
                ..Default::default()
            });
        };
        show(false, false, false);
        settings_window::show_agents();
        Script {
            length: LENGTH,
            path: if english() { PATH_EN } else { PATH },
            presses: PRESSES,
            whatsnew: false,
            at: Box::new(move |f| match f {
                ON => show(true, false, false),
                READ => show(true, true, false),
                NAME => show(true, true, true),
                _ => {}
            }),
        }
    }

    fn segments_script() -> Script {
        use segments::*;
        use settings_window::{AgentsView, Allowed};
        super::show_records();
        super::show_talk();
        settings_window::people(super::contacts());
        settings_window::summary(super::summary_view(super::SummaryState::Ready { outdated: false, same: false }, 7));
        settings_window::agents(super::agents_on());
        settings_window::with_window(|ui| ui.set_page(0));
        let rules = |work: Allowed, home: Allowed| settings_window::agents(AgentsView { categories: vec![(1, work), (2, home)], ..super::agents_on() });
        Script {
            length: LENGTH,
            path: PATH,
            presses: PRESSES,
            whatsnew: false,
            at: Box::new(move |f| match ANSWERS.iter().position(|a| *a == f) {
                Some(0) => rules(Allowed::Nothing, Allowed::Read),
                Some(1) => rules(Allowed::Name, Allowed::Read),
                Some(2) => rules(Allowed::Name, Allowed::Name),
                _ => {}
            }),
        }
    }

    fn text_script() -> Script {
        use text::*;
        settings_window::with_window(|ui| ui.set_page(2));
        Script { length: LENGTH, path: PATH, presses: PRESSES, whatsnew: false, at: Box::new(|_| {}) }
    }

    /// The newest record before processing again: the third voice counted as the second.
    fn merged_view() -> settings_window::RecordView {
        let mut v = newest_view();
        v.speakers.truncate(2);
        let second = v.speakers.get(1).map(|s| (s.key.clone(), s.name.clone(), s.color));
        if let (Some(last), Some((key, name, color))) = (v.lines.last_mut(), second) {
            (last.speaker, last.who, last.color) = (key, name, color);
        }
        v.retry = true;
        v.audio = true;
        v
    }

    fn retry_script() -> Script {
        use retry::*;
        show_rows();
        settings_window::with_window(|ui| ui.set_page(0));
        settings_window::record_page(Some(merged_view()));
        Script {
            length: LENGTH,
            path: PATH,
            presses: PRESSES,
            whatsnew: false,
            at: Box::new(|f| {
                if f == PROCESSING {
                    let mut v = merged_view();
                    (v.busy, v.stoppable, v.retry, v.voices) = (true, true, false, 2);
                    settings_window::record_page(Some(v));
                }
                if f == DONE {
                    let mut v = newest_view();
                    (v.retry, v.audio, v.voices) = (true, true, 2);
                    settings_window::record_page(Some(v));
                }
            }),
        }
    }

    fn update_script() -> Script {
        use update::*;
        show_rows();
        settings_window::with_window(|ui| ui.set_page(0));
        settings_window::update_state(FROM, &settings_window::Update::Ready(TO.into()));
        Script { length: LENGTH, path: PATH, presses: PRESSES, whatsnew: false, at: Box::new(|_| {}) }
    }

    fn whatsnew_script() -> Script {
        use settings_window::whatsnew::{self, Hooks, Notes, WhatsNew};
        use news::*;
        let lang = texts::current();
        let all = changelog::embedded(lang, TO);
        let notes = changelog::between(&all, FROM, TO)
            .into_iter()
            .map(|r| Notes { date: changelog::date_label(&r.date, lang), name: r.version, new: r.new, fixed: r.fixed })
            .collect();
        let w = WhatsNew { before: true, version: TO.into(), from: FROM.into(), notes };
        whatsnew::open(w, Hooks { stand: Box::new(Default::default), update: Box::new(|| {}) }, false).unwrap();
        Script {
            length: LENGTH,
            path: PATH,
            presses: PRESSES,
            whatsnew: true,
            at: Box::new(|f| {
                if (SCROLL.0..SCROLL.1).contains(&f) {
                    let (x, y) = pointer(PATH, f);
                    let position = LogicalPosition::new(x, y);
                    whatsnew::with_window(|ui| ui.window().dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: SCROLL.2 }));
                }
            }),
        }
    }

    fn pointer(path: &[(u32, f32, f32)], f: u32) -> (f32, f32) {
        let i = path.iter().position(|p| p.0 > f).unwrap_or(path.len());
        if i == 0 || i == path.len() {
            let p = path[i.min(path.len() - 1)];
            return (p.1, p.2);
        }
        let (a, b) = (path[i - 1], path[i]);
        let t = (f - a.0) as f32 / (b.0 - a.0) as f32;
        let e = if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 };
        (a.1 + (b.1 - a.1) * e, a.2 + (b.2 - a.2) * e)
    }

    fn settings_script() -> Script {
        use settings::*;
        let label = texts::tr("Середня кнопка миші");
        Script {
            length: LENGTH,
            path: PATH,
            presses: PRESSES,
            whatsnew: false,
            at: Box::new(move |f| {
                if f == LEARN.0 {
                    settings_window::learn_press(label, 1);
                }
                if f == LEARN.1 {
                    settings_window::learn_press(label, 2);
                }
                if f == LEARN.2 {
                    settings_window::learned(Some(("mouse:middle".into(), label.into())));
                }
            }),
        }
    }

    /// The opened record's key; its row is the first in the list.
    pub const NEWEST: &str = "2026-12-07_14-05-00";

    /// Three finished records, the newest first, in the window's language.
    pub fn show_rows() {
        show_rows_with(12);
    }

    /// The same, the newest `minutes` long.
    fn show_rows_with(minutes: u32) {
        use settings_window::{RecordPhase, Row, RowState};
        use texts::{tr, trf};
        let row = |key: &str, when: String, title: &str, min: u32, people: u32| Row {
            key: key.into(),
            when,
            title: title.into(),
            meta: format!("{} · {}", trf("{} хв", &[&min]), trf("{} учасники", &[&people])),
            state: RowState::Done,
            retry: false,
            percent: None,
            people: vec![],
            categories: vec![],
        };
        settings_window::records(
            &[
                row(NEWEST, trf("Сьогодні, {}", &[&"14:05"]), "Telegram", minutes, 3),
                row("2026-12-06_16-30-00", trf("Вчора, {}", &[&"16:30"]), "Zoom", 48, 4),
                row("2026-12-04_10-00-00", format!("4 {}", tr("грудня")), "Teams", 32, 3),
            ],
            RecordPhase::Idle,
        );
    }

    /// The newest record's page: three voices, the user's first.
    pub fn newest_view() -> settings_window::RecordView {
        use settings_window::{Speaker, TextLine};
        use texts::{tr, trf};
        let en = texts::current() == texts::Lang::En;
        let said: [(&str, &str); 4] = if en {
            [
                ("me", "Hi everyone! Can you all hear me? Let's start with the release."),
                ("speaker:1", "The build is done, and the installer was tested on two machines."),
                ("me", "Great. What's left before Thursday?"),
                ("speaker:2", "The download page texts. I'll take care of that."),
            ]
        } else {
            [
                ("me", "Добрий день! Усі на зв'язку? Почнімо з релізу."),
                ("speaker:1", "Збірку закінчили, інсталятор перевірили на двох машинах."),
                ("me", "Чудово. Що лишилося до четверга?"),
                ("speaker:2", "Тексти на сторінці завантаження. Я візьму це на себе."),
            ]
        };
        let who = |key: &str| match key {
            "me" => (tr("Я").to_string(), 0),
            "speaker:1" => (trf("Мовець {}", &[&1]), 1),
            _ => (trf("Мовець {}", &[&2]), 2),
        };
        let lines = said
            .iter()
            .enumerate()
            .map(|(i, (key, text))| {
                let s = 3 + i * 8;
                TextLine { time: format!("00:{:02}:{:02}", s / 60, s % 60), start: s as f32, end: (s + 5) as f32, who: who(key).0, color: who(key).1, text: (*text).into(), speaker: (*key).into(), hit: false, words: vec![] }
            })
            .collect();
        let speakers = ["me", "speaker:1", "speaker:2"].map(|k| Speaker { key: k.into(), name: who(k).0, color: who(k).1, person: None, named: false });
        settings_window::RecordView {
            key: NEWEST.into(),
            title: "Telegram".into(),
            meta: format!("{} · {}", trf("Сьогодні, {}", &[&"14:05"]), trf("{} хв", &[&12])),
            from: String::new(),
            note: String::new(),
            note_news: false,
            busy: false,
            stoppable: false,
            retry: false,
            audio: false,
            playback_duration: 0.0,
            imported: false,
            voices: 0,
            speakers: speakers.into(),
            found: String::new(),
            lines,
            compare: None,
            asks: vec![],
            categories: vec![],
            own_categories: false,
            title_by_agent: false,
            details: vec![],
        }
    }

    fn records_script() -> Script {
        use records::*;
        let name: &'static str = if texts::current() == texts::Lang::En { "Emma" } else { "Олена" };
        show_rows();
        Script {
            length: LENGTH,
            path: PATH,
            presses: PRESSES,
            whatsnew: false,
            at: Box::new(move |f| {
                let letters: Vec<char> = name.chars().collect();
                if f < TYPE_FROM || !(f - TYPE_FROM).is_multiple_of(TYPE_STEP) {
                    return;
                }
                let i = ((f - TYPE_FROM) / TYPE_STEP) as usize;
                let text: Option<String> = match i.cmp(&letters.len()) {
                    std::cmp::Ordering::Less => Some(letters[i].to_string()),
                    std::cmp::Ordering::Equal => Some(slint::SharedString::from(Key::Return).into()),
                    _ => None,
                };
                if let Some(t) = text {
                    settings_window::with_window(|ui| {
                        ui.window().dispatch_event(WindowEvent::KeyPressed { text: t.as_str().into() });
                        ui.window().dispatch_event(WindowEvent::KeyReleased { text: t.as_str().into() });
                    });
                }
            }),
        }
    }

    /// `name`: "settings" (default), "records", "text", "retry", "update", "whatsnew", "promise", "talk", "swaps",
    /// "people", "filter", "compare", "models", "word" or "agents".
    pub fn record(dir: PathBuf, name: &str) {
        std::fs::create_dir_all(&dir).unwrap();
        let script = match name {
            "records" => records_script(),
            "text" => text_script(),
            "retry" => retry_script(),
            "update" => update_script(),
            "whatsnew" => whatsnew_script(),
            "promise" => promise_script(),
            "talk" => talk_script(),
            "swaps" => swaps_script(),
            "people" => people_script(),
            "filter" => filter_script(),
            "compare" => compare_script(),
            "models" => models_script(),
            "word" => word_script(),
            "agents" => agents_script(),
            "segments" => segments_script(),
            _ => settings_script(),
        };
        // written on another thread: a slow disk never holds the frame timer
        let (pictures, queue) = std::sync::mpsc::channel::<(PathBuf, u32, u32, Vec<u8>)>();
        let mut writer = Some(std::thread::spawn(move || {
            for (path, w, h, px) in queue {
                let _ = std::fs::write(path, [&w.to_le_bytes()[..], &h.to_le_bytes()[..], &px[..]].concat());
            }
        }));
        let mut pictures = Some(pictures);
        // this one moves by the frames, not by the clock: smooth however slowly they are drawn (nothing in it waits for a timer)
        let mut own = (name == "segments").then(moves::Clock::new);
        let track: Rc<RefCell<Vec<String>>> = Rc::default();
        let frame = Rc::new(RefCell::new(0u32));
        let start = Instant::now();
        let late = Rc::new(RefCell::new(0u128));
        let timer = slint::Timer::default();
        timer.start(slint::TimerMode::Repeated, Duration::from_millis(1000 / FPS as u64), move || {
            let f = *frame.borrow();
            *frame.borrow_mut() += 1;
            let behind = start.elapsed().as_millis().saturating_sub(f as u128 * 1000 / FPS as u128);
            let mut l = late.borrow_mut();
            *l = (*l).max(behind);
            if std::env::var_os("MOVO_TOUR_DEBUG").is_some() && behind > 50 {
                println!("frame {f}: {behind} ms behind");
            }
            let length = script.length;
            if f >= length {
                drop(pictures.take());
                if let Some(w) = writer.take() {
                    let _ = w.join();
                }
                let _ = std::fs::write(dir.join("cursor.json"), format!("[{}]", track.borrow().join(",")));
                let _ = std::fs::write(dir.join("done"), format!("frames {length}, most behind {} ms\n", *l));
                println!("recorded {length} frames, most behind {} ms", *l);
                settings_window::close();
                std::process::exit(0);
            }
            let (x, y) = pointer(script.path, f);
            let position = LogicalPosition::new(x, y);
            let down = script.presses.iter().rev().find(|p| p.0 <= f).is_some_and(|p| p.1);
            let send = |w: &slint::Window| {
                w.dispatch_event(WindowEvent::PointerMoved { position });
                for p in script.presses.iter().filter(|p| p.0 == f) {
                    let button = PointerEventButton::Left;
                    w.dispatch_event(if p.1 { WindowEvent::PointerPressed { position, button } } else { WindowEvent::PointerReleased { position, button } });
                }
            };
            if script.whatsnew {
                settings_window::whatsnew::with_window(|ui| send(ui.window()));
            } else {
                settings_window::with_window(|ui| send(ui.window()));
            }
            (script.at)(f);
            if let Some(clock) = &mut own {
                clock.pass(1000 * u64::from(f + 1) / u64::from(FPS) - 1000 * u64::from(f) / u64::from(FPS));
            }
            track.borrow_mut().push(format!("{{\"x\":{x:.1},\"y\":{y:.1},\"down\":{down}}}"));
            let shot = if script.whatsnew { settings_window::whatsnew::snapshot() } else { settings_window::snapshot() };
            if let (Some((w, h, px)), Some(pictures)) = (shot, &pictures) {
                let _ = pictures.send((dir.join(format!("{f:04}.rgba")), w, h, px));
            }
        });
        slint::run_event_loop_until_quit().unwrap();
    }
}

/// The «Що нового» window: both modes, the busy state, its buttons.
mod whatsnew_check {
    use std::cell::{Cell, RefCell};
    use std::path::PathBuf;
    use std::rc::Rc;

    use settings_window::whatsnew::{Stand, self, Hooks, Notes, WhatsNew};
    use slint::{ComponentHandle, Model};

    pub struct Check {
        dir: PathBuf,
        suffix: &'static str,
        busy: Rc<Cell<bool>>,
        waiting: Rc<Cell<bool>>,
        updates: Rc<RefCell<u32>>,
    }

    fn notes(n: usize) -> Vec<Notes> {
        let all = [
            Notes { name: "1.2.0".into(), date: "7 грудня 2026".into(), new: vec!["Обробку запису можна зупинити й запустити знову.".into(), "Точніше розпізнавання за замовчуванням.".into()], fixed: vec!["Запис, що не обробився, можна обробити ще раз.".into()] },
            Notes { name: "1.1.0".into(), date: "1 грудня 2026".into(), new: vec!["Імена співрозмовників можна змінити.".into()], fixed: vec![] },
            Notes { name: "1.0.1".into(), date: "24 листопада 2026".into(), new: vec![], fixed: vec!["Програма запускається з вимкненим мікрофоном.".into()] },
        ];
        all.into_iter().take(n).collect()
    }

    impl Check {
        pub fn new(dir: PathBuf, suffix: &'static str) -> Self {
            Check { dir, suffix, busy: Rc::default(), waiting: Rc::default(), updates: Rc::default() }
        }

        fn hooks(&self) -> Hooks {
            let (busy, waiting, updates) = (self.busy.clone(), self.waiting.clone(), self.updates.clone());
            Hooks { stand: Box::new(move || Stand { busy: busy.get(), waiting: waiting.get(), by_itself: true, ..Default::default() }), update: Box::new(move || *updates.borrow_mut() += 1) }
        }

        fn shot(&self, name: &str) {
            if let Some((w, h, px)) = whatsnew::snapshot() {
                let mut b = w.to_le_bytes().to_vec();
                b.extend(h.to_le_bytes());
                b.extend(px);
                let _ = std::fs::write(self.dir.join(format!("{name}{}.rgba", self.suffix)), b);
            }
        }

        pub fn step(&self, i: i32, ok: &dyn Fn(bool, &str)) {
            use whatsnew::with_window as w;
            match i {
                0 => {
                    let before = WhatsNew { before: true, version: "1.2.0".into(), from: "1.0.0".into(), notes: notes(3) };
                    whatsnew::open(before, self.hooks(), true).unwrap();
                }
                1 => {
                    self.shot("whatsnew-before");
                    ok(whatsnew::is_open() && w(|ui| ui.get_before() && ui.get_versions().row_count() == 3 && !ui.get_busy()) == Some(true), "Що нового before an update lists the versions");
                    ok(w(|ui| ui.get_versions().row_data(0).is_some_and(|v| v.new.row_count() == 2 && v.fixed.row_count() == 1)) == Some(true), "with their groups");
                    w(|ui| ui.invoke_update());
                    ok(*self.updates.borrow() == 1, "Оновити й перезапустити asks the program once");
                    self.busy.set(true);
                }
                3 => {
                    ok(w(|ui| ui.get_busy()) == Some(true), "while a record runs the update waits");
                    self.shot("whatsnew-busy");
                    self.busy.set(false);
                    self.waiting.set(true);
                    let before = WhatsNew { before: true, version: "1.2.0".into(), from: "1.0.0".into(), notes: notes(3) };
                    whatsnew::open(before, self.hooks(), false).unwrap();
                    ok(w(|ui| ui.get_waiting() && !ui.get_busy()) == Some(true), "pressed while other work runs, the update says it will follow");
                    self.shot("whatsnew-waiting");
                    self.waiting.set(false);
                    let after = WhatsNew { before: false, version: "1.2.0".into(), from: String::new(), notes: notes(1) };
                    whatsnew::open(after, self.hooks(), false).unwrap();
                }
                4 => {
                    self.shot("whatsnew-after");
                    ok(w(|ui| !ui.get_before() && !ui.get_busy() && ui.get_versions().row_count() == 1) == Some(true), "opened again it shows the new content: after the update");
                    w(|ui| ui.invoke_dismiss());
                }
                5 => {
                    ok(!whatsnew::is_open(), "Гаразд closes it");
                    self.busy.set(false);
                    let empty = WhatsNew { before: true, version: "1.3.0".into(), from: "1.2.0".into(), notes: vec![] };
                    whatsnew::open(empty, self.hooks(), false).unwrap();
                }
                6 => {
                    self.shot("whatsnew-empty");
                    ok(w(|ui| ui.get_versions().row_count() == 0 && ui.window().is_visible()) == Some(true), "an update without notes still opens");
                    whatsnew::close();
                    ok(!whatsnew::is_open(), "closed");
                }
                _ => {}
            }
        }
    }
}
