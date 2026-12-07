//! What each version changed, from CHANGELOG.md (English) and CHANGELOG.uk.md: `## 1.1.0 — 2026-12-07`, then
//! `### New` / `### Fixed` (`### Нове` / `### Виправлено`), then `- item` lines; indented lines continue an item.
//! The files are compiled in for the window after an update; a downloaded release carries both in its notes, each
//! after a line `<!-- lang: en -->` / `<!-- lang: uk -->`.

use texts::Lang;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Release {
    pub version: String,
    /// as written, ISO (2026-12-07); may be empty
    pub date: String,
    pub new: Vec<String>,
    pub fixed: Vec<String>,
}

const EN: &str = include_str!("../../../CHANGELOG.md");
const UK: &str = include_str!("../../../CHANGELOG.uk.md");

const FIXED: [&str; 2] = ["Fixed", "Виправлено"];

/// The releases of a changelog in the order written (newest first).
pub fn parse(md: &str) -> Vec<Release> {
    let mut out: Vec<Release> = vec![];
    let mut fixed = false;
    // the item lines go on
    let mut open = false;
    for line in md.lines() {
        let t = line.trim_end();
        if let Some(h) = t.strip_prefix("## ") {
            let (version, date) = match h.split_once([' ', '\t']) {
                Some((v, rest)) => (v, rest.trim_start_matches([' ', '—', '–', '-']).trim()),
                None => (h.trim(), ""),
            };
            out.push(Release { version: version.trim_start_matches('v').to_string(), date: date.to_string(), ..Default::default() });
            fixed = false;
            open = false;
        } else if let Some(h) = t.strip_prefix("### ") {
            fixed = FIXED.contains(&h.trim());
            open = false;
        } else if let Some(r) = out.last_mut() {
            let list = if fixed { &mut r.fixed } else { &mut r.new };
            if let Some(item) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
                list.push(item.trim().to_string());
                open = true;
            } else if open && t.starts_with([' ', '\t']) && !t.trim().is_empty() {
                if let Some(last) = list.last_mut() {
                    last.push(' ');
                    last.push_str(t.trim());
                }
            } else {
                open = false;
            }
        }
    }
    out
}

/// The part of release notes in `lang`: after its marker line up to the next marker; notes without markers whole.
pub fn pick_lang(notes: &str, lang: Lang) -> String {
    let want = match lang {
        Lang::En => "en",
        Lang::Uk => "uk",
    };
    let mut has_markers = false;
    let mut part: Option<String> = None;
    let mut inside = false;
    for line in notes.lines() {
        if let Some(code) = line.trim().strip_prefix("<!-- lang:").and_then(|s| s.strip_suffix("-->")) {
            has_markers = true;
            inside = code.trim() == want;
            continue;
        }
        if inside {
            let p = part.get_or_insert_with(String::new);
            p.push_str(line);
            p.push('\n');
        }
    }
    if has_markers { part.unwrap_or_default() } else { notes.to_string() }
}

/// The numbers of a version: `1.10.0-beta` → [1, 10, 0] (a suffix ignored, missing parts 0).
fn numbers(v: &str) -> [u64; 3] {
    let core = v.trim().trim_start_matches('v').split(['-', '+']).next().unwrap_or("");
    let mut n = [0; 3];
    for (i, p) in core.split('.').take(3).enumerate() {
        n[i] = p.parse().unwrap_or(0);
    }
    n
}

/// Whether version `a` is newer than `b`.
pub fn newer(a: &str, b: &str) -> bool {
    numbers(a) > numbers(b)
}

/// The releases newer than `after` and not newer than `upto`, newest first.
pub fn between(rs: &[Release], after: &str, upto: &str) -> Vec<Release> {
    let mut out: Vec<Release> = rs.iter().filter(|r| newer(&r.version, after) && !newer(&r.version, upto)).cloned().collect();
    out.sort_by_key(|r| std::cmp::Reverse(numbers(&r.version)));
    out
}

/// The changelog compiled into this build.
pub fn embedded(lang: Lang) -> Vec<Release> {
    parse(match lang {
        Lang::En => EN,
        Lang::Uk => UK,
    })
}

