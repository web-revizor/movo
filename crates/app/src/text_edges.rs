//! How a dictated text starts and ends. Its first letter: as recognized, capital or small (dictating into the middle
//! of a sentence). Its end: as recognized, closed with a period, or with no period (stopping right after the last
//! word often leaves «...»: the recognizer heard no end of the sentence).

/// `text_start` values in the settings file, in the window's order.
pub const TEXT_STARTS: [&str; 3] = ["as-heard", "capital", "small"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TextStart {
    AsHeard,
    Capital,
    Small,
}

impl TextStart {
    pub fn from_setting(v: &str) -> TextStart {
        match v {
            "capital" => TextStart::Capital,
            "small" => TextStart::Small,
            _ => TextStart::AsHeard,
        }
    }

    /// `t` with its first letter changed (marks and quotes before it stay).
    pub fn apply(self, t: &str) -> String {
        // the first letter or digit; a text starting with a number is left as it is
        let Some((i, c)) = t.char_indices().find(|(_, c)| c.is_alphanumeric()).filter(|(_, c)| c.is_alphabetic()) else {
            return t.to_string();
        };
        let first: String = match self {
            TextStart::AsHeard => return t.to_string(),
            TextStart::Capital => c.to_uppercase().collect(),
            TextStart::Small => c.to_lowercase().collect(),
        };
        format!("{}{first}{}", &t[..i], &t[i + c.len_utf8()..])
    }
}

/// `text_end` values in the settings file, in the window's order.
pub const TEXT_ENDS: [&str; 3] = ["as-heard", "period", "none"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TextEnd {
    AsHeard,
    Period,
    NoPeriod,
}

impl TextEnd {
    pub fn from_setting(v: &str) -> TextEnd {
        match v {
            "period" => TextEnd::Period,
            "none" => TextEnd::NoPeriod,
            _ => TextEnd::AsHeard,
        }
    }

    /// `t` (already trimmed) with its end changed; «?» and «!» always stay.
    pub fn apply(self, t: &str) -> String {
        if self == TextEnd::AsHeard {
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

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(starts, [TextStart::AsHeard, TextStart::Capital, TextStart::Small]);
        let ends: Vec<TextEnd> = TEXT_ENDS.iter().map(|v| TextEnd::from_setting(v)).collect();
        assert_eq!(ends, [TextEnd::AsHeard, TextEnd::Period, TextEnd::NoPeriod]);
        assert_eq!(TextEnd::from_setting("odd"), TextEnd::AsHeard);
    }
}
