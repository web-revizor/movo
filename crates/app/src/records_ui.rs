//! Conversation records as the settings window shows them: the list rows and a record's page.

use std::path::{Path, PathBuf};

use records::{Book, Record, State, Who};
use settings_window::{CompareLine, CompareView, LineChange, Mark, PassCard, RecordView, Row, RowState, Speaker, TextLine, WordAsk, WordForm, WordMark};
use texts::{tr, trf};

use crate::settings::RECORD_FORMATS;

/// The record's key: its folder name.
pub fn key(r: &Record) -> String {
    r.dir.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned())
}

pub fn name(r: &Record) -> String {
    records::name(&r.meta)
}

/// The program before the start time when the user named the record (its name no longer says it).
fn when(r: &Record, today: (i32, u32, u32)) -> String {
    let when = records::when(&key(r), today);
    match (&r.meta.title, &r.meta.app) {
        (Some(_), Some(app)) => format!("{app} · {when}"),
        _ => when,
    }
}

/// The passes now: the record in its pass and how far it is, and the records waiting for theirs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PassesNow {
    pub running: Option<(PathBuf, records::Shown)>,
    pub waiting: Vec<PathBuf>,
}

pub fn rows(list: &[Record], today: (i32, u32, u32), now: &PassesNow, book: &Book) -> Vec<Row> {
    list.iter()
        .map(|r| {
            let running = now.running.as_ref().filter(|(d, _)| *d == r.dir);
            Row {
                key: key(r),
                when: when(r, today),
                title: name(r),
                meta: if r.unfinished() { String::new() } else if records::is_waiting(r) { tr("Новий текст готовий").into() } else { records::summary(&r.meta) },
                state: match r.meta.state {
                    _ if running.is_some() => RowState::Processing,
                    _ if now.waiting.contains(&r.dir) => RowState::Waiting,
                    State::Done => RowState::Done,
                    State::Recording => RowState::Recording,
                    State::Processing => RowState::Processing,
                    State::Failed => RowState::Failed,
                    State::Stopped => RowState::Stopped,
                },
                retry: r.can_retry() && running.is_none() && !now.waiting.contains(&r.dir),
                percent: running.map(|(_, s)| s.percent),
                people: book.people_of(&r.meta).iter().map(|p| p.id).collect(),
                categories: book.categories_of(&r.meta),
            }
        })
        .collect()
}

/// The card of the record in its pass; None when no pass runs.
pub fn card(list: &[Record], now: &PassesNow) -> Option<PassCard> {
    let (dir, shown) = now.running.as_ref()?;
    let r = list.iter().find(|r| r.dir == *dir)?;
    Some(PassCard { key: key(r), title: name(r), percent: shown.percent, left: left(shown.left_s), waiting: now.waiting.len() })
}

/// The time left of a pass as the card says it; "" while it is not known.
pub fn left(seconds: Option<u64>) -> String {
    match seconds {
        None => String::new(),
        Some(s) if s < 60 => tr("ще менше хвилини").to_string(),
        Some(s) => {
            let m = s.div_ceil(60);
            match (m / 60, m % 60) {
                (0, m) => trf("ще ≈ {} хв", &[&m]),
                (h, 0) => trf("ще ≈ {} год", &[&h]),
                (h, m) => trf("ще ≈ {} год {} хв", &[&h, &m]),
            }
        }
    }
}

/// How long a pass took: «40 с», «3 хв 20 с», «1 год 5 хв».
pub fn took(seconds: f64) -> String {
    let s = seconds.round().max(1.0) as u64;
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, 0, s) => trf("{} с", &[&s]),
        (0, m, 0) => trf("{} хв", &[&m]),
        (0, m, s) => trf("{} хв {} с", &[&m, &s]),
        (h, 0, _) => trf("{} год", &[&h]),
        (h, m, _) => trf("{} год {} хв", &[&h, &m]),
    }
}

