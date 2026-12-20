//! Shows the settings window with sample values.
//!
//! cargo run --release -p settings-window --example show                 the window to click through
//! cargo run --release -p settings-window --example show -- --check <folder>
//!   goes through every section, learning and Зберегти by itself, reports PASS / FAIL lines and saves each state as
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
//! --lang en   the window in English (pictures named <name>-en)
//! --theme light|dark   the window in that theme (as Windows has it without this)
#![windows_subsystem = "console"]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use texts::swap::{Replacements, Swap};
use settings_window::{Swaps, Agents, AgentsAction, AgentsView, Allowed, Contact, Contacts, Form, Hooks, People, PeopleAction};

/// The program's changelog reader, for the «Що нового» tour.
#[path = "../../app/src/changelog.rs"]
#[allow(dead_code)]
mod changelog;
use slint::platform::Key;
use slint::{ComponentHandle, Model};
use slint::winit_030::WinitWindowAccessor;

/// The message Windows sends when its accent colour changes, and what the window shows after it.
mod accent {
    use slint::ComponentHandle;
    use slint::private_unstable_api::ensure_context;
    use slint::winit_030::WinitWindowAccessor;
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_DWMCOLORIZATIONCOLORCHANGED};

    pub fn now() -> u32 {
        ensure_context().unwrap().accent_color().as_argb_encoded()
    }

    pub fn tell(argb: u32) {
        let h = settings_window::with_window(|ui| ui.window().with_winit_window(|w: &slint::winit_030::winit::window::Window| w.window_handle().map(|h| h.as_raw())));
        if let Some(Some(Ok(RawWindowHandle::Win32(h)))) = h {
            // SAFETY: the open window of this thread.
            unsafe { SendMessageW(HWND(h.hwnd.get() as *mut _), WM_DWMCOLORIZATIONCOLORCHANGED, Some(WPARAM(argb as usize)), Some(LPARAM(0))) };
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
    const STATES: [(&str, i32, bool, (f32, f32)); 7] = [
        ("records", 0, false, WIDE),
        ("button", 1, false, SMALL),
        ("text", 2, false, SMALL),
        ("microphone", 3, false, SMALL),
        ("pill", 4, false, (1440.0, 640.0)),
        ("system", 5, false, SMALL),
        ("button-learning", 1, true, SMALL),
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
    let (playback, choose, people) = (asked.clone(), asked.clone(), asked.clone());
    let (swaps, agents, back, seen, chosen) = (asked.clone(), asked.clone(), asked.clone(), asked.clone(), asked.clone());
    let (m1, m2, m3, m4, t1, s1) = (asked.clone(), asked.clone(), asked.clone(), asked.clone(), asked.clone(), asked);
    Hooks {
        place: None,
        update_check: Box::new(move || u1.borrow_mut().push("update check".into())),
        update_notes: Box::new(move || u2.borrow_mut().push("update notes".into())),
        update_apply: Box::new(move || u3.borrow_mut().push("update apply".into())),
        record_toggle: Box::new(move || r1.borrow_mut().push("toggle".into())),
        record_open: Box::new(move |k| {
            r2.borrow_mut().push(format!("open {k}"));
            // the program answers later, never inside the call
            slint::Timer::single_shot(Duration::ZERO, || settings_window::record_page(Some(record_view(4))));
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
        replacements: Box::new(move |r| swaps.borrow_mut().push(format!("replacements {r:?}"))),
        record_note_seen: Box::new(move |k| seen.borrow_mut().push(format!("note seen {k}"))),
        records_model: Box::new(move |id| chosen.borrow_mut().push(format!("records model {id}"))),
        record_title_back: Box::new(move |k| back.borrow_mut().push(format!("title back {k}"))),
        people: Box::new(move |a| people.borrow_mut().push(format!("people {a:?}"))),
        record_search: Box::new(move |q| s1.borrow_mut().push(format!("search [{q}]"))),
        record_stop: Box::new(move |k| r7.borrow_mut().push(format!("stop {k}"))),
        record_retry: Box::new(move |k, n| r8.borrow_mut().push(format!("retry {k} {n}"))),
        record_choose: Box::new(move |k, what| choose.borrow_mut().push(format!("choose {k} {what:?}"))),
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
        replacements: Box::new(|_| {}),
        record_title_back: Box::new(|_| {}),
        record_note_seen: Box::new(|_| {}),
        records_model: Box::new(|_| {}),
        record_search: Box::new(|_| {}),
        record_stop: Box::new(|_| {}),
        record_retry: Box::new(|_, _| {}),
        record_import: Box::new(|_| {}),
        record_choose: Box::new(|_, _| {}),
        record_delete_audio: Box::new(|_| {}),
        update_check: Box::new(|| {}),
        update_notes: Box::new(|| {}),
        update_apply: Box::new(|| {}),
        open_site: Box::new(|| {}),
        open_dictations: Box::new(|| {}),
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
                languages: "Українська, англійська й російська".into(),
                size: "37 МБ".into(),
                memory: texts::trf("{} МБ, для записів від {} МБ", &[&100, &400]),
                license: "GPL-3.0".into(),
                license_url: "https://github.com/dkaraush/tinyasr/blob/main/LICENSE".into(),
                credits: vec!["Автор: dkaraush".into()],
                state: ModelState::BuiltIn,
                percent: 0.0,
                problem: String::new(),
                in_use: false,
                records: true,
            },
            ModelInfo {
                id: "parakeet-uk".into(),
                name: "Parakeet UK".into(),
                about: tr("Текст записів розмов").into(),
                languages: "Українська".into(),
                size: "640 МБ".into(),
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
            },
        ],
        if percent == Some(100.0) { "677 МБ" } else { "37 МБ" },
    );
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
const WORD_AT: (f32, f32) = (780.0, 263.0);

/// The rows of «Заміни»: the variants and the right word.
fn swap_rows() -> Vec<(Vec<String>, String)> {
    settings_window::with_window(|ui| ui.global::<Swaps>().get_rows().iter().map(|r| (r.heard.iter().map(Into::into).collect(), r.write.into())).collect()).unwrap_or_default()
}

/// The window's size in logical pixels, as the user would drag it.
/// Where the first changed line of `compare_view` is in a window 960 × 600.
const COMPARE_LISTEN_Y: f32 = 263.0;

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

/// The done sample record opened for the pictures: a short talk between named people, with the player.
fn show_talk() {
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
            TextLine { time: format!("00:{:02}:{:02}", s / 60, s % 60), start: s as f32, end: (s + 5) as f32, who: names[who].into(), color: who as i32, text: text.into(), speaker: KEYS[who].into(), hit: false }
        })
        .collect();
    let speakers = [None, Some(6), Some(4)].into_iter().enumerate().map(|(i, person)| Speaker { key: KEYS[i].into(), name: names[i].into(), color: i as i32, person, named: person.is_some() }).collect();
    settings_window::record_page(Some(settings_window::RecordView {
        speakers,
        lines,
        meta: format!("{} · {}", texts::trf("Вчора, {}", &[&"16:30"]), texts::trf("{} хв", &[&2])),
        playback_duration: 96.0,
        playback_length: "00:01:36".into(),
        details: vec![(texts::tr("Обробка тривала").into(), texts::trf("{} с", &[&14])), (texts::tr("Модель").into(), "Parakeet".into()), (texts::tr("Голоси").into(), "3".into())],
        ..record_view(0)
    }));
    settings_window::record_playback(settings_window::PlaybackView { key: OPENED.into(), position: 24.0, time: "00:00:24".into(), playing: true, speed: 0, error: String::new() });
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
            TextLine { time: format!("00:{:02}:{:02}", s / 60, s % 60), start: s as f32, end: (s + 5) as f32, who: name.into(), color, text: text.into(), speaker: key.into(), hit: false }
        })
        .collect();
    let speakers = ["me", "speaker:1", "speaker:2"].map(|k| Speaker { key: k.into(), name: who(k).0.into(), color: who(k).1, person: None, named: false });
    settings_window::RecordView {
        key: OPENED.into(),
        title: "Teams".into(),
        meta: format!("{} · {}", texts::trf("Вчора, {}", &[&"16:30"]), texts::trf("{} хв", &[&32])),
        note: String::new(),
        note_news: false,
        busy: false,
        stoppable: false,
        // its audio is kept (the row says so)
        retry: true,
        audio: true,
        playback_duration: 0.0,
        playback_length: String::new(),
        imported: false,
        voices: 0,
        speakers: speakers.into(),
        found: String::new(),
        lines,
        details: vec![(texts::tr("Обробка тривала").into(), texts::trf("{} хв {} с", &[&3, &20])), (texts::tr("Модель").into(), "Parakeet".into()), (texts::tr("Голоси").into(), "3".into())],
        compare: None,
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
    v.playback_length = "00:02:00".into();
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
    let quiet = check.is_some() || record.is_some();
    if quiet {
        // SAFETY: set before any other thread starts.
        unsafe { std::env::set_var("MOVO_QUIET_WINDOWS", "1") };
    }
    let on_screen = screen.is_some();
    let english = std::env::args().skip_while(|a| a != "--lang").nth(1).is_some_and(|l| l == "en");
    texts::set(if english { texts::Lang::En } else { texts::Lang::Uk });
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
    let saved: Rc<RefCell<Vec<Form>>> = Rc::default();
    let learns = Rc::new(RefCell::new((0, 0)));
    // what the pill preview was asked: Some(position) or None
    let previews: Rc<RefCell<Vec<Option<usize>>>> = Rc::default();
    let (s2, l2, l3, p2) = (saved.clone(), learns.clone(), learns.clone(), previews.clone());
    // what the Записи section asked of the program
    let asked: Rc<RefCell<Vec<String>>> = Rc::default();
    let first_run: Rc<RefCell<Vec<String>>> = Rc::default();
    let interactive = check.is_none() && record.is_none() && screen.is_none();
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
                println!("FAIL {name}: the content is wider than the window");
                fails.borrow_mut().push(format!("{name}: wider than the window"));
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
    let heard_at = |position| settings_window::PlaybackView { key: OPENED.into(), position, time: String::new(), playing: true, speed: 1, error: String::new() };
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(300), move || {
        let i = *step.borrow();
        *step.borrow_mut() += 1;
        use settings_window::with_window as w;
        if (0..=4).contains(&i) {
            w(|ui| ui.set_page(i + 1));
        }
        if i == 1 {
            // the Текст section's picture shows the choices under Додатково too
            w(|ui| ui.set_text_more(true));
        }
        match i {
            1..=5 => shot(["button", "text", "microphone", "pill", "system"][i as usize - 1]),
            6 => {
                ok(*previews.borrow() == [Some(4), None], "the Пігулка section shows the pill, leaving it hides it");
                w(|ui| ui.set_page(1));
                ok(w(|ui| !ui.get_changed()) == Some(true), "nothing changed yet: Зберегти is off");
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
                    ok(before == 0 && accent::orange() > 50, "the open window takes the new accent colour of Windows");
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
                ok(w(|ui| ui.get_trigger_label() == "Миша X1" && ui.get_changed() && !ui.get_learning()) == Some(true), "the new button shows, Зберегти is on");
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
                    ui.invoke_save();
                });
            }
            10 => {
                let s = saved.borrow();
                let f = s.first();
                ok(s.len() == 1, "Зберегти gives the values back once");
                ok(f.is_some_and(|f| f.records_offer && f.records_speakers && f.records_drop_echo && !f.records_keep_audio && f.record_format == 0 && !f.records_delete_on_uninstall && f.threads == 4 && f.speed == 1 && f.check_updates && f.auto_update), "the records settings come back as given");
                ok(f.is_some_and(|f| f.trigger == "mouse:x1" && f.beep && f.position == 0 && f.size == 130 && f.margin == 60 && f.side_margin == 50 && f.transparency == 70 && f.esc_cancels && f.lang == 0 && f.click == 2 && f.shortest == 0 && f.text_start == 2 && f.text_end == 1), "with the new button and the changed values");
                ok(w(|ui| ui.get_saved() && !ui.get_changed()) == Some(true), "the window stays open: Збережено shows, Зберегти is off again");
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
                settings_window::close();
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
                w(|ui| {
                    ui.invoke_record_copy();
                    ui.set_confirm_delete(true);
                });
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
                ok(w(|ui| ui.get_confirm_delete()) == Some(true), "a refresh keeps the delete question");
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
            }
            25 => {
                ok(w(|ui| !ui.get_record_done()) == Some(true), "Скопійовано fades after a moment");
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
                ok(w(|ui| ui.get_records_settings() && ui.get_records_offer()) == Some(true), "Налаштування opens the recording settings apart from the list");
                keys(&[&key(Key::Escape)]);
            }
            32 => {
                ok(w(|ui| !ui.get_records_settings()) == Some(true), "Esc goes back from the recording settings to the list");
                settings_window::record_page(Some(record_view(4)));
            }
            33 => {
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
                ok(w(|ui| ui.get_fits()) == Some(true), "the update bar fits beside Закрити and Зберегти");
                let n = asked.borrow().len();
                ok(asked.borrow()[n - 3..] == ["update check", "update notes", "update apply"], "Перевірити оновлення, Що нового and Оновити й перезапустити reach the program");
                settings_window::update_state("1.2.0", &Update::Unavailable);
                ok(w(|ui| ui.get_update_kind() == 0) == Some(true), "a copy that does not update itself says so");
                // Моделі: the built-in one and one to download
                show_models(None);
                w(|ui| ui.set_page(7));
            }
            38 => {
                shot("models");
                ok(w(|ui| ui.get_models().row_count() == 2 && ui.get_model_open() == "tinyasr") == Some(true), "Моделі lists the models and shows the first");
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
                ok(w(|ui| ui.get_page() == 0) == Some(true) && asked.borrow().last() == Some(&format!("open {PASSING}")), "a click on the card opens its record");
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
                sample.playback_length = "00:02:00".into();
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
                ok(captured.get(1) == Some(&format!("playback {OPENED} Skip(-5)")), "the timeline takes keyboard focus on drag");
                drop(captured);
                settings_window::record_playback(settings_window::PlaybackView {
                    key: OPENED.into(), position: 46.5, time: "00:00:46".into(),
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
                    key: OPENED.into(), position: 103.0, time: "00:01:43".into(),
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
                imported.playback_length = "00:32:00".into();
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
                click(912.0, COMPARE_LISTEN_Y);
                ok(asked.borrow().as_slice() == [format!("playback {OPENED} FromLine(11.0)")], "a line can be listened to");
                let at = |position: f32, playing| settings_window::record_playback(settings_window::PlaybackView { key: OPENED.into(), position, time: String::new(), playing, speed: 0, error: String::new() });
                at(60.0, true);
                at(11.2, true);
                let row = |i: usize| w(|ui| ui.get_compare_rows().row_data(i)).flatten().unwrap();
                // the word «перевірив», on the second row of the first changed line
                click(825.0, COMPARE_LISTEN_Y + 17.0);
                ok(row(1).picked == 2, "a click on a correction takes the other text's words");
                click(825.0, COMPARE_LISTEN_Y + 17.0);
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
                settings_window::record_playback(settings_window::PlaybackView { key: OPENED.into(), position: 15.1, time: String::new(), playing: true, speed: 0, error: String::new() });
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
                let last = Replacements { dictation: true, records: false, list: vec![Swap { heard: vec!["верцель".into()], write: "Vercel".into() }] };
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
            130 => {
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

/// The promo tours: a scripted pointer, one snapshot per frame.
mod tour {
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use slint::platform::{Key, PointerEventButton, WindowEvent};
    use slint::{ComponentHandle, LogicalPosition};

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

    /// The version the promo updates from, and to.
    const FROM: &str = "1.2.4";
    const TO: &str = "1.2.6";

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
        let all = super::changelog::embedded(lang);
        let notes = super::changelog::between(&all, FROM, TO)
            .into_iter()
            .map(|r| Notes { date: super::changelog::date_label(&r.date, lang), name: r.version, new: r.new, fixed: r.fixed })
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
                row(NEWEST, trf("Сьогодні, {}", &[&"14:05"]), "Telegram", 12, 3),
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
                TextLine { time: format!("00:{:02}:{:02}", s / 60, s % 60), start: s as f32, end: (s + 5) as f32, who: who(key).0, color: who(key).1, text: (*text).into(), speaker: (*key).into(), hit: false }
            })
            .collect();
        let speakers = ["me", "speaker:1", "speaker:2"].map(|k| Speaker { key: k.into(), name: who(k).0, color: who(k).1, person: None, named: false });
        settings_window::RecordView {
            key: NEWEST.into(),
            title: "Telegram".into(),
            meta: format!("{} · {}", trf("Сьогодні, {}", &[&"14:05"]), trf("{} хв", &[&12])),
            note: String::new(),
            note_news: false,
            busy: false,
            stoppable: false,
            retry: false,
            audio: false,
            playback_duration: 0.0,
            playback_length: String::new(),
            imported: false,
            voices: 0,
            speakers: speakers.into(),
            found: String::new(),
            lines,
            compare: None,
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

    /// `name`: "settings" (default), "records", "text", "retry", "update" or "whatsnew".
    pub fn record(dir: PathBuf, name: &str) {
        std::fs::create_dir_all(&dir).unwrap();
        let script = match name {
            "records" => records_script(),
            "text" => text_script(),
            "retry" => retry_script(),
            "update" => update_script(),
            "whatsnew" => whatsnew_script(),
            _ => settings_script(),
        };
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
            track.borrow_mut().push(format!("{{\"x\":{x:.1},\"y\":{y:.1},\"down\":{down}}}"));
            let shot = if script.whatsnew { settings_window::whatsnew::snapshot() } else { settings_window::snapshot() };
            if let Some((w, h, px)) = shot {
                let mut b = w.to_le_bytes().to_vec();
                b.extend(h.to_le_bytes());
                b.extend(px);
                let _ = std::fs::write(dir.join(format!("{f:04}.rgba")), b);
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
            Check { dir, suffix, busy: Rc::default(), updates: Rc::default() }
        }

        fn hooks(&self) -> Hooks {
            let (busy, updates) = (self.busy.clone(), self.updates.clone());
            Hooks { stand: Box::new(move || Stand { busy: busy.get(), by_itself: true, ..Default::default() }), update: Box::new(move || *updates.borrow_mut() += 1) }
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
