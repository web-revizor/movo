//! `show --moves <folder>`: from every page to Записи, Люди and Моделі and back, at 960, 1440 and 1920 px, with records and
//! people, with none, and with what is on the new page changed at that very moment. The time is the check's own: the parts
//! of the window right of the menu are measured at the change and 40, 80, 160 and 300 ms after it, and must be where they
//! stay; nothing of the page that is left may be among them. `-` for the folder: no pictures.

use std::cell::Cell;
use std::path::{Path, PathBuf};

use i_slint_core::accessibility::AccessibleStringProperty as Said;
use i_slint_core::animations::{Instant, update_animations};
use i_slint_core::item_tree::ItemRc;
use i_slint_core::properties::ChangeTracker;
use i_slint_core::window::WindowInner;
use settings_window::with_window as w;

use super::*;

const MENU: f32 = 181.0;
const AT: [u64; 5] = [0, 40, 80, 160, 300];
/// Everything rests by then.
const REST: u64 = 600;
const TO: [i32; 3] = [0, 8, 7];

type Rect = [f32; 4];
/// Does its changes: how many, how many of them wrong.
type Step = Box<dyn Fn(&Clock) -> (u32, u32)>;

fn name(page: i32) -> &'static str {
    pages::PAGES.iter().find(|p| p.0 == page).map_or("?", |p| p.1)
}

/// The parts seen right of the menu.
fn seen() -> Vec<(ItemRc, Rect)> {
    fn walk(i: ItemRc, out: &mut Vec<(ItemRc, Rect)>) {
        let there = i.is_visible();
        // a part that is hidden, with all that is in it
        if !there && i.borrow().as_ref().clips_children() {
            return;
        }
        if there {
            let g = i.geometry();
            let at = i.map_to_window(g.origin);
            if at.x + g.width() > MENU && g.width() > 0.0 && g.height() > 0.0 {
                out.push((i.clone(), [at.x, at.y, g.width(), g.height()]));
            }
        }
        let mut child = i.first_child();
        while let Some(c) = child {
            child = c.next_sibling();
            walk(c, out);
        }
    }
    let mut out = vec![];
    w(|ui| walk(ItemRc::new_root(WindowInner::from_pub(ui.window()).component()), &mut out));
    out
}

fn called(i: &ItemRc) -> String {
    let mut at = Some(i.clone());
    for _ in 0..6 {
        let Some(i) = at else { break };
        if let Some(s) = i.accessible_string_property(Said::Label).filter(|s| !s.is_empty()) {
            return format!("«{s}»");
        }
        at = i.parent_item(i_slint_core::item_tree::ParentItemTraversalMode::StopAtPopups);
    }
    "a part".into()
}

/// What is not in its place in a frame; `rest`: the window at rest.
fn differs(frame: &[(ItemRc, Rect)], rest: &[(ItemRc, Rect)]) -> Vec<String> {
    let mut wrong = vec![];
    for (i, r) in frame {
        match rest.iter().find(|(j, _)| i == j) {
            None => wrong.push(format!("{} {r:.0?} is not of this page", called(i))),
            Some((_, to)) if r.iter().zip(to).any(|(a, b)| (a - b).abs() > 0.5) => wrong.push(format!("{} {r:.0?} -> {to:.0?}", called(i))),
            _ => {}
        }
    }
    for (i, r) in rest.iter().filter(|(i, _)| !frame.iter().any(|(j, _)| i == j)) {
        wrong.push(format!("{} {r:.0?} comes later", called(i)));
    }
    wrong
}

/// What the pages show; `full`: records with one open, people with one open.
fn fill(full: bool) {
    if full {
        show_records();
        show_talk();
        settings_window::summary(summary_view(SummaryState::Ready { outdated: false, same: false }, 7));
        settings_window::people(contacts());
        w(|ui| ui.global::<People>().invoke_show(7));
    } else {
        settings_window::records(&[], settings_window::RecordPhase::Idle);
        settings_window::record_page(None);
        w(|ui| ui.global::<People>().set_open(0));
        settings_window::people(Contacts::default());
    }
}

/// The line under the pages that says a new version is there.
fn version(there: bool) {
    settings_window::update_state("1.2.0", &if there { settings_window::Update::Found("1.3.0".into()) } else { settings_window::Update::Latest });
}

/// Time of the check's own, ahead of the real one.
pub struct Clock(Cell<Instant>);

impl Clock {
    pub fn new() -> Clock {
        let now = w(|ui| Instant::now(WindowInner::from_pub(ui.window()).context())).unwrap_or_default();
        Clock(Cell::new(now + Duration::from_secs(60)))
    }