/// The record's Відомості: what is known of it and its last pass, in the order the page lists them. A record whose
/// pass was before these were kept lists only what its folder shows; nothing is guessed.
pub fn details(r: &Record, voices: usize) -> Vec<(String, String)> {
    let m = &r.meta;
    let mut out = vec![];
    if let Some(app) = &m.app {
        out.push((if m.file.is_some() { tr("Файл") } else { tr("Програма") }.to_string(), app.clone()));
    }
    if let Some(s) = m.pass_s {
        out.push((tr("Обробка тривала").to_string(), took(s)));
    }
    if let Some(at) = records::processed_at(m) {
        out.push((tr("Оброблено").to_string(), at));
    }
    if let Some(id) = &m.model {
        out.push((tr("Модель").to_string(), catalog::find(id).map_or_else(|| id.clone(), |c| c.name.clone())));
    }
    if !m.langs.is_empty() {
        out.push((tr("Мови").to_string(), crate::settings_form::langs_label(&m.langs)));
    }
    if voices > 0 {
        out.push((tr("Голоси").to_string(), voices.to_string()));
    }
    let source = [tr("Мікрофон"), tr("Звук комп’ютера")];
    for (index, missing) in m.capture_loss.iter().enumerate() {
        if let Some(from) = missing {
            out.push((source[index].to_string(), trf("Немає звуку від {}", &[&records::clock(*from)])));
        }
    }
    // its own audio, else the imported file it is made from
    let own: u64 = ["me.wav", "them.wav"].iter().filter_map(|n| std::fs::metadata(r.dir.join(n)).ok()).map(|f| f.len()).sum();
    let size = if own > 0 { Some(own) } else { r.source_file().and_then(|f| std::fs::metadata(f).ok()).map(|f| f.len()) };
    if let Some(b) = size.filter(|b| *b > 0) {
        out.push((tr("Розмір аудіо").to_string(), crate::models_ui::size_label(b)));
    }
    out
}

/// The text of another pass beside the one the record has; none when no new text waits.
fn compare(r: &Record, old: &[records::Line]) -> Option<CompareView> {
    let new = records::waiting(r)?;
    let lines = new.lines();
    let voices_now = records::Voices::of(&r.meta, old, &lines);
    let mut named = r.meta.clone();
    named.names = voices_now.names.clone();
    let changes = records::changes(old, &lines);
    let count = |f: &dyn Fn(&records::Change) -> bool| changes.iter().filter(|c| f(c)).count();
    let counts: Vec<String> = [
        (tr("Виправлено: {}"), count(&records::Change::edited)),
        (tr("інший мовець: {}"), count(&|c| c.moved)),
        (tr("додано: {}"), count(&|c| c.old.is_none())),
        (tr("прибрано: {}"), count(&|c| c.new.is_none())),
    ]
    .into_iter()
    .filter(|(_, n)| *n > 0)
    .map(|(t, n)| t.replace("{}", &n.to_string()))
    .collect();
    let line = |c: &records::Change| {
        let was = c.old.map(|w| voices_now.now(w));
        let said = |w| (records::speaker_name(&named, w), color(w));
        let (who, color) = c.new.or(was).map_or_else(Default::default, said);
        CompareLine {
            time: records::clock(c.start),
            start: c.start as f32,
            end: c.end as f32,
            who,
            color,
            before: was.filter(|_| c.moved).map(said),
            change: match (c.old, c.new) {
                (None, _) => LineChange::Added,
                (_, None) => LineChange::Removed,
                _ if c.same() => LineChange::Same,
                _ => LineChange::Edited,
            },
            parts: c
                .parts
                .iter()
                .map(|(p, t)| {
                    let mark = match p {
                        records::Part::Same => Mark::Same,
                        records::Part::Removed => Mark::Removed,
                        records::Part::Added => Mark::Added,
                    };
                    (mark, t.clone())
                })
                .collect(),
        }
    };
    Some(CompareView {
        how: how(r, &new.meta, voices(old), voices(&lines)),
        counts: if counts.is_empty() { tr("Слова й мовці ті самі, інші лише розділові знаки, великі літери чи поділ на репліки").into() } else { counts.join(" · ") },
        lines: changes.iter().map(line).collect(),
    })
}

fn voices(lines: &[records::Line]) -> usize {
    lines.iter().map(|l| records::speaker_key(l.who)).collect::<std::collections::HashSet<_>>().len()
}

/// How the pass that wrote the new text differs from the one before; what is not known of the earlier one is left out.
fn how(r: &Record, new: &records::Meta, voices_before: usize, voices_now: usize) -> String {
    let old = &r.meta;
    let mut out = vec![];
    let mut add = |what: &str, before: Option<String>, now: Option<String>| {
        if let (Some(a), Some(b)) = (before, now)
            && a != b
        {
            out.push(format!("{what}: {a} → {b}"));
        }
    };
    let model = |m: &records::Meta| m.model.as_ref().map(|id| catalog::find(id).map_or_else(|| id.clone(), |c| c.name.clone()));
    add(tr("Модель"), model(old), model(new));
    let langs = |m: &records::Meta| (!m.langs.is_empty()).then(|| crate::settings_form::langs_label(&m.langs));
    add(tr("Мови"), langs(old), langs(new));
    add(tr("Голоси"), Some(voices_before.to_string()), Some(voices_now.to_string()));
    let on = |b: bool| if b { tr("увімкнено") } else { tr("вимкнено") }.to_string();
    add(tr("Прибирання луни"), old.how.map(|h| on(h.drop_echo)), new.how.map(|h| on(h.drop_echo)));
    add(tr("Підсилення тихого голосу"), old.how.map(|h| on(h.gain)), new.how.map(|h| on(h.gain)));
    let beam = |m: &records::Meta| m.how.and_then(|h| h.beam).map(|b| crate::settings_form::speed_label(b as usize));
    add(tr("Розпізнавання"), beam(old), beam(new));
    out.join(" · ")
}

