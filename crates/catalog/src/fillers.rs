//! What a model writes for noise. On a hum, a breath or a short «угу» in Ukrainian speech Parakeet UK writes English
//! sounds and short words: «Mm-hmm», «Uh-huh», «No», «Okay». A reply made only of them is dropped; any other reply
//! stays as it is, a short real «так», «ні», «ага», «угу» included.

/// Latin words that, alone in a reply, are noise in Ukrainian speech (lower case, hyphens and repeats folded).
const NOISE: &[&str] = &[
    "mmhmm", "mhm", "mm", "hmm", "hm", "uhhuh", "uhuh", "uh", "um", "umm", "ah", "oh", "no", "okay", "ok", "yeah", "ha",
    "haha", "huh",
];

/// Folds a word for the list: lower case, letters only, a letter run three or more long cut to two
/// («Mmmm» = «mm», «Hmmm» = «hmm»).
fn fold(w: &str) -> String {
    let mut out = String::new();
    let mut last = None;
    let mut run = 0;
    for c in w.chars().filter(|c| c.is_alphabetic()).flat_map(char::to_lowercase) {
        run = if Some(c) == last { run + 1 } else { 1 };
        last = Some(c);
        if run <= 2 {
            out.push(c);
        }
    }
    out
}

/// True when the reply has words and every one of them is noise.
pub fn only_noise(text: &str) -> bool {
    let words: Vec<String> = text
        // «Mm-hmm» and «Uh-huh» are one sound each: hyphens join, the rest splits
        .split(|c: char| !(c.is_alphabetic() || c == '-'))
        .map(fold)
        .filter(|w| !w.is_empty())
        .collect();
    !words.is_empty() && words.iter().all(|w| NOISE.contains(&w.as_str()))
}

/// The reply, or an empty one when it is only noise (an empty reply is not written).
pub fn clean(text: String) -> String {
    if only_noise(&text) { String::new() } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_alone_is_dropped() {
        for t in [
            "Mm-hmm.", "Uh-huh.", "No.", "Okay.", "OK", "mm", "Mmm.", "Hmm?", "Mhm", "Uh, um.", "Mm-hmm. Mm-hmm.",
            "No, no.", "Okay. Okay.", " Uh-huh ", "Mm-hmmm", "Oh.", "Yeah.", "Ha ha.",
        ] {
            assert!(only_noise(t), "{t:?}");
            assert_eq!(clean(t.to_string()), "");
        }
    }

    #[test]
    fn real_replies_stay() {
        for t in [
            "Так.", "Ні.", "Ага.", "Угу.", "Мгм.", "Так, так.", "Ну", "Добре.", "Окей.", "Ok, давай.", "No, я не про це.",
            "Mm-hmm, так.", "Nokia", "Hello.", "Yes.", "Okay Google", "Number one", "", "  ", "...", "123",
        ] {
            assert!(!only_noise(t), "{t:?}");
            assert_eq!(clean(t.to_string()), t);
        }
    }
}
