//! A record's summary in the words its page shows.

use std::path::Path;

use records::{Record, State};
use settings_window::{SummaryAction, SummaryChange, SummaryLine, SummaryPart, SummaryPoint, SummaryState, SummaryView};
use summary::compare::{self, Choice};
use summary::{Edit, Error, Fault, Part, Point, Shown, Step, Summary, Talk};
use texts::{tr, trf};

use crate::records_ui::key;
use crate::summaries::{self, Failure, Stage};
use crate::{summary_model, summary_server};

/// `stage`: where the summary asked for is; `model`: one that writes summaries is there.
pub fn view(r: &Record, stage: Option<Stage>, model: bool) -> SummaryView {
    let talk = Talk::of(r);
    let there = r.meta.state == State::Done && !talk.lines.is_empty() && !records::is_waiting(r);
    let mut v = SummaryView { key: key(r), state: SummaryState::Hidden, lines: vec![], kept: false, by: String::new(), speakers: speakers(&talk), changes: vec![] };
    if !there {
        return v;
    }
    // the one before stays to be read and corrected while another is made
    let old = match summaries::of(r) {
        Ok(o) => o.map(|o| o.0),
        Err(e) if matches!(stage, None | Some(Stage::Same)) => {
            v.state = SummaryState::Failed(trf("Підсумок не читається: {}", &[&e]));
            return v;
        }
        Err(_) => None,
    };
    v.kept = old.is_some();
    v.by = old.as_ref().map_or(String::new(), |s| s.by.clone());
    v.lines = old.as_ref().map_or(vec![], |s| lines(s, &talk));
    v.state = match stage {
        Some(Stage::Failed(e @ Failure { why: Error::Server(_), .. })) => SummaryState::ServerFailed(problem(&e)),
        Some(Stage::Failed(e)) => SummaryState::Failed(problem(&e)),
        Some(s @ (Stage::Waiting | Stage::Starting | Stage::Working(_) | Stage::NoRoomYet)) => {
            if let (None, Stage::Working(w)) = (&old, &s) {
                v.lines = lines(&w.so_far, &talk);
            }
            working(&s)
        }
        stage => match old {
            Some(old) => match compare::waiting(r, &talk) {
                Some(new) => {
                    v.changes = changes(&old, &new, &talk);
                    SummaryState::Choose
                }
                None => SummaryState::Ready { outdated: old.outdated(&talk), same: stage == Some(Stage::Same) },
            },
            None if model => SummaryState::None,
            None => SummaryState::NoModel,
        },
    };
    v
}

fn working(s: &Stage) -> SummaryState {
    let state = |text: &str, percent| SummaryState::Working { text: text.into(), percent };
    if !summary_model::BUILT_IN && matches!(s, Stage::Starting | Stage::Working(Shown { step: Step::Reading | Step::Writing, .. })) {
        let name = summary_server::now().target().map_or(tr("Сервер").into(), |t| t.name);
        let percent = if let Stage::Working(w) = s { w.percent } else { None };
        return state(&trf("{} готує підсумок…", &[&name]), percent);
    }
    match s {
        Stage::Working(s) => {
            let text = match s.step {
                Step::Reading => tr("Читаю розмову…"),
                Step::Writing => tr("Пишу підсумок…"),
                Step::Checking => tr("Перевіряю рішення й завдання…"),
            };
            state(text, s.percent)
        }
        Stage::Waiting => state(tr("Підсумок почнеться, коли закінчиться попередня робота"), None),
        Stage::NoRoomYet => state(tr("Підсумок почнеться, коли у відеокарти звільниться пам’ять"), None),
        _ => state(tr("Запускаю модель…"), None),
    }
}

/// Everybody heard, in the order they come: (key, name).
fn speakers(talk: &Talk) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for l in &talk.lines {
        if out.iter().all(|s| s.0 != l.key) {
            out.push((l.key.clone(), l.name.clone()));
        }
    }
    out
}

