//! `show --keys` (in Ukrainian: it knows parts by their names): real keys (window messages) after real clicks. Every button of every state below is clicked; where it is
//! gone afterwards, Esc and, on Записи, Ctrl+F must still reach the window. Then the dialogs, which let no key through to
//! the page under them (`--keys 1`, `--keys 2`: one half each, to run at the same time), the sliders by the arrows and the fields that keep what is typed when they are left.

use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::rc::Rc;
use std::time::Duration;

use i_slint_core::accessibility::AccessibleStringProperty as Said;
use i_slint_core::item_tree::{ItemRc, ItemWeak};
use i_slint_core::items::AccessibleRole;
use i_slint_core::window::WindowInner;
use settings_window::with_window as w;
use slint::ComponentHandle;
use texts::tr;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_KEYDOWN, WM_KEYUP};

use super::*;

/// What is done after so many ticks of the timer.
type Step = (u32, Box<dyn FnOnce(&mut Run)>);
type Steps = Vec<Step>;

/// A key of the keyboard: its virtual key, scan code, and whether it is one of the grey ones.
#[derive(Clone, Copy)]
struct Hit(u16, u32, bool);
const ESC: Hit = Hit(0x1B, 0x01, false);
const CTRL: Hit = Hit(0x11, 0x1D, false);
const F: Hit = Hit(0x46, 0x21, false);
const RIGHT: Hit = Hit(0x27, 0x4D, true);
const LEFT: Hit = Hit(0x25, 0x4B, true);
const UP: Hit = Hit(0x26, 0x48, true);
const END: Hit = Hit(0x23, 0x4F, true);
const ENTER: Hit = Hit(0x0D, 0x1C, false);
const TAB: Hit = Hit(0x09, 0x0F, false);

/// What is pasted.
const PASTED: &str = "ключ \"C:\\нова\" 'м’ята' <b class=\"x\">";

fn post(k: Hit, down: bool) {
    let Some(h) = accent::window() else { return };
    let how = 1 | k.1 << 16 | u32::from(k.2) << 24 | if down { 0 } else { 0xC000_0000 };
    // SAFETY: the open window of this thread.
    let _ = unsafe { PostMessageW(Some(h), if down { WM_KEYDOWN } else { WM_KEYUP }, WPARAM(k.0 as usize), LPARAM(how as i32 as isize)) };
}

fn press(k: Hit) {
    post(k, true);
    post(k, false);
}

fn find_keys() {
    post(CTRL, true);
    press(F);
    post(CTRL, false);
}

struct Part {
    item: ItemWeak,
    name: String,
    at: (f32, f32),
}

fn said(i: &ItemRc, what: Said) -> String {
    i.accessible_string_property(what).map(|s| s.to_string()).unwrap_or_default()
}

/// The parts of this role that are seen and can be used now.
fn parts(role: AccessibleRole) -> Vec<Part> {
    let mut found = vec![];
    w(|ui| {
        let size = ui.window().size().to_logical(ui.window().scale_factor());
        let mut look = |i: &ItemRc| {
            if i.is_accessible() && i.accessible_role() == role && i.is_visible() && said(i, Said::Enabled) != "false" && said(i, Said::Expandable) != "true" {
                let g = i.geometry();
                let at = i.map_to_window(g.center());
                if at.x > 0.0 && at.y > 0.0 && at.x < size.width && at.y < size.height {
                    found.push(Part { item: i.downgrade(), name: said(i, Said::Label), at: (at.x, at.y) });
                }
            }
        };
        fn walk(i: ItemRc, look: &mut dyn FnMut(&ItemRc)) {
            look(&i);
            let mut child = i.first_child();
            while let Some(c) = child {
                child = c.next_sibling();
                walk(c, look);
            }
        }
        walk(ItemRc::new_root(WindowInner::from_pub(ui.window()).component()), &mut look);
    });
    found
}

/// Where the tab of this name beside the list of records is.
pub fn tab_at(name: &str) -> Option<(f32, f32)> {
    parts(AccessibleRole::Tab).into_iter().find(|p| p.name == name && p.at.0 > 440.0).map(|p| p.at)
}