/// «7 грудня 2026» / «December 7, 2026»; a date not in the ISO form as written.
pub fn date_label(iso: &str, lang: Lang) -> String {
    const UK_MONTHS: [&str; 12] = ["січня", "лютого", "березня", "квітня", "травня", "червня", "липня", "серпня", "вересня", "жовтня", "листопада", "грудня"];
    const EN_MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let mut p = iso.split('-').map(|s| s.parse::<u32>().ok());
    let (Some(Some(y)), Some(Some(m @ 1..=12)), Some(Some(d @ 1..=31)), None) = (p.next(), p.next(), p.next(), p.next()) else {
        return iso.to_string();
    };
    let m = m as usize - 1;
    match lang {
        Lang::Uk => format!("{d} {} {y}", UK_MONTHS[m]),
        Lang::En => format!("{} {d}, {y}", EN_MONTHS[m]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEW: [&str; 2] = ["New", "Нове"];

    const SAMPLE: &str = "# What's new\n\nIntro text.\n\n## 1.2.0 — 2026-12-07\r\n\r\n### New\r\n- One\r\n  more line\r\n- Two\r\n\r\n### Fixed\r\n- Three\r\n\r\n## v1.1.0 - 2026-12-01\n- Plain item\n\n## 1.0.0\n";

    #[test]
    fn parses_versions_groups_and_continued_items() {
        let r = parse(SAMPLE);
        assert_eq!(r.len(), 3);
        assert_eq!((r[0].version.as_str(), r[0].date.as_str()), ("1.2.0", "2026-12-07"));
        assert_eq!(r[0].new, ["One more line", "Two"]);
        assert_eq!(r[0].fixed, ["Three"]);
        assert_eq!((r[1].version.as_str(), r[1].date.as_str()), ("1.1.0", "2026-12-01"));
        assert_eq!(r[1].new, ["Plain item"], "items before any group are new");
        assert_eq!((r[2].version.as_str(), r[2].date.as_str(), r[2].new.len()), ("1.0.0", "", 0));
    }

    #[test]
    fn version_order() {
        assert!(newer("1.10.0", "1.9.0"));
        assert!(!newer("1.1", "1.1.0"));
        assert!(!newer("1.1.0-beta", "1.1.0"));
        assert!(newer("2.0.0", "1.99.99"));
        assert!(!newer("", "0.0.1"));
    }

    #[test]
    fn range_after_upto_newest_first() {
        let r = parse(SAMPLE);
        let v = |rs: Vec<Release>| rs.into_iter().map(|r| r.version).collect::<Vec<_>>();
        assert_eq!(v(between(&r, "1.0.0", "1.2.0")), ["1.2.0", "1.1.0"]);
        assert_eq!(v(between(&r, "1.1.0", "1.1.0")), Vec::<String>::new());
        assert_eq!(v(between(&r, "1.0.0", "1.1.5")), ["1.1.0"], "a version missing from the file: what is there up to it");
        assert_eq!(v(between(&r, "0.9.0", "1.0.0")), ["1.0.0"]);
    }

    #[test]
    fn notes_pick_their_language() {
        let notes = "<!-- lang: en -->\r\n## 1.2.0\r\n- One\r\n<!-- lang: uk -->\r\n## 1.2.0\r\n- Один\r\n";
        assert_eq!(parse(&pick_lang(notes, Lang::Uk))[0].new, ["Один"]);
        assert_eq!(parse(&pick_lang(notes, Lang::En))[0].new, ["One"]);
        assert_eq!(pick_lang("## 1.2.0\n- One\n", Lang::Uk), "## 1.2.0\n- One\n", "no markers: the whole notes");
        assert_eq!(pick_lang("<!-- lang: en -->\n- One\n", Lang::Uk), "", "marked, but not in this language");
    }

    #[test]
    fn dates_in_each_language() {
        assert_eq!(date_label("2026-12-07", Lang::Uk), "7 грудня 2026");
        assert_eq!(date_label("2026-01-31", Lang::En), "January 31, 2026");
        assert_eq!(date_label("soon", Lang::En), "soon");
        assert_eq!(date_label("", Lang::Uk), "");
    }

    #[test]
    fn embedded_files_agree_and_use_known_groups() {
        let (en, uk) = (embedded(Lang::En), embedded(Lang::Uk));
        assert!(!en.is_empty());
        let heads = |rs: &[Release]| rs.iter().map(|r| (r.version.clone(), r.date.clone())).collect::<Vec<_>>();
        assert_eq!(heads(&en), heads(&uk), "both files list the same versions and dates");
        for (a, b) in en.iter().zip(&uk) {
            assert_eq!((a.new.len(), a.fixed.len()), (b.new.len(), b.fixed.len()), "{}: as many items in each language", a.version);
            assert!(!a.new.is_empty() || !a.fixed.is_empty(), "{}: has items", a.version);
            assert!(!a.date.is_empty() && date_label(&a.date, Lang::En) != a.date, "{}: an ISO date", a.version);
        }
        for md in [EN, UK] {
            for h in md.lines().filter_map(|l| l.strip_prefix("### ")) {
                assert!(NEW.contains(&h.trim()) || FIXED.contains(&h.trim()), "unknown group «{h}»");
            }
        }
        let versions: Vec<_> = en.iter().map(|r| r.version.clone()).collect();
        let mut sorted = versions.clone();
        sorted.sort_by_key(|v| std::cmp::Reverse(numbers(v)));
        assert_eq!(versions, sorted, "newest first");
    }
}
