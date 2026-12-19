//! People and categories in the window: the filters over the records, who a speaker is, a record's categories and the
//! section «Люди». The program keeps them and gives them with `people`; the window asks for a change with
//! `PeopleAction`.

use std::collections::BTreeSet;

use slint::{ComponentHandle, Model, ModelRc, VecModel};
use texts::{fold, tr};

use crate::{Open, People, PersonRecord, PersonRow, SettingsWindow, Tag, show_rows, with};

/// Someone the user knows; `categories`: the ids of theirs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contact {
    pub id: u32,
    pub name: String,
    pub categories: Vec<u32>,
}

/// All the categories (id, name) and people, in the order shown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contacts {
    pub categories: Vec<(u32, String)>,
    pub people: Vec<Contact>,
}

/// What the user changes; answer each with `people`, `records` and `record_page`.
#[derive(Clone, Debug, PartialEq)]
pub enum PeopleAction {
    /// a speaker of a record is this person (None: the usual name back)
    Assign { record: String, speaker: String, person: Option<u32> },
    /// … is the person of this name, a new one when there is none
    Name { record: String, speaker: String, name: String },
    /// a record's own categories (None: those of its people)
    Categories { record: String, categories: Option<Vec<u32>> },
    Add(String),
    Rename(u32, String),
    Remove(u32),
    /// (person, category, whether they are in it)
    Put(u32, u32, bool),
    /// for the person or the record too, when there is one
    AddCategory { name: String, person: Option<u32>, record: Option<String> },
    RenameCategory(u32, String),
    RemoveCategory(u32),
}

/// What the window keeps for them.
#[derive(Default)]
pub(crate) struct State {
    book: Contacts,
    /// the records shown: of any of these categories (0: with none) and with any of these people; empty: all
    by_category: BTreeSet<u32>,
    by_person: BTreeSet<u32>,
    look: String,
    filter_look: String,
    picks: Vec<Pick>,
    /// the open record's
    categories: Vec<u32>,
    own: bool,
    /// a person just asked for: opened once the program gives them; true: their name is to be typed
    awaited: Option<bool>,
}

#[derive(Clone, Debug, PartialEq)]
enum Pick {
    Person(u32),
    Add(String),
    Clear,
}

impl Contacts {
    fn person(&self, id: u32) -> Option<&Contact> {
        self.people.iter().find(|p| p.id == id)
    }

    fn category(&self, id: u32) -> Option<&str> {
        self.categories.iter().find(|c| c.0 == id).map(|c| c.1.as_str())
    }

    /// Those whose name or categories have every word of `query`.
    fn find(&self, query: &str) -> Vec<&Contact> {
        let query = fold(query);
        let words: Vec<&str> = query.split_whitespace().collect();
        let has = |p: &Contact| {
            let names: Vec<String> = std::iter::once(p.name.as_str()).chain(p.categories.iter().filter_map(|c| self.category(*c))).map(fold).collect();
            words.iter().all(|w| names.iter().any(|n| n.contains(w)))
        };
        self.people.iter().filter(|p| has(p)).collect()
    }

    /// `name` as a new person's: none when it is blank or somebody has it.
    fn new_name(&self, name: &str) -> Option<String> {
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        (!name.is_empty() && !self.people.iter().any(|p| fold(&p.name) == fold(&name))).then_some(name)
    }

    /// Who the speaker may be: the people found, then the name typed as a new person, then no name. `person` is who they
    /// are now, `named` the name they have without being anybody's.
    fn picks(&self, query: &str, person: u32, named: Option<&str>) -> Vec<Pick> {
        let mut out: Vec<Pick> = self.find(query).into_iter().map(|p| Pick::Person(p.id)).collect();
        out.extend(self.new_name(if query.trim().is_empty() { named.unwrap_or_default() } else { query }).map(Pick::Add));
        if query.trim().is_empty() && (person != 0 || named.is_some()) {
            out.push(Pick::Clear);
        }
        out
    }
}

/// Whether a record is shown by the filters.
fn passes(by_category: &BTreeSet<u32>, by_person: &BTreeSet<u32>, categories: &[u32], people: &[u32]) -> bool {
    let category = by_category.is_empty() || categories.iter().any(|c| by_category.contains(c)) || (categories.is_empty() && by_category.contains(&0));
    category && (by_person.is_empty() || people.iter().any(|p| by_person.contains(p)))
}

impl State {
    pub(crate) fn contacts(&self) -> &Contacts {
        &self.book
    }

    pub(crate) fn shows(&self, r: &crate::Row) -> bool {
        passes(&self.by_category, &self.by_person, &r.categories, &r.people)
    }

    pub(crate) fn tags(&self, ids: &[u32]) -> ModelRc<Tag> {
        tags(self.book.categories.iter().filter(|c| ids.contains(&c.0)).map(|c| (c, true)))
    }