/// The segments and tabs right of the menu, by name and middle.
pub fn tabs() -> Vec<(String, (f32, f32))> {
    parts(AccessibleRole::Tab).into_iter().filter(|p| p.at.0 > 181.0).map(|p| (p.name, p.at)).collect()
}

/// What the keyboard is on is the search over the list of records.
fn in_search() -> bool {
    w(|ui| WindowInner::from_pub(ui.window()).focus_item.borrow().upgrade().is_some_and(|i| said(&i, Said::Label) == "Пошук у записах")) == Some(true)
}

fn menu_open() -> bool {
    w(|ui| !WindowInner::from_pub(ui.window()).active_popups().is_empty()) == Some(true)
}

thread_local! {
    /// what the window asked of the program
    static ASKED: RefCell<Rc<RefCell<Vec<String>>>> = RefCell::default();
}

/// How many times the program was asked about the data folder: its dialog closes by the program.
fn folder_asked() -> usize {
    ASKED.with(|a| a.borrow().borrow().iter().filter(|a| a.starts_with("data ")).count())
}

/// Whatever Esc can close: it changes when Esc is heard.
fn closable() -> String {
    w(|ui| format!("{:?}", (folder_asked(), ui.global::<People>().get_confirm_person(), ui.get_confirm_delete(), ui.get_records_settings(), ui.global::<DataFolder>().get_state(), ui.global::<SummaryServer>().get_asking(), ui.get_drop(), ui.get_fixing(), ui.get_record_open(), ui.get_record_editing(), ui.global::<People>().get_editing(), ui.global::<Summary>().get_editing()))).unwrap_or_default()
}

struct State {
    name: &'static str,
    set: Box<dyn Fn()>,
    /// what the program does after any button of the state
    answer: Box<dyn Fn()>,
}

fn page(n: i32) {
    w(|ui| ui.set_page(n));
}

