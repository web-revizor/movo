//! `show --pages <folder>`: every page and every state of a record's page at 960, 1440 and 1920 px, a picture of each. What
//! is under the first line must begin at the same height everywhere, at the left and the right edge alike, and nothing may
//! be larger than the window; what a record is made from never pushes its date or the buttons beside it away. `-` for the folder: no pictures.

use std::path::PathBuf;

use settings_window::with_window as w;

use slint::platform::Key;

use super::*;

/// Under the first line, from the window's top.
const TOP: usize = 56;
pub const PAGES: [(i32, &str); 12] = [
    (0, "records"), (8, "people"), (9, "agents"), (1, "button"), (2, "text"), (11, "dictations"), (10, "swaps"), (3, "microphone"), (4, "pill"), (7, "models"), (5, "system"), (6, "about"),
];

type Set = Box<dyn Fn()>;

fn ready() -> SummaryState {
    SummaryState::Ready { outdated: false, same: false }
}

/// An imported file's name, with no space to break at.
const FILE: &str = "Запис_наради_з_постачальниками_щодо_нового_каталогу_й_планів_на_наступний_квартал_2026-12-05_частина_1.m4a";

/// The record made from that file, named by the user.
fn file(v: &mut settings_window::RecordView) {
    v.title = "Нарада з постачальниками".into();
    v.from = FILE.into();
}

/// The states of a record's page.
fn records() -> Vec<(&'static str, Set)> {
    fn s(name: &'static str, set: impl Fn() + 'static) -> (&'static str, Set) {
        (name, Box::new(set))
    }
    let open = |f: fn(&mut settings_window::RecordView)| {
        move || {
            let mut v = talk_view();
            f(&mut v);
            settings_window::record_page(Some(v));
        }
    };
    let text = move |f: fn(&mut settings_window::RecordView)| {
        move || {
            open(f)();
            settings_window::summary(summary_view(ready(), 7));
        }
    };
    let sum = |v: fn() -> SummaryView| {
        move || {
            show_talk();
            settings_window::summary(v());
            w(|ui| ui.global::<Summary>().set_open(true));
        }
    };
    let long = |v: &mut settings_window::RecordView| v.title = if texts::current() == texts::Lang::En { "The new catalogue with the suppliers and the plans for the next quarter" } else { "Обговорення нового каталогу з постачальниками й планів на наступний квартал" }.into();
    vec![
        s("none", || settings_window::record_page(None)),
        s("text", text(|_| {})),
        s("long-name", text(long)),
        s("voices", move || { text(|_| {})(); w(|ui| ui.invoke_record_ask_retry()); }),
        s("file", text(file)),
        s("file-processing", open(|v| { file(v); (v.busy, v.stoppable, v.retry, v.audio) = (true, true, false, false); })),
        s("file-audio-question", move || { text(file)(); w(|ui| ui.set_confirm_audio(true)); }),
        // the question about voices is the text's: it goes with the text, by the mouse, by the keys, by the program
        s("voices-click", move || { text(|_| {})(); w(|ui| ui.invoke_record_ask_retry()); soon(|| tab(true)); }),
        s("voices-keys", move || { text(|_| {})(); w(|ui| ui.invoke_record_ask_retry()); soon(|| { tab(false); keys(&[&key(Key::RightArrow)]); }); }),
        s("voices-program", move || { text(|_| {})(); w(|ui| ui.invoke_record_ask_retry()); soon(|| { w(|ui| ui.global::<Summary>().set_open(true)); }); }),
        s("voices-from-summary", move || { sum(|| summary_view(ready(), 7))(); w(|ui| ui.invoke_record_ask_retry()); }),
        s("details", move || { text(|_| {})(); w(|ui| ui.set_details_open(true)); }),
        s("audio-question", move || { text(long)(); w(|ui| ui.set_confirm_audio(true)); }),
        s("name-edited", move || { text(|_| {})(); w(|ui| ui.set_record_editing("title".into())); }),
        s("name-by-agent", text(|v| v.title_by_agent = true)),
        s("no-audio", text(|v| (v.retry, v.audio) = (false, false))),
        s("copied", move || { text(|_| {})(); settings_window::record_copied(true); }),
        s("processing", open(|v| (v.busy, v.stoppable, v.retry, v.audio, v.note) = (true, true, false, false, "Обробляється ще раз; поки що показано попередній текст.".into()))),
        s("failed", open(|v| v.note = "Запис не вдалося обробити; аудіо збережено.".into())),
        s("recording", open(|v| { (v.busy, v.retry, v.audio) = (true, false, false); v.lines.clear(); })),
        s("two-texts", || settings_window::record_page(Some(compare_view()))),
        s("summary", sum(|| summary_view(ready(), 7))),
        s("summary-none", sum(|| summary_view(SummaryState::None, 0))),
        s("summary-again", sum(|| SummaryView { kept: true, ..summary_view(SummaryState::Working { text: "Пишу підсумок…".into(), percent: Some(45) }, 7) })),
        s("summary-two", sum(summary_choice)),
    ]
}