/// What is to be said above a finished text: another pass changed nothing, the chosen model was not there.
fn done_note(r: &Record) -> String {
    let name = |id: &str| catalog::find(id).map_or_else(|| id.to_string(), |m| m.name.clone());
    let same = r.meta.same.then(|| match &r.meta.model {
        Some(m) => trf("Оброблено ще раз: текст не змінився. Модель: {}.", &[&name(m)]),
        None => tr("Оброблено ще раз: текст не змінився.").into(),
    });
    // the user learns who wrote the text and what to do
    let fallback = r.meta.fallback.as_ref().map(|id| trf("Модель «{}» недоступна, тому текст розпізнала вбудована. Її можна завантажити в розділі «Моделі».", &[&name(id)]));
    [same, fallback].into_iter().flatten().collect::<Vec<_>>().join(" ")
}

/// The record's page; the lines that `query` finds are marked. `known`: the words the user writes their own way; none:
/// the doubtful words are not shown.
pub fn page(r: &Record, today: (i32, u32, u32), query: &str, book: &Book, known: Option<&[String]>) -> RecordView {
    let (_, lines, draft) = records::text(r);
    let hits = records::hits(&r.meta, &lines, query);
    // nothing is asked of a draft, of a record in work or while a text is to be chosen
    let sure = draft || r.unfinished() || records::is_waiting(r);
    let unsure = known.filter(|_| !sure).map(|k| records::doubts::shown(&lines, &records::doubts::load(r), k)).unwrap_or_default();
    let minutes = (r.meta.duration_s / 60.0).round().max(1.0) as u64;
    let when = records::when(&key(r), today);
    let mut heard: Vec<Who> = lines.iter().map(|l| l.who).collect();
    heard.sort_by_key(|&w| if w == Who::Them { i32::MAX } else { color(w) });
    heard.dedup();
    RecordView {
        key: key(r),
        title: name(r),
        title_by_agent: r.meta.title_was.is_some(),
        meta: if r.meta.state == State::Recording || r.meta.duration_s <= 0.0 { when } else { format!("{when} · {}", trf("{} хв", &[&minutes])) },
        from: r.meta.app.clone().filter(|_| r.meta.title.is_some()).unwrap_or_default(),
        note: match r.meta.state {
            State::Recording => tr("Триває запис; поки що показано чернетку.").into(),
            // an imported file has no draft
            State::Processing if !draft => tr("Обробляється ще раз; поки що показано попередній текст.").into(),
            State::Processing if lines.is_empty() => tr("Текст ще готується.").into(),
            State::Processing => tr("Готується остаточний текст; поки що показано чернетку.").into(),
            State::Failed if r.can_retry() => tr("Запис не вдалося обробити; аудіо збережено.").into(),
            State::Failed => tr("Запис не вдалося обробити.").into(),
            State::Stopped if lines.is_empty() => tr("Обробку зупинено.").into(),
            State::Stopped => tr("Обробку зупинено; показано чернетку.").into(),
            State::Done => done_note(r),
        },
        note_news: r.meta.state == State::Done && r.meta.same,
        busy: r.unfinished(),
        stoppable: r.meta.state == State::Processing,
        retry: r.can_retry(),
        audio: !r.unfinished() && r.has_audio(),
        playback_duration: if r.can_play() { r.meta.duration_s as f32 } else { 0.0 },
        imported: r.meta.file.is_some(),
        voices: r.meta.voices,
        details: details(r, heard.len()),
        compare: compare(r, &lines),
        asks: unsure
            .groups
            .iter()
            .map(|g| WordAsk {
                forms: g.forms.iter().map(|(heard, keys, everyday)| WordForm { heard: heard.clone(), keys: keys.clone(), everyday: *everyday }).collect(),
                at: g.at as f32,
                known: g.known.clone(),
                above: g.asked(),
            })
            .collect(),
        categories: book.categories_of(&r.meta),
        own_categories: r.meta.categories.is_some(),
        speakers: heard
            .into_iter()
            .map(|w| {
                let key = records::speaker_key(w);
                Speaker {
                    name: records::speaker_name(&r.meta, w),
                    color: color(w),
                    person: r.meta.people.get(&key).copied().filter(|p| book.person(*p).is_some()),
                    named: r.meta.names.contains_key(&key),
                    key,
                }
            })
            .collect(),
        found: query.trim().to_string(),
        lines: lines
            .iter()
            .zip(hits)
            .enumerate()
            .map(|(index, (l, hit))| TextLine {
                time: records::clock(l.start),
                start: if draft { -1.0 } else { l.start as f32 },
                end: l.end.unwrap_or_else(|| lines.get(index + 1).map_or(r.meta.duration_s, |next| next.start)) as f32,
                who: records::speaker_name(&r.meta, l.who),
                color: color(l.who),
                speaker: records::speaker_key(l.who),
                text: l.text.clone(),
                hit,
                words: unsure.marks.iter().filter(|m| m.line == index).map(|m| WordMark { range: m.range.clone(), key: m.key.clone(), heard: m.heard.clone(), at: m.at as f32, ask: m.group }).collect(),
            })
            .collect(),
    }
}

