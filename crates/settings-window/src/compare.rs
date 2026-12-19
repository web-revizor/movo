//! The rows of two texts compared, as the record's page shows them.

use slint::StyledText;
use texts::{tr, trf};

use crate::{CompareLine, CompareRow, CompareView, LineChange, LinePick, Mark};

/// Colours of a word that goes and of one that stays: on a dark window, on a light one.
const DARK: [&str; 2] = ["#f0a3a3", "#8fd6a0"];
const LIGHT: [&str; 2] = ["#b3262e", "#1d7a3a"];

/// What is picked of the old text, line by line; nothing at first: the new text.
#[derive(Default)]
pub(crate) struct Picks(Vec<LinePick>);

#[derive(Clone, Copy, PartialEq)]
enum Picked {
    New = 0,
    Old = 1,
    Partly = 2,
}

#[derive(Default)]
pub(crate) struct Count {
    new: usize,
    old: usize,
    partly: usize,
}

impl Count {
    pub(crate) fn label(&self) -> String {
        let all = trf("Нове: {} · старе: {}", &[&self.new, &self.old]);
        if self.partly > 0 { format!("{all} · {}", trf("частково: {}", &[&self.partly])) } else { all }
    }

    pub(crate) fn mixed(&self) -> bool {
        self.partly > 0 || (self.new > 0 && self.old > 0)
    }

    pub(crate) fn all_old(&self) -> bool {
        self.old > 0 && !self.mixed()
    }
}

impl Picks {
    pub(crate) fn list(&self) -> Vec<LinePick> {
        self.0.iter().filter(|p| p.speaker || !p.corrections.is_empty()).cloned().collect()
    }

    fn of(&self, line: usize) -> Option<&LinePick> {
        self.0.iter().find(|p| p.line == line)
    }

    /// The whole line as in one of the texts.
    pub(crate) fn line(&mut self, line: usize, l: &CompareLine, old: bool) {
        self.0.retain(|p| p.line != line);
        if old {
            self.0.push(LinePick { line, speaker: l.before.is_some(), corrections: (0..corrections(l)).collect() });
        }
    }

    /// The other text's words for one correction.
    pub(crate) fn correction(&mut self, line: usize, n: usize) {
        let at = self.0.iter().position(|p| p.line == line).unwrap_or_else(|| {
            self.0.push(LinePick { line, ..Default::default() });
            self.0.len() - 1
        });
        let c = &mut self.0[at].corrections;
        match c.iter().position(|x| *x == n) {
            Some(i) => {
                c.remove(i);
            }
            None => c.push(n),
        }
    }

    fn state(&self, line: usize, l: &CompareLine) -> Picked {
        let Some(p) = self.of(line) else { return Picked::New };
        let (picked, all) = (p.corrections.len() + usize::from(p.speaker), corrections(l) + usize::from(l.before.is_some()));
        match picked {
            0 => Picked::New,
            n if n >= all => Picked::Old,
            _ => Picked::Partly,
        }
    }

    pub(crate) fn count(&self, lines: &[CompareLine]) -> Count {
        let mut out = Count::default();
        for (i, l) in lines.iter().enumerate().filter(|(_, l)| l.change != LineChange::Same) {
            match self.state(i, l) {
                Picked::New => out.new += 1,
                Picked::Old => out.old += 1,
                Picked::Partly => out.partly += 1,
            }
        }
        out
    }
}

/// Runs of words that differ.
fn corrections(l: &CompareLine) -> usize {
    let differs = |p: &(Mark, String)| p.0 != Mark::Same;
    (0..l.parts.len()).filter(|&i| differs(&l.parts[i]) && (i == 0 || !differs(&l.parts[i - 1]))).count()
}

/// The same lines, maybe under other names.
pub(crate) fn same_parts(a: Option<&CompareView>, b: Option<&CompareView>) -> bool {
    let (Some(a), Some(b)) = (a, b) else { return false };
    a.lines.len() == b.lines.len() && a.lines.iter().zip(&b.lines).all(|(a, b)| a.start == b.start && a.change == b.change && a.parts == b.parts && a.before.is_some() == b.before.is_some())
}