/// Why the server made none. Only words of ours: a server's own could hold anything.
pub(crate) fn fault(f: Fault, name: &str, local: bool) -> String {
    match f {
        Fault::NotConnected => tr("Сервер для підсумків не під’єднано.").into(),
        Fault::NoConsent => tr("Текст не надіслано: потрібна ваша згода. Спробуйте ще раз.").into(),
        Fault::NoKey => trf("Немає ключа для {}. Додайте його в налаштуваннях сервера.", &[&name]),
        Fault::BadKey => trf("{} не приймає ключ. Перевірте його в налаштуваннях сервера.", &[&name]),
        Fault::Denied => trf("{} не дозволяє цей запит. Перевірте права ключа або виберіть іншу модель.", &[&name]),
        Fault::Limit => trf("{} не приймає запит: вичерпано ліміт або кошти. Перевірте свій рахунок чи спробуйте пізніше.", &[&name]),
        Fault::NoModel => trf("У {} немає вибраної моделі. Виберіть іншу в налаштуваннях сервера.", &[&name]),
        Fault::Offline if local => trf("{} не відповідає. Перевірте, чи його запущено. Текст розмови цілий.", &[&name]),
        Fault::Offline => trf("{} не відповідає. Перевірте з’єднання з інтернетом. Текст розмови цілий.", &[&name]),
        Fault::Slow => trf("{} надто довго не відповідає. Спробуйте пізніше. Текст розмови цілий.", &[&name]),
        Fault::Changed => trf("Замість {} тепер відповідає інша програма, або модель працює вже не на цьому комп’ютері. Текст не надіслано. Спробуйте ще раз, і Movo запитає, чи надсилати його.", &[&name]),
        Fault::Down => trf("{} зараз не працює. Спробуйте пізніше.", &[&name]),
        Fault::Cut => tr("Відповідь обірвалася. Спробуйте ще раз.").into(),
        Fault::Declined => tr("Модель відмовилася робити підсумок цієї розмови. Виберіть іншу модель.").into(),
        Fault::TooLong => tr("Розмова задовга для цієї моделі. Виберіть іншу модель.").into(),
        Fault::Moved => trf("{} відповідає з іншої адреси. Перевірте адресу в налаштуваннях сервера.", &[&name]),
        Fault::Refused(code) => trf("{} не приймає запит (код {}). Виберіть іншу модель.", &[&name, &code]),
        Fault::Unreadable => tr("Модель відповіла не так, як треба. Спробуйте ще раз або виберіть іншу.").into(),
    }
}

/// Why there is no summary and what can be done.
pub(crate) fn problem(e: &Failure) -> String {
    let gb = |mb: u64| {
        let s = format!("{:.1}", mb as f64 / 1024.0);
        if texts::current() == texts::Lang::Uk { s.replace('.', ",") } else { s }
    };
    match &e.why {
        Error::NoRoom { needed_mb, free_mb: Some(free) } => {
            trf("Замало вільної відеопам’яті: потрібно {} ГБ, вільно {} ГБ. Закрийте гру чи іншу важку програму.", &[&gb(*needed_mb), &gb(*free)])
        }
        Error::NoRoom { needed_mb, free_mb: None } => trf("Для підсумків потрібна відеокарта, у якої вільно {} ГБ пам’яті.", &[&gb(*needed_mb)]),
        Error::Server(f) => {
            // it had one when it began
            if (*f, e.server.is_some()) == (Fault::NotConnected, true) {
                return tr("Налаштування сервера змінилися. Спробуйте ще раз.").into();
            }
            let (name, local) = e.server.as_ref().map_or((tr("Сервер"), false), |(n, l)| (n, *l));
            fault(*f, name, local)
        }
        _ => tr("Підсумок не вдався. Текст розмови цілий, спробуйте ще раз.").into(),
    }
}

fn title(p: Part) -> &'static str {
    match p {
        Part::Decisions => tr("Рішення"),
        Part::Tasks => tr("Завдання"),
        Part::Questions => tr("Відкриті питання"),
    }
}

