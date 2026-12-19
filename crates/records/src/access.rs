//! Which records agents may read or change (`access.json` beside the records). Everything is closed until the user opens
//! it: by category, or by a person (talks with nobody else in them); a category can be limited above both.

use std::collections::BTreeMap;
use std::path::Path;

use crate::folder::{Record, write_atomic};
use crate::markdown::{Line, Who};
use crate::people::Book;

pub(crate) const FILE: &str = "access.json";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    #[default]
    Closed,
    Read,
    Change,
}

impl Level {
    fn name(self) -> &'static str {
        match self {
            Level::Closed => "closed",
            Level::Read => "read",
            Level::Change => "change",
        }
    }

    /// What is not known is closed.
    fn of(v: &serde_json::Value) -> Level {
        [Level::Read, Level::Change].into_iter().find(|l| v.as_str() == Some(l.name())).unwrap_or_default()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Access {
    pub on: bool,
    /// opened by category and by person (ids of the `Book`)
    pub categories: BTreeMap<u32, Level>,
    pub people: BTreeMap<u32, Level>,
    /// the most a record of a category may be opened to, whatever opens it
    pub limits: BTreeMap<u32, Level>,
}

impl Access {
    /// Closed when there is no file or it cannot be understood.
    pub fn load(root: &Path) -> Access {
        std::fs::read_to_string(root.join(FILE)).ok().and_then(|t| Access::from_json(&t)).unwrap_or_default()
    }

    pub fn save(&self, root: &Path) -> Result<(), String> {
        std::fs::create_dir_all(root).map_err(|e| format!("{}: {e}", root.display()))?;
        write_atomic(&root.join(FILE), self.to_json().as_bytes())
    }

    fn to_json(&self) -> String {
        let map = |m: &BTreeMap<u32, Level>| m.iter().map(|(k, l)| (k.to_string(), l.name())).collect::<BTreeMap<_, _>>();
        let v = serde_json::json!({ "version": 1, "on": self.on, "categories": map(&self.categories), "people": map(&self.people), "limits": map(&self.limits) });
        serde_json::to_string_pretty(&v).unwrap_or_default() + "\n"
    }

    fn from_json(text: &str) -> Option<Access> {
        let v: serde_json::Value = serde_json::from_str(text).ok()?;
        if v["version"].as_u64() != Some(1) {
            return None;
        }
        // a rule that cannot be read could be a limit: then nothing is open
        let map = |m: &serde_json::Value| m.as_object()?.iter().map(|(k, l)| Some((k.parse().ok()?, Level::of(l)))).collect::<Option<BTreeMap<u32, Level>>>();
        Some(Access { on: v["on"].as_bool()?, categories: map(&v["categories"])?, people: map(&v["people"])?, limits: map(&v["limits"])? })
    }

    /// What agents may do with a record whose text is `lines`.
    pub fn level(&self, book: &Book, rec: &Record, lines: &[Line]) -> Level {
        if !self.on || rec.unfinished() {
            return Level::Closed;
        }
        let of = |m: &BTreeMap<u32, Level>, id: &u32| m.get(id).copied().unwrap_or_default();
        let categories = book.categories_of(&rec.meta);
        let by_category = categories.iter().map(|c| of(&self.categories, c)).max().unwrap_or_default();
        let by_person = only_person(book, rec, lines).map(|p| of(&self.people, &p)).unwrap_or_default();
        let limit = categories.iter().filter_map(|c| self.limits.get(c)).min().copied().unwrap_or(Level::Change);
        by_category.max(by_person).min(limit)
    }
}

/// The one person heard besides the user; none when somebody else is heard, or a voice nobody is named for.
fn only_person(book: &Book, rec: &Record, lines: &[Line]) -> Option<u32> {
    let mut others = lines.iter().filter(|l| l.who != Who::Me).map(|l| rec.meta.people.get(&crate::view::speaker_key(l.who)).copied());
    let first = others.next()??;
    (others.all(|p| p == Some(first)) && book.person(first).is_some()).then_some(first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder::{Meta, State};

    const LEVELS: [Level; 3] = [Level::Closed, Level::Read, Level::Change];

    fn line(who: Who) -> Line {
        Line { start: 0.0, end: None, who, text: "так".into() }
    }

    /// People 3 (category 1) and 4 (category 2).
    fn book() -> Book {
        let mut b = Book::default();
        let (o, m) = (b.add_person("Олена").unwrap(), b.add_person("Мама").unwrap());
        assert_eq!((o, m), (3, 4));
        b.put(o, 1, true);
        b.put(m, 2, true);
        b
    }

    fn record(people: &[(&str, u32)]) -> Record {
        let mut meta = Meta::from_json(r#"{"version":1,"started":"2026-12-06T12:05:00Z","state":"done"}"#).unwrap();
        meta.people = people.iter().map(|(k, p)| (k.to_string(), *p)).collect();
        Record { dir: "x".into(), meta }
    }

    #[test]
    fn every_rule_with_every_other() {
        let b = book();
        let r = record(&[("speaker:1", 3)]);
        let talk = [line(Who::Me), line(Who::Speaker(1))];
        for on in [false, true] {
            for category in LEVELS {
                for person in LEVELS {
                    for limit in [None, Some(Level::Closed), Some(Level::Read), Some(Level::Change)] {
                        let a = Access { on, categories: [(1, category)].into(), people: [(3, person)].into(), limits: limit.map(|l| (1, l)).into_iter().collect() };
                        let want = if on { category.max(person).min(limit.unwrap_or(Level::Change)) } else { Level::Closed };
                        assert_eq!(a.level(&b, &r, &talk), want, "{a:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_person_opens_only_talks_with_nobody_else() {
        let b = book();
        let a = Access { on: true, people: [(3, Level::Change), (9, Level::Change)].into(), ..Default::default() };
        let at = |people: &[(&str, u32)], lines: &[Who]| a.level(&b, &record(people), &lines.iter().map(|w| line(*w)).collect::<Vec<_>>());
        let (me, one, two, them) = (Who::Me, Who::Speaker(1), Who::Speaker(2), Who::Them);
        assert_eq!(at(&[("speaker:1", 3)], &[me, one]), Level::Change);
        assert_eq!(at(&[("speaker:1", 3)], &[one]), Level::Change, "the user said nothing");
        assert_eq!(at(&[("them", 3)], &[me, them]), Level::Change);
        assert_eq!(at(&[("speaker:1", 3), ("speaker:2", 3)], &[one, two]), Level::Change, "one person taken for two voices");
        assert_eq!(at(&[("speaker:1", 3), ("speaker:2", 4)], &[one, two]), Level::Closed);
        assert_eq!(at(&[("speaker:1", 3)], &[one, two]), Level::Closed, "a voice nobody is named for");
        assert_eq!(at(&[("speaker:1", 3)], &[me]), Level::Closed, "they are not heard");
        assert_eq!(at(&[("speaker:1", 9)], &[one]), Level::Closed, "a person deleted since");
        assert_eq!(at(&[], &[me]), Level::Closed);
    }

    #[test]
    fn of_several_categories_the_widest_opens_and_the_strictest_limits() {
        let b = book();
        let mut r = record(&[("speaker:1", 3), ("speaker:2", 4)]);
        let talk = [line(Who::Speaker(1)), line(Who::Speaker(2))];
        let mut a = Access { on: true, categories: [(1, Level::Change)].into(), ..Default::default() };
        assert_eq!(a.level(&b, &r, &talk), Level::Change);
        a.limits.insert(2, Level::Read);
        assert_eq!(a.level(&b, &r, &talk), Level::Read);
        a.limits.insert(1, Level::Closed);
        assert_eq!(a.level(&b, &r, &talk), Level::Closed);
        r.meta.categories = Some(vec![]);
        assert_eq!(a.level(&b, &r, &talk), Level::Closed, "no category: nothing opens it");
        r.meta.categories = Some(vec![2]);
        a.categories.insert(2, Level::Change);
        assert_eq!(a.level(&b, &r, &talk), Level::Read);
        r.meta.state = State::Processing;
        assert_eq!(a.level(&b, &r, &talk), Level::Closed, "a record in work");
    }

    #[test]
    fn what_cannot_be_read_is_closed() {
        let d = std::env::temp_dir().join(format!("movo-access-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        assert_eq!(Access::load(&d), Access::default());
        let a = Access { on: true, categories: [(1, Level::Read)].into(), people: [(3, Level::Change)].into(), limits: [(2, Level::Closed)].into() };
        a.save(&d).unwrap();
        assert_eq!(Access::load(&d), a);
        let good = std::fs::read_to_string(d.join(FILE)).unwrap();
        for bad in [good.replace("\"limits\"", "\"limit\""), good.replace("\"2\"", "\"two\""), good.replace("\"version\": 1", "\"version\": 2"), good[..40].to_string()] {
            assert_ne!(bad, good);
            std::fs::write(d.join(FILE), bad).unwrap();
            assert_eq!(Access::load(&d), Access::default());
        }
        std::fs::write(d.join(FILE), good.replace("\"change\"", "\"all\"").replace("\"closed\"", "\"some\"")).unwrap();
        let a = Access::load(&d);
        assert_eq!((a.people[&3], a.limits[&2]), (Level::Closed, Level::Closed));
        let _ = std::fs::remove_dir_all(&d);
    }
}