    /// Every category, those of `ids` ticked.
    fn checks(&self, ids: &[u32]) -> ModelRc<Tag> {
        tags(self.book.categories.iter().map(|c| (c, ids.contains(&c.0))))
    }

    fn row(&self, p: &Contact, on: bool) -> PersonRow {
        PersonRow { kind: 0, id: p.id as i32, name: p.name.as_str().into(), on, tags: self.tags(&p.categories) }
    }

    /// The names of a record's people in its row of the list.
    pub(crate) fn names(&self, r: &crate::Row) -> String {
        r.people.iter().filter_map(|p| self.book.person(*p)).map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ")
    }
}

fn tags<'a>(list: impl Iterator<Item = (&'a (u32, String), bool)>) -> ModelRc<Tag> {
    model(list.map(|((id, name), on)| Tag { id: *id as i32, name: name.as_str().into(), on }).collect())
}

fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

/// The people and categories as they are now.
pub fn people(book: Contacts) {
    with(|o| {
        let s = &mut o.people;
        let known: BTreeSet<u32> = s.book.people.iter().map(|p| p.id).collect();
        let new = book.people.iter().find(|p| !known.contains(&p.id)).map(|p| p.id);
        s.by_category.retain(|c| *c == 0 || book.category(*c).is_some());
        s.by_person.retain(|p| book.person(*p).is_some());
        s.book = book;
        let g = o.ui.global::<People>();
        if s.book.person(g.get_open() as u32).is_none() {
            g.set_open(0);
        }
        if let (Some(id), Some(name_it)) = (new, s.awaited) {
            s.awaited = None;
            g.set_open(id as i32);
            g.set_confirm_person(0);
            if name_it {
                g.set_editing("person".into());
            }
        }
        show(o);
        show_rows(o);
        crate::agents::show(o);
    });
}

/// Everything of them in the window, from what it keeps.
fn show(o: &Open) {
    let (s, g) = (&o.people, o.ui.global::<People>());
    g.set_categories(s.checks(&[]));
    show_list(o);
    g.set_total(s.book.people.len() as i32);
    if let Some(p) = s.book.person(g.get_open() as u32) {
        g.set_person(PersonRow { tags: s.checks(&p.categories), ..s.row(p, true) });
    }
    show_records_of(o);
    show_filters(o);
    show_record(o);
}

fn show_list(o: &Open) {
    let (s, g) = (&o.people, o.ui.global::<People>());
    g.set_list(model(s.book.find(&s.look).into_iter().map(|p| s.row(p, false)).collect()));
    g.set_list_new(s.book.new_name(&s.look).unwrap_or_default().into());
}

/// The records of the person open in «Люди».
pub(crate) fn show_records_of(o: &Open) {
    let g = o.ui.global::<People>();
    let open = g.get_open() as u32;
    let rows = o.rows.iter().filter(|r| open != 0 && r.people.contains(&open));
    g.set_person_records(model(
        rows.map(|r| {
            let when = if r.meta.is_empty() { r.when.clone() } else { format!("{} · {}", r.when, r.meta) };
            PersonRecord { key: r.key.as_str().into(), title: r.title.as_str().into(), when: when.into() }
        })
        .collect(),
    ));
}

fn show_filters(o: &Open) {
    let (s, g) = (&o.people, o.ui.global::<People>());
    g.set_filter_categories(s.checks(&s.by_category.iter().copied().collect::<Vec<_>>()));
    g.set_filter_none(s.by_category.contains(&0));
    g.set_filter_people(model(s.book.find(&s.filter_look).into_iter().map(|p| s.row(p, s.by_person.contains(&p.id))).collect()));
    g.set_categories_chosen(s.by_category.len() as i32);
    g.set_people_chosen(s.by_person.len() as i32);
    let said = |chosen: &BTreeSet<u32>, all: &str, many: &str, name: &dyn Fn(u32) -> String| match chosen.len() {
        0 => all.to_string(),
        1 => chosen.iter().map(|id| name(*id)).collect(),
        n => many.replace("{}", &n.to_string()),
    };
    let category = |id: u32| if id == 0 { tr("Без категорії").to_string() } else { s.book.category(id).unwrap_or_default().to_string() };
    g.set_categories_text(said(&s.by_category, tr("Усі категорії"), tr("Категорії: {}"), &category).into());
    let person = |id: u32| s.book.person(id).map(|p| p.name.clone()).unwrap_or_default();
    g.set_people_text(said(&s.by_person, tr("Усі люди"), tr("Люди: {}"), &person).into());
}

/// The open record's categories.
fn show_record(o: &Open) {
    let (s, g) = (&o.people, o.ui.global::<People>());
    g.set_record_categories(s.tags(&s.categories));
    g.set_record_checks(s.checks(&s.categories));
    g.set_record_own(s.own);
}

