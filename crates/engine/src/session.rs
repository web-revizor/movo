//! tinyasr live sessions with earshot as the session's VAD.

use std::time::Instant;

use tinyasr::{Event, Files, Word};

use crate::vad;

pub struct Models(tinyasr::Models);

impl Models {
    /// `model`: the recognizer's .tzf bytes.
    pub fn load(model: &[u8], threads: usize) -> Result<Models, String> {
        let mut m = tinyasr::Models::load(Files { asr: model, vad: &[] }).map_err(str::to_string)?;
        m.set_threads(threads.max(1));
        Ok(Models(m))
    }

    /// How many threads recognition runs on from now on.
    pub fn set_threads(&mut self, threads: usize) {
        self.0.set_threads(threads.max(1));
    }

    /// `para`: tinypar's .tpar bytes: long texts get line and paragraph breaks at the end of a session; None: none.
    pub fn set_paragraphs(&mut self, para: Option<&[u8]>) -> Result<(), String> {
        self.0.set_para(para).map_err(str::to_string)
    }

    pub fn langs(&self) -> Vec<String> {
        self.0.langs().into_iter().map(str::to_string).collect()
    }

    pub fn inner(&self) -> &tinyasr::Models {
        &self.0
    }
}

/// The text heard so far; its first `sure` bytes are final words plus the full-context re-decode of the open
/// sentence, the rest is the streaming pass's newest guess.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Update {
    pub text: String,
    pub sure: usize,
}

impl Update {
    pub fn parts(&self) -> (&str, &str) {
        self.text.split_at(self.sure)
    }
}

/// Feed 16 kHz audio with push(); finish() gives the final text.
/// langs: one fixes the language; several: each re-decode runs in each and keeps the surest, starting in the first.
/// wall_clock: re-decodes are spaced by the time they really took (live use); false: by an estimate, so the same
/// audio always gives the same text (comparisons).
pub struct Session<'m> {
    s: tinyasr::Session<'m>,
    t: Transcript,
}

impl<'m> Session<'m> {
    pub fn new(m: &'m Models, langs: &[&str], beam: usize, wall_clock: bool) -> Session<'m> {
        let mut v = vad::Stream::new();
        let start = Instant::now();
        let opt = tinyasr::Options {
            start_lang: langs.first().copied().unwrap_or("").into(),
            clock: if wall_clock { Some(Box::new(move || start.elapsed().as_secs_f64())) } else { None },
            beam: if beam == 0 { tinyasr::DEFAULT_BEAM } else { beam },
            vad: Some(Box::new(move |x: &[f32]| v.chunk(x))),
            ..Default::default()
        };
        Session { s: tinyasr::Session::new(&m.0, langs, opt), t: Transcript::default() }
    }

    pub fn push(&mut self, pcm: &[f32]) -> Update {
        let ev = self.s.push(pcm);
        self.t.take(ev)
    }

    pub fn finish(mut self) -> String {
        let ev = self.s.finish();
        self.t.take(ev).text
    }
}

pub fn join(words: &[Word]) -> String {
    let mut s = String::new();
    for w in words {
        if !s.is_empty() && !w.join {
            s.push(' ');
        }
        s.push_str(&w.text);
    }
    s
}

#[derive(Default)]
struct Transcript {
    words: Vec<Word>,
    partial: Vec<Word>,
    open: usize, // leading words of `partial` from the full-context re-decode
}

impl Transcript {
    fn take(&mut self, ev: Vec<Event>) -> Update {
        for e in ev {
            match e {
                Event::Commit(w) => {
                    self.words.extend(w);
                    self.partial.clear();
                    self.open = 0;
                }
                Event::Partial { open, tail } => {
                    self.open = open.len();
                    self.partial = open.into_iter().chain(tail).collect();
                }
                // the whole text again, with line and paragraph breaks as words of their own
                Event::Replace(w) => {
                    self.words = w;
                    self.partial.clear();
                    self.open = 0;
                }
                _ => {}
            }
        }
        let all: Vec<Word> = self.words.iter().chain(&self.partial).cloned().collect();
        let text = join(&all);
        let sure = join(&all[..self.words.len() + self.open]);
        let sure = if text.starts_with(&sure) { sure.len() } else { 0 };
        Update { text, sure }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(text: &str, join: bool) -> Word {
        Word { text: text.into(), start: 0.0, end: 0.0, join }
    }

    #[test]
    fn join_spaces_words_but_not_joined_pieces() {
        assert_eq!(join(&[w("при", false), w("віт", true), w(",", true), w("світе", false)]), "привіт, світе");
    }

    #[test]
    fn sure_part_is_commits_and_open_sentence() {
        let mut t = Transcript::default();
        let u = t.take(vec![Event::Commit(vec![w("Добрий", false), w("день.", false)])]);
        assert_eq!(u.parts(), ("Добрий день.", ""));
        let u = t.take(vec![Event::Partial { open: vec![w("Як", false)], tail: vec![w("справи", false)] }]);
        assert_eq!(u.parts(), ("Добрий день. Як", " справи"));
    }

    #[test]
    fn a_replace_gives_the_text_with_its_breaks() {
        let mut t = Transcript::default();
        t.take(vec![Event::Commit(vec![w("Перше.", false)]), Event::Commit(vec![w("Друге.", false)])]);
        let u = t.take(vec![Event::Replace(vec![w("Перше.", false), w("\n\n", true), w("Друге.", true)])]);
        assert_eq!(u.parts(), ("Перше.\n\nДруге.", ""));
    }

    #[test]
    fn a_commit_replaces_the_partial() {
        let mut t = Transcript::default();
        t.take(vec![Event::Partial { open: vec![], tail: vec![w("чернетка", false)] }]);
        let u = t.take(vec![Event::Commit(vec![w("Готово.", false)])]);
        assert_eq!(u.parts(), ("Готово.", ""));
    }
}