    pub fn pass(&self, ms: u64) {
        self.0.set(self.0.get() + Duration::from_millis(ms));
        update_animations(self.0.get());
        ChangeTracker::run_change_handlers();
    }
}

fn save(dir: &Path, name: &str, (wide, high, px): (u32, u32, Vec<u8>)) {
    let mut b = wide.to_le_bytes().to_vec();
    b.extend(high.to_le_bytes());
    b.extend(px);
    let _ = std::fs::write(dir.join(format!("{name}.rgba")), b);
}

/// One change of the page: how many of its frames are wrong, the first of them told.
fn change(clock: &Clock, from: i32, to: i32, news: Option<bool>, title: &str, dir: Option<&Path>) -> bool {
    w(|ui| ui.set_page(from));
    clock.pass(0);
    settings_window::snapshot();
    clock.pass(1000);
    settings_window::snapshot();
    clock.pass(1000);
    settings_window::snapshot();
    if let Some(full) = news {
        fill(full);
    }
    w(|ui| ui.set_page(to));
    frames(clock, title, dir)
}

/// The frames of a page that has just come: whether all of it is in its place in each.
fn frames(clock: &Clock, title: &str, dir: Option<&Path>) -> bool {
    let mut frames = vec![];
    let mut now = 0;
    for at in AT.into_iter().chain([REST]) {
        clock.pass(at - now);
        now = at;
        // drawn as it is on the screen: what a page repeats is made only then
        let picture = settings_window::snapshot();
        if let (Some(dir), Some(p)) = (dir, picture) {
            save(dir, &format!("{title}-{at:03}"), p);
        }
        frames.push(seen());
    }
    let Some(rest) = frames.pop() else { return false };
    let wrong: Vec<(u64, Vec<String>)> = AT.into_iter().zip(&frames).map(|(at, f)| (at, differs(f, &rest))).filter(|(_, d)| !d.is_empty()).collect();
    match wrong.first() {
        _ if rest.len() < 20 => println!("FAIL {title}: only {} parts seen", rest.len()),
        None => println!("PASS {title}"),
        Some((at, d)) => println!("FAIL {title}: {} of {} frames; at {at} ms {} parts: {}", wrong.len(), AT.len(), d.len(), d.iter().take(4).cloned().collect::<Vec<_>>().join("; ")),
    }
    wrong.is_empty() && rest.len() >= 20
}

/// After a press on a segment its ground goes there once, never back; `answer`: when the program sets the value and how.
fn glide(clock: &Clock, title: &str, to: (f32, f32), answer: Option<(u64, &dyn Fn())>, dir: Option<&Path>) -> bool {
    click(to.0, to.1);
    let mut places: Vec<Vec<(ItemRc, Rect)>> = vec![];
    for at in (0..=700).step_by(20) {
        clock.pass(if at == 0 { 0 } else { 20 });
        if let Some((when, set)) = answer && when == at {
            set();
            clock.pass(0);
        }
        let picture = settings_window::snapshot();
        if let (Some(dir), Some(p)) = (dir.filter(|_| [0, 80, 160, 320].contains(&at)), picture) {
            save(dir, &format!("{title}-{at:03}"), p);
        }
        // beside the pressed one, no higher than a row of segments
        places.push(seen().into_iter().filter(|(_, r)| r[1] <= to.1 && r[1] + r[3] >= to.1 && r[3] < 40.0).collect());
    }
    let Some(last) = places.last().cloned() else { return false };
    // what ends over the pressed segment and did not begin there
    let mut told = vec![];
    for (i, end) in last.iter().filter(|(_, r)| r[0] <= to.0 && r[0] + r[2] >= to.0) {
        let x: Vec<f32> = places.iter().filter_map(|p| p.iter().find(|(j, _)| i == j).map(|(_, r)| r[0])).collect();
        if x.iter().any(|v| (v - end[0]).abs() > 0.5) {
            let steps: Vec<f32> = x.windows(2).map(|w| w[1] - w[0]).filter(|d| d.abs() > 0.01).collect();
            let once = steps.iter().all(|d| d.signum() == steps[0].signum());
            told.push((x.len(), steps.len(), once, x[0], end[0]));
        }
    }
    let good = told.len() == 1 && told[0].1 >= 5 && told[0].2;
    println!("{} {title}: {told:?} (frames, steps, one way, from, to)", if good { "PASS" } else { "FAIL" });
    good
}