/// After the page is laid out.
fn soon(f: fn()) {
    slint::Timer::single_shot(Duration::from_millis(120), f);
}

/// A click on a tab of the record.
fn tab(summary: bool) {
    let name = match (texts::current() == texts::Lang::En, summary) {
        (true, true) => "Summary",
        (true, false) => "Text",
        (false, true) => "Підсумок",
        (false, false) => "Текст",
    };
    match after_click::tab_at(name) {
        Some((x, y)) => click(x, y),
        None => println!("FAIL no tab «{name}»"),
    }
}

/// What is wrong with the record's page in this state besides its size.
fn wrong_on(name: &str) -> Option<String> {
    let (asks, summing) = w(|ui| (ui.get_asking_voices() || (ui.get_summing() && ui.get_confirm_retry()), ui.get_summing()))?;
    let state = name.split_once('-')?.1;
    let want = match state {
        "record-voices" | "record-voices-from-summary" => (true, false),
        "record-voices-click" | "record-voices-keys" | "record-voices-program" => (false, true),
        _ => return None,
    };
    (want != (asks, summing)).then(|| format!("the question about voices is open: {asks}, the summary shows: {summing}"))
}

/// The first height under the line where something is drawn, at this distance from the left edge.
fn top(w: usize, h: usize, px: &[u8], x: usize) -> Option<usize> {
    let at = |x: usize, y: usize| &px[(y * w + x) * 4..(y * w + x) * 4 + 3];
    let ground = at(w - 6, TOP - 6);
    // on a dark ground what is darker still is the shadow of a button over it
    let dark = ground.iter().all(|c| *c < 128);
    (TOP - 8..h).find(|y| if dark { at(x, *y).iter().zip(ground).any(|(a, b)| a > b) } else { at(x, *y) != ground })
}

/// The card of the data folder holds its text: free lines over the card, then free lines in it over the text.
fn folder_in_its_card(w: usize, px: &[u8], scale: f32) -> bool {
    let plain = |y: usize| {
        let row = &px[(y * w + (200.0 * scale) as usize) * 4..(y * w + (520.0 * scale) as usize) * 4];
        row.chunks(4).all(|p| p == &row[..4]).then(|| row[..3].to_vec())
    };
    let (from, to) = ((312.0 * scale) as usize, (345.0 * scale) as usize);
    let mut runs: Vec<(Vec<u8>, usize)> = vec![];
    for y in from..to {
        match (plain(y), runs.last_mut()) {
            (Some(c), Some(last)) if last.0 == c => last.1 += 1,
            (Some(c), _) => runs.push((c, 1)),
            (None, _) => runs.push((vec![], 0)),
        }
    }
    runs.iter().filter(|r| r.1 >= (6.0 * scale) as usize).count() >= 2
}

