//! The interface language and the program's texts outside the Slint windows. Texts are written in Ukrainian in the
//! code (`tr("…")`, `trf("… {} …", &[…])`); their English is in translations/en/LC_MESSAGES/texts.po. The Slint
//! windows translate their own `@tr` texts from the .po file named after their crate in the same folder.

use std::fmt::Display;
use std::sync::atomic::{AtomicU8, Ordering};

#[cfg(test)]
mod po;
pub mod swap;

mod table {
    include!(concat!(env!("OUT_DIR"), "/en.rs"));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Uk,
    En,
}

static LANG: AtomicU8 = AtomicU8::new(0);

/// The language every text is shown in from now on.
pub fn set(lang: Lang) {
    LANG.store(lang as u8, Ordering::Relaxed);
}

pub fn current() -> Lang {
    if LANG.load(Ordering::Relaxed) == Lang::En as u8 { Lang::En } else { Lang::Uk }
}

/// The language a setting asks for: "uk", "en", anything else as Windows.
pub fn from_setting(value: &str) -> Lang {
    match value {
        "uk" => Lang::Uk,
        "en" => Lang::En,
        _ => windows(),
    }
}

/// Ukrainian when Windows shows its own texts in Ukrainian, English otherwise.
pub fn windows() -> Lang {
    // SAFETY: plain query.
    let id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
    from_langid(id)
}

fn from_langid(id: u16) -> Lang {
    // the primary language is the low 10 bits; 0x22 is Ukrainian
    if id & 0x3ff == 0x22 { Lang::Uk } else { Lang::En }
}

/// `s` as a search compares it: lower case, and ’ ʼ ‘ as '.
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| if matches!(c, '\u{2019}' | '\u{02BC}' | '\u{2018}') { '\'' } else { c })
        .collect()
}

/// What the Slint windows' bundled translations call the language ("" is the Ukrainian they are written in).
pub fn slint_code(lang: Lang) -> &'static str {
    match lang {
        Lang::Uk => "",
        Lang::En => "en",
    }
}

/// `uk` in the current language.
pub fn tr(uk: &'static str) -> &'static str {
    match current() {
        Lang::Uk => uk,
        Lang::En => english(uk).unwrap_or(uk),
    }
}

/// `uk` in the current language with each `{}` replaced by the next of `args`.
pub fn trf(uk: &'static str, args: &[&dyn Display]) -> String {
    let mut out = String::new();
    let mut args = args.iter();
    let mut parts = tr(uk).split("{}");
    if let Some(first) = parts.next() {
        out.push_str(first);
    }
    for p in parts {
        if let Some(a) = args.next() {
            out.push_str(&a.to_string());
        }
        out.push_str(p);
    }
    out
}

fn english(uk: &str) -> Option<&'static str> {
    table::EN.binary_search_by(|(id, _)| (*id).cmp(uk)).ok().map(|i| table::EN[i].1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    fn files(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                if !matches!(p.file_name().and_then(|n| n.to_str()), Some("target" | ".git")) {
                    files(&p, ext, out);
                }
            } else if p.extension().is_some_and(|x| x == ext) {
                out.push(p);
            }
        }
    }

    /// The string literals that follow each `call` in `text` (the call's first argument).
    fn literals(text: &str, call: &str) -> Vec<String> {
        let mut out = vec![];
        let mut rest = text;
        while let Some(i) = rest.find(call) {
            // `tr(` itself, not the end of another name such as `push_str(`
            let whole = !rest[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_');
            rest = &rest[i + call.len()..];
            if !whole {
                continue;
            }
            let mut s = String::new();
            let mut chars = rest.chars();
            while let Some(c) = chars.next() {
                match c {
                    '\\' => match chars.next() {
                        Some('n') => s.push('\n'),
                        Some(o) => s.push(o),
                        None => break,
                    },
                    '"' => break,
                    _ => s.push(c),
                }
            }
            out.push(s);
        }
        out
    }

    fn po_file(domain: &str) -> Vec<(String, String)> {
        let p = root().join(format!("translations/en/LC_MESSAGES/{domain}.po"));
        po::parse(&std::fs::read_to_string(&p).unwrap()).unwrap().into_iter().filter(|(id, _)| !id.is_empty()).collect()
    }

    /// Every text the code shows has its English, and the English keeps every `{}`; nothing in the file is unused.
    fn check(domain: &str, used: BTreeSet<String>) {
        let po = po_file(domain);
        let known: BTreeSet<String> = po.iter().map(|(id, _)| id.clone()).collect();
        let missing: Vec<_> = used.difference(&known).collect();
        assert!(missing.is_empty(), "{domain}.po has no English for {missing:#?}");
        let unused: Vec<_> = known.difference(&used).collect();
        assert!(unused.is_empty(), "{domain}.po has texts the code no longer shows: {unused:#?}");
        for (id, s) in &po {
            assert!(!s.is_empty(), "{domain}.po: no English for {id:?}");
            assert_eq!(id.matches("{}").count(), s.matches("{}").count(), "{domain}.po: placeholders differ in {id:?}");
        }
    }

    #[test]
    fn every_rust_text_has_its_english() {
        let mut rs = vec![];
        files(&root().join("crates"), "rs", &mut rs);
        let mut used = BTreeSet::new();
        for f in rs.iter().filter(|f| !f.ends_with("texts/src/lib.rs")) {
            let text = std::fs::read_to_string(f).unwrap();
            for call in ["tr(\"", "trf(\""] {
                used.extend(literals(&text, call));
            }
        }
        assert!(used.len() > 20, "the scan found the texts ({})", used.len());
        check("texts", used);
    }

    #[test]
    fn the_compiled_table_is_the_file_s() {
        for (id, s) in po_file("texts") {
            assert_eq!(english(&id), Some(s.as_str()), "{id}");
        }
    }

    #[test]
    fn every_window_text_has_its_english() {
        let mut slint = vec![];
        files(&root().join("crates/settings-window/ui"), "slint", &mut slint);
        let used: BTreeSet<String> = slint.iter().flat_map(|f| literals(&std::fs::read_to_string(f).unwrap(), "@tr(\"")).collect();
        assert!(used.len() > 20, "the scan found the texts ({})", used.len());
        check("settings-window", used);
    }

    #[test]
    fn language_from_windows_and_settings() {
        assert_eq!(from_langid(0x0422), Lang::Uk, "Ukrainian (Ukraine)");
        assert_eq!(from_langid(0x0409), Lang::En, "English (US)");
        assert_eq!(from_langid(0x0415), Lang::En, "Polish: English");
        assert_eq!(from_setting("uk"), Lang::Uk);
        assert_eq!(from_setting("en"), Lang::En);
    }

    #[test]
    fn texts_follow_the_language() {
        // the only test that changes the language
        assert_eq!(tr("Вийти"), "Вийти");
        set(Lang::En);
        assert_eq!(tr("Вийти"), "Quit");
        assert_eq!(trf("Мікрофон не відкрився: {}", &[&"busy"]), "Microphone did not open: busy");
        assert_eq!(tr("не з таблиці"), "не з таблиці", "a text with no English stays as it is");
        set(Lang::Uk);
        assert_eq!(trf("Мікрофон не відкрився: {}", &[&"busy"]), "Мікрофон не відкрився: busy");
    }
}
