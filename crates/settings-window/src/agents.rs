//! The section «Агенти»: which records agents may open. The program keeps the rules and gives them with `agents`; the
//! window asks for a change with `AgentsAction`.

use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::{AgentRecord, AgentRule, Agents, Open, SettingsWindow, with};

/// What agents may do with a record.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Allowed {
    #[default]
    Nothing,
    Read,
    /// read it, name it and those who speak in it
    Name,
}

/// The rules, by the ids of `Contacts`, and what they open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AgentsView {
    pub on: bool,
    pub categories: Vec<(u32, Allowed)>,
    pub people: Vec<(u32, Allowed)>,
    /// the most a category's records are opened to; none: no limit
    pub limits: Vec<(u32, Allowed)>,
    /// the keys of the records open now
    pub open: Vec<(String, Allowed)>,
    /// movo-cli is there to be connected
    pub can_connect: bool,
}

/// What the user changes; answer each but the copying with `agents`.
#[derive(Clone, Debug, PartialEq)]
pub enum AgentsAction {
    On(bool),
    Category(u32, Allowed),
    Person(u32, Allowed),
    /// None: no limit
    Limit(u32, Option<Allowed>),
    /// the words that tell an agent of movo-cli: answer with `agents_copied`
    CopyPrompt,
    /// the command that connects Claude Code: answer with `agents_copied`
    CopyCommand,
    /// the settings for another agent: answer with `agents_copied`
    CopySettings,
}

/// The place in «Немає», «Читати», «Читати й називати».
fn place(a: Allowed) -> i32 {
    match a {
        Allowed::Nothing => 0,
        Allowed::Read => 1,
        Allowed::Name => 2,
    }
}

fn allowed(place: i32) -> Allowed {
    match place {
        1 => Allowed::Read,
        2 => Allowed::Name,
        _ => Allowed::Nothing,
    }
}

/// The place in «Без обмежень», «Лише читати», «Закрито».
fn limit_place(a: Option<Allowed>) -> i32 {
    match a {
        None | Some(Allowed::Name) => 0,
        Some(Allowed::Read) => 1,
        Some(Allowed::Nothing) => 2,
    }
}

fn limit(place: i32) -> Option<Allowed> {
    match place {
        0 => None,
        1 => Some(Allowed::Read),
        _ => Some(Allowed::Nothing),
    }
}

/// The rules as they are now (after `people` and `records`, whose names it shows).
pub fn agents(view: AgentsView) {
    with(|o| {
        o.agents = view;
        show(o);
    });
}

/// The asked text is on the clipboard (1: the command, 2: the settings, 3: the words for an agent); the button says so for a moment.
pub fn agents_copied(what: i32) {
    with(|o| o.ui.global::<Agents>().set_copied(what));
    slint::Timer::single_shot(std::time::Duration::from_secs(2), move || {
        with(|o| {
            let g = o.ui.global::<Agents>();
            if g.get_copied() == what {
                g.set_copied(0);
            }
        });
    });
}

/// The same rows changed in place: a row made anew would begin its choice again, not go to it.
fn kept(there: ModelRc<AgentRule>, rows: Vec<AgentRule>) -> ModelRc<AgentRule> {
    if there.row_count() != rows.len() || there.iter().zip(&rows).any(|(a, b)| a.id != b.id) {
        return ModelRc::new(VecModel::from(rows));
    }
    for (i, r) in rows.into_iter().enumerate() {
        if there.row_data(i).as_ref() != Some(&r) {
            there.set_row_data(i, r);
        }
    }
    there
}

pub(crate) fn show(o: &Open) {
    let (v, g) = (&o.agents, o.ui.global::<Agents>());
    let book = o.people.contacts();
    let of = |rules: &[(u32, Allowed)], id: u32| rules.iter().find(|r| r.0 == id).map(|r| r.1);
    let row = |id: u32, name: &str, level: i32| AgentRule { id: id as i32, name: name.into(), level };
    g.set_on(v.on);
    g.set_categories(kept(g.get_categories(), book.categories.iter().map(|(id, n)| row(*id, n, place(of(&v.categories, *id).unwrap_or_default()))).collect()));
    g.set_people(kept(g.get_people(), book.people.iter().map(|p| row(p.id, &p.name, place(of(&v.people, p.id).unwrap_or_default()))).collect()));
    g.set_limits(kept(g.get_limits(), book.categories.iter().map(|(id, n)| row(*id, n, limit_place(of(&v.limits, *id)))).collect()));
    let records = o.rows.iter().filter_map(|r| {
        let level = v.open.iter().find(|x| x.0 == r.key)?.1;
        Some(AgentRecord { key: r.key.as_str().into(), title: r.title.as_str().into(), when: r.when.as_str().into(), level: place(level) })
    });
    g.set_records(ModelRc::new(VecModel::from(records.collect::<Vec<_>>())));
    g.set_total(o.rows.len() as i32);
    g.set_can_connect(v.can_connect);
}

pub(crate) fn connect(ui: &SettingsWindow) {
    fn ask(action: AgentsAction) {
        with(|o| (o.hooks.agents)(action));
    }
    let g = ui.global::<Agents>();
    g.on_switch(|on| ask(AgentsAction::On(on)));
    g.on_category(|id, p| ask(AgentsAction::Category(id as u32, allowed(p))));
    g.on_person(|id, p| ask(AgentsAction::Person(id as u32, allowed(p))));
    g.on_limit(|id, p| ask(AgentsAction::Limit(id as u32, limit(p))));
    g.on_copy(|what| {
        ask(match what {
            1 => AgentsAction::CopyCommand,
            2 => AgentsAction::CopySettings,
            _ => AgentsAction::CopyPrompt,
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_choice_is_its_place() {
        for p in 0..3 {
            assert_eq!(place(allowed(p)), p);
            assert_eq!(limit_place(limit(p)), p);
        }
        assert_eq!(allowed(7), Allowed::Nothing);
        assert_eq!(limit(7), Some(Allowed::Nothing));
    }
}
