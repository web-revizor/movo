//! The rows of two texts compared, as the record's page shows them.

use slint::StyledText;
use texts::trf;

use crate::{CompareLine, CompareRow, Mark};

/// Colours of a word removed and of one added: on a dark window, on a light one.
const DARK: [&str; 2] = ["#f0a3a3", "#8fd6a0"];
const LIGHT: [&str; 2] = ["#b3262e", "#1d7a3a"];

/// The rows shown; `only`: lines that did not change are counted instead.
pub(crate) fn rows(lines: &[CompareLine], only: bool) -> Vec<CompareRow> {
    let mut out = vec![];
    let mut left = 0;
    for l in lines {
        if only && !l.changed {
            left += 1;
            continue;
        }
        gap(&mut out, &mut left);
        out.push(CompareRow {
            kind: i32::from(l.changed),
            time: l.time.as_str().into(),
            start: l.start,
            end: l.end,
            who: l.who.as_str().into(),
            color: l.color,
            dark: styled(&l.parts, DARK),
            light: styled(&l.parts, LIGHT),
            note: l.note.as_str().into(),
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

fn styled(parts: &[(Mark, String)], [removed, added]: [&str; 2]) -> StyledText {
    let md: Vec<String> = parts
        .iter()
        .map(|(mark, t)| match mark {
            Mark::Same => plain(t),
            Mark::Removed => format!("<font color=\"{removed}\">~~{}~~</font>", plain(t)),
            Mark::Added => format!("<font color=\"{added}\">{}</font>", plain(t)),
        })
        .collect();
    StyledText::from_markdown(&md.join(" ")).unwrap_or_else(|_| StyledText::from_plain_text(&parts.iter().map(|p| p.1.as_str()).collect::<Vec<_>>().join(" ")))
}

/// `t` as Markdown that reads as it is written.
fn plain(t: &str) -> String {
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
        CompareLine { time: "00:00:01".into(), start: 1.0, end: 2.0, who: "Я".into(), color: 0, note: String::new(), changed, parts: vec![(Mark::Same, "а".into())] }
    }

    #[test]
    fn unchanged_lines_are_counted_between_the_changed_ones() {
        let lines = [false, false, true, false, true].map(line);
        assert_eq!(rows(&lines, true).iter().map(|r| r.kind).collect::<Vec<_>>(), [2, 1, 2, 1]);
        assert!(rows(&lines, true)[0].note.contains('2'));
        assert_eq!(rows(&lines, false).iter().map(|r| r.kind).collect::<Vec<_>>(), [0, 0, 1, 0, 1]);
        assert!(rows(&[], true).is_empty());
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
                let md = match mark {
                    Mark::Same => plain(t),
                    Mark::Removed => format!("<font color=\"#f0a3a3\">~~{}~~</font>", plain(t)),
                    Mark::Added => format!("<font color=\"#f0a3a3\">{}</font>", plain(t)),
                };
                if t != "\u{e541}" {
                    assert!(StyledText::from_markdown(&md).is_ok(), "{md}");
                }
                let shown = format!("{:?}", styled(&[(mark, t.into())], DARK));
                assert!(t == "\u{e541}" || shown.contains(&format!("text: {t:?}")), "{mark:?} {t}: {shown}");
            }
        }
    }
}