/// Who and when, under a point's words.
fn note(x: &Point, talk: &Talk) -> String {
    // the name of now, not of the day the summary was made
    let who = talk.lines.iter().find(|l| l.key == x.who).map_or("", |l| &l.name);
    let who = if x.text.starts_with(who) { "" } else { who };
    let mut note: Vec<&str> = [who, x.due.as_str()].into_iter().filter(|t| !t.is_empty()).collect();
    if x.doubt {
        note.push(tr("перевірте за розмовою"));
    }
    note.join(" · ")
}

fn lines(s: &Summary, talk: &Talk) -> Vec<SummaryLine> {
    let mut out = vec![];
    let point = |part, at, x: &Point| {
        let line = x.at.first().and_then(|a| talk.lines.iter().position(|l| l.start == *a));
        let time = line.map_or(String::new(), |i| records::clock(talk.lines[i].start));
        SummaryLine::Point(SummaryPoint { part, at, text: x.text.clone(), note: note(x, talk), who: x.who.clone(), due: x.due.clone(), time, line })
    };
    if !s.about.is_empty() {
        out.push(SummaryLine::Heading(tr("Головне").into()));
        out.push(point(SummaryPart::About, 0, &Point { text: s.about.clone(), ..Default::default() }));
    }
    for p in Part::ALL {
        if !s.part(p).is_empty() {
            out.push(SummaryLine::Heading(title(p).into()));
        }
        let part = match p {
            Part::Decisions => SummaryPart::Decisions,
            Part::Tasks => SummaryPart::Tasks,
            Part::Questions => SummaryPart::Questions,
        };
        out.extend(s.part(p).iter().enumerate().map(|(at, x)| point(part, at, x)));
    }
    out
}

fn changes(old: &Summary, new: &Summary, talk: &Talk) -> Vec<SummaryChange> {
    let mut last: Option<Option<Part>> = None;
    let side = |p: &Option<Point>| p.as_ref().map(|p| (p.text.clone(), note(p, talk)));
    let one = |c: &compare::Change| {
        let first = last != Some(c.part);
        last = Some(c.part);
        SummaryChange {
            heading: first.then(|| c.part.map_or(tr("Головне"), title).into()),
            same: c.same(),
            old: side(&c.old),
            new: side(&c.new),
            keeps_old: c.keeps_old(),
        }
    };
    compare::changes(old, new).iter().map(one).collect()
}

/// The summary can be saved: it is there, and neither being made nor one of two to choose from.
pub fn savable(v: &SummaryView) -> bool {
    v.kept && !matches!(v.state, SummaryState::Working { .. } | SummaryState::Choose)
}

/// Writes the summary to `path`, whole or not at all: Markdown, or plain text as it is copied.
pub fn export(r: &Record, path: &Path, plain: bool) -> Result<(), String> {
    let gone = || tr("Підсумку вже немає").to_string();
    // since the dialog opened another one may have been made
    if !savable(&view(r, None, true)) {
        return Err(gone());
    }
    records::write_atomic(path, written(r, plain).ok_or_else(gone)?.as_bytes())
}

fn written(r: &Record, plain: bool) -> Option<String> {
    let name = crate::records_ui::name(r);
    if plain {
        return Some(format!("{name}\n\n{}", text(r)?));
    }
    let mut out = format!("# {name}\n");
    let mut points = false;
    let (s, talk) = summaries::of(r).ok()??;
    for l in lines(&s, &talk) {
        // a paragraph or a list begins after an empty line
        let list = matches!(&l, SummaryLine::Point(p) if p.part != SummaryPart::About);
        if !(list && points) {
            out.push('\n');
        }
        points = list;
        match l {
            SummaryLine::Heading(t) => out += &format!("## {t}\n"),
            SummaryLine::Point(p) if p.part == SummaryPart::About => out += &format!("{}\n", p.text),
            SummaryLine::Point(p) if p.note.is_empty() => out += &format!("- {}\n", p.text),
            SummaryLine::Point(p) => out += &format!("- {} ({})\n", p.text, p.note),
        }
    }
    Some(out)
}