fn states() -> Vec<State> {
    fn s(name: &'static str, set: impl Fn() + 'static, answer: impl Fn() + 'static) -> State {
        State { name, set: Box::new(set), answer: Box::new(answer) }
    }
    let quiet = || settings_window::RecordView { retry: false, audio: false, ..record_view(4) };
    let record = |f: fn(&mut settings_window::RecordView)| {
        move || {
            let mut v = record_view(4);
            f(&mut v);
            settings_window::record_page(Some(v));
        }
    };
    let done = move || settings_window::record_page(Some(quiet()));
    let sum = |state: fn() -> SummaryView| {
        move || {
            show_talk();
            settings_window::summary(state());
            w(|ui| ui.global::<Summary>().set_open(true));
        }
    };
    let working = || settings_window::summary(summary_view(SummaryState::Working { text: tr("Читаю розмову…").into(), percent: Some(45) }, 0));
    let model = |percent: Option<f32>, open: &'static str, asks: bool| {
        move || {
            page(7);
            show_models(percent);
            w(|ui| {
                ui.set_model_open(open.into());
                ui.set_confirm_model_delete(asks);
            });
        }
    };
    let person = |who: i32, category: i32| {
        move || {
            page(8);
            settings_window::people(contacts());
            w(|ui| {
                let g = ui.global::<People>();
                g.set_open(7);
                g.set_confirm_person(who);
                g.set_confirm_category(category);
            });
        }
    };
    let fewer = || {
        let mut c = contacts();
        c.people.retain(|p| p.id != 7);
        c.categories.retain(|c| c.0 != 1);
        settings_window::people(c);
    };
    let server = |v: fn() -> ServerView, edit: bool, tab: i32| {
        move || {
            page(7);
            show_models(None);
            settings_window::summary_server(v());
            w(|ui| {
                ui.set_model_open("server".into());
                if edit {
                    ui.global::<SummaryServer>().invoke_edit();
                }
                if tab >= 0 {
                    ui.global::<SummaryServer>().set_tab(tab);
                }
            });
        }
    };
    let gone = || settings_window::summary_server(ServerView::default());
    let folder = |state: DataState| {
        move || {
            page(5);
            settings_window::data_folder(data_view(state.clone(), false));
        }
    };
    let update = |u: settings_window::Update, on: i32| {
        move || {
            page(on);
            settings_window::update_state("1.2.0", &u);
        }
    };
    let latest = || settings_window::update_state("1.2.0", &settings_window::Update::Latest);
    vec![
        s("record", record(|v| (v.note, v.note_news, v.title_by_agent) = ("Оброблено ще раз.".into(), true, true)), done),
        s("record in processing", record(|v| (v.busy, v.stoppable, v.retry) = (true, true, false)), done),
        s("only the audio?", || { settings_window::record_page(Some(record_view(4))); w(|ui| ui.set_confirm_audio(true)); }, || {}),
        s("how many voices?", || { settings_window::record_page(Some(record_view(4))); w(|ui| ui.invoke_record_ask_retry()); }, || {}),
        s("list of records", || {}, || show_queue(42)),
        s("two texts", || settings_window::record_page(Some(compare_view())), done),
        s("no summary", sum(|| summary_view(SummaryState::None, 0)), working),
        s("summary in work", sum(|| summary_view(SummaryState::Working { text: String::new(), percent: Some(45) }, 0)), || settings_window::summary(summary_view(SummaryState::None, 0))),
        s("summary", sum(|| summary_view(SummaryState::Ready { outdated: true, same: true }, 7)), working),
        s("summary edited", || { show_talk(); settings_window::summary(summary_view(SummaryState::Ready { outdated: false, same: false }, 7)); w(|ui| { ui.global::<Summary>().set_open(true); ui.global::<Summary>().invoke_edit(2, 1); }); }, || {}),
        s("two summaries", sum(summary_choice), || settings_window::summary(summary_view(SummaryState::Ready { outdated: false, same: false }, 7))),
        s("summary failed", sum(|| summary_view(SummaryState::Failed("x".into()), 0)), working),
        s("server failed", sum(|| summary_view(SummaryState::ServerFailed("x".into()), 0)), working),
        s("no model for summaries", sum(|| summary_view(SummaryState::NoModel, 0)), || {}),
        s("words to ask about", || { show_rows_of_unsure(); w(|ui| ui.global::<Unsure>().set_open(true)); }, || {}),
        s("a model not here", model(None, "parakeet-uk", false), || show_models(Some(40.0))),
        s("a model on its way", model(Some(40.0), "parakeet-uk", false), || show_models(None)),
        s("a model here", model(Some(100.0), "parakeet-uk", false), || { w(|ui| ui.set_records_model("parakeet-uk".into())); }),
        s("delete the model?", model(Some(100.0), "parakeet-uk", true), || {}),
        s("a file of one's own", || { page(7); language_models(); w(|ui| ui.set_model_open("gguf".into())); }, || { w(|ui| ui.set_summary_model("gguf".into())); }),
        s("a server connected", server(cloud_server, false, -1), gone),
        s("a server changed", server(cloud_server, true, -1), gone),
        s("servers found", server(|| own_servers(true), false, 4), || settings_window::summary_server(own_connected())),
        s("no emoji yet", || { page(2); w(|ui| ui.set_emoji_ready(false)); }, || { w(|ui| ui.set_emoji_ready(true)); }),
        s("a button is learned", || { page(1); w(|ui| ui.invoke_learn()); }, || {}),
        s("a person", person(0, 0), || {}),
        s("delete the person?", person(7, 0), fewer),
        s("delete the category?", person(0, 1), fewer),
        s("a list of words", || { page(10); settings_window::replacements(Ok(Replacements { list: vec![Swap { heard: vec!["верцель".into(), "версель".into()], write: "Vercel".into() }], ..Default::default() })); }, || {}),
        s("no update known", update(settings_window::Update::Latest, 6), update(settings_window::Update::Checking, 6)),
        s("an update", update(settings_window::Update::Ready("1.3.0".into()), 6), latest),
        s("an update, another page", update(settings_window::Update::Ready("1.3.0".into()), 5), latest),
        s("the data elsewhere", || { page(5); settings_window::data_folder(data_view(DataState::Idle, true)); }, folder(DataState::Idle)),
        s("move the data?", folder(DataState::Ask { cloud: false }), folder(DataState::Waiting)),
        s("move the data to a cloud?", folder(DataState::Ask { cloud: true }), folder(DataState::Waiting)),
        s("data found there", folder(DataState::Found), folder(DataState::Failed("x".into()))),
        s("the move waits", folder(DataState::Waiting), folder(DataState::Idle)),
        s("the data moves", folder(DataState::Moving(42.0)), folder(DataState::Failed("x".into()))),
        s("the settings of recording", || { w(|ui| ui.set_records_settings(true)); }, || {}),
        // the last ones: the window stays wide. A record's buttons over its text are in the line of its name there, and the
        // agents' buttons are seen
        s("a record in a wide window", || { size(1440.0, 860.0); settings_window::record_page(Some(record_view(4))); }, || {}),
        s("a summary in a wide window", || { size(1440.0, 860.0); show_talk(); settings_window::summary(summary_view(SummaryState::Ready { outdated: false, same: false }, 7)); w(|ui| ui.global::<Summary>().set_open(true)); }, working),
        s("agents", || { size(1440.0, 860.0); page(9); settings_window::agents(agents_on()); }, || {}),
    ]
}

