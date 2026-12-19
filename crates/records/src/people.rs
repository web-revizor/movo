//! The people the user knows from the records and the categories they are put in (`people.json` beside the records).
//! A record keeps the ids of its people by speaker (`Meta::people`) and their names as they are now (`Meta::names`), so
//! its text reads the same without this file. Nobody is recognised by voice: the user says who speaks.

use std::path::Path;

use crate::folder::{Meta, Record, write_atomic};

pub(crate) const FILE: &str = "people.json";

/// The longest name of a person or a category; a longer one is cut.
pub const MAX_NAME: usize = 60;

#[derive(Clone, Debug, PartialEq)]
pub struct Category {
    pub id: u32,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    pub id: u32,
    pub name: String,
    pub categories: Vec<u32>,
}

/// Ids are given once and never again, also after what had them is deleted.
#[derive(Clone, Debug, PartialEq)]
pub struct Book {
    next: u32,
    pub categories: Vec<Category>,
    pub people: Vec<Person>,
}

impl Default for Book {
    fn default() -> Book {
        let categories = [texts::tr("Робота"), texts::tr("Дім")].into_iter().zip(1..).map(|(n, id)| Category { id, name: n.into() }).collect();
        Book { next: 3, categories, people: vec![] }
    }
}

/// `name` as it is kept: spaces evened out, cut to `MAX_NAME`; none when nothing is left.
fn clean(name: &str) -> Option<String> {
    let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_NAME).collect();
    Some(name.trim().to_string()).filter(|n| !n.is_empty())
}

fn same(a: &str, b: &str) -> bool {
    crate::search::fold(a) == crate::search::fold(b)
}

