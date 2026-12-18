//! Looking for words in records: their names, the names of those heard and their text, with case and the kind of
//! apostrophe not counted.

use crate::folder::{Meta, Record};
use crate::markdown::{Line, Who};

/// `s` as a search compares it: lower case, and ’ ʼ ‘ as '.
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| if matches!(c, '\u{2019}' | '\u{02BC}' | '\u{2018}') { '\'' } else { c })
        .collect()
}

/// What a search looks through in one record, folded: its name and program, the names of those heard, its lines.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Searchable {
    names: Vec<String>,
    lines: Vec<String>,
}

impl Searchable {
    /// Reads the record's text (`view::text`).
    pub fn of(rec: &Record) -> Searchable {
        let (_, lines, _) = crate::view::text(rec);
        Searchable::from(&rec.meta, &lines)
    }

    pub fn from(meta: &Meta, lines: &[Line]) -> Searchable {
        let mut heard: Vec<Who> = vec![];
        for l in lines {
            if !heard.contains(&l.who) {
                heard.push(l.who);
            }
        }
        let names = std::iter::once(crate::view::name(meta))
            .chain(meta.app.clone())
            .chain(heard.into_iter().map(|w| crate::view::speaker_name(meta, w)))
            .map(|n| fold(&n))
            .collect();
        Searchable { names, lines: lines.iter().map(|l| fold(&l.text)).collect() }
    }

    /// `query` is folded already and not empty.
    pub fn has(&self, query: &str) -> bool {
        self.names.iter().chain(&self.lines).any(|s| s.contains(query))
    }
}

/// The lines of a record that `query` finds (in what was said or in who said it); none for a blank query.
pub fn hits(meta: &Meta, lines: &[Line], query: &str) -> Vec<bool> {
    let q = fold(query.trim());
    if q.is_empty() {
        return vec![false; lines.len()];
    }
    lines.iter().map(|l| fold(&l.text).contains(&q) || fold(&crate::view::speaker_name(meta, l.who)).contains(&q)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta() -> Meta {
        let mut m = Meta::from_json(r#"{"version":1,"started":"2026-12-06T12:05:00Z","state":"done"}"#).unwrap();
        m.app = Some("Telegram".into());
        m
    }

    fn line(who: Who, text: &str) -> Line {
        Line { start: 0.0, end: None, who, text: text.into() }
    }

    #[test]
    fn case_and_the_kind_of_apostrophe_do_not_count() {
        assert_eq!(fold("П’ЯТНИЦЯ"), "п'ятниця");
        assert_eq!(fold("пʼятниця"), fold("П'ятниця"));
        assert_eq!(fold("«Лапки» \"і\" C:\\Шлях"), "«лапки» \"і\" c:\\шлях");
        let mut m = meta();
        m.title = Some("План на «Q1»".into());
        m.names.insert("speaker:1".into(), "Олена".into());
        let lines = [
            line(Who::Me, "Зустрінемось у п’ятницю"),
            line(Who::Speaker(1), r#"Файл лежить у C:\Звіти\"нове""#),
            line(Who::Speaker(2), "Добре"),
        ];
        let s = Searchable::from(&m, &lines);
        for q in ["п'ятниц", "ПʼЯТНИЦ", "п‘ятниц", "«q1»", "план", "telegram", "олена", "мовець 2", r"c:\звіти\", "\"нове\""] {
            assert!(s.has(&fold(q)), "{q}");
        }
        for q in ["субота", "мовець 3", "п\"ятниц"] {
            assert!(!s.has(&fold(q)), "{q}");
        }
    }

    #[test]
    fn a_line_is_found_by_its_words_or_by_who_said_it() {
        let mut m = meta();
        m.names.insert("me".into(), "Віталій".into());
        let lines = [line(Who::Me, "Привіт"), line(Who::Them, "Вітаю, як справи?"), line(Who::Me, "ВІТАЮ")];
        assert_eq!(hits(&m, &lines, " віта "), vec![true, true, true]);
        assert_eq!(hits(&m, &lines, "вітаю"), vec![false, true, true]);
        assert_eq!(hits(&m, &lines, "вони"), vec![false, true, false]);
        assert_eq!(hits(&m, &lines, "  "), vec![false, false, false]);
    }
}