/// The window as it opens, on Записи.
fn afresh() {
    page(0);
    w(|ui| {
        ui.set_drop("".into());
        ui.set_fixing(-1);
        ui.set_learning(false);
        ui.set_records_settings(false);
        ui.set_confirm_audio(false);
        ui.set_confirm_delete(false);
        ui.set_confirm_retry(false);
        ui.set_confirm_model_delete(false);
        ui.set_records_model("tinyasr".into());
        ui.global::<People>().set_confirm_person(0);
        ui.global::<People>().set_confirm_category(0);
        ui.global::<SummaryServer>().set_asking(false);
        ui.global::<Summary>().set_open(false);
        ui.global::<Unsure>().set_open(false);
    });
    settings_window::data_folder(data_view(DataState::Idle, false));
    settings_window::pass_card(None);
    settings_window::record_page(None);
    show_records();
}

mod station {
    use std::ffi::c_void;
    type H = *mut c_void;
    #[link(name = "user32")]
    unsafe extern "system" {
        pub fn CreateWindowStationW(name: *const u16, flags: u32, access: u32, security: *const c_void) -> H;
        pub fn SetProcessWindowStation(station: H) -> i32;
        pub fn CreateDesktopW(name: *const u16, device: *const u16, mode: *const c_void, flags: u32, access: u32, security: *const c_void) -> H;
        pub fn SetThreadDesktop(desktop: H) -> i32;
        pub fn OpenClipboard(window: H) -> i32;
        pub fn EmptyClipboard() -> i32;
        pub fn SetClipboardData(format: u32, data: H) -> H;
        pub fn CloseClipboard() -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn GlobalAlloc(flags: u32, bytes: usize) -> H;
        pub fn GlobalLock(data: H) -> H;
        pub fn GlobalUnlock(data: H) -> i32;
    }
}

/// The check pastes, and the clipboard is the user's: a window station has one of its own, so this process moves to a new
/// one before it makes a window. Without it the check does not go on.
pub fn own_clipboard() {
    use std::ptr::{null, null_mut};
    let name: Vec<u16> = "check\0".encode_utf16().collect();
    let text: Vec<u16> = PASTED.encode_utf16().chain([0]).collect();
    // SAFETY: handles from the calls before, each looked at; the memory is as large as the text and goes to the clipboard.
    unsafe {
        let station = station::CreateWindowStationW(null(), 0, 0x037F, null());
        assert!(!station.is_null() && station::SetProcessWindowStation(station) != 0, "no window station of its own");
        let desktop = station::CreateDesktopW(name.as_ptr(), null(), null(), 0, 0x01FF, null());
        assert!(!desktop.is_null() && station::SetThreadDesktop(desktop) != 0, "no desktop of its own");
        assert!(station::OpenClipboard(null_mut()) != 0, "its clipboard does not open");
        station::EmptyClipboard();
        let data = station::GlobalAlloc(2, text.len() * 2);
        std::ptr::copy_nonoverlapping(text.as_ptr(), station::GlobalLock(data).cast(), text.len());
        station::GlobalUnlock(data);
        station::SetClipboardData(13, data);
        station::CloseClipboard();
    }
}

