//! Where Movo keeps its data, in Система: the program gives the folder and how a move goes with `data_folder`; the
//! window asks with `DataAction` (a folder is chosen here, in the system's folder dialog).

use std::path::PathBuf;

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::{DataFolder, Open, SettingsWindow, with};

#[derive(Clone, Debug, Default, PartialEq)]
pub enum DataState {
    #[default]
    Idle,
    /// a move there is asked; true: OneDrive syncs it
    Ask { cloud: bool },
    /// Movo's data is in the chosen folder
    Found,
    Short,
    Inside,
    /// asked, waits until Movo is free
    Waiting,
    /// copying, percent done
    Moving(f32),
    /// why
    Failed(String),
    /// moved; true: the old folder could not be deleted yet
    Moved(bool),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DataView {
    pub path: String,
    pub custom: bool,
    pub state: DataState,
    pub to: String,
    pub records: usize,
    /// records, models, dictations, all
    pub sizes: [String; 4],
    pub free: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DataAction {
    Pick(PathBuf),
    /// back to the usual folder
    Back,
    /// move into the folder asked about
    Move,
    /// work with the data found there
    Use,
    /// stop the copy, or the move that waits
    Stop,
    Open,
    /// the window of the move is closed
    Seen,
}

/// The data folder and how a move goes.
pub fn data_folder(view: DataView) {
    with(|o| {
        o.data = view;
        show(o);
    });
}

fn show(o: &Open) {
    let (v, g) = (&o.data, o.ui.global::<DataFolder>());
    let state = match &v.state {
        DataState::Idle => 0,
        DataState::Ask { cloud: false } => 1,
        DataState::Ask { cloud: true } => 2,
        DataState::Found => 3,
        DataState::Short => 4,
        DataState::Inside => 5,
        DataState::Waiting => 6,
        DataState::Moving(_) => 7,
        DataState::Failed(_) => 8,
        DataState::Moved(_) => 9,
    };
    g.set_path(v.path.as_str().into());
    g.set_path_lines(lines(&v.path).into());
    g.set_custom(v.custom);
    g.set_to(v.to.as_str().into());
    g.set_records(v.records as i32);
    let sizes: Vec<SharedString> = v.sizes.iter().map(|s| s.as_str().into()).collect();
    g.set_sizes(ModelRc::new(VecModel::from(sizes)));
    g.set_free(v.free.as_str().into());
    g.set_percent(if let DataState::Moving(p) = v.state { p } else { 0.0 });
    g.set_why(if let DataState::Failed(w) = &v.state { w.as_str().into() } else { "".into() });
    g.set_left(matches!(v.state, DataState::Moved(true)));
    g.set_state(state);
}

pub(crate) fn connect(ui: &SettingsWindow) {
    fn ask(a: DataAction) {
        with(|o| (o.hooks.data)(a));
    }
    let g = ui.global::<DataFolder>();
    g.on_pick(|| {
        let Some(dir) = crate::open_folder(texts::tr("Папка для даних Movo")) else { return };
        ask(DataAction::Pick(dir));
    });
    g.on_back(|| ask(DataAction::Back));
    g.on_go(|| ask(DataAction::Move));
    g.on_use_there(|| ask(DataAction::Use));
    g.on_stop(|| ask(DataAction::Stop));
    g.on_open(|| ask(DataAction::Open));
    g.on_seen(|| ask(DataAction::Seen));
}

/// A path in lines a hint has room for, cut after a `\` where there is one.
fn lines(path: &str) -> String {
    const LINE: usize = 100;
    let mut out = String::new();
    let mut rest: Vec<char> = path.chars().collect();
    while rest.len() > LINE {
        let cut = rest[..LINE].iter().rposition(|c| *c == '\\').map_or(LINE, |i| i + 1);
        out.extend(rest.drain(..cut));
        out.push('\n');
    }
    out.extend(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_path_is_whole_in_its_hint() {
        assert_eq!(lines("D:\\Movo"), "D:\\Movo");
        let long = format!("D:\\{}\\{}", "Нова тека".repeat(9), "ї".repeat(150));
        let said = lines(&long);
        assert_eq!(said.replace('\n', ""), long);
        assert!(said.lines().all(|l| l.chars().count() <= 100) && said.lines().next().unwrap().ends_with('\\'), "{said}");
    }
}
