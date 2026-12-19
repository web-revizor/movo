//! What the window shows of a record: its text read back from `record.md` (or the draft), the row's date and
//! summary; and the record actions: delete, export.

use std::path::Path;

use texts::{tr, trf};

use crate::folder::{Meta, Record};
use crate::markdown::{Line, Who};

/// A speaker name in either language the program speaks.
fn who_of(name: &str) -> Who {
    match name {
        "Я" | "Me" => Who::Me,
        _ => ["Мовець ", "Speaker "]
            .iter()
            .find_map(|p| name.strip_prefix(p).and_then(|n| n.parse().ok()))
            .map_or(Who::Them, Who::Speaker),
    }
}

fn seconds(clock: &str) -> Option<f64> {
    let mut it = clock.split(':').map(|p| p.parse::<u64>().ok());
    let (h, m, s) = (it.next()??, it.next()??, it.next()??);
    Some(h.checked_mul(3600)?.checked_add(m.checked_mul(60)?)?.checked_add(s)? as f64)
}

/// Title and lines of a `record.md`.
pub fn parse_markdown(s: &str) -> (String, Vec<Line>) {
    let mut title = String::new();
    let mut out = vec![];
    let mut timing: Option<(f64, f64)> = None;
    for l in s.lines() {
        let previous = timing.take();
        if let Some(t) = l.strip_prefix("# ").filter(|_| title.is_empty() && out.is_empty()) {
            title = t.to_string();
        } else if let Some((start, end)) = l.strip_prefix("<!-- movo-time ")
            .and_then(|s| s.strip_suffix(" -->"))
            .and_then(|s| s.split_once(' '))
            .and_then(|(a, b)| Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?)))
            .filter(|(a, b)| a < b)
        {
            timing = Some((start as f64 / 1000.0, end as f64 / 1000.0));
        } else if let Some(rest) = l.strip_prefix('`')
            && let Some((clock, rest)) = rest.split_once("` **")
            && let Some((name, text)) = rest.split_once(":** ")
            && let Some(start) = seconds(clock)
        {
            let (start, end) = previous.filter(|(precise, _)| precise.floor() == start)
                .map_or((start, None), |(a, b)| (a, Some(b)));
            out.push(Line { start, end, who: who_of(name), text: text.to_string() });
        }
    }
    (title, out)
}

/// The lines of a `draft.md` («Я», «Вони»), empty ones left out.
pub fn parse_draft(s: &str) -> Vec<Line> {
    s.lines()
        .filter_map(|l| {
            let (name, text) = l.strip_prefix("**")?.split_once(":**")?;
            let text = text.trim();
            (!text.is_empty()).then(|| Line { start: 0.0, end: None, who: who_of(name), text: text.to_string() })
        })
        .collect()
}

/// The row's date from the folder name (local start time): «Сьогодні, 11:00», «Вчора, 16:30», «4 грудня»,
/// «4 грудня 2025». `today`: local (year, month, day).
pub fn when(folder: &str, today: (i32, u32, u32)) -> String {
    let num = |r: std::ops::Range<usize>| folder.get(r).and_then(|v| v.parse::<u32>().ok());
    let (Some(y), Some(m @ 1..=12), Some(d @ 1..=31), Some(h), Some(min)) = (num(0..4), num(5..7), num(8..10), num(11..13), num(14..16)) else {
        return folder.to_string();
    };
    let day = days(y as i32, m, d);
    let now = days(today.0, today.1, today.2);
    if day == now {
        trf("Сьогодні, {}", &[&format!("{h:02}:{min:02}")])
    } else if day + 1 == now {
        trf("Вчора, {}", &[&format!("{h:02}:{min:02}")])
    } else if y as i32 == today.0 {
        format!("{d} {}", crate::markdown::month(m))
    } else {
        format!("{d} {} {y}", crate::markdown::month(m))
    }
}