/// The place and the text of the field that has the keyboard.
fn field() -> Option<((f32, f32), String)> {
    w(|ui| {
        let i = WindowInner::from_pub(ui.window()).focus_item.borrow().upgrade()?;
        let input = i.downcast::<i_slint_core::items::TextInput>()?;
        let at = i.map_to_window(i.geometry().center());
        Some(((at.x, at.y), input.as_pin_ref().text().to_string()))
    })
    .flatten()
}

/// The fields that keep what is typed when they are left: the right button, «Вставити», then Tab.
fn fields(asked: &Rc<RefCell<Vec<String>>>) -> Steps {
    fn named(what: &'static str) {
        w(|ui| ui.set_record_editing(what.into()));
    }
    // each: the save it makes, what is opened first, the field, whether it is edited
    type Case = (&'static str, &'static str, fn(), fn(), fn() -> bool);
    let page_of_record = || settings_window::record_page(Some(record_view(4)));
    let all: Vec<Case> = vec![
        ("the title", "retitle", page_of_record, || named("title"), || w(|ui| ui.get_record_editing() == "title") == Some(true)),
        ("a speaker's name", "rename", page_of_record, || named("me"), || w(|ui| ui.get_record_editing() == "me") == Some(true)),
        ("«ще варіант»", "replacements", || {
            page(10);
            settings_window::replacements(Ok(Default::default()));
        }, || {
            w(|ui| ui.global::<Swaps>().invoke_add());
        }, || field().is_some()),
    ];
    let mut steps: Steps = vec![];
    for (name, save, open, set, editing) in all {
        let saves = {
            let asked = asked.clone();
            move || asked.borrow().iter().filter(|a| a.starts_with(save)).cloned().collect::<Vec<_>>()
        };
        let (a, s2, s3, s4) = (asked.clone(), saves.clone(), saves.clone(), saves);
        steps.push((0, Box::new(|_| afresh())));
        steps.push((1, Box::new(move |_| open())));
        steps.push((2, Box::new(move |_| set())));
        steps.push((6, Box::new(move |run| {
            a.borrow_mut().clear();
            let Some((at, _)) = field() else { return run.ok(false, &format!("{name}: the field is ready to type in")) };
            // typed first: what a field that is left would save
            keys(&["а", "б"]);
            use slint::platform::{PointerEventButton::Right, WindowEvent};
            let position = slint::LogicalPosition::new(at.0, at.1);
            w(|ui| {
                ui.window().dispatch_event(WindowEvent::PointerMoved { position });
                ui.window().dispatch_event(WindowEvent::PointerPressed { position, button: Right });
                ui.window().dispatch_event(WindowEvent::PointerReleased { position, button: Right });
            });
        })));
        steps.push((2, Box::new(move |run| {
            run.ok(menu_open() && s2().is_empty(), &format!("{name}: the right button opens the menu and saves nothing: {:?}", s2()));
            // the last but one
            press(END);
            press(UP);
            press(ENTER);
        })));
        steps.push((3, Box::new(move |run| {
            let text = field().map(|f| f.1).unwrap_or_default();
            run.ok(text == format!("аб{PASTED}") && editing() && !menu_open() && s3().is_empty(), &format!("{name}: «Вставити» puts the text in and the field is still edited: {text:?} {:?}", s3()));
            press(TAB);
        })));
        steps.push((3, Box::new(move |run| run.ok(s4().len() == 1, &format!("{name}: left, it is saved once: {:?}", s4())))));
    }
    steps
}

struct Run {
    todo: VecDeque<Step>,
    fails: Vec<String>,
    /// buttons looked at already, by name and place
    known: HashSet<String>,
    gone: usize,
}

impl Run {
    /// `f` after `ticks` of the timer, before what is planned already.
    fn next(&mut self, steps: Steps) {
        for s in steps.into_iter().rev() {
            self.todo.push_front(s);
        }
    }

    fn ok(&mut self, good: bool, what: &str) {
        println!("{} {what}", if good { "PASS" } else { "FAIL" });
        if !good {
            self.fails.push(what.into());
        }
    }
}

/// Buttons that open a dialog of Windows.
fn opens_windows(name: &str) -> bool {
    ["Відкрити файл", "Змінити…", "Інша папка…", "Вибрати файл…", "Інший файл…"].contains(&name)
}

