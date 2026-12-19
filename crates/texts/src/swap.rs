//! Words the recognizer keeps getting wrong and how they are written. A variant is looked for as whole words, whatever
//! its capitals, the kind of apostrophe or the spaces between its words; of several at one place the longest is taken.

use crate::fold;

/// Any of `heard` is written as `write`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Swap {
    pub heard: Vec<String>,
    pub write: String,
}

/// The user's list and where it is used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replacements {
    pub dictation: bool,
    pub records: bool,
    pub list: Vec<Swap>,
}

impl Default for Replacements {
    fn default() -> Self {
        Replacements { dictation: true, records: true, list: vec![] }
    }
}

/// A list ready to be applied.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Swaps(Vec<(Vec<char>, String)>);

/// A letter or digit, or an apostrophe inside a word.
fn in_word(text: &[char], i: usize) -> bool {
    let letter = |i: usize| text.get(i).is_some_and(|c| c.is_alphanumeric());
    letter(i) || (text.get(i) == Some(&'\'') && i > 0 && letter(i - 1) && letter(i + 1))
}

/// One character for each of `s`, as `fold` compares them.
fn folded(s: &str) -> Vec<char> {
    s.chars().map(|c| fold(c.encode_utf8(&mut [0; 4])).chars().next().unwrap_or(c)).collect()
}

/// Where `variant` beginning at `at` ends.
fn ends(text: &[char], at: usize, variant: &[char]) -> Option<usize> {
    let mut i = at;
    for v in variant {
        if *v == ' ' {
            let from = i;
            while text.get(i).is_some_and(|c| c.is_whitespace()) {
                i += 1;
            }
            if i == from {
                return None;
            }
        } else if text.get(i) == Some(v) {
            i += 1;
        } else {
            return None;
        }
    }
    let cut = |i: usize| i > 0 && in_word(text, i - 1) && in_word(text, i);
    (!cut(at) && !cut(i)).then_some(i)
}

impl Swaps {
    pub fn new(list: &[Swap]) -> Swaps {
        let mut out: Vec<(Vec<char>, String)> = vec![];
        for s in list.iter().filter(|s| !s.write.trim().is_empty()) {
            for h in &s.heard {
                let v = folded(&h.split_whitespace().collect::<Vec<_>>().join(" "));
                if !v.is_empty() && out.iter().all(|x| x.0 != v) {
                    out.push((v, s.write.trim().to_string()));
                }
            }
        }
        out.sort_by_key(|x| std::cmp::Reverse(x.0.len()));
        Swaps(out)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `text` in parts; true: one put in place of what was heard.
    pub fn parts(&self, text: &str) -> Vec<(bool, String)> {
        let (chars, look) = (text.chars().collect::<Vec<_>>(), folded(text));
        let (mut out, mut kept, mut i) = (vec![], String::new(), 0);
        while i < chars.len() {
            if let Some((end, write)) = self.0.iter().find_map(|(v, w)| ends(&look, i, v).map(|e| (e, w))) {
                if !kept.is_empty() {
                    out.push((false, std::mem::take(&mut kept)));
                }
                out.push((true, write.clone()));
                i = end;
            } else {
                kept.push(chars[i]);
                i += 1;
            }
        }
        if !kept.is_empty() {
            out.push((false, kept));
        }
        out
    }

    pub fn apply(&self, text: &str) -> String {
        if self.is_empty() { text.to_string() } else { self.parts(text).into_iter().map(|p| p.1).collect() }
    }
}

/// `text` cut into its words (true) and what is between them.
pub fn words(text: &str) -> Vec<(bool, String)> {
    let look = folded(text);
    let mut out: Vec<(bool, String)> = vec![];
    for (i, c) in text.chars().enumerate() {
        let word = in_word(&look, i);
        match out.last_mut() {
            Some(p) if p.0 == word => p.1.push(c),
            _ => out.push((word, c.into())),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn swaps(list: &[(&[&str], &str)]) -> Swaps {
        Swaps::new(&list.iter().map(|(h, w)| Swap { heard: h.iter().map(|s| s.to_string()).collect(), write: w.to_string() }).collect::<Vec<_>>())
    }

    #[test]
    fn heard_words_are_written_as_asked() {
        let s = swaps(&[
            (&["верцель", "версель"], "Vercel"),
            (&["пул реквест", "пул"], "pull request"),
            (&["реквест"], "request"),
            (&["комп"], "ПК"),
            (&["мʼята"], "м'ята \"C:\\нова\" <b class='x'>"),
            (&["c++"], "C++"),
            (&["", "  "], "ніколи"),
            (&["без пари"], " "),
        ]);
        for (text, want) in [
            ("Верцель збере, а ВЕРСЕЛЬ — ні.", "Vercel збере, а Vercel — ні."),
            ("верцелю, переверцель, верцель2", "верцелю, переверцель, верцель2"),
            ("«верцель»верцель-збірка", "«Vercel»Vercel-збірка"),
            ("пул  \nреквест і пул, реквест", "pull request і pull request, request"),
            ("комп'ютер, комп’ютер, комп", "комп'ютер, комп’ютер, ПК"),
            ("Комп'", "ПК'"),
            ("М’ЯТА", "м'ята \"C:\\нова\" <b class='x'>"),
            ("мова c++, c++11", "мова C++, C++11"),
            ("без пари \"C:\\нова\\u0426\" <i a='1'>", "без пари \"C:\\нова\\u0426\" <i a='1'>"),
            ("İверцель верцель", "İверцель Vercel"),
            ("", ""),
        ] {
            assert_eq!(s.apply(text), want, "{text}");
        }
    }

    #[test]
    fn what_is_put_in_is_not_changed_again_and_is_told_apart() {
        let s = swaps(&[(&["один"], "два"), (&["два"], "три"), (&["ОДИН"], "пізніше")]);
        assert_eq!(s.parts("один, два"), [(true, "два".to_string()), (false, ", ".into()), (true, "три".into())]);
        assert!(swaps(&[]).is_empty());
    }

    #[test]
    fn words_and_what_is_between() {
        let w = words("Комп’ютер — «верцель», 2 'пул'");
        assert_eq!(w.iter().filter(|p| p.0).map(|p| p.1.as_str()).collect::<Vec<_>>(), ["Комп’ютер", "верцель", "2", "пул"]);
        assert_eq!(w.iter().map(|p| p.1.as_str()).collect::<String>(), "Комп’ютер — «верцель», 2 'пул'");
    }
}
