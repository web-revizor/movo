//! When the «Що нового» window is due and what it lists: after an update from the changelog compiled in, before one
//! from the notes of the downloaded release.

use settings_window::whatsnew::{Notes, WhatsNew};
use texts::Lang;

use crate::changelog::{self, Release};

/// The only release that kept no `last_seen_version`.
const FIRST_RELEASE: &str = "1.0.0";

/// The version the window after an update counts from, when it is due: `current` is newer than the one seen last.
/// A fresh install (nothing seen, no button chosen yet) sees nothing.
pub fn due(last_seen: &str, has_button: bool, current: &str) -> Option<String> {
    let from = match last_seen.trim() {
        "" if !has_button => return None,
        "" => FIRST_RELEASE,
        v => v,
    };
    changelog::newer(current, from).then(|| from.to_string())
}

fn notes(rs: &[Release], lang: Lang) -> Vec<Notes> {
    rs.iter()
        .map(|r| Notes { name: r.version.clone(), date: changelog::date_label(&r.date, lang), new: r.new.clone(), fixed: r.fixed.clone() })
        .collect()
}

/// The window after an update from `from` to `current`; none when the changelog has nothing in between.
pub fn after(from: &str, current: &str, lang: Lang) -> Option<WhatsNew> {
    let rs = changelog::between(&changelog::embedded(lang), from, current);
    (!rs.is_empty()).then(|| WhatsNew { before: false, version: current.into(), from: from.into(), notes: notes(&rs, lang) })
}

/// The window before updating from `current` to `version`, with the release's notes (both languages, or one).
pub fn before(release_notes: &str, current: &str, version: &str, lang: Lang) -> WhatsNew {
    let all = changelog::parse(&changelog::pick_lang(release_notes, lang));
    let mut rs = changelog::between(&all, current, version);
    if rs.is_empty() {
        // the same version offered again (a build of it installed by hand): its own section, not an empty window
        rs = all.into_iter().filter(|r| r.version == version).collect();
    }
    WhatsNew { before: true, version: version.into(), from: current.into(), notes: notes(&rs, lang) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn due_after_a_newer_version_only() {
        assert_eq!(due("", false, "1.1.0"), None, "a fresh install");
        assert_eq!(due("", true, "1.1.0").as_deref(), Some("1.0.0"), "settings of 1.0.0, which kept no version");
        assert_eq!(due("", true, "1.0.0"), None);
        assert_eq!(due("1.1.0", true, "1.1.0"), None, "seen already");
        assert_eq!(due("1.1.0", true, "1.3.0").as_deref(), Some("1.1.0"), "versions skipped");
        assert_eq!(due("1.3.0", true, "1.2.0"), None, "an older version started");
    }

    #[test]
    fn after_lists_the_compiled_in_versions() {
        let w = after("1.0.0", "1.1.0", Lang::Uk).expect("1.1.0 is in the changelog");
        assert!(!w.before && w.version == "1.1.0" && w.from == "1.0.0");
        assert_eq!(w.notes.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["1.1.0"]);
        assert_eq!(w.notes[0].date, "7 грудня 2026");
        assert!(!w.notes[0].new.is_empty());
        assert!(after("1.1.0", "1.1.0", Lang::En).is_none(), "nothing in between: no window");
        assert!(after("9.0.0", "9.1.0", Lang::En).is_none(), "a version the file does not know");
    }

    #[test]
    fn before_takes_the_release_notes_in_the_language() {
        let notes = "<!-- lang: en -->\r\n## 1.3.0 — 2027-01-02\r\n### New\r\n- C\r\n## 1.2.0 — 2026-12-20\r\n### Fixed\r\n- B\r\n## 1.1.0 — 2026-12-07\r\n- A\r\n<!-- lang: uk -->\r\n## 1.3.0 — 2027-01-02\r\n### Нове\r\n- В\r\n## 1.2.0 — 2026-12-20\r\n### Виправлено\r\n- Б\r\n## 1.1.0 — 2026-12-07\r\n- А\r\n";
        let w = before(notes, "1.1.0", "1.3.0", Lang::Uk);
        assert!(w.before && w.version == "1.3.0" && w.from == "1.1.0");
        assert_eq!(w.notes.iter().map(|n| (n.name.as_str(), n.date.as_str())).collect::<Vec<_>>(), [("1.3.0", "2 січня 2027"), ("1.2.0", "20 грудня 2026")]);
        assert_eq!((w.notes[0].new.clone(), w.notes[1].fixed.clone()), (vec!["В".to_string()], vec!["Б".to_string()]));
        assert_eq!(before(notes, "1.1.0", "1.3.0", Lang::En).notes[0].new, ["C"]);
        assert!(before("", "1.1.0", "1.2.0", Lang::Uk).notes.is_empty(), "a release without notes: the header only");
        let again = before(notes, "1.3.0", "1.3.0", Lang::En);
        assert_eq!(again.notes.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["1.3.0"], "the same version again: its own notes");
    }

    #[test]
    fn before_reads_notes_as_make_release_packs_them() {
        // tools/make_release.py: each changelog after its marker
        let notes = format!("<!-- lang: en -->\n{}\n<!-- lang: uk -->\n{}", include_str!("../../../CHANGELOG.md").trim(), include_str!("../../../CHANGELOG.uk.md").trim());
        let (uk, en) = (before(&notes, "1.0.0", "1.1.0", Lang::Uk), before(&notes, "1.0.0", "1.1.0", Lang::En));
        assert_eq!(uk.notes.len(), 1);
        assert_eq!(uk.notes[0].new.len(), en.notes[0].new.len());
        assert_ne!(uk.notes[0].new[0], en.notes[0].new[0], "each in its own language");
    }
}