/// The rows shown; `only`: lines that did not change are counted instead.
pub(crate) fn rows(lines: &[CompareLine], picks: &Picks, only: bool) -> Vec<CompareRow> {
    let mut out = vec![];
    let mut left = 0;
    for (i, l) in lines.iter().enumerate() {
        let changed = l.change != LineChange::Same;
        if only && !changed {
            left += 1;
            continue;
        }
        gap(&mut out, &mut left);
        let (picked, pick) = (picks.state(i, l), picks.of(i));
        let before = l.before.as_ref().filter(|_| pick.is_some_and(|p| p.speaker));
        let (who, color) = before.map_or((&l.who, l.color), |(w, c)| (w, *c));
        let note = match (l.change, &l.before) {
            (LineChange::Added, _) => if picked == Picked::New { tr("додано") } else { tr("не додавати") }.to_string(),
            (LineChange::Removed, _) => if picked == Picked::New { tr("прибрано") } else { tr("прибрану репліку лишено") }.to_string(),
            (_, Some(_)) if before.is_some() => trf("у новому тексті: {}", &[&l.who]),
            (_, Some((w, _))) => trf("раніше: {}", &[w]),
            _ => String::new(),
        };
        let old = pick.map_or(&[][..], |p| &p.corrections);
        out.push(CompareRow {
            kind: i32::from(changed),
            line: i as i32,
            picked: picked as i32,
            time: l.time.as_str().into(),
            start: l.start,
            end: l.end,
            who: who.as_str().into(),
            color,
            dark: styled(&l.parts, old, DARK),
            light: styled(&l.parts, old, LIGHT),
            note: note.into(),
        });
    }
    gap(&mut out, &mut left);
    out
}

fn gap(out: &mut Vec<CompareRow>, left: &mut usize) {
    if *left > 0 {
        out.push(CompareRow { kind: 2, note: trf("Реплік без змін у словах: {}", &[left]).into(), ..Default::default() });
        *left = 0;
    }
}

/// `old`: the corrections that stay as in the old text. Each correction is a link with its number.
fn styled(parts: &[(Mark, String)], old: &[usize], [goes, stays]: [&str; 2]) -> StyledText {
    let (mut number, mut inside) = (0, false);
    let md: Vec<String> = parts
        .iter()
        .map(|(mark, t)| {
            if *mark == Mark::Same {
                number += usize::from(inside);
                inside = false;
                return plain(t);
            }
            inside = true;
            // the colour around the link, or the link's own one wins
            if (*mark == Mark::Removed) == old.contains(&number) {
                format!("<font color=\"{stays}\">[{}]({number})</font>", plain(t))
            } else {
                format!("<font color=\"{goes}\">[~~{}~~]({number})</font>", plain(t))
            }
        })
        .collect();
    StyledText::from_markdown(&md.join(" ")).unwrap_or_else(|_| StyledText::from_plain_text(&parts.iter().map(|p| p.1.as_str()).collect::<Vec<_>>().join(" ")))
}

