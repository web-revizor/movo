//! How a dictated text starts and ends. Its first letter: as recognized, capital or small (dictating into the middle
//! of a sentence). Its end: as recognized, closed with a period, or with no period (stopping right after the last
//! word often leaves «...»: the recognizer heard no end of the sentence). «Auto» picks both from the text around the
//! caret: a capital letter at the start of a sentence, no period when the text goes into the middle of one.

use input::caret::Around;

/// `text_start` values in the settings file, in the window's order.
pub const TEXT_STARTS: [&str; 4] = ["as-heard", "auto", "capital", "small"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TextStart {
    AsHeard,
    Auto,
    Capital,
    Small,
}

impl TextStart {
    pub fn from_setting(v: &str) -> TextStart {
        match v {
            "auto" => TextStart::Auto,
            "capital" => TextStart::Capital,
            "small" => TextStart::Small,
            _ => TextStart::AsHeard,
        }
    }

    /// Auto made concrete by the text around the caret; without it the text stays as recognized.
    pub fn resolve(self, around: Option<&Around>) -> TextStart {
        match (self, around) {
            (TextStart::Auto, None) => TextStart::AsHeard,
            (TextStart::Auto, Some(a)) => match a.before.trim_end().chars().last() {
                None | Some('.' | '?' | '!' | '…') => TextStart::Capital,
                Some(_) => TextStart::Small,
            },
            (s, _) => s,
        }
    }

    /// `t` with its first letter changed (marks and quotes before it stay); Auto must be resolved first.
    pub fn apply(self, t: &str) -> String {
        // the first letter or digit; a text starting with a number is left as it is
        let Some((i, c)) = t.char_indices().find(|(_, c)| c.is_alphanumeric()).filter(|(_, c)| c.is_alphabetic()) else {
            return t.to_string();
        };
        let first: String = match self {
            TextStart::AsHeard | TextStart::Auto => return t.to_string(),
            TextStart::Capital => c.to_uppercase().collect(),
            TextStart::Small => c.to_lowercase().collect(),
        };
        format!("{}{first}{}", &t[..i], &t[i + c.len_utf8()..])
    }
}

/// `text_end` values in the settings file, in the window's order.
pub const TEXT_ENDS: [&str; 4] = ["as-heard", "auto", "period", "none"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TextEnd {
    AsHeard,
    Auto,
    Period,
    NoPeriod,
}

impl TextEnd {
    pub fn from_setting(v: &str) -> TextEnd {
        match v {
            "auto" => TextEnd::Auto,
            "period" => TextEnd::Period,
            "none" => TextEnd::NoPeriod,
            _ => TextEnd::AsHeard,
        }
    }

    /// Auto made concrete by the text after the caret: a period at the end of the line or before the next sentence,
    /// none in the middle of one; without that text the end stays as recognized.
    pub fn resolve(self, around: Option<&Around>) -> TextEnd {
        match (self, around) {
            (TextEnd::Auto, None) => TextEnd::AsHeard,
            (TextEnd::Auto, Some(a)) => match a.after.trim_start().chars().next() {
                None => TextEnd::Period,
                Some(c) if c.is_uppercase() => TextEnd::Period,
                Some(_) => TextEnd::NoPeriod,
            },
            (e, _) => e,
        }
    }

    /// `t` (already trimmed) with its end changed; «?» and «!» always stay. Auto must be resolved first.
    pub fn apply(self, t: &str) -> String {
        if matches!(self, TextEnd::AsHeard | TextEnd::Auto) {
            return t.to_string();
        }
        let open = t.strip_suffix("...").or_else(|| t.strip_suffix('…')).unwrap_or(t).trim_end();
        match self {
            TextEnd::Period => match open.chars().last() {
                None => String::new(),
                Some('.' | '?' | '!') => open.to_string(),
                Some(_) => format!("{open}."),
            },
            _ => open.strip_suffix('.').unwrap_or(open).to_string(),
        }
    }
}

/// Marks that close or go on with what stands before them: no space before them, and a dictated text that ends
/// right before one does not bring its own end mark.
fn is_mark(c: char) -> bool {
    matches!(c, '.' | ',' | '!' | '?' | '…' | ':' | ';' | ')' | ']' | '»' | '"' | '”' | '\'')
}

/// Marks after which a text follows with no space.
fn opens(c: char) -> bool {
    c.is_whitespace() || matches!(c, '(' | '[' | '«' | '„' | '"' | '“' | '\'' | '/' | '\\' | '-')
}

/// The text to paste for `t` fitted to the field: its first letter, a space before it when it would stick to the word
/// before the caret, its end mark and a space after it, all from the text around the caret; never a second end mark
/// before one already there. A field that gives no text around the caret gets a sentence: capital letter, end mark
/// and a space after it.
pub fn fit(t: &str, around: Option<&Around>) -> String {
    let t = t.trim();
    if t.is_empty() {
        return String::new();
    }
    let Some(a) = around else {
        return format!("{} ", TextEnd::Period.apply(&TextStart::Capital.apply(t)));
    };
    let t = TextStart::Auto.resolve(around).apply(t);
    let t = match a.after.trim_start().chars().next() {
        Some(c) if is_mark(c) => {
            let open = t.strip_suffix("...").unwrap_or(&t);
            open.trim_end_matches(['.', ',', '!', '?', '…', ':', ';']).trim_end().to_string()
        }
        _ => TextEnd::Auto.resolve(around).apply(&t),
    };
    let before = a.before.chars().last().is_some_and(|c| !opens(c)) && !t.starts_with(is_mark);
    let after = a.after.chars().next().is_none_or(|c| !c.is_whitespace() && !is_mark(c));
    format!("{}{t}{}", if before { " " } else { "" }, if after { " " } else { "" })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every case of the field around the caret: (before, after, heard, pasted).
    #[test]
    fn fit_shapes_the_text_by_the_field() {
        let cases = [
            ("", "", "переносимо на четвер...", "Переносимо на четвер. "),
            ("Перше речення. ", "", "друге речення", "Друге речення. "),
            ("Перше речення.", "", "друге речення.", " Друге речення. "),
            ("Справді?", "", "так", " Так. "),
            ("Я думаю,", "", "Що варто почекати.", " що варто почекати. "),
            ("Я думаю, ", "", "Що варто почекати.", "що варто почекати. "),
            ("Зустріч у", "  о десятій.", "Четвер.", " четвер"),
            ("Зустріч у", "о десятій.", "Четвер.", " четвер "),
            ("Ти прийдеш", "?", "Завтра?", " завтра"),
            ("Ти прийдеш", " ?", "Завтра?", " завтра"),
            ("Сказав", ".", "Добре...", " добре"),
            ("Сказав", "…", "Добре…", " добре"),
            ("Список: (", ")", "Див. додаток.", "див. додаток"),
            ("Він сказав «", "»", "Так.", "так"),
            ("Кінець.", " Наступне речення.", "ще одне", " Ще одне."),
            ("Добре, ", " і повідомимо", "Переносимо на четвер...", "переносимо на четвер"),
            ("Добре", ", і далі", "Переносимо.", " переносимо"),
            ("Рік", "", "2026", " 2026. "),
            ("", "", "", ""),
            ("Шлях C:\\Temp\\", "", "файл", "файл. "),
            ("Слово", "", ", а потім", ", а потім. "),
        ];
        for (b, a, heard, want) in cases {
            let around = Around { before: b.into(), after: a.into() };
            assert_eq!(fit(heard, Some(&around)), want, "{b:?} | {a:?} ← {heard:?}");
        }
    }

    #[test]
    fn fit_without_the_field_makes_a_sentence() {
        assert_eq!(fit("переносимо на четвер", None), "Переносимо на четвер. ");
        assert_eq!(fit(" Переносимо на четвер... ", None), "Переносимо на четвер. ");
        assert_eq!(fit("справді?", None), "Справді? ");
        assert_eq!(fit("", None), "");
    }

    #[test]
    fn each_choice_ends_the_text_its_way() {
        let cases = [
            ("Тоді переносимо на четвер...", "Тоді переносимо на четвер...", "Тоді переносимо на четвер.", "Тоді переносимо на четвер"),
            ("Тоді переносимо на четвер…", "Тоді переносимо на четвер…", "Тоді переносимо на четвер.", "Тоді переносимо на четвер"),
            ("Тоді переносимо на четвер.", "Тоді переносимо на четвер.", "Тоді переносимо на четвер.", "Тоді переносимо на четвер"),
            ("Тоді переносимо на четвер", "Тоді переносимо на четвер", "Тоді переносимо на четвер.", "Тоді переносимо на четвер"),
            ("Переносимо на четвер?", "Переносимо на четвер?", "Переносимо на четвер?", "Переносимо на четвер?"),
            ("Переносимо!", "Переносимо!", "Переносимо!", "Переносимо!"),
            ("Він сказав «так»", "Він сказав «так»", "Він сказав «так».", "Він сказав «так»"),
            ("Перше речення. Друге...", "Перше речення. Друге...", "Перше речення. Друге.", "Перше речення. Друге"),
        ];
        for (t, heard, period, none) in cases {
            assert_eq!(TextEnd::AsHeard.apply(t), heard);
            assert_eq!(TextEnd::Period.apply(t), period, "{t}");
            assert_eq!(TextEnd::NoPeriod.apply(t), none, "{t}");
        }
    }

    #[test]
    fn the_first_letter_follows_the_choice() {
        assert_eq!(TextStart::Small.apply("Переносимо на четвер."), "переносимо на четвер.");
        assert_eq!(TextStart::Capital.apply("переносимо на четвер."), "Переносимо на четвер.");
        assert_eq!(TextStart::AsHeard.apply("переносимо"), "переносимо");
        assert_eq!(TextStart::Small.apply("«Так», — сказав він."), "«так», — сказав він.");
        assert_eq!(TextStart::Capital.apply("2026 рік"), "2026 рік");
        assert_eq!(TextStart::Capital.apply(""), "");
    }

    #[test]
    fn every_setting_value_has_its_choice() {
        let starts: Vec<TextStart> = TEXT_STARTS.iter().map(|v| TextStart::from_setting(v)).collect();
        assert_eq!(starts, [TextStart::AsHeard, TextStart::Auto, TextStart::Capital, TextStart::Small]);
        let ends: Vec<TextEnd> = TEXT_ENDS.iter().map(|v| TextEnd::from_setting(v)).collect();
        assert_eq!(ends, [TextEnd::AsHeard, TextEnd::Auto, TextEnd::Period, TextEnd::NoPeriod]);
        assert_eq!(TextEnd::from_setting("odd"), TextEnd::AsHeard);
    }

    fn at(before: &str, after: &str) -> Around {
        Around { before: before.into(), after: after.into() }
    }

    #[test]
    fn auto_follows_the_text_around_the_caret() {
        let start = |b: &str| TextStart::Auto.resolve(Some(&at(b, "")));
        assert_eq!(start(""), TextStart::Capital, "empty field");
        assert_eq!(start("Перше речення. "), TextStart::Capital);
        assert_eq!(start("Справді?"), TextStart::Capital);
        assert_eq!(start("Отже…  "), TextStart::Capital);
        assert_eq!(start("Я думаю, що "), TextStart::Small);
        assert_eq!(start("Список:"), TextStart::Small);
        let end = |a: &str| TextEnd::Auto.resolve(Some(&at("", a)));
        assert_eq!(end(""), TextEnd::Period, "end of the line");
        assert_eq!(end("   "), TextEnd::Period);
        assert_eq!(end(" Наступне речення."), TextEnd::Period);
        assert_eq!(end(" і далі"), TextEnd::NoPeriod);
        assert_eq!(end(", а потім"), TextEnd::NoPeriod);
        assert_eq!(end("."), TextEnd::NoPeriod, "the period is already there");
        assert_eq!(end("2026"), TextEnd::NoPeriod);
        assert_eq!(TextStart::Auto.resolve(None), TextStart::AsHeard, "no text around the caret");
        assert_eq!(TextEnd::Auto.resolve(None), TextEnd::AsHeard);
        assert_eq!(TextStart::Small.resolve(Some(&at("", ""))), TextStart::Small, "a fixed choice stays");
        assert_eq!(TextEnd::Period.resolve(Some(&at("", " і далі"))), TextEnd::Period);
    }
}
