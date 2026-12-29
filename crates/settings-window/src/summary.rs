//! The summary of the open record, a tab beside its text. The program words it and gives it with `summary`, after
//! `record_page` and as the work goes on.

use std::rc::Rc;

use slint::{ComponentHandle, ModelRc, VecModel};
use texts::{tr, trf};

use crate::{Open, SettingsWindow, SummaryChangeRow, SummaryRow, update, with};

#[derive(Clone, Debug, PartialEq)]
pub enum SummaryState {
    /// the record has no finished text yet: no tab
    Hidden,
    None,
    /// no model that writes summaries is downloaded
    NoModel,
    Working { text: String, percent: Option<u8> },
    Failed(String),
    /// the server did not do it: its settings are offered too
    ServerFailed(String),
    /// `same`: just made again, and it says what the one before said
    Ready { outdated: bool, same: bool },
    /// made again: the user chooses between it and the one before (`SummaryView::changes`)
    Choose,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SummaryPart {
    About,
    Decisions,
    Tasks,
    Questions,
}

impl SummaryPart {
    fn of(place: i32) -> SummaryPart {
        match place {
            1 => SummaryPart::Decisions,
            2 => SummaryPart::Tasks,
            3 => SummaryPart::Questions,
            _ => SummaryPart::About,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SummaryPoint {
    pub part: SummaryPart,
    /// its place in its part
    pub at: usize,
    pub text: String,
    /// who and when, as shown under it
    pub note: String,
    /// a speaker's key, "" nobody
    pub who: String,
    pub due: String,
    pub time: String,
    /// its place in the record's lines
    pub line: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SummaryLine {
    Heading(String),
    Point(SummaryPoint),
}

/// A point of two summaries compared: its words and who and when, in each that has it.
#[derive(Clone, Debug, PartialEq)]
pub struct SummaryChange {
    /// of its part, when it is the first there
    pub heading: Option<String>,
    pub same: bool,
    pub old: Option<(String, String)>,
    pub new: Option<(String, String)>,
    /// the old one is picked until the user says otherwise
    pub keeps_old: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SummaryView {
    /// the record's
    pub key: String,
    pub state: SummaryState,
    pub lines: Vec<SummaryLine>,
    /// the lines are the kept summary: they can be corrected, copied, made again
    pub kept: bool,
    /// the server that made it; "": a model on this PC
    pub by: String,
    /// who may be given a task: (key, name)
    pub speakers: Vec<(String, String)>,
    pub changes: Vec<SummaryChange>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SummaryAction {
    /// make it, or make it again; `Some`: detailed or quick for this once, whatever the settings say
    Make(Option<bool>),
    Stop,
    /// `at` none: a new point; `was`: its words as shown; no words in `text`: deleted
    Edit { part: SummaryPart, at: Option<usize>, was: String, text: String, who: String, due: String },
    KeepOld,
    TakeNew,
    /// for each of `SummaryView::changes`, whether the old one stays
    TakePicked(Vec<bool>),
    Copy,
    /// to a file, in this one of `Form::record_formats`: answer as for `Hooks::record_save`
    Save(usize),
}

#[derive(Default)]
pub(crate) struct State {
    rows: Rc<VecModel<SummaryRow>>,
    key: String,
    speakers: Vec<(String, String)>,
    changes: Vec<SummaryChange>,
    picks: Vec<bool>,
}

/// Answers `Hooks::record_open` and `Hooks::summary`; that of another record than the open one is dropped.
pub fn summary(view: SummaryView) {
    with(|o| {
        if o.record.as_deref() != Some(view.key.as_str()) {
            return;
        }
        let (state, status, percent, outdated, repeated) = match &view.state {
            SummaryState::Hidden => (0, "", None, false, false),
            SummaryState::None => (1, "", None, false, false),
            SummaryState::NoModel => (2, "", None, false, false),
            SummaryState::Working { text, percent } => (3, text.as_str(), *percent, false, false),
            SummaryState::Failed(why) | SummaryState::ServerFailed(why) => (4, why.as_str(), None, false, false),
            SummaryState::Ready { outdated, same } => (5, "", None, *outdated && !*same, *same),
            SummaryState::Choose => (6, "", None, false, false),
        };
        let same = o.summary.key == view.key;
        // points that are there stay in place, so only the new ones come in
        update(&o.summary.rows, view.lines.iter().map(|l| row(l, &view.speakers)).collect(), same);
        o.summary.key.clone_from(&view.key);
        if !same || o.summary.changes != view.changes {
            o.summary.picks = view.changes.iter().map(|c| c.keeps_old).collect();
        }
        o.summary.speakers = view.speakers;
        o.summary.changes = view.changes;
        let g = o.ui.global::<crate::Summary>();
        g.set_rows(ModelRc::from(o.summary.rows.clone()));
        let names: Vec<slint::SharedString> = std::iter::once(tr("Нікому").into()).chain(o.summary.speakers.iter().map(|s| s.1.as_str().into())).collect();
        g.set_speakers(ModelRc::new(VecModel::from(names)));
        g.set_kept(view.kept);
        g.set_of_server(matches!(view.state, SummaryState::ServerFailed(_)));
        g.set_by(view.by.as_str().into());
        g.set_status(status.into());
        g.set_percent(percent.map_or(-1.0, f32::from));
        g.set_outdated(outdated);
        g.set_repeated(repeated);
        g.set_state(state);
        if !view.kept {
            g.set_editing(false);
        }
        show_changes(o);
    });
}

fn row(l: &SummaryLine, speakers: &[(String, String)]) -> SummaryRow {
    match l {
        SummaryLine::Heading(t) => SummaryRow { kind: 0, text: t.into(), line: -1, at: -1, ..Default::default() },
        SummaryLine::Point(p) => SummaryRow {
            kind: if p.part == SummaryPart::About { 1 } else { 2 },
            part: p.part as i32,
            at: p.at as i32,
            text: p.text.as_str().into(),
            note: p.note.as_str().into(),
            who: speakers.iter().position(|s| s.0 == p.who).map_or(0, |i| i as i32 + 1),
            due: p.due.as_str().into(),
            time: p.time.as_str().into(),
            line: p.line.map_or(-1, |n| n as i32),
        },
    }
}

fn show_changes(o: &Open) {
    let (s, g) = (&o.summary, o.ui.global::<crate::Summary>());
    let only = g.get_only_changes();
    let mut heading: Option<&String> = None;
    let mut rows = vec![];
    for (n, c) in s.changes.iter().enumerate() {
        heading = c.heading.as_ref().or(heading);
        if c.same && only {
            continue;
        }
        let words = |p: &Option<(String, String)>| p.clone().unwrap_or_default();
        let (old, new) = (words(&c.old), words(&c.new));
        rows.push(SummaryChangeRow {
            heading: heading.take().map(|h| h.as_str().into()).unwrap_or_default(),
            n: n as i32,
            same: c.same,
            old: old.0.into(),
            old_note: old.1.into(),
            new: new.0.into(),
            new_note: new.1.into(),
            keeps_old: s.picks.get(n).copied().unwrap_or_default(),
        });
    }
    g.set_changes(ModelRc::new(VecModel::from(rows)));
    let picks = || s.changes.iter().zip(&s.picks).filter(|(c, _)| !c.same).map(|(_, p)| *p);
    let (all, old) = (picks().count(), picks().filter(|p| *p).count());
    g.set_picked(trf("Нове: {} · старе: {}", &[&(all - old), &old]).into());
    g.set_mixed(old > 0 && old < all);
    g.set_all_old(all > 0 && old == all);
}

/// Another record opens: its summary comes after its page, nothing of the last one shows meanwhile.
pub(crate) fn leave(o: &Open) {
    o.summary.rows.set_vec(vec![]);
    let g = o.ui.global::<crate::Summary>();
    g.set_editing(false);
    g.set_only_changes(true);
    g.set_state(0);
}

pub(crate) fn connect(ui: &SettingsWindow) {
    fn ask(a: impl FnOnce(&Open) -> SummaryAction) {
        with(|o| {
            if let Some(key) = o.record.clone() {
                (o.hooks.summary)(key, a(o));
            }
        });
    }
    let g = ui.global::<crate::Summary>();
    g.on_make(|| ask(|_| SummaryAction::Make(None)));
    g.on_make_as(|detailed| ask(|_| SummaryAction::Make(Some(detailed))));
    g.on_stop(|| ask(|_| SummaryAction::Stop));
    g.on_copy(|| ask(|_| SummaryAction::Copy));
    g.on_save(|format| ask(|_| SummaryAction::Save(format.max(0) as usize)));
    g.on_keep(|part, at, was, text, who, due| {
        ask(|o| SummaryAction::Edit {
            part: SummaryPart::of(part),
            at: usize::try_from(at).ok(),
            was: was.into(),
            text: text.trim().into(),
            who: usize::try_from(who - 1).ok().and_then(|i| o.summary.speakers.get(i)).map(|s| s.0.clone()).unwrap_or_default(),
            due: due.trim().into(),
        });
    });
    g.on_pick(|n, old| {
        with(|o| {
            if let Some(p) = o.summary.picks.get_mut(n as usize) {
                *p = old;
            }
            show_changes(o);
        });
    });
    g.on_only_changes_toggled(|| {
        with(|o| show_changes(o));
    });
    g.on_choose(|new| ask(|_| if new { SummaryAction::TakeNew } else { SummaryAction::KeepOld }));
    g.on_choose_picked(|| ask(|o| SummaryAction::TakePicked(o.summary.picks.clone())));
}