/// `t` as Markdown that reads as it is written.
pub(crate) fn plain(t: &str) -> String {
    // the character Slint takes for a place to fill
    const PLACE: char = '\u{e541}';
    let mut out = String::with_capacity(t.len());
    for c in t.chars().filter(|c| *c != PLACE) {
        if c.is_ascii_punctuation() {
            out.push('\\');
        }
        out.push(if c.is_control() { ' ' } else { c });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(changed: bool) -> CompareLine {
        let change = if changed { LineChange::Edited } else { LineChange::Same };
        CompareLine { time: "00:00:01".into(), start: 1.0, end: 2.0, who: "Я".into(), color: 0, before: None, change, parts: vec![(Mark::Same, "а".into())] }
    }

    #[test]
    fn unchanged_lines_are_counted_between_the_changed_ones() {
        let lines = [false, false, true, false, true].map(line);
        assert_eq!(rows(&lines, &Picks::default(), true).iter().map(|r| r.kind).collect::<Vec<_>>(), [2, 1, 2, 1]);
        assert!(rows(&lines, &Picks::default(), true)[0].note.contains('2'));
        assert_eq!(rows(&lines, &Picks::default(), false).iter().map(|r| r.kind).collect::<Vec<_>>(), [0, 0, 1, 0, 1]);
        assert!(rows(&[], &Picks::default(), true).is_empty());
    }

    #[test]
    fn any_text_is_shown_as_it_is_written() {
        let odd = [
            "1. # *шлях* C:\\Звіти\\_x_ <b class=\"x\">’ʼ'</b> &amp; ~~x~~ [a](b) `c` |",
            "# заголовок",
            "- пункт",
            "~~~",
            "…?!",
            "«лапки»",
            "\u{e541}",
        ];
        for t in odd {
            for mark in [Mark::Same, Mark::Removed, Mark::Added] {
                for old in [&[][..], &[0]] {
                    let shown = format!("{:?}", styled(&[(mark, t.into())], old, DARK));
                    assert!(t == "\u{e541}" || shown.contains(&format!("text: {t:?}")), "{mark:?} {t}: {shown}");
                    // marked, so it was read as Markdown and not shown plain after an error
                    assert!(t == "\u{e541}" || mark == Mark::Same || shown.contains("Link"), "{mark:?} {t}: {shown}");
                }
            }
        }
    }

    #[test]
    fn picks_of_a_line() {
        let two = vec![(Mark::Same, "а".into()), (Mark::Removed, "б".into()), (Mark::Added, "в".into()), (Mark::Same, "г".into()), (Mark::Added, "ґ".into())];
        let moved = CompareLine { before: Some(("Олена".into(), 2)), ..line(true) };
        let moved = CompareLine { parts: vec![(Mark::Same, "а".into())], ..moved };
        let added = CompareLine { change: LineChange::Added, parts: vec![(Mark::Added, "а".into())], ..line(true) };
        let removed = CompareLine { change: LineChange::Removed, parts: vec![(Mark::Removed, "а".into())], ..line(true) };
        let lines = [CompareLine { parts: two, ..line(true) }, moved, line(false), added, removed];
        let mut p = Picks::default();
        let shown = |p: &Picks| rows(&lines, p, true).iter().filter(|r| r.kind == 1).map(|r| (r.line, r.picked, r.who.to_string(), r.note.to_string())).collect::<Vec<_>>();
        let row = |line, picked, who: &str, note: &str| (line, picked, who.to_string(), note.to_string());
        assert_eq!(shown(&p), [row(0, 0, "Я", ""), row(1, 0, "Я", "раніше: Олена"), row(3, 0, "Я", "додано"), row(4, 0, "Я", "прибрано")]);
        assert!(!p.count(&lines).mixed() && !p.count(&lines).all_old() && p.list().is_empty());
        p.correction(0, 1);
        assert_eq!((shown(&p)[0].1, p.count(&lines).label().as_str(), p.count(&lines).mixed()), (2, "Нове: 3 · старе: 0 · частково: 1", true));
        p.correction(0, 0);
        assert_eq!((shown(&p)[0].1, p.count(&lines).label().as_str()), (1, "Нове: 3 · старе: 1"));
        assert_eq!(p.list(), [LinePick { line: 0, speaker: false, corrections: vec![1, 0] }]);
        [1, 3, 4].into_iter().for_each(|i| p.line(i, &lines[i], true));
        assert_eq!(shown(&p)[1..], [row(1, 1, "Олена", "у новому тексті: Я"), row(3, 1, "Я", "не додавати"), row(4, 1, "Я", "прибрану репліку лишено")]);
        assert!(p.count(&lines).all_old() && !p.count(&lines).mixed());
        p.correction(0, 0);
        p.correction(0, 1);
        (0..5).for_each(|i| p.line(i, &lines[i], false));
        assert!(p.list().is_empty());
    }
}