/// 0 the user, n speaker n, -1 the other side heard as one voice.
fn color(w: Who) -> i32 {
    match w {
        Who::Me => 0,
        Who::Speaker(n) => n as i32,
        Who::Them => -1,
    }
}

/// The record `key` under `root`.
pub fn find(root: &Path, key: &str) -> Option<Record> {
    records::list(root).into_iter().find(|r| self::key(r) == key)
}

/// The file name the save dialog offers: the record's name and the start time, then `what` ("": its text), with `ext`;
/// what Windows does not take in a file name is left out.
pub fn file_name(r: &Record, what: &str, ext: &str) -> String {
    let name: String = name(r).chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { ' ' } else { c }).collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    // a name of dots only would leave a file named by its extension alone
    let name = name.trim_matches('.').trim();
    let name = if name.is_empty() { tr("Розмова") } else { name };
    let what = if what.is_empty() { String::new() } else { format!(" {what}") };
    format!("{name} {}{what}.{ext}", key(r))
}

/// What a record can be saved as: (extension, its name in menus), in the order of `RECORD_FORMATS`.
pub fn formats() -> Vec<(String, String)> {
    RECORD_FORMATS
        .iter()
        .map(|&e| {
            let label = match e {
                "md" => "Markdown (.md)".to_string(),
                "txt" => tr("Текст (.txt)").to_string(),
                _ => format!(".{e}"),
            };
            (e.to_string(), label)
        })
        .collect()
}