pub(crate) fn record(o: &mut Open, categories: &[u32], own: bool) {
    o.people.categories = categories.to_vec();
    o.people.own = own;
    show_record(o);
}

/// The window's texts are in another language now.
pub(crate) fn language_changed(o: &Open) {
    show_filters(o);
}

fn filtered(o: &Open) {
    show_filters(o);
    show_rows(o);
}

fn toggle(set: &mut BTreeSet<u32>, id: u32) {
    if !set.remove(&id) {
        set.insert(id);
    }
}

fn ask(o: &Open, action: PeopleAction) {
    (o.hooks.people)(action);
}

/// Who a speaker is now: (their person or 0, the name they have without being anybody's).
fn speaker(o: &Open, key: &str) -> (u32, Option<String>) {
    let s = o.speakers.iter().find(|s| s.key == key).unwrap_or_default();
    (s.person as u32, (s.person == 0 && s.named).then(|| s.name.to_string()))
}

pub(crate) fn connect(ui: &SettingsWindow) {
    let g = ui.global::<People>();
    g.on_look(|t| {
        with(|o| {
            o.people.look = t.into();
            show_list(o);
        });
    });
    g.on_show(|id| {
        with(|o| {
            let g = o.ui.global::<People>();
            g.set_open(id);
            g.set_confirm_person(0);
            show(o);
        });
    });
    g.on_add(|name| {
        with(|o| {
            let blank = name.trim().is_empty();
            o.people.look.clear();
            // a name of its own: the one typed next replaces it
            let usual = tr("Нова людина");
            let free = (1..).map(|n| if n == 1 { usual.to_string() } else { format!("{usual} {n}") }).find(|n| o.people.book.new_name(n).is_some());
            o.people.awaited = Some(blank);
            show_list(o);
            ask(o, PeopleAction::Add(if blank { free.unwrap_or_default() } else { name.into() }));
        });
    });
    g.on_rename(|id, name| {
        with(|o| {
            let name = name.trim().to_string();
            if !name.is_empty() && o.people.book.person(id as u32).is_some_and(|p| p.name != name) {
                ask(o, PeopleAction::Rename(id as u32, name));
            }
        });
    });
    g.on_remove(|id| {
        with(|o| {
            o.ui.global::<People>().set_confirm_person(0);
            ask(o, PeopleAction::Remove(id as u32));
        });
    });
    g.on_put(|person, category, there| {
        with(|o| ask(o, PeopleAction::Put(person as u32, category as u32, there)));
    });
    g.on_add_category(|person, name| {
        with(|o| {
            if !name.trim().is_empty() {
                ask(o, PeopleAction::AddCategory { name: name.trim().into(), person: (person != 0).then_some(person as u32), record: None });
            }
        });
    });
    g.on_rename_category(|id, name| {
        with(|o| {
            let name = name.trim().to_string();
            if !name.is_empty() && o.people.book.category(id as u32).is_some_and(|n| n != name) {
                ask(o, PeopleAction::RenameCategory(id as u32, name));
            }
        });
    });
    g.on_remove_category(|id| {
        with(|o| {
            o.ui.global::<People>().set_confirm_category(0);
            ask(o, PeopleAction::RemoveCategory(id as u32));
        });
    });
    g.on_filter_look(|t| {
        with(|o| {
            o.people.filter_look = t.into();
            show_filters(o);
        });
    });
    g.on_filter_category(|id| {
        with(|o| {
            toggle(&mut o.people.by_category, id as u32);
            filtered(o);
        });
    });
    g.on_filter_person(|id| {
        with(|o| {
            toggle(&mut o.people.by_person, id as u32);
            filtered(o);
        });
    });
    g.on_clear_categories(|| {
        with(|o| {
            o.people.by_category.clear();
            filtered(o);
        });
    });
    g.on_clear_people(|| {
        with(|o| {
            o.people.by_person.clear();
            filtered(o);
        });
    });
    g.on_pick_look(|key, query| {
        with(|o| {
            let (person, named) = speaker(o, &key);
            o.people.picks = o.people.book.picks(&query, person, named.as_deref());
            let rows = o.people.picks.iter().map(|p| match p {
                Pick::Person(id) => o.people.book.person(*id).map(|p| o.people.row(p, *id == person)).unwrap_or_default(),
                Pick::Add(name) => PersonRow { kind: 1, name: name.as_str().into(), ..Default::default() },
                Pick::Clear => PersonRow { kind: 2, ..Default::default() },
            });
            let rows = model(rows.collect());
            let g = o.ui.global::<People>();
            // nothing typed: Enter changes nothing
            g.set_pick_at(if query.trim().is_empty() { -1 } else { 0 });
            g.set_picks(rows);
        });
    });
    g.on_pick(|key, i| {
        with(|o| {
            let (Some(record), Some(pick)) = (o.record.clone(), o.people.picks.get(i.max(0) as usize).cloned()) else { return };
            let speaker = key.to_string();
            let (name, action) = match pick {
                Pick::Person(id) => (o.people.book.person(id).map(|p| p.name.clone()), PeopleAction::Assign { record, speaker, person: Some(id) }),
                Pick::Add(name) => (Some(name.clone()), PeopleAction::Name { record, speaker, name }),
                Pick::Clear => (None, PeopleAction::Assign { record, speaker, person: None }),
            };
            if let Some(n) = name {
                crate::name_speaker(o, &key, &n);
            }
            ask(o, action);
        });
    });
    g.on_record_put(|id| {
        with(|o| {
            let Some(record) = o.record.clone() else { return };
            let mut set: BTreeSet<u32> = o.people.categories.iter().copied().collect();
            toggle(&mut set, id as u32);
            ask(o, PeopleAction::Categories { record, categories: Some(set.into_iter().collect()) });
        });
    });
    g.on_record_as_people(|| {
        with(|o| {
            let Some(record) = o.record.clone() else { return };
            ask(o, PeopleAction::Categories { record, categories: None });
        });
    });
    g.on_record_add_category(|name| {
        with(|o| {
            if !name.trim().is_empty() {
                ask(o, PeopleAction::AddCategory { name: name.trim().into(), person: None, record: o.record.clone() });
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> Contacts {
        let person = |id, name: &str, categories: &[u32]| Contact { id, name: name.into(), categories: categories.into() };
        Contacts {
            categories: vec![(1, "Робота".into()), (2, "Дім".into())],
            people: vec![person(3, "Мама", &[2]), person(4, "О’Ніл \"Ко\" C:\\Нова", &[1]), person(5, "Олена Роботяга", &[1, 2]), person(6, "Хтось", &[])],
        }
    }

    fn found(query: &str) -> Vec<u32> {
        book().find(query).iter().map(|p| p.id).collect()
    }

    #[test]
    fn people_are_found_by_name_and_by_category() {
        assert_eq!(found(""), [3, 4, 5, 6]);
        assert_eq!(found("РОБОТ"), [4, 5]);
        assert_eq!(found("дім"), [3, 5]);
        assert_eq!(found("олена дім"), [5], "every word, in the name or in a category");
        assert_eq!(found("о'ніл робота"), [4]);
        assert_eq!(found("c:\\нова"), [4]);
        assert_eq!(found("олена хтось"), Vec::<u32>::new());
    }

    #[test]
    fn who_a_speaker_may_be() {
        let b = book();
        let add = |n: &str| Pick::Add(n.into());
        assert_eq!(b.picks("мам", 0, None), [Pick::Person(3), add("мам")]);
        assert_eq!(b.picks(" МАМА ", 0, None), [Pick::Person(3)], "nobody is added twice");
        assert_eq!(b.picks(" Новий   друг ", 0, None), [add("Новий друг")]);
        let all = [3, 4, 5, 6].map(Pick::Person);
        assert_eq!(b.picks("", 0, None), all);
        assert_eq!(b.picks("", 3, None), [&all[..], &[Pick::Clear]].concat());
        assert_eq!(b.picks("", 0, Some("Петро")), [&all[..], &[add("Петро"), Pick::Clear]].concat(), "a name given before can become a person");
        assert_eq!(b.picks("", 0, Some("мама")), [&all[..], &[Pick::Clear]].concat());
    }

    #[test]
    fn records_by_any_of_the_categories_and_any_of_the_people() {
        let shown = |c: &[u32], p: &[u32], of: &[u32], with: &[u32]| passes(&c.iter().copied().collect(), &p.iter().copied().collect(), of, with);
        // no filter; one; several; records with no category; both kinds at once
        assert!(shown(&[], &[], &[], &[]) && shown(&[], &[], &[1], &[3]));
        assert!(shown(&[1], &[], &[1, 2], &[]) && !shown(&[1], &[], &[2], &[]) && !shown(&[1], &[], &[], &[]));
        assert!(shown(&[1, 2], &[], &[2], &[]) && shown(&[0, 2], &[], &[], &[]) && shown(&[0, 2], &[], &[2], &[]) && !shown(&[0, 2], &[], &[1], &[]));
        assert!(shown(&[], &[3, 4], &[], &[4, 5]) && !shown(&[], &[3, 4], &[], &[5]) && !shown(&[], &[3], &[], &[]));
        assert!(shown(&[1], &[3], &[1], &[3]) && !shown(&[1], &[3], &[1], &[4]) && !shown(&[1], &[3], &[2], &[3]));
    }
}
