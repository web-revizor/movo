//! The section «Заміни»: words the recognizer gets wrong and how to write them. The program keeps the list and gives it
//! with `replacements` when the window opens; from then on the window's rows are the list, and the program gets the
//! whole of it after each change.

use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Model, ModelRc, SharedString, StyledText, VecModel};
use texts::fold;
use texts::swap::{self, Replacements, Swap};

use crate::compare::plain;
use crate::{Open, SettingsWindow, SwapRow, with};

/// Typing is kept once it pauses.
const PAUSE: Duration = Duration::from_millis(400);

#[derive(Default)]
pub(crate) struct State {
    rows: Rc<VecModel<SwapRow>>,
    typed: slint::Timer,
}

/// The user's list as it is now, or why its file cannot be read (nothing can be changed then).
pub fn replacements(r: Result<Replacements, String>) {
    with(|o| {
        let g = o.ui.global::<crate::Swaps>();
        g.set_broken(r.as_ref().err().map(SharedString::from).unwrap_or_default());
        let r = r.unwrap_or_default();
        g.set_dictation(r.dictation);
        g.set_records(r.records);
        o.swaps.rows.set_vec(r.list.iter().map(|s| row(s.heard.iter().map(|h| h.as_str().into()).collect(), &s.write, 0)).collect::<Vec<_>>());
        g.set_rows(ModelRc::from(o.swaps.rows.clone()));
        show_try(o);
    });
}

fn row(heard: Vec<SharedString>, write: &str, fresh: i32) -> SwapRow {
    SwapRow { heard: ModelRc::new(VecModel::from(heard)), write: write.into(), fresh }
}

/// The rows with something in them.
fn now(o: &Open) -> Replacements {
    let g = o.ui.global::<crate::Swaps>();
    let list = o.swaps.rows.iter().map(|r| Swap { heard: r.heard.iter().map(Into::into).collect(), write: r.write.trim().into() });
    Replacements { dictation: g.get_dictation(), records: g.get_records(), list: list.filter(|s| !s.heard.is_empty() || !s.write.is_empty()).collect() }
}

fn keep(o: &Open) {
    o.swaps.typed.stop();
    show_try(o);
    (o.hooks.replacements)(now(o));
}

/// What was typed a moment ago is kept before the window goes.
pub(crate) fn flush(o: &Open) {
    if o.swaps.typed.running() {
        keep(o);
    }
}

fn show_try(o: &Open) {
    let g = o.ui.global::<crate::Swaps>();
    let parts = swap::Swaps::new(&now(o).list).parts(g.get_try_text().trim());
    let md: String = parts.iter().map(|(put, t)| if *put { format!("<u>{}</u>", plain(t)) } else { plain(t) }).collect();
    g.set_try_result(StyledText::from_markdown(&md).unwrap_or_else(|_| StyledText::from_plain_text(&parts.iter().map(|p| p.1.as_str()).collect::<String>())));
}

