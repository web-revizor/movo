//! The record's text: `record.md` and its plain-text copy.

use texts::{tr, trf};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Who {
    Me,
    Them,
    /// Numbered from 1 in the order the voices first speak.
    Speaker(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// Seconds from the start of the recording.
    pub start: f64,
    pub end: Option<f64>,
    pub who: Who,
    pub text: String,
}

/// Who is heard in `lines`, each once, as they come.
pub fn heard(lines: &[Line]) -> Vec<Who> {
    let mut out = vec![];
    for l in lines {
        if !out.contains(&l.who) {
            out.push(l.who);
        }
    }
    out
}

/// The speaker's name as the text shows it.
pub fn who(w: Who) -> String {
    match w {
        Who::Me => tr("Я").to_string(),
        Who::Them => tr("Вони").to_string(),
        Who::Speaker(n) => trf("Мовець {}", &[&n]),
    }
}

/// «00:01:05».
pub fn clock(s: f64) -> String {
    let t = s.max(0.0) as u64;
    format!("{:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
}

pub(crate) fn month(m: u32) -> &'static str {
    match m {
        1 => tr("січня"),
        2 => tr("лютого"),
        3 => tr("березня"),
        4 => tr("квітня"),
        5 => tr("травня"),
        6 => tr("червня"),
        7 => tr("липня"),
        8 => tr("серпня"),
        9 => tr("вересня"),
        10 => tr("жовтня"),
        11 => tr("листопада"),
        _ => tr("грудня"),
    }
}

/// «Telegram · 6 грудня 2026, 14:05 · 32 хв»; the date and time come from the folder name (local start time).
pub fn title(app: Option<&str>, folder: &str, duration_s: f64) -> String {
    heading(vec![app.map_or_else(|| tr("Розмова").to_string(), str::to_string)], folder, duration_s)
}

/// `names` («Планування · Telegram») with the start and the length, as `title` has them.
pub fn heading(names: Vec<String>, folder: &str, duration_s: f64) -> String {
    let mut parts = names;
    let num = |r: std::ops::Range<usize>| folder.get(r).and_then(|v| v.parse::<u32>().ok());
    if let (Some(y), Some(m @ 1..=12), Some(d), Some(h), Some(min)) = (num(0..4), num(5..7), num(8..10), num(11..13), num(14..16)) {
        parts.push(format!("{d} {} {y}, {h:02}:{min:02}", month(m)));
    }
    let minutes = (duration_s / 60.0).round().max(1.0) as u64;
    parts.push(trf("{} хв", &[&minutes]));
    parts.join(" · ")
}

pub fn to_markdown(title: &str, lines: &[Line]) -> String {
    markdown_with(title, lines, &who)
}

pub(crate) fn record_markdown(title: &str, lines: &[Line]) -> String {
    use std::fmt::Write;
    let mut out = format!("# {title}\n");
    if !lines.is_empty() {
        out.push('\n');
    }
    for line in lines {
        if let Some(end) = line.end {
            let millis = |s: f64| (s * 1000.0).floor() as u64;
            let _ = writeln!(out, "<!-- movo-time {} {} -->", millis(line.start), millis(end));
        }
        let _ = writeln!(out, "`{}` **{}:** {}", clock(line.start), who(line.who), line.text);
    }
    out
}

/// `to_markdown` with the speakers named by `name`.
pub fn markdown_with(title: &str, lines: &[Line], name: &dyn Fn(Who) -> String) -> String {
    let mut out = format!("# {title}\n");
    if !lines.is_empty() {
        out.push('\n');
    }
    for l in lines {
        out += &format!("`{}` **{}:** {}\n", clock(l.start), name(l.who), l.text);
    }
    out
}

/// The same lines without markup: "00:00:04  Я: text".
pub fn to_text(title: &str, lines: &[Line]) -> String {
    text_with(title, lines, &who)
}

/// `to_text` with the speakers named by `name`.
pub fn text_with(title: &str, lines: &[Line], name: &dyn Fn(Who) -> String) -> String {
    let mut out = format!("{title}\n");
    if !lines.is_empty() {
        out.push('\n');
    }
    for l in lines {
        out += &format!("{}  {}: {}\n", clock(l.start), name(l.who), l.text);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two() -> Vec<Line> {
        vec![
            Line { start: 4.2, end: None, who: Who::Me, text: "Добрий день".into() },
            Line { start: 11.0, end: None, who: Who::Speaker(1), text: "Так".into() },
        ]
    }

    #[test]
    fn markdown_format_is_exact() {
        let t = "Telegram · 6 грудня 2026, 14:05 · 32 хв";
        assert_eq!(
            to_markdown(t, &two()),
            "# Telegram · 6 грудня 2026, 14:05 · 32 хв\n\n`00:00:04` **Я:** Добрий день\n`00:00:11` **Мовець 1:** Так\n"
        );
    }

    #[test]
    fn text_format_is_exact() {
        let lines = [two(), vec![Line { start: 3725.0, end: None, who: Who::Them, text: "Бувайте".into() }]].concat();
        assert_eq!(to_text("T", &lines), "T\n\n00:00:04  Я: Добрий день\n00:00:11  Мовець 1: Так\n01:02:05  Вони: Бувайте\n");
    }

    #[test]
    fn empty_record_gives_title_only() {
        assert_eq!(to_markdown("T", &[]), "# T\n");
        assert_eq!(to_text("T", &[]), "T\n");
    }

    #[test]
    fn title_from_folder_name() {
        assert_eq!(title(Some("Telegram"), "2026-12-06_14-05-00", 32.0 * 60.0 + 10.0), "Telegram · 6 грудня 2026, 14:05 · 32 хв");
        assert_eq!(title(None, "2026-01-31_09-00-07-2", 20.0), "Розмова · 31 січня 2026, 09:00 · 1 хв");
    }
}