/// The format of the file chosen in the save dialog: by its extension, else `asked`.
pub fn format_of(path: &Path, asked: usize) -> usize {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase());
    ext.and_then(|e| RECORD_FORMATS.iter().position(|f| *f == e)).unwrap_or(asked)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(list: &[Record], today: (i32, u32, u32), now: &PassesNow) -> Vec<Row> {
        super::rows(list, today, now, &Book::default())
    }

    fn page(r: &Record, today: (i32, u32, u32), query: &str) -> RecordView {
        super::page(r, today, query, &Book::default(), Some(&[]))
    }

    #[test]
    fn people_and_categories_show_in_the_row_and_on_the_page() {
        let d = root("people");
        let mut r = record(&d, State::Done, None);
        let lines = [1, 2].map(|n| records::Line { start: n as f64, end: None, who: Who::Speaker(n), text: "a".into() });
        std::fs::write(r.dir.join("record.md"), records::to_markdown("T", &lines)).unwrap();
        let mut book = Book::default();
        let (known, gone) = (book.add_person("Олена").unwrap(), book.add_person("Петро").unwrap());
        book.put(known, 2, true);
        records::assign(&mut r, "speaker:1", book.person(known)).unwrap();
        records::assign(&mut r, "speaker:2", book.person(gone)).unwrap();
        book.remove_person(gone);
        let row = &super::rows(&[r.clone()], records::today(), &PassesNow::default(), &book)[0];
        assert_eq!((row.people.clone(), row.categories.clone()), (vec![known], vec![2]));
        let p = super::page(&r, records::today(), "", &book, None);
        assert_eq!(p.speakers.iter().map(|s| (s.name.as_str(), s.person, s.named)).collect::<Vec<_>>(), [("Олена", Some(known), true), ("Петро", None, true)]);
        assert_eq!((p.categories, p.own_categories), (vec![2], false));
        records::set_categories(&mut r, Some(vec![])).unwrap();
        let p = super::page(&r, records::today(), "", &book, None);
        assert_eq!((p.categories, p.own_categories), (vec![], true));
        let _ = std::fs::remove_dir_all(&d);
    }

    fn root(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("movo-records-ui-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn record(root: &Path, state: State, app: Option<&str>) -> Record {
        let mut r = records::create(root, std::time::SystemTime::now()).unwrap();
        r.meta.state = state;
        r.meta.app = app.map(str::to_string);
        r.meta.duration_s = 1920.0;
        r.meta.speakers = 2;
        r.save_meta().unwrap();
        r
    }

    #[test]
    fn rows_name_the_program_and_keep_the_folder_key() {
        let d = root("rows");
        let done = record(&d, State::Done, Some("Teams"));
        let live = record(&d, State::Recording, None);
        let rows = rows(&[done.clone(), live.clone()], records::today(), &PassesNow::default());
        assert_eq!((rows[0].title.as_str(), rows[0].state, rows[0].key.clone()), ("Teams", RowState::Done, key(&done)));
        assert_eq!(rows[0].meta, "32 хв · 3 учасники");
        assert_eq!((rows[1].title.as_str(), rows[1].state, rows[1].meta.as_str()), ("Розмова", RowState::Recording, ""));
        assert!(rows[1].when.starts_with("Сьогодні, "), "{}", rows[1].when);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_record_in_its_pass_shows_how_far_and_those_after_it_wait() {
        let d = root("passes");
        let running = record(&d, State::Processing, Some("Zoom"));
        let waiting = record(&d, State::Stopped, None);
        let done = record(&d, State::Done, Some("Teams"));
        let list = [running.clone(), waiting.clone(), done];
        let now = PassesNow { running: Some((running.dir.clone(), records::Shown { percent: 42, left_s: Some(400) })), waiting: vec![waiting.dir.clone()] };
        let rows = rows(&list, records::today(), &now);
        assert_eq!(rows.iter().map(|r| (r.state, r.percent)).collect::<Vec<_>>(), [(RowState::Processing, Some(42)), (RowState::Waiting, None), (RowState::Done, None)]);
        assert!(!rows[1].retry, "a waiting record is not offered to process again");
        assert_eq!(card(&list, &now), Some(PassCard { key: key(&running), title: "Zoom".into(), percent: 42, left: "ще ≈ 7 хв".into(), waiting: 1 }));
        assert_eq!(card(&list, &PassesNow::default()), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn time_left_in_whole_minutes_up() {
        assert_eq!(left(None), "");
        assert_eq!(left(Some(59)), "ще менше хвилини");
        assert_eq!(left(Some(60)), "ще ≈ 1 хв");
        assert_eq!(left(Some(61)), "ще ≈ 2 хв");
        assert_eq!(left(Some(3600)), "ще ≈ 1 год");
        assert_eq!(left(Some(5000)), "ще ≈ 1 год 24 хв");
    }

    #[test]
    fn page_colours_by_speaker_and_says_what_is_shown() {
        let d = root("page");
        let r = record(&d, State::Done, None);
        let lines = vec![
            records::Line { start: 4.0, end: None, who: Who::Me, text: "a".into() },
            records::Line { start: 65.0, end: None, who: Who::Speaker(2), text: "b".into() },
            records::Line { start: 70.0, end: None, who: Who::Them, text: "c".into() },
        ];
        std::fs::write(r.dir.join("record.md"), records::to_markdown("T", &lines)).unwrap();
        let p = page(&r, records::today(), "");
        assert_eq!(p.lines.iter().map(|l| (l.time.as_str(), l.who.as_str(), l.color)).collect::<Vec<_>>(), [("00:00:04", "Я", 0), ("00:01:05", "Мовець 2", 2), ("00:01:10", "Вони", -1)]);
        assert!(p.note.is_empty() && !p.busy);
        assert!(p.meta.ends_with(" · 32 хв"), "{}", p.meta);
        let busy = page(&record(&d, State::Processing, None), records::today(), "");
        assert!(busy.busy && !busy.note.is_empty(), "a record in work: no Видалити, a note above the draft");
        assert!(busy.stoppable && !busy.retry);
        for (state, plays) in [(State::Recording, false), (State::Processing, true), (State::Done, true)] {
            let r = record(&d, state, None);
            assert_eq!(page(&r, records::today(), "").playback_duration, 0.0, "{state:?}: no audio, no player");
            std::fs::write(r.dir.join("them.wav"), b"RIFF").unwrap();
            assert_eq!(page(&r, records::today(), "").playback_duration > 0.0, plays, "{state:?}: the player is there once the audio is whole");
        }
        let failed = record(&d, State::Failed, None);
        let p = page(&failed, records::today(), "");
        assert!(!p.note.contains("аудіо") && !p.retry, "no audio: nothing to process again");
        std::fs::write(failed.dir.join("me.wav"), b"RIFF").unwrap();
        let p = page(&failed, records::today(), "");
        assert!(p.note.contains("аудіо") && p.retry && !p.busy && !p.stoppable);
        let mut imported = record(&d, State::Processing, None);
        imported.update_meta(|m| m.duration_s = 0.0).unwrap();
        let p = page(&imported, records::today(), "");
        assert!(!p.note.contains("чернетку") && !p.meta.contains("хв"), "no draft, its length not known yet: {} {}", p.note, p.meta);
        let stopped = record(&d, State::Stopped, None);
        std::fs::write(stopped.dir.join("them.wav"), b"RIFF").unwrap();
        let p = page(&stopped, records::today(), "");
        assert!(p.retry && p.audio && !p.busy && p.note.contains("зупинено"), "{}", p.note);
        let mut fell_back = record(&d, State::Done, None);
        fell_back.update_meta(|m| m.fallback = Some("parakeet-uk".into())).unwrap();
        let p = page(&fell_back, records::today(), "");
        assert!(p.note.contains("Parakeet UK") && p.note.contains("вбудована"), "{}", p.note);
        assert!(!p.note_news, "stays with the text");
        let mut same = record(&d, State::Done, None);
        same.update_meta(|m| (m.same, m.model) = (true, Some("parakeet-uk".into()))).unwrap();
        let p = page(&same, records::today(), "");
        assert!(p.note_news && p.note.contains("не змінився") && p.note.contains("Parakeet UK"), "{}", p.note);
        records::same_seen(&mut same).unwrap();
        let p = page(&same, records::today(), "");
        assert!(!p.note_news && p.note.is_empty(), "{}", p.note);
        let row = &rows(&[stopped], records::today(), &PassesNow::default())[0];
        assert_eq!((row.state, row.retry), (RowState::Stopped, true));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_new_text_waits_beside_the_record_s_own_and_says_what_changed() {
        let d = root("compare");
        let mut r = record(&d, State::Done, Some("Teams"));
        let line = |start: f64, who: Who, text: &str| records::Line { start, end: Some(start + 4.0), who, text: text.into() };
        let old = [
            line(0.0, Who::Speaker(1), "Шлях C:\\Звіти, «план» і \"бюджет\" на завтра."),
            line(5.0, Who::Me, "Це п'ятниця, <b class=\"x\">чи ні?"),
            line(10.0, Who::Speaker(2), "Так, у п'ятницю зранку."),
        ];
        std::fs::write(r.dir.join("record.md"), records::to_markdown("T", &old)).unwrap();
        records::rename(&mut r, "speaker:1", "Олена").unwrap();
        r.update_meta(|m| {
            m.model = Some("tinyasr".into());
            m.how = Some(records::How { drop_echo: true, gain: true, beam: Some(6) });
        })
        .unwrap();
        assert_eq!(page(&r, records::today(), "").compare, None);
        // the voices numbered the other way round
        let new = [line(0.0, Who::Speaker(2), "Шлях C:\\Звіти, «план» і \"бюджети\" на завтра."), line(5.0, Who::Me, "Це п'ятниця, <b class=\"x\">чи ні?")];
        let mut meta = r.meta.clone();
        meta.model = Some("parakeet-uk".into());
        meta.how = Some(records::How { drop_echo: false, gain: true, beam: None });
        let waiting = serde_json::json!({ "markdown": records::to_markdown("T", &new), "meta": {
            "version": 1, "started": meta.started, "state": "done", "model": meta.model,
            "how": { "drop_echo": false, "gain": true, "beam": null },
        }});
        std::fs::write(r.dir.join("new.json"), waiting.to_string()).unwrap();
        let p = page(&r, records::today(), "");
        assert_eq!(p.lines.len(), 3, "the record's own text stays the page's");
        let c = p.compare.unwrap();
        assert_eq!(c.how, "Модель: tinyasr → Parakeet UK · Голоси: 3 → 2 · Прибирання луни: увімкнено → вимкнено");
        assert_eq!(c.counts, "Виправлено: 1 · прибрано: 1");
        assert_eq!(c.lines.iter().map(|l| (l.who.as_str(), l.change)).collect::<Vec<_>>(), [("Олена", LineChange::Edited), ("Я", LineChange::Same), ("Мовець 3", LineChange::Removed)]);
        assert_eq!(c.lines[0].parts, [
            (Mark::Same, "Шлях C:\\Звіти, «план» і".to_string()),
            (Mark::Removed, "\"бюджет\"".into()),
            (Mark::Added, "\"бюджети\"".into()),
            (Mark::Same, "на завтра.".into()),
        ]);
        assert_eq!(rows(&[r.clone()], records::today(), &PassesNow::default())[0].meta, "Новий текст готовий");
        records::take(&mut r).unwrap();
        let p = page(&r, records::today(), "");
        assert_eq!((p.compare, p.lines.len(), p.lines[0].who.as_str()), (None, 2, "Олена"), "the name goes with the voice");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_search_marks_the_lines_it_finds_on_the_page() {
        let d = root("hits");
        let mut r = record(&d, State::Done, None);
        records::rename(&mut r, "speaker:1", "Олена").unwrap();
        let lines = vec![
            records::Line { start: 1.0, end: None, who: Who::Me, text: "Шлях: C:\\Звіти\\".into() },
            records::Line { start: 2.0, end: None, who: Who::Speaker(1), text: "Добре, \"домовились\"".into() },
            records::Line { start: 3.0, end: None, who: Who::Me, text: "До п’ятниці «без змін»".into() },
        ];
        std::fs::write(r.dir.join("record.md"), records::to_markdown("T", &lines)).unwrap();
        let marked = |q: &str| page(&r, records::today(), q).lines.iter().map(|l| l.hit).collect::<Vec<_>>();
        assert_eq!(marked("ПʼЯТНИЦ"), [false, false, true]);
        assert_eq!(marked("олена"), [false, true, false]);
        assert_eq!(marked("\\звіти\\"), [true, false, false]);
        assert_eq!(marked("\"домовились\""), [false, true, false]);
        assert_eq!(marked(""), [false, false, false]);
        assert_eq!(page(&r, records::today(), " п'ят ").found, "п'ят");
    }

    #[test]
    fn an_imported_record_can_be_processed_again_from_its_file_but_has_no_audio_of_its_own_to_delete() {
        let d = root("imported");
        std::fs::create_dir_all(&d).unwrap();
        let file = d.join("Дзвінок.m4a");
        std::fs::write(&file, b"x").unwrap();
        let mut r = records::import(&d.join("records"), &file, std::time::SystemTime::now()).unwrap();
        r.update_meta(|m| {
            m.state = State::Done;
            m.voices = 3;
        })
        .unwrap();
        let p = page(&r, records::today(), "");
        assert_eq!((p.retry, p.audio, p.imported, p.voices, p.title.as_str()), (true, false, true, 3, "Дзвінок"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn page_lists_the_speakers_with_the_names_given() {
        let d = root("names");
        let mut r = record(&d, State::Done, None);
        let lines = vec![
            records::Line { start: 1.0, end: None, who: Who::Speaker(2), text: "a".into() },
            records::Line { start: 2.0, end: None, who: Who::Me, text: "b".into() },
            records::Line { start: 3.0, end: None, who: Who::Speaker(1), text: "c".into() },
            records::Line { start: 4.0, end: None, who: Who::Speaker(2), text: "d".into() },
        ];
        std::fs::write(r.dir.join("record.md"), records::to_markdown("T", &lines)).unwrap();
        records::rename(&mut r, "speaker:2", "Олена").unwrap();
        let p = page(&r, records::today(), "");
        let chips: Vec<_> = p.speakers.iter().map(|s| (s.key.as_str(), s.name.as_str(), s.color)).collect();
        assert_eq!(chips, [("me", "Я", 0), ("speaker:1", "Мовець 1", 1), ("speaker:2", "Олена", 2)], "each once, in a fixed order");
        let who: Vec<_> = p.lines.iter().map(|l| (l.who.as_str(), l.speaker.as_str())).collect();
        assert_eq!(who[0], ("Олена", "speaker:2"));
        assert_eq!(who[1], ("Я", "me"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn find_by_key_and_file_name_has_no_colons() {
        let d = root("find");
        let r = record(&d, State::Done, Some("Zoom"));
        assert_eq!(find(&d, &key(&r)), Some(r.clone()));
        assert_eq!(find(&d, "nope"), None);
        let n = file_name(&r, "", "txt");
        assert!(n.starts_with("Zoom ") && n.ends_with(".txt") && !n.contains(':'), "{n}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_named_record_shows_its_name_everywhere_and_its_program_under_it() {
        let d = root("named");
        let mut r = record(&d, State::Done, Some("Zoom"));
        let given = "План «Q1»: \"бюджет\" / п'ятниця ’ʼ C:\\temp\\x?";
        records::retitle(&mut r, given).unwrap();
        let list = records::list(&d);
        let row = &rows(&list, (2026, 12, 6), &PassesNow::default())[0];
        assert_eq!(row.title, given);
        assert!(row.when.starts_with("Zoom · "), "{}", row.when);
        let p = page(&list[0], (2026, 12, 6), "");
        assert_eq!(p.title, given);
        assert!(p.from == "Zoom" && !p.meta.contains("Zoom") && p.meta.ends_with("32 хв"), "{} {}", p.from, p.meta);
        let now = PassesNow { running: Some((r.dir.clone(), records::Shown::default())), waiting: vec![] };
        assert_eq!(card(&list, &now).unwrap().title, given);
        // what Windows does not take in a file name is gone; the rest stays as typed
        let n = file_name(&list[0], "", "md");
        assert_eq!(n, format!("План «Q1» бюджет п'ятниця ’ʼ C temp x {}.md", key(&r)));
        // blank: the program's name again
        records::retitle(&mut r, "  \n ").unwrap();
        let list = records::list(&d);
        assert_eq!(list[0].meta.title, None);
        assert_eq!(rows(&list, (2026, 12, 6), &PassesNow::default())[0].title, "Zoom");
        assert_eq!(page(&list[0], (2026, 12, 6), "").from, "", "the title says it");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn details_list_only_what_is_known() {
        let d = root("details");
        let mut r = record(&d, State::Done, Some("Zoom"));
        // a record processed before details were kept: no audio, nothing of its pass
        assert_eq!(details(&r, 0), [("Програма".to_string(), "Zoom".to_string())]);
        std::fs::write(r.dir.join("them.wav"), vec![0u8; 3000]).unwrap();
        let labels = |v: &[(String, String)]| v.iter().map(|(l, _)| l.clone()).collect::<Vec<_>>();
        assert_eq!(labels(&details(&r, 2)), ["Програма", "Голоси", "Розмір аудіо"]);
        r.update_meta(|m| {
            m.pass_s = Some(200.4);
            m.processed = Some("2026-12-06T12:40:10Z".into());
            m.model = Some(catalog::BUILT_IN.into());
            m.langs = vec!["uk".into(), "en".into()];
        })
        .unwrap();
        let all = details(&r, 3);
        assert_eq!(labels(&all), ["Програма", "Обробка тривала", "Оброблено", "Модель", "Мови", "Голоси", "Розмір аудіо"]);
        assert_eq!(all[1].1, "3 хв 20 с");
        assert!(all[2].1.contains("грудня 2026"), "{}", all[2].1);
        assert_eq!(all[3].1, catalog::find(catalog::BUILT_IN).unwrap().name);
        assert_eq!(all[5].1, "3");
        // a model no longer in the catalog keeps its id rather than nothing
        r.update_meta(|m| m.model = Some("gone-model".into())).unwrap();
        assert_eq!(details(&r, 0)[3].1, "gone-model");
        // an imported file: its name
        r.update_meta(|m| (m.app, m.file) = (Some("нарада.m4a".into()), Some("C:\\Нова\\нарада.m4a".into()))).unwrap();
        assert_eq!(details(&r, 0)[0], ("Файл".to_string(), "нарада.m4a".to_string()));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn processing_time_reads_in_whole_units() {
        assert_eq!(took(0.2), "1 с");
        assert_eq!(took(40.4), "40 с");
        assert_eq!(took(180.0), "3 хв");
        assert_eq!(took(200.0), "3 хв 20 с");
        assert_eq!(took(3600.0), "1 год");
        assert_eq!(took(3900.0), "1 год 5 хв");
    }

    #[test]
    fn a_name_of_signs_only_still_names_a_file() {
        let d = root("signs");
        let mut r = record(&d, State::Done, None);
        records::retitle(&mut r, "..?*..").unwrap();
        assert_eq!(file_name(&records::list(&d)[0], "", "txt"), format!("Розмова {}.txt", key(&r)));
        assert_eq!(file_name(&records::list(&d)[0], "підсумок", "md"), format!("Розмова {} підсумок.md", key(&r)), "not over the text's file");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn formats_follow_the_settings_list_and_the_chosen_file_decides() {
        let f = formats();
        assert_eq!(f.iter().map(|(e, _)| e.as_str()).collect::<Vec<_>>(), crate::settings::RECORD_FORMATS);
        assert!(f.iter().all(|(e, label)| label.contains(&format!(".{e}"))), "{f:?}");
        // the type picked in the dialog wins over the one the button asked for
        assert_eq!(format_of(Path::new(r"C:\x\Zoom.TXT"), 0), 1);
        assert_eq!(format_of(Path::new("a.md"), 1), 0);
        assert_eq!(format_of(Path::new("a.docx"), 1), 1, "an unknown one keeps the asked format");
        assert_eq!(format_of(Path::new("a"), 0), 0);
    }
}