/// One click on the `n`th button of this name in the state, then one key.
fn click_then(state: Rc<State>, name: String, n: usize, find: bool) -> Steps {
    let part: Rc<RefCell<Option<Part>>> = Rc::default();
    let before: Rc<RefCell<Option<String>>> = Rc::default();
    let (s1, s2, s3) = (state.clone(), state.clone(), state);
    let (p1, p2, p3) = (part.clone(), part.clone(), part);
    let (b1, b2) = (before.clone(), before);
    vec![
        (0, Box::new(|_| afresh())),
        (1, Box::new(move |_| (s1.set)())),
        (4, Box::new(move |_| {
            let p = parts(AccessibleRole::Button).into_iter().filter(|p| p.name == name).nth(n);
            if let Some(p) = &p {
                click(p.at.0, p.at.1);
            }
            *p1.borrow_mut() = p;
        })),
        (1, Box::new(move |_| (s2.answer)())),
        (4, Box::new(move |run| {
            let p = p2.borrow();
            let Some(p) = p.as_ref() else { return };
            let gone = settings_window::is_open() && !menu_open() && !p.item.upgrade().is_some_and(|i| i.is_visible());
            run.known.insert(format!("{} {:?}", p.name, p.at));
            if !gone {
                return;
            }
            let covered = w(|ui| ui.global::<DataFolder>().get_state() > 0) == Some(true);
            if find {
                // a field that took the place of the button has the keyboard itself
                if covered || field().is_some() || w(|ui| ui.get_page()) != Some(0) {
                    return;
                }
                find_keys();
            } else {
                // something for Esc to close, where the state has nothing
                if !covered {
                    w(|ui| ui.global::<People>().set_confirm_person(999));
                } else if w(|ui| ui.global::<DataFolder>().get_state()) == Some(7) {
                    return;
                }
                press(ESC);
            }
            *b1.borrow_mut() = Some(closable());
        })),
        (1, Box::new(move |run| {
            let (p, before) = (p3.borrow(), b2.borrow());
            let (Some(p), Some(before)) = (p.as_ref(), before.as_ref()) else { return };
            run.gone += usize::from(!find);
            let good = if find { in_search() } else { closable() != *before };
            run.ok(good, &format!("{}: «{}» goes with its click, {} is heard", s3.name, p.name, if find { "Ctrl+F" } else { "Esc" }));
        })),
    ]
}

fn sweep(state: State) -> Steps {
    let state = Rc::new(state);
    let s = state.clone();
    vec![
        (0, Box::new(|_| afresh())),
        (1, Box::new(move |_| (s.set)())),
        (4, Box::new(move |run| {
            let all = parts(AccessibleRole::Button);
            if all.is_empty() {
                run.ok(false, &format!("{}: no button found", state.name));
            }
            for (i, p) in all.iter().enumerate().rev() {
                let n = all[..i].iter().filter(|q| q.name == p.name).count();
                // of a row for each person or category two are enough
                if n > 1 || opens_windows(&p.name) || run.known.contains(&format!("{} {:?}", p.name, p.at)) {
                    continue;
                }
                let mut steps = click_then(state.clone(), p.name.clone(), n, false);
                if w(|ui| ui.get_page()) == Some(0) {
                    steps.extend(click_then(state.clone(), p.name.clone(), n, true));
                }
                run.next(steps);
            }
        })),
    ]
}

