//! The user's people and categories between the settings window and their file beside the records.

use std::path::Path;

use records::{Book, Person};
use settings_window::{Contact, Contacts, PeopleAction};
use texts::tr;

use crate::records_ui::find;

pub fn contacts(book: &Book) -> Contacts {
    Contacts {
        categories: book.categories.iter().map(|c| (c.id, c.name.clone())).collect(),
        people: book.people.iter().map(|p| Contact { id: p.id, name: p.name.clone(), categories: p.categories.clone() }).collect(),
    }
}

/// Does what the window asked with the people, the categories and the records under `root`.
pub fn change(root: &Path, action: PeopleAction) -> Result<(), String> {
    let assign = |record: &str, speaker: &str, person: Option<&Person>| match find(root, record) {
        Some(mut r) => records::assign(&mut r, speaker, person),
        None => Ok(()),
    };
    match action {
        PeopleAction::Assign { record, speaker, person: None } => assign(&record, &speaker, None),
        PeopleAction::Assign { record, speaker, person: Some(id) } => match Book::load(root)?.person(id) {
            Some(p) => assign(&record, &speaker, Some(p)),
            None => Ok(()),
        },
        PeopleAction::Name { record, speaker, name } => {
            let person = Book::change(root, |b| b.add_person(&name).and_then(|id| b.person(id).cloned()))?;
            match person {
                Some(p) => assign(&record, &speaker, Some(&p)),
                None => Ok(()),
            }
        }
        PeopleAction::Categories { record, categories } => match find(root, &record) {
            Some(mut r) => records::set_categories(&mut r, categories),
            None => Ok(()),
        },
        PeopleAction::Add(name) => Book::change(root, |b| b.add_person(&name)).map(|_| ()),
        PeopleAction::Rename(id, name) => {
            let now = Book::change(root, |b| if b.rename_person(id, &name) { b.person(id).map(|p| p.name.clone()) } else { None })?;
            let now = now.ok_or_else(|| tr("Людина з таким ім'ям уже є").to_string())?;
            records::follow_person(root, id, Some(&now))
        }
        PeopleAction::Remove(id) => {
            Book::change(root, |b| b.remove_person(id))?;
            records::follow_person(root, id, None)
        }
        PeopleAction::Put(person, category, there) => Book::change(root, |b| b.put(person, category, there)),
        PeopleAction::AddCategory { name, person, record } => {
            let id = Book::change(root, |b| {
                let id = b.add_category(&name)?;
                if let Some(p) = person {
                    b.put(p, id, true);
                }
                Some(id)
            })?;
            match (id, record.and_then(|r| find(root, &r))) {
                (Some(id), Some(mut r)) => {
                    let mut own = Book::load(root)?.categories_of(&r.meta);
                    if !own.contains(&id) {
                        own.push(id);
                    }
                    records::set_categories(&mut r, Some(own))
                }
                _ => Ok(()),
            }
        }
        PeopleAction::RenameCategory(id, name) => {
            if Book::change(root, |b| b.rename_category(id, &name))? { Ok(()) } else { Err(tr("Категорія з такою назвою вже є").into()) }
        }
        PeopleAction::RemoveCategory(id) => {
            Book::change(root, |b| b.remove_category(id))?;
            records::forget_category(root, id)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::records_ui::key;

    const ODD: &str = r#"О’Ніл "Ко" C:\Нова\тека <b a="1">"#;

    #[test]
    fn what_the_window_asks_is_kept_and_seen_in_the_records() {
        let root = std::env::temp_dir().join(format!("movo-people-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut made = records::create(&root, std::time::SystemTime::now()).unwrap();
        made.update_meta(|m| m.state = records::State::Done).unwrap();
        let (record, speaker) = (key(&made), "speaker:1".to_string());
        let meta = || find(&root, &record).unwrap().meta;
        let book = || Book::load(&root).unwrap();
        let ask = |a| change(&root, a).unwrap();
        ask(PeopleAction::Name { record: record.clone(), speaker: speaker.clone(), name: ODD.into() });
        let id = book().people[0].id;
        assert_eq!((meta().names[&speaker].as_str(), meta().people[&speaker]), (ODD, id));
        ask(PeopleAction::Put(id, 1, true));
        assert_eq!(contacts(&book()).people, [Contact { id, name: ODD.into(), categories: vec![1] }]);
        assert_eq!(book().categories_of(&meta()), [1]);
        // a new category for the record joins the ones it has
        ask(PeopleAction::AddCategory { name: ODD.into(), person: None, record: Some(record.clone()) });
        let new = book().categories[2].id;
        assert_eq!(meta().categories, Some(vec![1, new]));
        ask(PeopleAction::RemoveCategory(1));
        assert_eq!((meta().categories, book().people[0].categories.clone()), (Some(vec![new]), vec![]));
        ask(PeopleAction::Categories { record: record.clone(), categories: None });
        assert_eq!(meta().categories, None);
        ask(PeopleAction::AddCategory { name: "Клуб".into(), person: Some(id), record: None });
        assert_eq!(book().categories_of(&meta()).len(), 1);
        ask(PeopleAction::Rename(id, " Олена ".into()));
        assert_eq!(meta().names[&speaker], "Олена");
        ask(PeopleAction::Add("Мама".into()));
        let mother = book().people.iter().find(|p| p.name == "Мама").unwrap().id;
        assert!(change(&root, PeopleAction::Rename(mother, "олена".into())).is_err(), "two people of one name");
        assert!(change(&root, PeopleAction::RenameCategory(new, "дім".into())).is_err());
        ask(PeopleAction::Assign { record: record.clone(), speaker: speaker.clone(), person: Some(mother) });
        assert_eq!((meta().names[&speaker].as_str(), meta().people[&speaker]), ("Мама", mother));
        ask(PeopleAction::Remove(mother));
        assert_eq!((meta().names[&speaker].as_str(), meta().people.is_empty()), ("Мама", true));
        ask(PeopleAction::Assign { record: record.clone(), speaker: speaker.clone(), person: None });
        assert!(meta().names.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