/// A variant as it is kept: small letters, single spaces.
fn tidy(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Puts `heard` (several with commas between) into row `at` and takes it out of the others: one variant is written in
/// one way only.
fn hear(rows: &VecModel<SwapRow>, at: usize, heard: &str) -> bool {
    let new: Vec<String> = heard.split(',').map(tidy).filter(|h| !h.is_empty()).collect();
    if new.is_empty() || at >= rows.row_count() {
        return false;
    }
    for i in 0..rows.row_count() {
        let Some(r) = rows.row_data(i) else { continue };
        let had: Vec<SharedString> = r.heard.iter().collect();
        let mut has = had.clone();
        if i == at {
            for n in &new {
                if has.iter().all(|h| fold(h) != fold(n)) {
                    has.push(n.as_str().into());
                }
            }
        } else {
            has.retain(|h| new.iter().all(|n| fold(h) != fold(n)));
        }
        if has != had {
            rows.set_row_data(i, SwapRow { heard: ModelRc::new(VecModel::from(has)), ..r });
        }
    }
    true
}

/// `heard` is written as `write` from now on: in the row of that word, or in a new one at the top.
fn always(rows: &VecModel<SwapRow>, heard: &str, write: &str) {
    let at = rows.iter().position(|r| fold(r.write.trim()) == fold(write)).unwrap_or_else(|| {
        rows.insert(0, row(vec![], write, 1));
        0
    });
    hear(rows, at, heard);
}

pub(crate) fn connect(ui: &SettingsWindow) {
    let g = ui.global::<crate::Swaps>();
    g.on_switched(|| {
        with(|o| keep(o));
    });
    g.on_add(|| {
        with(|o| o.swaps.rows.insert(0, row(vec![], "", 2)));
    });
    g.on_remove(|i| {
        with(|o| {
            if (i as usize) < o.swaps.rows.row_count() {
                o.swaps.rows.remove(i as usize);
                keep(o);
            }
        });
    });
    g.on_write(|i, t| {
        with(|o| {
            if let Some(r) = o.swaps.rows.row_data(i as usize) {
                o.swaps.rows.set_row_data(i as usize, SwapRow { write: t, ..r });
                show_try(o);
                o.swaps.typed.start(slint::TimerMode::SingleShot, PAUSE, || {
                    with(|o| keep(o));
                });
            }
        });
    });
    g.on_hear(|i, t| {
        with(|o| {
            if hear(&o.swaps.rows, i as usize, &t) {
                keep(o);
            }
        });
    });
    g.on_unhear(|i, j| {
        with(|o| {
            if let Some(r) = o.swaps.rows.row_data(i as usize) {
                let has: Vec<SharedString> = r.heard.iter().enumerate().filter(|(k, _)| *k != j as usize).map(|(_, h)| h).collect();
                o.swaps.rows.set_row_data(i as usize, SwapRow { heard: ModelRc::new(VecModel::from(has)), ..r });
                keep(o);
            }
        });
    });
    g.on_try(|_| {
        with(|o| show_try(o));
    });
    // asked while the window is drawn: these read their arguments only
    g.on_linked(|text| {
        let md: String = swap::words(&text).iter().enumerate().map(|(n, (word, t))| if *word { format!("[{}]({n})", plain(t)) } else { plain(t) }).collect();
        StyledText::from_markdown(&md).unwrap_or_else(|_| StyledText::from_plain_text(&text))
    });
    g.on_word(|text, n| n.parse().ok().and_then(|n: usize| swap::words(&text).into_iter().nth(n)).map(|w| w.1.into()).unwrap_or_default());
    g.on_always(|heard, write| {
        with(|o| {
            let write = write.trim();
            if !write.is_empty() {
                always(&o.swaps.rows, &heard, write);
                o.ui.global::<crate::Swaps>().set_try_text(heard);
                keep(o);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(rows: &VecModel<SwapRow>) -> Vec<(Vec<String>, String)> {
        rows.iter().map(|r| (r.heard.iter().map(Into::into).collect(), r.write.into())).collect()
    }

    fn is(heard: &[&str], write: &str) -> (Vec<String>, String) {
        (heard.iter().map(|s| s.to_string()).collect(), write.into())
    }

    #[test]
    fn a_variant_is_in_one_row_only() {
        let rows = VecModel::from(vec![row(vec!["верцель".into()], "Vercel", 0), row(vec![], "версія", 0)]);
        assert!(hear(&rows, 0, " Версель,  ВЕРЦЕЛЬ , пул   реквест"));
        assert_eq!(view(&rows), [is(&["верцель", "версель", "пул реквест"], "Vercel"), is(&[], "версія")]);
        assert!(hear(&rows, 1, "версель"));
        assert_eq!(view(&rows), [is(&["верцель", "пул реквест"], "Vercel"), is(&["версель"], "версія")]);
        assert!(!hear(&rows, 0, " , ") && !hear(&rows, 7, "щось"));
    }

    #[test]
    fn a_word_of_a_record_joins_the_row_of_its_right_word() {
        let rows = VecModel::from(vec![row(vec!["версель".into()], "Vercel", 0)]);
        always(&rows, "Верцель", "vercel");
        always(&rows, "Мʼята", "м'ята \"C:\\нова\"");
        assert_eq!(view(&rows), [is(&["мʼята"], "м'ята \"C:\\нова\""), is(&["версель", "верцель"], "Vercel")]);
    }
}