impl Book {
    /// The book beside the records under `root`; a new one when there is none. A damaged file is an error: it is never
    /// written over.
    pub fn load(root: &Path) -> Result<Book, String> {
        let path = root.join(FILE);
        match std::fs::read_to_string(&path) {
            Ok(t) => Book::from_json(&t).ok_or_else(|| format!("{}: {}", path.display(), texts::tr("файл пошкоджено"))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Book::default()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    pub fn save(&self, root: &Path) -> Result<(), String> {
        std::fs::create_dir_all(root).map_err(|e| format!("{}: {e}", root.display()))?;
        write_atomic(&root.join(FILE), self.to_json().as_bytes())
    }

    /// Changes the book on the disk and gives back what `change` does.
    pub fn change<T>(root: &Path, change: impl FnOnce(&mut Book) -> T) -> Result<T, String> {
        let mut book = Book::load(root)?;
        let out = change(&mut book);
        book.save(root)?;
        Ok(out)
    }

    fn to_json(&self) -> String {
        let categories: Vec<_> = self.categories.iter().map(|c| serde_json::json!({ "id": c.id, "name": c.name })).collect();
        let people: Vec<_> = self.people.iter().map(|p| serde_json::json!({ "id": p.id, "name": p.name, "categories": p.categories })).collect();
        let v = serde_json::json!({ "version": 1, "next": self.next, "categories": categories, "people": people });
        serde_json::to_string_pretty(&v).unwrap_or_default() + "\n"
    }

    fn from_json(text: &str) -> Option<Book> {
        let v: serde_json::Value = serde_json::from_str(text).ok()?;
        let id = |v: &serde_json::Value| v.as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0);
        let name = |v: &serde_json::Value| v["name"].as_str().and_then(clean);
        let categories = v["categories"].as_array()?.iter().map(|c| Some(Category { id: id(&c["id"])?, name: name(c)? })).collect::<Option<Vec<_>>>()?;
        let known = |n: &u32| categories.iter().any(|c| c.id == *n);
        let people = v["people"]
            .as_array()?
            .iter()
            .map(|p| Some(Person { id: id(&p["id"])?, name: name(p)?, categories: p["categories"].as_array()?.iter().filter_map(id).filter(known).collect() }))
            .collect::<Option<Vec<_>>>()?;
        let used = categories.iter().map(|c| c.id).chain(people.iter().map(|p| p.id)).max().unwrap_or(0);
        Some(Book { next: id(&v["next"])?.max(used + 1), categories, people })
    }

    fn id(&mut self) -> u32 {
        let id = self.next;
        self.next += 1;
        id
    }

    pub fn person(&self, id: u32) -> Option<&Person> {
        self.people.iter().find(|p| p.id == id)
    }

    /// The person named `name`, a new one when nobody is; none for a blank name.
    pub fn add_person(&mut self, name: &str) -> Option<u32> {
        let name = clean(name)?;
        if let Some(p) = self.people.iter().find(|p| same(&p.name, &name)) {
            return Some(p.id);
        }
        let id = self.id();
        self.people.push(Person { id, name, categories: vec![] });
        self.sort();
        Some(id)
    }

    /// By name, the order people are looked for in.
    fn sort(&mut self) {
        self.people.sort_by_key(|p| (crate::search::fold(&p.name), p.id));
    }

    /// False: blank, or somebody else has this name.
    pub fn rename_person(&mut self, id: u32, name: &str) -> bool {
        let Some(name) = clean(name).filter(|n| !self.people.iter().any(|p| p.id != id && same(&p.name, n))) else { return false };
        let Some(p) = self.people.iter_mut().find(|p| p.id == id) else { return false };
        p.name = name;
        self.sort();
        true
    }

    pub fn remove_person(&mut self, id: u32) {
        self.people.retain(|p| p.id != id);
    }

    /// Puts a person in a category, or takes them out of it.
    pub fn put(&mut self, person: u32, category: u32, there: bool) {
        if !self.categories.iter().any(|c| c.id == category) {
            return;
        }
        if let Some(p) = self.people.iter_mut().find(|p| p.id == person) {
            p.categories.retain(|c| *c != category);
            if there {
                p.categories.push(category);
            }
        }
    }

    /// The category named `name`, a new one when there is none; none for a blank name.
    pub fn add_category(&mut self, name: &str) -> Option<u32> {
        let name = clean(name)?;
        if let Some(c) = self.categories.iter().find(|c| same(&c.name, &name)) {
            return Some(c.id);
        }
        let id = self.id();
        self.categories.push(Category { id, name });
        Some(id)
    }

    /// False: blank, or another category has this name.
    pub fn rename_category(&mut self, id: u32, name: &str) -> bool {
        let Some(name) = clean(name).filter(|n| !self.categories.iter().any(|c| c.id != id && same(&c.name, n))) else { return false };
        let Some(c) = self.categories.iter_mut().find(|c| c.id == id) else { return false };
        c.name = name;
        true
    }

    pub fn remove_category(&mut self, id: u32) {
        self.categories.retain(|c| c.id != id);
        for p in &mut self.people {
            p.categories.retain(|c| *c != id);
        }
    }

    /// The people a record knows, each once, in the book's order.
    pub fn people_of(&self, meta: &Meta) -> Vec<&Person> {
        self.people.iter().filter(|p| meta.people.values().any(|id| *id == p.id)).collect()
    }

    /// A record's categories in the book's order: the ones given to it by hand, else those of its people.
    pub fn categories_of(&self, meta: &Meta) -> Vec<u32> {
        let people = self.people_of(meta);
        let there = |c: &u32| match &meta.categories {
            Some(own) => own.contains(c),
            None => people.iter().any(|p| p.categories.contains(c)),
        };
        self.categories.iter().map(|c| c.id).filter(there).collect()
    }
}

/// Says who a speaker of this record is (`None`: the usual name back).
pub fn assign(rec: &mut Record, key: &str, person: Option<&Person>) -> Result<(), String> {
    rec.update_meta(|m| {
        match person {
            Some(p) => {
                m.people.insert(key.into(), p.id);
                m.names.insert(key.into(), p.name.clone());
            }
            None => {
                m.people.remove(key);
                m.names.remove(key);
            }
        };
    })
}

/// Gives the record its own categories; `None`: those of its people again.
pub fn set_categories(rec: &mut Record, categories: Option<Vec<u32>>) -> Result<(), String> {
    rec.update_meta(|m| m.categories = categories)
}

/// The records follow a person renamed (`Some`) or deleted (`None`: the records keep the name).
pub fn follow_person(root: &Path, id: u32, name: Option<&str>) -> Result<(), String> {
    for mut rec in crate::folder::list(root).into_iter().filter(|r| r.meta.people.values().any(|p| *p == id)) {
        rec.update_meta(|m| {
            let keys: Vec<String> = m.people.iter().filter(|(_, p)| **p == id).map(|(k, _)| k.clone()).collect();
            for k in keys {
                match name {
                    Some(n) => {
                        m.names.insert(k, n.into());
                    }
                    None => {
                        m.people.remove(&k);
                    }
                }
            }
        })?;
    }
    Ok(())
}

/// A deleted category leaves the records it was given to by hand.
pub fn forget_category(root: &Path, id: u32) -> Result<(), String> {
    for mut rec in crate::folder::list(root).into_iter().filter(|r| r.meta.categories.as_ref().is_some_and(|c| c.contains(&id))) {
        rec.update_meta(|m| {
            if let Some(c) = &mut m.categories {
                c.retain(|c| *c != id);
            }
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder::State;
    use crate::markdown::{Line, Who, to_markdown};

    const ODD: &str = r#"О’Ніл "Ко" C:\Нова\тека <b a="1">"#;

    fn root(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("movo-people-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn record(root: &Path) -> Record {
        let mut r = crate::folder::create(root, std::time::SystemTime::now()).unwrap();
        r.update_meta(|m| m.state = State::Done).unwrap();
        r
    }

    fn again(r: &Record) -> Record {
        crate::folder::open(&r.dir, std::time::SystemTime::now()).unwrap()
    }

    #[test]
    fn the_book_reads_back_as_written() {
        let d = root("book");
        assert_eq!(Book::load(&d).unwrap().categories.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Робота", "Дім"]);
        assert!(!d.exists(), "reading makes no file");
        let (p, c) = Book::change(&d, |b| {
            let (p, c) = (b.add_person(&format!("  {ODD}\n ")).unwrap(), b.add_category(ODD).unwrap());
            b.put(p, c, true);
            b.put(p, 1, true);
            b.put(p, 99, true);
            (p, c)
        })
        .unwrap();
        let b = Book::load(&d).unwrap();
        assert_eq!(b.person(p), Some(&Person { id: p, name: ODD.into(), categories: vec![c, 1] }));
        assert_eq!(b.categories[2].name, ODD);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_damaged_book_is_left_as_it_is() {
        let d = root("damaged");
        std::fs::create_dir_all(&d).unwrap();
        for text in ["{", "{}", r#"{"next":3,"categories":[{"id":0,"name":"a"}],"people":[]}"#] {
            std::fs::write(d.join(FILE), text).unwrap();
            assert!(Book::change(&d, |b| b.add_person("Олена")).is_err());
            assert_eq!(std::fs::read_to_string(d.join(FILE)).unwrap(), text);
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn names_are_one_each_and_ids_are_never_given_again() {
        let mut b = Book::default();
        let o = b.add_person("Олена").unwrap();
        assert_eq!(b.add_person(" ОЛЕНА "), Some(o));
        assert_eq!((b.add_person("  "), b.add_category("\n")), (None, None));
        let a = b.add_person("Андрій").unwrap();
        assert_eq!(b.people.iter().map(|p| p.id).collect::<Vec<_>>(), [a, o], "by name");
        assert!(!b.rename_person(a, "олена") && !b.rename_person(a, " ") && b.rename_person(a, "АНДРІЙ"));
        assert!(!b.rename_category(1, "дім") && b.rename_category(1, "Офіс"));
        b.remove_person(o);
        assert!(b.add_person("Олена").unwrap() > o.max(a));
        assert_eq!(b.add_person(&"ї".repeat(200)).and_then(|p| b.person(p)).unwrap().name.chars().count(), MAX_NAME);
    }

    #[test]
    fn a_record_has_the_categories_of_its_people_until_it_gets_its_own() {
        let d = root("categories");
        let mut r = record(&d);
        let mut b = Book::default();
        let (o, m) = (b.add_person("Олена").unwrap(), b.add_person("Мама").unwrap());
        b.put(o, 1, true);
        b.put(m, 2, true);
        assert_eq!(b.categories_of(&r.meta), Vec::<u32>::new());
        assign(&mut r, "speaker:2", b.person(m)).unwrap();
        assign(&mut r, "speaker:1", b.person(o)).unwrap();
        assign(&mut r, "speaker:3", b.person(o)).unwrap();
        let mut r = again(&r);
        assert_eq!(b.categories_of(&r.meta), [1, 2]);
        assert_eq!(b.people_of(&r.meta).len(), 2, "two voices of one person");
        assert_eq!(crate::speaker_name(&r.meta, Who::Speaker(1)), "Олена");
        set_categories(&mut r, Some(vec![2, 77])).unwrap();
        assert_eq!(b.categories_of(&again(&r).meta), [2]);
        set_categories(&mut r, Some(vec![])).unwrap();
        assert_eq!(b.categories_of(&again(&r).meta), Vec::<u32>::new(), "none by hand stays none");
        set_categories(&mut r, None).unwrap();
        assign(&mut r, "speaker:2", None).unwrap();
        let r = again(&r);
        assert_eq!(b.categories_of(&r.meta), [1]);
        assert_eq!(crate::speaker_name(&r.meta, Who::Speaker(2)), "Мовець 2");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn records_follow_a_person_renamed_and_keep_the_name_of_one_deleted() {
        let d = root("follow");
        let (mut r, other) = (record(&d), record(&d));
        let mut b = Book::default();
        let o = b.add_person("Олена").unwrap();
        assign(&mut r, "them", b.person(o)).unwrap();
        follow_person(&d, o, Some(ODD)).unwrap();
        assert_eq!(crate::speaker_name(&again(&r).meta, Who::Them), ODD);
        assert!(again(&other).meta.names.is_empty());
        follow_person(&d, o, None).unwrap();
        let m = again(&r).meta;
        assert!(m.people.is_empty() && m.names["them"] == ODD);
        set_categories(&mut r, Some(vec![1, 2])).unwrap();
        forget_category(&d, 1).unwrap();
        assert_eq!(again(&r).meta.categories, Some(vec![2]));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_typed_name_is_no_longer_that_person() {
        let d = root("typed");
        let mut r = record(&d);
        let mut b = Book::default();
        let o = b.add_person("Олена").unwrap();
        assign(&mut r, "speaker:1", b.person(o)).unwrap();
        crate::rename(&mut r, "speaker:1", "Хтось").unwrap();
        assert!(again(&r).meta.people.is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn people_stay_with_their_voices_in_the_text_of_another_pass() {
        let d = root("again");
        let mut r = record(&d);
        let mut b = Book::default();
        let (o, a) = (b.add_person("Олена").unwrap(), b.add_person("Андрій").unwrap());
        let line = |n, start, text: &str| Line { start, end: None, who: Who::Speaker(n), text: text.into() };
        std::fs::write(r.dir.join("record.md"), to_markdown("T", &[line(1, 1.0, "збірку вчора закінчили"), line(2, 9.0, "тексти візьму на себе")])).unwrap();
        assign(&mut r, "speaker:1", b.person(o)).unwrap();
        assign(&mut r, "speaker:2", b.person(a)).unwrap();
        let new = crate::New { markdown: to_markdown("T", &[line(2, 1.0, "збірку вчора закінчили"), line(1, 9.0, "тексти візьму на себе")]), meta: r.meta.clone() };
        crate::compare::keep(&r, &new).unwrap();
        crate::take(&mut r).unwrap();
        let m = again(&r).meta;
        assert_eq!((m.people["speaker:2"], m.people["speaker:1"]), (o, a));
        assert_eq!((m.names["speaker:2"].as_str(), m.names["speaker:1"].as_str()), ("Олена", "Андрій"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