pub fn run(dir: PathBuf, suffix: &'static str) {
    let pictures = dir.as_os_str() != "-";
    if pictures {
        let _ = std::fs::create_dir_all(&dir);
    }
    show_queue(42);
    settings_window::pass_card(None);
    settings_window::agents(agents_on());
    let mut steps: Vec<(String, Set, bool)> = vec![];
    for (wide, high) in [(960, 600), (1440, 860), (1920, 1040)] {
        let mut add = |name: String, set: Set, page: bool| {
            steps.push((format!("{wide}-{name}"), Box::new(move || { size(wide as f32, high as f32); set(); }), page));
        };
        for (page, name) in PAGES {
            add(name.into(), Box::new(move || {
                match page {
                    0 => { show_talk(); settings_window::summary(summary_view(ready(), 7)); w(|ui| ui.global::<Summary>().set_open(false)); }
                    7 => { show_models(Some(100.0)); w(|ui| ui.set_model_open("parakeet-uk".into())); }
                    8 => { settings_window::people(contacts()); w(|ui| ui.global::<People>().invoke_show(7)); }
                    10 => settings_window::replacements(Ok(Replacements { list: vec![Swap { heard: vec!["верцель".into(), "версель".into()], write: "Vercel".into() }], ..Default::default() })),
                    _ => {}
                }
                w(|ui| ui.set_page(page));
            }), true);
        }
        // the most rows a page can have, and the bar of an update under it
        if wide == 960 {
            for page in [2, 5, 1, 3, 4] {
                add(format!("bar-{page}"), Box::new(move || {
                    settings_window::update_state("1.2.0", &settings_window::Update::Found("1.3.0".into()));
                    w(|ui| {
                        ui.set_fit_text(false);
                        ui.set_emoji_ready(true);
                        ui.set_emoji(true);
                        ui.set_page(page);
                    });
                }), true);
            }
            add("bar-gone".into(), Box::new(|| settings_window::update_state("1.2.0", &settings_window::Update::Latest)), false);
        }
        if wide == 960 {
            // a folder of the user's own: its path and one more button
            add("bar-folder".into(), Box::new(|| {
                settings_window::update_state("1.2.0", &settings_window::Update::Found("1.3.0".into()));
                settings_window::data_folder(data_view(DataState::Idle, true));
                w(|ui| ui.set_page(5));
            }), true);
            // a path of 200 characters, then its hint
            add("bar-long-folder".into(), Box::new(|| {
                let path = format!("D:\\Робочі документи\\{}\\Movo", "Записи розмов за 2026 рік\\".repeat(7).trim_end_matches('\\'));
                settings_window::data_folder(DataView { path, ..data_view(DataState::Idle, true) });
                w(|ui| {
                    ui.set_page(5);
                    ui.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(300.0, 377.0) });
                });
            }), true);
            add("bar-long-folder-hint".into(), Box::new(|| {}), true);
            add("bar-folder-gone".into(), Box::new(|| {
                settings_window::update_state("1.2.0", &settings_window::Update::Latest);
                settings_window::data_folder(data_view(DataState::Idle, false));
            }), false);
        }
        for (name, set) in records() {
            add(format!("record-{name}"), Box::new(move || {
                w(|ui| {
                    ui.set_page(0);
                    ui.set_details_open(false);
                    ui.set_confirm_audio(false);
                    ui.set_confirm_retry(false);
                    ui.global::<Summary>().set_open(false);
                });
                settings_window::record_page(None);
                set();
            }), false);
        }
    }
    let (at, fails, held) = (std::cell::Cell::new(0), std::cell::Cell::new(0), std::cell::Cell::new(false));
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(450), move || {
        let i = at.get();
        // what is done `soon` has its own time, also where the window is drawn slowly
        if i > 0 && steps[i - 1].0.contains("-voices-") && !held.replace(true) {
            return;
        }
        held.set(false);
        if i > 0 {
            let (name, _, page) = &steps[i - 1];
            let mut wrong = vec![];
            if w(|ui| ui.get_fits()) == Some(false) {
                wrong.push("larger than the window".into());
            }
            wrong.extend(wrong_on(name));
            if let Some((wide, high, px)) = settings_window::snapshot() {
                if *page || name.ends_with("record-none") {
                    let scale = w(|ui| ui.window().scale_factor()).unwrap_or(1.0);
                    let (l, r) = (top(wide as usize, high as usize, &px, (230.0 * scale) as usize), top(wide as usize, high as usize, &px, wide as usize - (60.0 * scale) as usize));
                    // in a narrow window the people and the tabs are over a record's text
                    let (l, r) = if name == "960-records" { (l, l) } else { (l, r) };
                    if (l, r) != (Some(TOP), Some(TOP)) {
                        wrong.push(format!("begins at {l:?} on the left, {r:?} on the right, not {TOP}"));
                    }
                }
                if name.starts_with("960-bar-long-folder") && !folder_in_its_card(wide as usize, &px, w(|ui| ui.window().scale_factor()).unwrap_or(1.0)) {
                    wrong.push("the path does not fit its card".into());
                }
                if pictures {
                    let mut b = wide.to_le_bytes().to_vec();
                    b.extend(high.to_le_bytes());
                    b.extend(px);
                    let _ = std::fs::write(dir.join(format!("{name}{suffix}.rgba")), b);
                }
            }
            println!("{} {name}{}", if wrong.is_empty() { "PASS" } else { "FAIL" }, wrong.iter().map(|t: &String| format!(": {t}")).collect::<String>());
            fails.set(fails.get() + usize::from(!wrong.is_empty()));
        }
        match steps.get(i) {
            Some((_, set, _)) => set(),
            None => {
                println!("{}", if fails.get() == 0 { "all passed".into() } else { format!("FAILED: {}", fails.get()) });
                settings_window::close();
                std::process::exit(i32::from(fails.get() > 0));
            }
        }
        at.set(i + 1);
    });
    slint::run_event_loop_until_quit().unwrap();
}