/// The segments of a record, of its question about voices and of the agents, whose answer comes later; then a page left
/// in the middle of a glide.
fn glides(clock: &Clock, dir: Option<&Path>) -> (u32, u32) {
    let rest = || {
        for _ in 0..3 {
            clock.pass(400);
            settings_window::snapshot();
        }
    };
    let at = |name: &str, n: usize| after_click::tabs().into_iter().filter(|t| t.0 == name).nth(n).map_or((0.0, 0.0), |t| t.1);
    let en = texts::current() == texts::Lang::En;
    let (summary, text) = if en { ("Summary", "Text") } else { ("Підсумок", "Текст") };
    let mut good = vec![];
    fill(true);
    w(|ui| {
        ui.set_page(0);
        // left open by the size before
        ui.global::<settings_window::Summary>().set_open(false);
    });
    rest();
    good.push(glide(clock, "glide-summary", at(summary, 0), None, dir));
    rest();
    good.push(glide(clock, "glide-text", at(text, 0), None, dir));
    w(|ui| ui.invoke_record_ask_retry());
    rest();
    good.push(glide(clock, "glide-voices", at("5", 0), None, dir));
    w(|ui| ui.set_page(9));
    rest();
    // the first rule from the last choice to the first one
    let none = after_click::tabs().first().map_or((0.0, 0.0), |t| t.1);
    good.push(glide(clock, "glide-agents-later", none, Some((200, &|| settings_window::agents(AgentsView { categories: vec![(2, Allowed::Read)], ..agents_on() }))), dir));
    settings_window::agents(agents_on());
    w(|ui| ui.set_page(0));
    rest();
    let to = at(summary, 0);
    click(to.0, to.1);
    clock.pass(40);
    settings_window::snapshot();
    good.push(leave(clock, 8, "glide-left"));
    good.push(leave(clock, 0, "glide-come-back"));
    (good.len() as u32, good.iter().filter(|g| !**g).count() as u32)
}

/// The page changed as it stands now, without a rest before it.
fn leave(clock: &Clock, to: i32, title: &str) -> bool {
    w(|ui| ui.set_page(to));
    frames(clock, title, None)
}

pub fn run(dir: PathBuf) {
    let dir = (dir.as_os_str() != "-").then_some(dir);
    if let Some(d) = &dir {
        let _ = std::fs::create_dir_all(d);
    }
    settings_window::agents(agents_on());
    settings_window::pass_card(None);
    show_models(Some(100.0));
    w(|ui| ui.set_model_open("parakeet-uk".into()));
    let mut steps: Vec<Step> = vec![];
    for (wide, high) in [(960, 600), (1440, 860), (1920, 1040)] {
        steps.push(Box::new(move |_| { size(wide as f32, high as f32); (0, 0) }));
        let kept = dir.clone();
        steps.push(Box::new(move |clock| glides(clock, kept.as_deref().filter(|_| wide == 1440))));
        for data in ["full", "empty", "news"] {
            steps.push(Box::new(move |_| { size(wide as f32, high as f32); fill(data != "empty"); version(data != "empty"); (0, 0) }));
            for (page, _) in pages::PAGES {
                let dir = dir.clone();
                steps.push(Box::new(move |clock| {
                    let (mut all, mut bad) = (0, 0);
                    for to in TO.into_iter().filter(|t| *t != page) {
                        for (n, (from, to)) in [(page, to), (to, page)].into_iter().enumerate() {
                            let title = format!("{wide}-{data}-{}-{}", name(from), name(to));
                            let kept = dir.as_deref().filter(|_| data == "full" && [from, to].iter().all(|p| TO.contains(p)));
                            all += 1;
                            bad += u32::from(!change(clock, from, to, (data == "news").then_some(n == 0), &title, kept));
                        }
                    }
                    (all, bad)
                }));
            }
        }
    }
    let clock = Clock::new();
    let (at, count) = (Cell::new(0), Cell::new((0, 0)));
    let timer = slint::Timer::default();
    // a new size reaches the window between the steps
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(250), move || {
        let Some(step) = steps.get(at.get()) else {
            let (all, bad) = count.get();
            println!("{all} changes of the page and glides, {bad} wrong");
            println!("{}", if bad == 0 { "all passed".into() } else { format!("FAILED: {bad}") });
            settings_window::close();
            std::process::exit(i32::from(bad > 0));
        };
        let (all, bad) = step(&clock);
        let (a, b) = count.get();
        count.set((a + all, b + bad));
        at.set(at.get() + 1);
    });
    slint::run_event_loop_until_quit().unwrap();
}