/// Days since 1970-01-01 of a civil date (Howard Hinnant's algorithm).
fn days(y: i32, m: u32, d: u32) -> i64 {
    let y = i64::from(y) - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (i64::from(m) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// «32 хв · 3 учасники · є аудіо».
pub fn summary(meta: &Meta) -> String {
    let minutes = (meta.duration_s / 60.0).round().max(1.0) as u64;
    let mut parts = vec![trf("{} хв", &[&minutes])];
    if meta.speakers > 0 {
        // a recording has the user besides the other side; an imported file only the voices found in it
        let n = meta.speakers + u32::from(meta.file.is_none());
        parts.push(match (n % 10, n % 100) {
            (1, r) if r != 11 => trf("{} учасник", &[&n]),
            (2..=4, r) if !(12..=14).contains(&r) => trf("{} учасники", &[&n]),
            _ => trf("{} учасників", &[&n]),
        });
    }
    if meta.audio {
        parts.push(tr("є аудіо").to_string());
    }
    parts.join(" · ")
}

/// The record's title and lines: `record.md` when written, else the draft (`true`).
pub fn text(rec: &Record) -> (String, Vec<Line>, bool) {
    if let Ok(md) = std::fs::read_to_string(rec.dir.join("record.md")) {
        let (title, lines) = parse_markdown(&md);
        return (title, lines, false);
    }
    let title = heading(&rec.meta, &folder(rec), rec.meta.duration_s);
    let draft = std::fs::read_to_string(rec.dir.join("draft.md")).map(|d| parse_draft(&d)).unwrap_or_default();
    (title, draft, true)
}

/// Deletes a finished record's folder; only a folder directly under `root`.
pub fn delete(root: &Path, rec: &Record) -> Result<(), String> {
    if rec.unfinished() {
        return Err(tr("Запис ще не завершено").into());
    }
    let canon = |p: &Path| std::fs::canonicalize(p).map_err(|e| format!("{}: {e}", p.display()));
    if canon(&rec.dir)?.parent() != Some(canon(root)?.as_path()) {
        return Err(format!("{}: not a record folder", rec.dir.display()));
    }
    std::fs::remove_dir_all(&rec.dir).map_err(|e| format!("{}: {e}", rec.dir.display()))
}

/// Deletes a finished record's audio; its text stays (it can no longer be processed again).
pub fn delete_audio(rec: &mut Record) -> Result<(), String> {
    if rec.unfinished() {
        return Err(tr("Запис ще не завершено").into());
    }
    for name in ["me.wav", "them.wav"] {
        let p = rec.dir.join(name);
        if p.exists() {
            std::fs::remove_file(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        }
    }
    rec.update_meta(|m| {
        m.audio = false;
        m.keep_audio = false;
    })
}

/// Deletes every record folder directly under `root` (finished or not) with the people and the agents' access kept
/// beside them, then `root` itself if that left it empty.
/// Other files and folders stay; links are not followed. The number of records deleted.
pub fn delete_all(root: &Path) -> Result<usize, String> {
    if !root.is_dir() {
        return Ok(0);
    }
    let mut n = 0;
    // list() takes only real folders (a junction is not one) with a readable meta.json
    for rec in crate::folder::list(root) {
        std::fs::remove_dir_all(&rec.dir).map_err(|e| format!("{}: {e}", rec.dir.display()))?;
        n += 1;
    }
    for name in [crate::people::FILE, crate::access::FILE] {
        let p = root.join(name);
        if p.is_file() {
            std::fs::remove_file(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        }
    }
    let _ = std::fs::remove_dir(root); // only when nothing else is left in it
    Ok(n)
}

/// A speaker's stable key in `meta.names`: "me", "them", "speaker:N".
pub fn speaker_key(w: Who) -> String {
    match w {
        Who::Me => "me".into(),
        Who::Them => "them".into(),
        Who::Speaker(n) => format!("speaker:{n}"),
    }
}

/// The speaker's name in this record: the one the user gave, else the usual one.
pub fn speaker_name(meta: &Meta, w: Who) -> String {
    meta.names.get(&speaker_key(w)).cloned().unwrap_or_else(|| crate::markdown::who(w))
}

/// Gives a speaker of this record its own name (blank: back to the usual one) and saves it.
pub fn rename(rec: &mut Record, key: &str, name: &str) -> Result<(), String> {
    let name = name.trim();
    rec.update_meta(|m| {
        m.people.remove(key);
        if name.is_empty() {
            m.names.remove(key);
        } else {
            m.names.insert(key.to_string(), name.to_string());
        }
    })
}

/// The record's name: the one the user gave it, else its program («Розмова» when not known).
pub fn name(meta: &Meta) -> String {
    meta.title.clone().or_else(|| meta.app.clone()).unwrap_or_else(|| tr("Розмова").to_string())
}

/// The heading of a record's text: «Telegram · 6 грудня 2026, 14:05 · 32 хв», led by the name the user gave it.
pub fn heading(meta: &Meta, folder: &str, duration_s: f64) -> String {
    match &meta.title {
        Some(t) => crate::markdown::heading(std::iter::once(t.clone()).chain(meta.app.clone()).collect(), folder, duration_s),
        None => crate::markdown::title(meta.app.as_deref(), folder, duration_s),
    }
}

fn folder(rec: &Record) -> String {
    rec.dir.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned())
}

/// When the record's last pass ended, in local time: «6 грудня 2026, 14:05»; none when not kept.
pub fn processed_at(meta: &Meta) -> Option<String> {
    let (y, m, d, h, min) = crate::folder::local(meta.processed.as_deref()?)?;
    Some(format!("{d} {} {y}, {h:02}:{min:02}", crate::markdown::month(m)))
}

/// The longest name a record takes; a longer one is cut (it also names saved files).
pub const MAX_TITLE: usize = 120;

/// Gives the record its own name (blank: back to its program's) and saves it. Line breaks become spaces.
pub fn retitle(rec: &mut Record, title: &str) -> Result<(), String> {
    let title = one_line(title);
    rec.update_meta(|m| {
        m.title = title;
        m.title_was = None;
    })
}

/// `s` in one line, at most `MAX_TITLE` long; none when blank.
fn one_line(s: &str) -> Option<String> {
    let s: String = s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_TITLE).collect();
    Some(s.trim().to_string()).filter(|s| !s.is_empty())
}

/// A name an agent gives the record. `false`: the user named it and `replace` is not asked for, nothing changed.
/// What it was before is kept (`title_back`).
pub fn retitle_by_agent(rec: &mut Record, title: &str, replace: bool) -> Result<bool, String> {
    let title = Some(one_line(title).ok_or("the title is blank")?);
    let mut done = false;
    rec.update_meta(|m| {
        done = replace || m.title.is_none() || m.title_was.is_some();
        if done {
            let before = m.title.take().unwrap_or_default();
            m.title_was.get_or_insert(before);
            m.title = title;
        }
    })?;
    Ok(done)
}

/// The name the record had before an agent's.
pub fn title_back(rec: &mut Record) -> Result<(), String> {
    rec.update_meta(|m| {
        if let Some(t) = m.title_was.take() {
            m.title = Some(t).filter(|t| !t.is_empty());
        }
    })
}

/// A name an agent gives a speaker: a name only, not one of the user's people. `false`: the speaker has one and
/// `replace` is not asked for, nothing changed.
pub fn rename_by_agent(rec: &mut Record, key: &str, name: &str, replace: bool) -> Result<bool, String> {
    let name = one_line(name).ok_or("the name is blank")?;
    let mut done = false;
    rec.update_meta(|m| {
        done = replace || !m.names.contains_key(key);
        if done {
            m.people.remove(key);
            m.names.insert(key.to_string(), name);
        }
    })?;
    Ok(done)
}

/// The record's text with its speakers' names, as Markdown or plain text (Копіювати, Зберегти як…).
pub fn render(rec: &Record, plain: bool) -> String {
    let (mut title, lines, _) = text(rec);
    // named after its text was written: the heading follows the name
    if rec.meta.title.is_some() {
        title = heading(&rec.meta, &folder(rec), rec.meta.duration_s);
    }
    let name = |w: Who| speaker_name(&rec.meta, w);
    if plain { crate::markdown::text_with(&title, &lines, &name) } else { crate::markdown::markdown_with(&title, &lines, &name) }
}

/// Writes the record's text to `path`: Markdown as `record.md` has it, or plain text.
pub fn export(rec: &Record, path: &Path, plain: bool) -> Result<(), String> {
    std::fs::write(path, render(rec, plain)).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_s_names_spare_the_user_s_and_the_old_title_comes_back() {
        let root = std::env::temp_dir().join(format!("movo-agent-names-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut r = crate::create(&root, std::time::SystemTime::now()).unwrap();
        let odd = "План «Q1» \"C:\\нова\" <b a='1'>";
        assert!(retitle_by_agent(&mut r, " \n ", true).is_err());
        assert_eq!(retitle_by_agent(&mut r, odd, false), Ok(true));
        assert_eq!(retitle_by_agent(&mut r, "Друга\nспроба", false), Ok(true), "its own name it may change");
        assert_eq!((r.meta.title.as_deref(), r.meta.title_was.as_deref()), (Some("Друга спроба"), Some("")));
        title_back(&mut r).unwrap();
        assert_eq!((r.meta.title.clone(), r.meta.title_was.clone()), (None, None));
        retitle(&mut r, odd).unwrap();
        assert_eq!(retitle_by_agent(&mut r, "Інша", false), Ok(false));
        assert_eq!(r.meta.title.as_deref(), Some(odd));
        assert_eq!(retitle_by_agent(&mut r, "Інша", true), Ok(true));
        title_back(&mut r).unwrap();
        assert_eq!(r.meta.title.as_deref(), Some(odd), "read back from the file byte for byte");
        retitle_by_agent(&mut r, "Інша", true).unwrap();
        retitle(&mut r, "Моя").unwrap();
        title_back(&mut r).unwrap();
        assert_eq!(r.meta.title.as_deref(), Some("Моя"), "the user's name after the agent's is the user's");
        assert_eq!(rename_by_agent(&mut r, "speaker:1", odd, false), Ok(true));
        assert_eq!(rename_by_agent(&mut r, "speaker:1", "Ні", false), Ok(false));
        r.update_meta(|m| m.people = [("speaker:1".to_string(), 7)].into()).unwrap();
        assert_eq!(rename_by_agent(&mut r, "speaker:1", "Так", true), Ok(true));
        assert_eq!((r.meta.names["speaker:1"].as_str(), r.meta.people.len()), ("Так", 0));
        let _ = std::fs::remove_dir_all(&root);
    }
    use crate::markdown::{to_markdown, to_text};
    use crate::folder::State;

    fn lines() -> Vec<Line> {
        vec![
            Line { start: 4.0, end: None, who: Who::Me, text: "Добрий день".into() },
            Line { start: 11.0, end: None, who: Who::Speaker(1), text: "Так, чути добре.".into() },
            Line { start: 3725.0, end: None, who: Who::Them, text: "Бувайте".into() },
        ]
    }

    fn temp_root(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("movo-view-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn markdown_reads_back() {
        let md = to_markdown("Telegram · 6 грудня 2026, 14:05 · 32 хв", &lines());
        assert_eq!(parse_markdown(&md), ("Telegram · 6 грудня 2026, 14:05 · 32 хв".to_string(), lines()));
    }

    #[test]
    fn playback_reads_precise_line_times_and_existing_markdown() {
        let line = Line {
            start: 4.125,
            end: Some(5.875),
            who: Who::Me,
            text: "План «Q1» о п’ятій, \"добре\" C:\\звіти <b>текст</b>".into(),
        };
        let saved = crate::markdown::record_markdown("Запис", std::slice::from_ref(&line));
        assert_eq!(parse_markdown(&saved), ("Запис".into(), vec![line.clone()]));
        let old = crate::markdown::to_markdown("Запис", std::slice::from_ref(&line));
        assert_eq!(parse_markdown(&old).1, vec![Line { start: 4.0, end: None, ..line }]);
    }

    #[test]
    fn markdown_names_in_english_read_back() {
        let md = "# T\n\n`00:00:04` **Me:** a\n`00:00:11` **Speaker 2:** b\n`00:00:12` **Them:** c\n";
        let (_, l) = parse_markdown(md);
        assert_eq!(l.iter().map(|l| l.who).collect::<Vec<_>>(), [Who::Me, Who::Speaker(2), Who::Them]);
    }

    #[test]
    fn markdown_keeps_colons_and_stars_in_text() {
        let md = "# T\n\n`00:01:00` **Я:** час: 10:30, **важливо**\n";
        assert_eq!(parse_markdown(md).1[0].text, "час: 10:30, **важливо**");
        assert_eq!(parse_markdown(md).1[0].start, 60.0);
    }

    #[test]
    fn draft_reads_both_sides_without_empty() {
        let d = "# Розмова · 6 грудня 2026, 14:05 · 1 хв (чернетка)\n\n**Я:** привіт\n\n**Вони:** \n";
        assert_eq!(parse_draft(d), vec![Line { start: 0.0, end: None, who: Who::Me, text: "привіт".into() }]);
    }

    #[test]
    fn when_says_today_yesterday_date_year() {
        assert_eq!(when("2026-12-06_11-00-05", (2026, 12, 6)), "Сьогодні, 11:00");
        assert_eq!(when("2026-12-05_16-30-00", (2026, 12, 6)), "Вчора, 16:30");
        assert_eq!(when("2026-11-30_09-00-00", (2026, 12, 1)), "Вчора, 09:00");
        assert_eq!(when("2025-12-31_09-00-00", (2026, 1, 1)), "Вчора, 09:00");
        assert_eq!(when("2026-12-04_09-00-00", (2026, 12, 6)), "4 грудня");
        assert_eq!(when("2025-12-04_09-00-00", (2026, 12, 6)), "4 грудня 2025");
        assert_eq!(when("odd", (2026, 12, 6)), "odd");
    }

    fn meta(duration_s: f64, speakers: u32, audio: bool) -> Meta {
        Meta {
            version: 1,
            started: "2026-12-06T12:05:00Z".into(),
            app: None,
            source: "endpoint".into(),
            duration_s,
            state: State::Done,
            speakers,
            audio,
            discard_audio: false,
            capture_loss: [None, None],
            keep_audio: false,
            names: Default::default(),
            people: Default::default(),
            categories: None,
            file: None,
            voices: 0,
            fallback: None,
            title: None, title_was: None,
            processed: None,
            pass_s: None,
            model: None,
            langs: vec![], how: None, again: false, same: false,
        }
    }

    #[test]
    fn summary_counts_people_in_ukrainian_forms() {
        assert_eq!(summary(&meta(1920.0, 2, false)), "32 хв · 3 учасники");
        assert_eq!(summary(&meta(60.0, 4, true)), "1 хв · 5 учасників · є аудіо");
        assert_eq!(summary(&meta(20.0, 0, false)), "1 хв");
        assert_eq!(summary(&meta(600.0, 20, false)), "10 хв · 21 учасник");
        let imported = Meta { file: Some("a.mp3".into()), ..meta(600.0, 2, false) };
        assert_eq!(summary(&imported), "10 хв · 2 учасники", "no «Я» in an imported file");
    }

    fn record(root: &Path) -> Record {
        crate::folder::create(root, std::time::SystemTime::now()).unwrap()
    }

    #[test]
    fn text_is_record_else_draft_else_nothing() {
        let root = temp_root("text");
        let rec = record(&root);
        assert_eq!(text(&rec).1, vec![], "no files yet");
        std::fs::write(rec.dir.join("draft.md"), "# x (чернетка)\n\n**Я:** a\n\n**Вони:** b\n").unwrap();
        let (_, l, draft) = text(&rec);
        assert!(draft && l.len() == 2);
        std::fs::write(rec.dir.join("record.md"), to_markdown("T", &lines())).unwrap();
        assert_eq!(text(&rec), ("T".to_string(), lines(), false));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn delete_removes_only_finished_child_of_root() {
        let root = temp_root("delete");
        let mut rec = record(&root);
        assert!(delete(&root, &rec).is_err(), "still recording");
        assert!(rec.dir.exists());
        rec.meta.state = State::Done;
        rec.save_meta().unwrap();
        let elsewhere = temp_root("delete-other");
        assert!(delete(&elsewhere, &rec).is_err(), "not under that root");
        assert!(rec.dir.exists());
        delete(&root, &rec).unwrap();
        assert!(!rec.dir.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn delete_audio_keeps_the_text_and_refuses_a_record_in_work() {
        let root = temp_root("delete-audio");
        let mut rec = record(&root);
        for n in ["me.wav", "them.wav"] {
            std::fs::write(rec.dir.join(n), b"RIFF").unwrap();
        }
        std::fs::write(rec.dir.join("record.md"), "text").unwrap();
        assert!(delete_audio(&mut rec).is_err(), "still recording");
        assert!(rec.dir.join("me.wav").exists());
        rec.update_meta(|m| {
            m.state = State::Done;
            m.audio = true;
            m.keep_audio = true;
        })
        .unwrap();
        delete_audio(&mut rec).unwrap();
        assert!(!rec.dir.join("me.wav").exists() && !rec.dir.join("them.wav").exists());
        assert!(rec.dir.join("record.md").exists(), "the text stays");
        let back = crate::folder::open(&rec.dir, std::time::SystemTime::now()).unwrap();
        assert_eq!((back.meta.state, back.meta.audio, back.meta.keep_audio), (State::Done, false, false));
        assert!(!back.can_retry());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn delete_all_removes_every_record_and_nothing_else() {
        let root = temp_root("delete-all");
        let done = record(&root);
        let unfinished = crate::folder::create(&root, std::time::SystemTime::now()).unwrap(); // left by a crash
        std::fs::write(done.dir.join("me.wav"), b"x").unwrap();
        let other = root.join("notes");
        std::fs::create_dir_all(&other).unwrap(); // not a record: no meta.json
        std::fs::write(root.join("readme.txt"), b"mine").unwrap();
        // a link to a folder outside: neither it nor what it points to is touched
        let outside = temp_root("delete-all-outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::copy(done.dir.join("meta.json"), outside.join("meta.json")).unwrap(); // looks like a record
        let link = root.join("2020-01-01_00-00-00");
        let linked = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(&outside).output().unwrap().status.success();
        assert!(linked, "junction made");

        assert_eq!(delete_all(&root), Ok(2));
        assert!(!done.dir.exists() && !unfinished.dir.exists());
        assert!(other.is_dir() && root.join("readme.txt").is_file() && outside.join("meta.json").is_file());
        let _ = std::fs::remove_dir(&link);
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&outside);

        let root = temp_root("delete-all-empty");
        record(&root);
        crate::people::Book::default().save(&root).unwrap();
        crate::access::Access::default().save(&root).unwrap();
        assert_eq!(delete_all(&root), Ok(1));
        assert!(!root.exists(), "an emptied records folder goes too");
        assert_eq!(delete_all(&root), Ok(0), "no folder: nothing to do");
    }

    #[test]
    fn export_writes_markdown_or_plain() {
        let root = temp_root("export");
        let rec = record(&root);
        std::fs::write(rec.dir.join("record.md"), to_markdown("T", &lines())).unwrap();
        let (md, txt) = (root.join("a.md"), root.join("a.txt"));
        export(&rec, &md, false).unwrap();
        export(&rec, &txt, true).unwrap();
        assert_eq!(std::fs::read_to_string(&md).unwrap(), to_markdown("T", &lines()));
        assert_eq!(std::fs::read_to_string(&txt).unwrap(), to_text("T", &lines()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn speaker_keys_are_stable() {
        assert_eq!([speaker_key(Who::Me), speaker_key(Who::Them), speaker_key(Who::Speaker(2))], ["me", "them", "speaker:2"]);
    }

    #[test]
    fn renamed_speakers_show_in_copy_and_export() {
        let root = temp_root("rename");
        let mut rec = record(&root);
        std::fs::write(rec.dir.join("record.md"), to_markdown("T", &lines())).unwrap();
        rename(&mut rec, "speaker:1", "  Олена ").unwrap();
        rename(&mut rec, "me", "Влад").unwrap();
        let back = crate::folder::list(&root).into_iter().next().unwrap();
        assert_eq!(speaker_name(&back.meta, Who::Speaker(1)), "Олена");
        assert_eq!(speaker_name(&back.meta, Who::Them), "Вони");
        let txt = render(&back, true);
        assert!(txt.contains("Влад: Добрий день") && txt.contains("Олена: Так, чути добре.") && txt.contains("Вони: Бувайте"), "{txt}");
        assert!(render(&back, false).contains("**Олена:** Так"));
        let out = root.join("named.txt");
        export(&back, &out, true).unwrap();
        assert_eq!(std::fs::read_to_string(&out).unwrap(), txt);
        rename(&mut rec, "speaker:1", " ").unwrap();
        let back = crate::folder::list(&root).into_iter().next().unwrap();
        assert!(render(&back, true).contains("Мовець 1: Так"), "a blank name gives the usual one back");
        assert_eq!(text(&back).1, lines(), "record.md keeps the usual names");
        let _ = std::fs::remove_dir_all(&root);
    }
}