/// The summary to paste elsewhere.
pub fn text(r: &Record) -> Option<String> {
    let (s, talk) = summaries::of(r).ok()??;
    let mut out = String::new();
    for l in lines(&s, &talk) {
        match l {
            SummaryLine::Heading(t) => out += &format!("{}{t}\n", if out.is_empty() { "" } else { "\n" }),
            SummaryLine::Point(p) if p.part == SummaryPart::About => out += &format!("{}\n", p.text),
            SummaryLine::Point(p) if p.note.is_empty() => out += &format!("- {}\n", p.text),
            SummaryLine::Point(p) => out += &format!("- {} ({})\n", p.text, p.note),
        }
    }
    Some(out)
}

/// What the window asked to change in the kept summary; false: it is not what the user saw any more.
pub fn change(r: &Record, action: SummaryAction) -> Result<bool, String> {
    let choose = |c: Choice| summaries::choose(r, &c).map(|()| true);
    match action {
        SummaryAction::Edit { part, at, was, text, who, due } => {
            let part = match part {
                SummaryPart::About => None,
                SummaryPart::Decisions => Some(Part::Decisions),
                SummaryPart::Tasks => Some(Part::Tasks),
                SummaryPart::Questions => Some(Part::Questions),
            };
            summaries::edit(r, &Edit { part, at, was, point: Point { text, who, due, ..Default::default() } })
        }
        SummaryAction::KeepOld => choose(Choice::Old),
        SummaryAction::TakeNew => choose(Choice::New),
        SummaryAction::TakePicked(old) => choose(Choice::Some(old)),
        SummaryAction::Make(_) | SummaryAction::Stop | SummaryAction::Copy | SummaryAction::Save(_) => Ok(true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(name: &str, state: State) -> (std::path::PathBuf, Record) {
        let d = std::env::temp_dir().join(format!("movo-summary-ui-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let mut r = records::create(&d, std::time::SystemTime::now()).unwrap();
        r.meta.state = state;
        r.save_meta().unwrap();
        let lines = [1, 2].map(|n| records::Line { start: f64::from(n) * 10.0, end: None, who: records::Who::Speaker(n), text: format!("слово {n}") });
        std::fs::write(r.dir.join("record.md"), records::to_markdown("T", &lines)).unwrap();
        (d, r)
    }

    fn some() -> Summary {
        let task = Point { text: "Подзвонити".into(), who: "speaker:2".into(), due: "завтра".into(), at: vec![20.0], doubt: true, edited: false };
        Summary { about: "Про все".into(), tasks: vec![task], ..Default::default() }
    }

    #[test]
    fn a_kept_summary_shows_with_the_names_of_now_and_its_places() {
        let (d, mut r) = record("kept", State::Done);
        assert_eq!((view(&r, None, true).state, view(&r, None, false).state), (SummaryState::None, SummaryState::NoModel));
        Summary { of: Talk::of(&r).mark(), ..some() }.save(&r).unwrap();
        records::rename(&mut r, "speaker:2", "Олена").unwrap();
        let v = view(&r, None, false);
        assert_eq!(v.state, SummaryState::Ready { outdated: false, same: false }, "a new name is no new text; without the model it still shows");
        let empty = SummaryPoint { part: SummaryPart::About, at: 0, text: "Про все".into(), note: String::new(), who: String::new(), due: String::new(), time: String::new(), line: None };
        let point = SummaryPoint { part: SummaryPart::Tasks, text: "Подзвонити".into(), note: "Олена · завтра · перевірте за розмовою".into(), who: "speaker:2".into(), due: "завтра".into(), time: "00:00:20".into(), line: Some(1), ..empty.clone() };
        assert_eq!(v.lines, [SummaryLine::Heading("Головне".into()), SummaryLine::Point(empty), SummaryLine::Heading("Завдання".into()), SummaryLine::Point(point)]);
        assert!(v.kept && v.speakers[1] == ("speaker:2".into(), "Олена".into()));
        assert_eq!(text(&r).unwrap(), "Головне\nПро все\n\nЗавдання\n- Подзвонити (Олена · завтра · перевірте за розмовою)\n");
        let named = Summary { tasks: vec![Point { text: "Олена подзвонить".into(), ..some().tasks[0].clone() }], ..some() };
        assert!(matches!(&lines(&named, &Talk::of(&r))[3], SummaryLine::Point(SummaryPoint { note, .. }) if note == "завтра · перевірте за розмовою"), "a name is said once");
        let other = [records::Line { start: 5.0, end: None, who: records::Who::Me, text: "інше".into() }];
        std::fs::write(r.dir.join("record.md"), records::to_markdown("T", &other)).unwrap();
        let v = view(&r, None, true);
        assert_eq!(v.state, SummaryState::Ready { outdated: true, same: false });
        assert!(matches!(&v.lines[3], SummaryLine::Point(SummaryPoint { line: None, time, .. }) if time.is_empty()), "its place is gone");
        std::fs::write(r.dir.join(summary::FILE), "{").unwrap();
        assert!(matches!(view(&r, None, true).state, SummaryState::Failed(_)));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_saved_summary_is_whole_or_not_there() {
        let odd = "О’Ніл \"Ко\" C:\\Нова\\тека <b a=\"1\"> # *не* `розмітка`\nдругий рядок";
        for (n, plain) in [(0, false), (1, true)] {
            let (d, mut r) = record(&format!("export-{n}"), State::Done);
            records::retitle(&mut r, "Каталог «Q1»").unwrap();
            let path = d.join("файл.out");
            let there = || std::fs::read_to_string(&path).ok();
            let only = |n: usize| assert_eq!(std::fs::read_dir(&d).unwrap().filter(|e| e.as_ref().unwrap().path().is_file()).count(), n, "nothing left beside it");
            assert!(export(&r, &path, plain).is_err() && there().is_none(), "no summary, no file");
            only(0);
            let of = Talk::of(&r).mark();
            let full = Summary { of, about: odd.into(), about_edited: true, decisions: vec![Point { text: odd.into(), ..Default::default() }, Point { text: "Два".into(), ..Default::default() }], ..some() };
            full.save(&r).unwrap();
            assert!(savable(&view(&r, None, false)));
            std::fs::write(&path, "що тут було").unwrap();
            export(&r, &path, plain).unwrap();
            let task = "- Подзвонити (Мовець 2 · завтра · перевірте за розмовою)\n";
            assert_eq!(there().unwrap(), if plain {
                format!("Каталог «Q1»\n\nГоловне\n{odd}\n\nРішення\n- {odd}\n- Два\n\nЗавдання\n{task}")
            } else {
                format!("# Каталог «Q1»\n\n## Головне\n\n{odd}\n\n## Рішення\n\n- {odd}\n- Два\n\n## Завдання\n\n{task}")
            });
            if plain {
                assert!(there().unwrap().ends_with(&text(&r).unwrap()), "the file says what is copied");
            }
            only(1);
            let before = there();
            // old, failed with this one kept: it is still the record's
            let failed = || Failure { why: Error::Server(Fault::Down), server: None };
            assert!(savable(&view(&r, Some(Stage::Failed(failed())), true)));
            for s in [Stage::Waiting, Stage::Starting, Stage::NoRoomYet] {
                assert!(!savable(&view(&r, Some(s), true)), "being made");
            }
            // nowhere to write: said, and nothing appears
            assert!(export(&r, &d.join("немає").join("файл"), plain).is_err());
            let locked = std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::OpenOptions::new().read(true), 1).open(&path).unwrap();
            assert!(export(&r, &path, plain).is_err(), "another program holds the file");
            drop(locked);
            assert_eq!(there(), before);
            only(1);
            compare::keep(&r, &Talk::of(&r), &Summary { about: "інше".into(), ..some() }).unwrap();
            assert!(!savable(&view(&r, None, true)) && export(&r, &path, plain).is_err(), "two to choose from");
            assert_eq!(there(), before);
            compare::drop_new(&r).unwrap();
            std::fs::write(r.dir.join(summary::FILE), "{").unwrap();
            assert!(export(&r, &path, plain).is_err(), "a broken one");
            assert_eq!(there(), before);
            std::fs::remove_dir_all(d).unwrap();
        }
    }

    #[test]
    fn made_again_it_waits_for_the_choice_and_corrections_stay() {
        let (d, r) = record("again", State::Done);
        some().save(&r).unwrap();
        let odd = r#"Подзвонити О’Ніл "Ко" C:\Нова\тека <b a="1">"#;
        let edit = |was: &str| SummaryAction::Edit { part: SummaryPart::Tasks, at: Some(0), was: was.into(), text: odd.into(), who: "speaker:1".into(), due: String::new() };
        assert_eq!((change(&r, edit("інше")), change(&r, edit("Подзвонити"))), (Ok(false), Ok(true)));
        let new = Summary { about: "Про все".into(), tasks: vec![Point { text: "Подзвонити завтра".into(), at: vec![20.0], ..Default::default() }], ..Default::default() };
        compare::keep(&r, &Talk::of(&r), &new).unwrap();
        let v = view(&r, None, true);
        assert_eq!((v.state, v.changes.len()), (SummaryState::Choose, 2));
        assert_eq!(v.changes[1].heading.as_deref(), Some("Завдання"));
        assert!(v.changes[0].same && v.changes[1].keeps_old && v.changes[1].old.as_ref().is_some_and(|o| o.0 == odd));
        let w = view(&r, Some(Stage::Starting), true);
        assert!(w.kept && w.lines.len() == 4 && matches!(w.state, SummaryState::Working { .. }), "the one before stays while another is made");
        change(&r, SummaryAction::TakePicked(v.changes.iter().map(|c| c.keeps_old).collect())).unwrap();
        let v = view(&r, Some(Stage::Same), true);
        assert!(matches!(v.state, SummaryState::Ready { same: true, .. }) && matches!(&v.lines[3], SummaryLine::Point(p) if p.text == odd && p.who == "speaker:1"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_failure_names_the_server_it_came_from() {
        let (d, r) = record("whose", State::Done);
        let mut s = summary_server::ServerSettings::default();
        let m = summary::remote::models::Listed { id: "m".into(), name: "m".into(), context: None, output: None, stays: false };
        s.connect(summary::Service::Claude, None, &summary::remote::models::Models::of(summary::remote::models::Engine::Unknown, vec![m.clone()]));
        s.choose(&m);
        summary_server::set(&s);
        assert_eq!(summary_server::now().target().unwrap().name, "Claude");
        for (why, server, want) in [
            (Fault::Limit, ("OpenAI", false), "OpenAI не приймає запит"),
            (Fault::Offline, ("Ollama", true), "Ollama не відповідає. Перевірте, чи його запущено"),
            (Fault::Slow, ("Google", false), "Google надто довго"),
            (Fault::NotConnected, ("OpenAI", false), "Налаштування сервера змінилися"),
        ] {
            let f = Failure { why: why.into(), server: Some((server.0.into(), server.1)) };
            let SummaryState::ServerFailed(t) = view(&r, Some(Stage::Failed(f)), true).state else { panic!("{why:?}") };
            assert!(t.starts_with(want) && !t.contains("Claude"), "{t}");
        }
        let none = Failure { why: Fault::NotConnected.into(), server: None };
        assert_eq!(problem(&none), "Сервер для підсумків не під’єднано.");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn work_shows_what_there_is_already_and_an_unfinished_record_shows_nothing() {
        let (d, r) = record("work", State::Done);
        let s = Stage::Working(Shown { step: Step::Writing, percent: Some(40), so_far: some() });
        let v = view(&r, Some(s.clone()), true);
        assert!(matches!(v.state, SummaryState::Working { percent: Some(40), .. }) && v.lines.len() == 4);
        assert!(matches!(view(&r, Some(Stage::Waiting), true).state, SummaryState::Working { percent: None, .. }));
        let no_room = Error::NoRoom { needed_mb: 3584, free_mb: Some(1229) };
        assert!(matches!(view(&r, Some(Stage::Failed(no_room.into())), true).state, SummaryState::Failed(t) if t.contains("3,5") && t.contains("1,2")));
        std::fs::remove_dir_all(d).unwrap();
        let (d, r) = record("busy", State::Processing);
        assert_eq!(view(&r, Some(s), true).state, SummaryState::Hidden);
        std::fs::remove_dir_all(d).unwrap();
    }
}