/// Ctrl+F while a dialog lies over Записи.
fn dialogs() -> Steps {
    type Case = (&'static str, fn(), fn() -> bool);
    let all: Vec<Case> = vec![
        ("«Видалити запис?»", || { settings_window::record_page(Some(record_view(4))); w(|ui| ui.set_confirm_delete(true)); }, || w(|ui| ui.get_confirm_delete()) == Some(true)),
        ("the settings of recording", || { w(|ui| ui.set_records_settings(true)); }, || w(|ui| ui.get_records_settings()) == Some(true)),
        ("the question about a server", || { show_talk(); settings_window::server_question(ServerQuestion { of: "a".into(), name: "OpenAI".into(), names: false, passes: false }); }, || w(|ui| ui.global::<SummaryServer>().get_asking()) == Some(true)),
        ("the data folder", || settings_window::data_folder(data_view(DataState::Ask { cloud: false }, false)), || w(|ui| ui.global::<DataFolder>().get_state() > 0) == Some(true)),
    ];
    let mut steps: Steps = vec![];
    for (name, set, open) in all {
        steps.push((0, Box::new(|_| afresh())));
        steps.push((1, Box::new(move |_| set())));
        steps.push((4, Box::new(|_| find_keys())));
        let asked = Rc::new(std::cell::Cell::new(0));
        let asked_now = asked.clone();
        steps.push((1, Box::new(move |run| {
            run.ok(open() && !in_search(), &format!("{name}: Ctrl+F stays in it"));
            asked.set(folder_asked());
            press(ESC);
        })));
        steps.push((4, Box::new(move |run| {
            run.ok(!open() || folder_asked() > asked_now.get(), &format!("{name}: Esc closes it"));
            settings_window::data_folder(data_view(DataState::Idle, false));
        })));
        steps.push((4, Box::new(|_| find_keys())));
        steps.push((1, Box::new(move |run| run.ok(in_search(), &format!("{name}: closed, Ctrl+F finds the search")))));
    }
    steps
}

/// The sliders of «Індикатор» by the arrows, each both ways.
fn sliders() -> Steps {
    fn values() -> [f32; 4] {
        w(|ui| [ui.get_margin(), ui.get_side_margin(), ui.get_size(), ui.get_transparency()].map(|v| v as f32)).unwrap_or_default()
    }
    let mut steps: Steps = vec![(0, Box::new(|_| {
        afresh();
        size(960.0, 900.0);
        page(4);
        w(|ui| {
            ui.set_overlay(true);
            ui.set_position(3);
        });
    }))];
    for n in 0..4 {
        let was: Rc<std::cell::Cell<[f32; 4]>> = Rc::default();
        let (w1, w2, w3) = (was.clone(), was.clone(), was);
        steps.push((4, Box::new(move |run| {
            let all = parts(AccessibleRole::Slider);
            if all.len() != 4 {
                run.ok(false, &format!("four sliders, not {}", all.len()));
            }
            if let Some(p) = all.get(n) {
                click(p.at.0, p.at.1);
            }
            w1.set(values());
            press(RIGHT);
        })));
        steps.push((1, Box::new(move |run| {
            run.ok(values()[n] > w2.get()[n], &format!("slider {n}: → moves it from {} to {}", w2.get()[n], values()[n]));
            w2.set(values());
            press(LEFT);
        })));
        steps.push((1, Box::new(move |run| run.ok(values()[n] < w3.get()[n], &format!("slider {n}: ← moves it from {} to {}", w3.get()[n], values()[n])))));
    }
    steps.push((0, Box::new(|_| size(960.0, 600.0))));
    steps
}

pub fn run(asked: Rc<RefCell<Vec<String>>>) {
    ASKED.set(asked.clone());
    let mut run = Run { todo: VecDeque::new(), fails: vec![], known: HashSet::new(), gone: 0 };
    let half = std::env::args().skip_while(|a| a != "--keys").nth(1).and_then(|h| h.parse::<usize>().ok());
    let mut steps = vec![];
    if half != Some(2) {
        steps.extend(sliders());
        steps.extend(dialogs());
        steps.extend(fields(&asked));
    }
    for (i, s) in states().into_iter().enumerate() {
        if half.is_none_or(|h| i % 2 == h - 1) {
            steps.extend(sweep(s));
        }
    }
    run.next(steps);
    let mut wait = 10;
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(60), move || {
        if wait > 0 {
            wait -= 1;
            return;
        }
        let Some((_, step)) = run.todo.pop_front() else {
            println!("{} buttons go with their click", run.gone);
            println!("{}", if run.fails.is_empty() { "all passed".to_string() } else { format!("FAILED: {} checks", run.fails.len()) });
            std::process::exit(i32::from(!run.fails.is_empty()));
        };
        // no screen draws this desktop, and what is new in the window is made when it is drawn
        w(|ui| WindowInner::from_pub(ui.window()).ensure_tree_instantiated());
        step(&mut run);
        wait = run.todo.front().map_or(0, |s| s.0);
    });
    slint::run_event_loop_until_quit().unwrap();
}
