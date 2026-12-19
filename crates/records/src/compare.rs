//! Another pass of a record that already has its text: the new text waits beside it in `new.json` until the user
//! chooses one, and the two are compared word by word.

use std::collections::{BTreeMap, HashMap};

use crate::folder::{Meta, Record, State, write_atomic};
use crate::markdown::{Line, Who};

const FILE: &str = "new.json";

/// The text of another pass, not chosen yet, and what it says of itself (`Meta`: the pass's own fields only).
#[derive(Clone, Debug, PartialEq)]
pub struct New {
    pub markdown: String,
    pub meta: Meta,
}

impl New {
    pub fn lines(&self) -> Vec<Line> {
        crate::view::parse_markdown(&self.markdown).1
    }
}

/// The new text waiting for the user's choice; none while the record is in work.
pub fn waiting(rec: &Record) -> Option<New> {
    if rec.unfinished() {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(rec.dir.join(FILE)).ok()?).ok()?;
    Some(New { markdown: v["markdown"].as_str()?.to_string(), meta: Meta::from_json(&v["meta"].to_string())? })
}

/// Whether a new text waits, without reading it.
pub fn is_waiting(rec: &Record) -> bool {
    !rec.unfinished() && rec.dir.join(FILE).is_file()
}

pub(crate) fn keep(rec: &Record, new: &New) -> Result<(), String> {
    let meta: serde_json::Value = serde_json::from_str(&new.meta.to_json()).map_err(|e| e.to_string())?;
    let v = serde_json::json!({ "markdown": new.markdown, "meta": meta });
    write_atomic(&rec.dir.join(FILE), v.to_string().as_bytes())
}

/// The new text becomes the record's; a name given to a speaker goes to the same voice in it.
pub fn take(rec: &mut Record) -> Result<(), String> {
    let Some(new) = waiting(rec) else { return Ok(()) };
    let (old, lines) = (crate::view::text(rec).1, new.lines());
    let (names, people) = (names_in(&rec.meta, &old, &lines), with_voices(&rec.meta.people, &old, &lines));
    write_atomic(&rec.dir.join("record.md"), new.markdown.as_bytes())?;
    rec.update_meta(|m| {
        m.names = names;
        m.people = people;
        m.take_pass(&new.meta);
    })?;
    drop_new(rec)
}

/// What of one changed line stays as in the old text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pick {
    /// its place in `changes`
    pub change: usize,
    pub speaker: bool,
    /// numbers of its corrections (`Change::corrections`)
    pub corrections: Vec<usize>,
}

/// The new text with `picks` of the old one becomes the record's.
pub fn take_some(rec: &mut Record, picks: &[Pick]) -> Result<(), String> {
    let Some(new) = waiting(rec) else { return Ok(()) };
    let (old, lines) = (crate::view::text(rec).1, new.lines());
    let voices = Voices::of(&rec.meta, &old, &lines);
    let none = Pick::default();
    let mixed: Vec<Line> = changes(&old, &lines)
        .iter()
        .enumerate()
        .filter_map(|(i, c)| c.line(picks.iter().find(|p| p.change == i).unwrap_or(&none), &voices))
        .collect();
    let heard: Vec<String> = crate::markdown::heard(&mixed).into_iter().filter(|w| *w != Who::Me).map(crate::view::speaker_key).collect();
    let title = crate::view::parse_markdown(&new.markdown).0;
    write_atomic(&rec.dir.join("record.md"), crate::markdown::record_markdown(&title, &mixed).as_bytes())?;
    // a voice only the lines left out had is not in the text
    let there = |k: &String| !k.starts_with("speaker:") || heard.contains(k);
    rec.update_meta(|m| {
        m.take_pass(&new.meta);
        m.speakers = heard.len() as u32;
        m.names = voices.names.into_iter().filter(|(k, _)| there(k)).collect();
        m.people = voices.people.into_iter().filter(|(k, _)| there(k)).collect();
    })?;
    drop_new(rec)
}

/// The voices of both texts in one numbering, the new text's; those it does not have come after them.
pub struct Voices {
    pub names: BTreeMap<String, String>,
    pub people: BTreeMap<String, u32>,
    of_old: Vec<(Who, Who)>,
}

impl Voices {
    pub fn of(meta: &Meta, old: &[Line], new: &[Line]) -> Voices {
        let key = crate::view::speaker_key;
        let same = Matched::of(old, new).voices;
        let mut out = Voices { names: names_in(meta, old, new), people: with_voices(&meta.people, old, new), of_old: vec![] };
        let now = crate::markdown::heard(new);
        let mut last = now.iter().map(|w| if let Who::Speaker(n) = w { *n } else { 0 }).max().unwrap_or(0);
        for w in crate::markdown::heard(old) {
            let found = now.iter().copied().find(|n| *n != Who::Me && same.get(&key(*n)) == Some(&w));
            let to = match (w, found) {
                (Who::Me, _) => Who::Me,
                (_, Some(n)) => n,
                (Who::Them, None) => Who::Them,
                (Who::Speaker(_), None) => {
                    last += 1;
                    let to = Who::Speaker(last);
                    if let Some(n) = meta.names.get(&key(w)) {
                        out.names.insert(key(to), n.clone());
                    }
                    if let Some(p) = meta.people.get(&key(w)) {
                        out.people.insert(key(to), *p);
                    }
                    to
                }
            };
            out.of_old.push((w, to));
        }
        out
    }

    /// A voice of the old text in the common numbering.
    pub fn now(&self, old: Who) -> Who {
        self.of_old.iter().find(|v| v.0 == old).map_or(old, |v| v.1)
    }
}

/// The record keeps its text; the new one is deleted.
pub fn drop_new(rec: &Record) -> Result<(), String> {
    let p = rec.dir.join(FILE);
    match std::fs::remove_file(&p) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {e}", p.display())),
        _ => Ok(()),
    }
}

/// The user has seen that another pass wrote the same text.
pub fn same_seen(rec: &mut Record) -> Result<(), String> {
    rec.update_meta(|m| m.same = false)
}

/// The speakers' names as the new text has them.
pub fn names_in(meta: &Meta, old: &[Line], new: &[Line]) -> BTreeMap<String, String> {
    with_voices(&meta.names, old, new)
}

/// What is known of the speakers (by `speaker_key`), each kept with the same voice in the new text.
fn with_voices<T: Clone>(known: &BTreeMap<String, T>, old: &[Line], new: &[Line]) -> BTreeMap<String, T> {
    let key = crate::view::speaker_key;
    let voices = Matched::of(old, new).voices;
    let mut out: BTreeMap<String, T> = known.iter().filter(|(k, _)| !k.starts_with("speaker:")).map(|(k, v)| (k.clone(), v.clone())).collect();
    for (now, before) in voices {
        if now.starts_with("speaker:")
            && matches!(before, Who::Speaker(_))
            && let Some(v) = known.get(&key(before))
        {
            out.insert(now, v.clone());
        }
    }
    out
}

impl Record {
    /// Its pass ended without a text (`state`: Stopped or Failed); a record that had its text before has it still.
    pub fn pass_left(&mut self, state: State) -> Result<(), String> {
        self.update_meta(|m| {
            m.state = if m.again { State::Done } else { state };
            m.again = false;
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Same,
    Removed,
    Added,
}

/// A line of the two texts together.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub start: f64,
    pub end: f64,
    /// who says it in the text before; none: the line is new
    pub old: Option<Who>,
    /// who says it in the new text; none: the line is gone
    pub new: Option<Who>,
    /// the new text gives it to another voice (not only another number of the same voice)
    pub moved: bool,
    /// a run of parts that are not `Same` is one correction
    pub parts: Vec<(Part, String)>,
    /// each `Same` part as the old text writes it (its capitals and punctuation); "" for the others
    was: Vec<String>,
}

impl Change {
    /// The line with what `pick` leaves of the old text; none when nothing of it is left.
    fn line(&self, pick: &Pick, voices: &Voices) -> Option<Line> {
        let (mut number, mut inside, mut all_old) = (0, false, true);
        let numbers: Vec<Option<usize>> = self
            .parts
            .iter()
            .map(|(p, _)| {
                if *p == Part::Same {
                    number += usize::from(inside);
                    inside = false;
                    return None;
                }
                inside = true;
                all_old &= pick.corrections.contains(&number);
                Some(number)
            })
            .collect();
        all_old &= numbers.iter().any(Option::is_some) || pick.speaker;
        let text: Vec<&str> = (self.parts.iter().zip(&self.was).zip(numbers))
            .filter_map(|(((p, t), was), n)| match (p, n.is_some_and(|n| pick.corrections.contains(&n))) {
                (Part::Same, _) if all_old => Some(was.as_str()),
                (Part::Same, _) | (Part::Removed, true) | (Part::Added, false) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        let who = match (self.old, self.new) {
            (Some(w), None) => voices.now(w),
            (Some(w), Some(_)) if self.moved && pick.speaker => voices.now(w),
            (_, Some(w)) => w,
            (None, None) => return None,
        };
        (!text.is_empty()).then(|| Line { start: self.start, end: Some(self.end), who, text: text.join(" ") })
    }

    pub fn edited(&self) -> bool {
        self.old.is_some() && self.new.is_some() && self.parts.iter().any(|p| p.0 != Part::Same)
    }

    pub fn same(&self) -> bool {
        self.old.is_some() && self.new.is_some() && !self.moved && !self.edited()
    }
}

/// A word of a text: how it is written, how it is compared (case and punctuation not counted), about when it is said.
struct Word {
    raw: String,
    key: String,
    at: f64,
    line: usize,
    mine: bool,
}

fn words(lines: &[Line]) -> Vec<Word> {
    let mut out: Vec<Word> = vec![];
    for (line, l) in lines.iter().enumerate() {
        let first = out.len();
        for raw in l.text.split_whitespace() {
            let key: String = crate::search::fold(raw).chars().filter(|c| c.is_alphanumeric()).collect();
            // a dash on its own belongs to the word before it
            if key.is_empty() && out.len() > first {
                let w = out.len() - 1;
                out[w].raw = format!("{} {raw}", out[w].raw);
                continue;
            }
            out.push(Word { raw: raw.into(), key: if key.is_empty() { raw.into() } else { key }, at: 0.0, line, mine: l.who == Who::Me });
        }
        let n = (out.len() - first).max(1) as f64;
        let long = end(lines, line) - l.start;
        for (i, w) in out[first..].iter_mut().enumerate() {
            w.at = l.start + long * i as f64 / n;
        }
    }
    out
}

/// When line `i` ends, or the next one starts where that was not kept.
fn end(lines: &[Line], i: usize) -> f64 {
    lines[i].end.unwrap_or_else(|| lines.get(i + 1).map_or(lines[i].start + 5.0, |n| n.start)).max(lines[i].start)
}

/// Where each line's words are among `words`.
fn ranges(words: &[Word], lines: usize) -> Vec<std::ops::Range<usize>> {
    let mut out = vec![0..0; lines];
    for (i, w) in words.iter().enumerate() {
        let r = &mut out[w.line];
        *r = if r.end == r.start { i..i + 1 } else { r.start..i + 1 };
    }
    out
}

/// Which words of the two texts are the same ones.
struct Matched {
    old: Vec<Word>,
    new: Vec<Word>,
    /// for each new word its old one, and the other way round
    of_new: Vec<Option<usize>>,
    of_old: Vec<Option<usize>>,
    /// new speaker key → the same voice before
    voices: HashMap<String, Who>,
}

impl Matched {
    fn of(a: &[Line], b: &[Line]) -> Matched {
        let (old, new) = (words(a), words(b));
        let mut m = Matched { of_new: vec![None; new.len()], of_old: vec![None; old.len()], old, new, voices: HashMap::new() };
        // each side on its own: the streams overlap in time
        for mine in [true, false] {
            for (i, j) in chain(&m.old, &m.new, mine) {
                m.of_old[i] = Some(j);
                m.of_new[j] = Some(i);
            }
        }
        // a few common words do not make two lines the same one
        let mut shared: HashMap<(usize, usize), usize> = HashMap::new();
        for (j, i) in m.of_new.iter().enumerate().filter_map(|(j, i)| Some((j, (*i)?))) {
            *shared.entry((m.old[i].line, m.new[j].line)).or_default() += 1;
        }
        let (in_old, in_new) = (ranges(&m.old, a.len()), ranges(&m.new, b.len()));
        for j in 0..m.new.len() {
            if let Some(i) = m.of_new[j] {
                let (la, lb) = (m.old[i].line, m.new[j].line);
                if shared[&(la, lb)] * 4 < in_old[la].len().min(in_new[lb].len()) {
                    m.of_new[j] = None;
                    m.of_old[i] = None;
                }
            }
        }
        m.pair_voices(a, b);
        m
    }

    /// The voices that say the most words in common are one voice.
    fn pair_voices(&mut self, a: &[Line], b: &[Line]) {
        let mut common: Vec<((Who, Who), usize)> = vec![];
        for (i, j) in self.of_new.iter().enumerate().filter_map(|(j, i)| Some(((*i)?, j))) {
            let pair = (a[self.old[i].line].who, b[self.new[j].line].who);
            match common.iter_mut().find(|c| c.0 == pair) {
                Some(c) => c.1 += 1,
                None => common.push((pair, 1)),
            }
        }
        common.sort_by_key(|c| std::cmp::Reverse(c.1));
        for ((before, now), _) in common {
            let now = crate::view::speaker_key(now);
            if !self.voices.contains_key(&now) && !self.voices.values().any(|v| *v == before) {
                self.voices.insert(now, before);
            }
        }
    }
}

/// The longest run of equal words in order, of one side (`mine`), said at about the same time; nearer ones first.
fn chain(old: &[Word], new: &[Word], mine: bool) -> Vec<(usize, usize)> {
    const NEAR_S: f64 = 4.0;
    let mut places: HashMap<&str, Vec<usize>> = HashMap::new();
    for (j, w) in new.iter().enumerate().filter(|(_, w)| w.mine == mine) {
        places.entry(&w.key).or_default().push(j);
    }
    // the best run ending at or before each new word: a Fenwick tree of (score, its last link)
    let mut tree: Vec<(f64, Option<usize>)> = vec![(0.0, None); new.len() + 1];
    let mut links: Vec<(usize, usize, Option<usize>)> = vec![];
    for (i, w) in old.iter().enumerate().filter(|(_, w)| w.mine == mine) {
        let found: Vec<(usize, f64, Option<usize>)> = places
            .get(w.key.as_str())
            .into_iter()
            .flatten()
            .filter(|&&j| (new[j].at - w.at).abs() <= NEAR_S)
            .map(|&j| {
                let (mut best, mut k) = ((0.0, None), j);
                while k > 0 {
                    if tree[k].0 > best.0 {
                        best = tree[k];
                    }
                    k -= k.isolate_lowest_one();
                }
                (j, best.0 + 1.0 + 0.5 * (1.0 - (new[j].at - w.at).abs() / NEAR_S), best.1)
            })
            .collect();
        for (j, score, before) in found {
            links.push((i, j, before));
            let mut k = j + 1;
            while k < tree.len() {
                if score > tree[k].0 {
                    tree[k] = (score, Some(links.len() - 1));
                }
                k += k.isolate_lowest_one();
            }
        }
    }
    let mut at = tree.iter().fold((0.0, None), |b, t| if t.0 > b.0 { *t } else { b }).1;
    let mut out = vec![];
    while let Some(l) = at {
        out.push((links[l].0, links[l].1));
        at = links[l].2;
    }
    out
}

/// The new text's lines with the words it changed, and the lines it no longer has, by time.
pub fn changes(old: &[Line], new: &[Line]) -> Vec<Change> {
    let m = Matched::of(old, new);
    let (old_words, new_words) = (ranges(&m.old, old.len()), ranges(&m.new, new.len()));
    // the words gone, beside the word kept next to them in their line; the lines with no word kept
    let mut before: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut after: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut gone: Vec<usize> = vec![];
    for (line, range) in old_words.iter().enumerate() {
        let Some(first) = range.clone().find_map(|i| m.of_old[i]) else {
            gone.push(line);
            continue;
        };
        let mut last = None;
        for i in range.clone() {
            match (m.of_old[i], last) {
                (Some(j), _) => last = Some(j),
                (None, Some(j)) => after.entry(j).or_default().push(i),
                (None, None) => before.entry(first).or_default().push(i),
            }
        }
    }
    let mut out: Vec<Change> = vec![];
    for (line, l) in new.iter().enumerate() {
        let mut parts: Vec<(Part, String)> = vec![];
        let mut spelled: Vec<String> = vec![];
        let mut put = |part: Part, w: &str, was: &str| match (parts.last_mut(), spelled.last_mut()) {
            (Some(p), Some(s)) if p.0 == part => {
                p.1 = format!("{} {w}", p.1);
                if part == Part::Same {
                    *s = format!("{s} {was}");
                }
            }
            _ => {
                parts.push((part, w.to_string()));
                spelled.push(was.to_string());
            }
        };
        let range = new_words[line].clone();
        let mut heard: Vec<(Who, usize)> = vec![];
        if range.clone().all(|j| m.of_new[j].is_none()) {
            // said at the same time with no word in common: one line heard differently
            let at = gone.iter().position(|&g| (old[g].who == Who::Me) == (l.who == Who::Me) && together(old, g, new, line));
            if let Some(g) = at.map(|at| gone.remove(at)) {
                old_words[g].clone().for_each(|i| put(Part::Removed, &m.old[i].raw, ""));
                heard.push((old[g].who, 1));
            }
            range.for_each(|j| put(Part::Added, &m.new[j].raw, ""));
        } else {
            let mut fresh: Vec<usize> = vec![];
            for j in range {
                let Some(i) = m.of_new[j] else {
                    fresh.push(j);
                    continue;
                };
                before.remove(&j).into_iter().flatten().for_each(|i| put(Part::Removed, &m.old[i].raw, ""));
                fresh.drain(..).for_each(|j| put(Part::Added, &m.new[j].raw, ""));
                put(Part::Same, &m.new[j].raw, &m.old[i].raw);
                after.remove(&j).into_iter().flatten().for_each(|i| put(Part::Removed, &m.old[i].raw, ""));
                let who = old[m.old[i].line].who;
                match heard.iter_mut().find(|h| h.0 == who) {
                    Some(h) => h.1 += 1,
                    None => heard.push((who, 1)),
                }
            }
            fresh.into_iter().for_each(|j| put(Part::Added, &m.new[j].raw, ""));
        }
        let was = heard.iter().max_by_key(|h| h.1).map(|h| h.0);
        let voice = m.voices.get(&crate::view::speaker_key(l.who)).copied().unwrap_or(l.who);
        out.push(Change { start: l.start, end: end(new, line), old: was, new: Some(l.who), moved: was.is_some_and(|w| w != voice), parts, was: spelled });
    }
    for g in gone {
        let l = &old[g];
        let line = Change { start: l.start, end: end(old, g), old: Some(l.who), new: None, moved: false, parts: vec![(Part::Removed, l.text.clone())], was: vec![String::new()] };
        let at = out.iter().position(|c| c.start > l.start).unwrap_or(out.len());
        out.insert(at, line);
    }
    out
}

/// The two lines share at least half the time of the longer one.
fn together(old: &[Line], a: usize, new: &[Line], b: usize) -> bool {
    let (ends, starts) = ((end(old, a), end(new, b)), (old[a].start, new[b].start));
    let both = ends.0.min(ends.1) - starts.0.max(starts.1);
    both > 0.0 && both * 2.0 >= (ends.0 - starts.0).max(ends.1 - starts.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(start: f64, who: Who, text: &str) -> Line {
        Line { start, end: Some(start + 5.0), who, text: text.into() }
    }

    /// «~gone~ +added+ kept», the way a test reads a line.
    fn shown(c: &Change) -> String {
        let part = |(p, t): &(Part, String)| match p {
            Part::Same => t.clone(),
            Part::Removed => format!("~{t}~"),
            Part::Added => format!("+{t}+"),
        };
        c.parts.iter().map(part).collect::<Vec<_>>().join(" ")
    }

    const A: Who = Who::Speaker(1);
    const B: Who = Who::Speaker(2);

    #[test]
    fn words_changed_lines_gone_and_lines_added() {
        let old = [
            line(0.0, Who::Me, "Добрий день, усі на зв'язку?"),
            line(6.0, A, "Збірку закінчили, інсталятор перевірив на двох машин."),
            line(7.0, Who::Me, "Збірку закінчили"),
            line(20.0, A, "У мене є чистий вікно."),
        ];
        let new = [
            line(0.0, Who::Me, "добрий день усі на зв’язку"),
            line(6.0, A, "Збірку закінчили, інсталятор перевірили на двох машинах."),
            line(20.0, A, "У мене є чистий Windows — C:\\Звіти \"нові\"."),
            line(30.0, Who::Me, "Добре, домовились."),
        ];
        let c = changes(&old, &new);
        assert_eq!(c.iter().map(shown).collect::<Vec<_>>(), [
            "добрий день усі на зв’язку",
            "Збірку закінчили, інсталятор ~перевірив~ +перевірили+ на двох ~машин.~ +машинах.+",
            "~Збірку закінчили~",
            "У мене є чистий ~вікно.~ +Windows — C:\\Звіти \"нові\".+",
            "+Добре, домовились.+",
        ]);
        assert_eq!(c.iter().map(|c| (c.same(), c.edited(), c.old.is_some(), c.new.is_some())).collect::<Vec<_>>(), [
            (true, false, true, true),
            (false, true, true, true),
            (false, false, true, false),
            (false, true, true, true),
            (false, false, false, true),
        ]);
    }

    #[test]
    fn words_changed_at_the_start_of_a_line_show_the_old_ones_first() {
        let c = changes(&[line(0.0, A, "вони прийшли вчора ввечері")], &[line(0.0, A, "вона прийшла вчора ввечері")]);
        assert_eq!(shown(&c[0]), "~вони прийшли~ +вона прийшла+ вчора ввечері");
    }

    #[test]
    fn a_line_split_by_the_new_pass_is_not_a_change() {
        let old = [line(0.0, A, "перша думка тут і друга думка там")];
        let new = [Line { end: Some(2.5), ..line(0.0, A, "перша думка тут") }, Line { end: Some(5.0), ..line(2.5, A, "і друга думка там") }];
        assert!(changes(&old, &new).iter().all(Change::same));
    }

    #[test]
    fn voices_numbered_the_other_way_round_are_the_same_voices() {
        let old = [line(0.0, A, "раз два три чотири"), line(6.0, B, "п'ять шість сім вісім"), line(12.0, A, "дев'ять десять")];
        let mut new = [line(0.0, B, "раз два три чотири"), line(6.0, A, "п'ять шість сім вісім"), line(12.0, B, "дев'ять десять")];
        assert!(changes(&old, &new).iter().all(Change::same));
        new[2].who = A;
        let c = changes(&old, &new);
        assert_eq!(c.iter().map(|c| c.moved).collect::<Vec<_>>(), [false, false, true]);
    }

    #[test]
    fn nothing_in_common_at_the_same_time_is_one_line_heard_differently() {
        let c = changes(&[line(0.0, A, "абв где")], &[line(0.0, A, "жзи клм")]);
        assert_eq!(c.iter().map(shown).collect::<Vec<_>>(), ["~абв где~ +жзи клм+"]);
        let c = changes(&[line(0.0, A, "абв где")], &[line(60.0, A, "абв где")]);
        assert_eq!(c.len(), 2, "the same words a minute later are another line");
        let c = changes(&[line(0.0, Who::Me, "абв где")], &[line(0.0, A, "абв где")]);
        assert_eq!(c.len(), 2, "the user and the other side are never one line");
    }

    #[test]
    fn no_word_of_either_text_is_lost_and_hours_take_moments() {
        let said = ["так", "ні", "і", "добре", "реліз", "завтра", "вікно", "машина", "текст", "запис"];
        let mut seed = 7u64;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % n
        };
        let mut text = |i: usize, wrong: bool| -> Line {
            let t: Vec<&str> = (0..8).map(|k| if wrong && next(6) == 0 { said[next(10)] } else { said[(i * 7 + k * 3) % 10] }).collect();
            line(i as f64 * 5.0, [Who::Me, A, B][i % 3], &t.join(" "))
        };
        let old: Vec<Line> = (0..4000).map(|i| text(i, false)).collect();
        let new: Vec<Line> = (0..4000).map(|i| text(i, true)).collect();
        let began = std::time::Instant::now();
        let c = changes(&old, &new);
        assert!(began.elapsed().as_secs() < 5, "{:?}", began.elapsed());
        let count = |lines: &[Line]| lines.iter().map(|l| l.text.split(' ').count()).sum::<usize>();
        let side = |p: Part| c.iter().flat_map(|c| &c.parts).filter(|q| q.0 == Part::Same || q.0 == p).map(|q| q.1.split(' ').count()).sum::<usize>();
        assert_eq!((side(Part::Removed), side(Part::Added)), (count(&old), count(&new)));
    }

    #[test]
    fn empty_texts() {
        assert!(changes(&[], &[]).is_empty());
        assert_eq!(changes(&[line(0.0, A, "а")], &[]).len(), 1);
        assert_eq!(changes(&[], &[line(0.0, A, "а")]).len(), 1);
    }

    /// Every way to pick of a line: nothing, all, and each correction on its own.
    #[test]
    fn a_text_of_picked_changes() {
        let old = [
            line(0.0, Who::Me, "Добрий день, Усі?"),
            line(6.0, A, "Збірку закінчили, інсталятор перевірив на двох машин."),
            line(12.0, Who::Me, "Шлях C:\\Ціна \"старий\""),
            line(20.0, B, "Тексти на сторінці і знімки екрана візьму на себе."),
            line(30.0, A, "Дякую усім за роботу сьогодні."),
        ];
        // A is the second voice now, the line of B is given to A
        let new = [
            line(0.0, Who::Me, "добрий день усі"),
            line(6.0, B, "Збірку закінчили інсталятор перевірили на двох машинах."),
            line(20.0, B, "Тексти на сторінці і знімки екрана візьму на себе."),
            line(30.0, B, "Дякую усім за роботу сьогодні."),
            line(40.0, Who::Me, "Добре."),
        ];
        let meta = Meta { names: [("speaker:1".to_string(), "Олена".to_string()), ("speaker:2".into(), "О’Ніл \"Ко\"".into())].into(), people: [("speaker:2".to_string(), 7)].into(), ..Meta::from_json(r#"{"version":1,"started":"2026-12-06T12:05:00Z","state":"done"}"#).unwrap() };
        let v = Voices::of(&meta, &old, &new);
        assert_eq!((v.now(Who::Me), v.now(A), v.now(B)), (Who::Me, B, Who::Speaker(3)));
        assert_eq!((v.names["speaker:2"].as_str(), v.names["speaker:3"].as_str(), v.people.get("speaker:3")), ("Олена", "О’Ніл \"Ко\"", Some(&7)));
        let c = changes(&old, &new);
        assert_eq!(c.iter().map(Change::same).collect::<Vec<_>>(), [true, false, false, false, true, false]);
        let said = |i: usize, speaker: bool, corrections: &[usize]| c[i].line(&Pick { change: i, speaker, corrections: corrections.into() }, &v).map(|l| (l.who, l.text));
        let is = |who, text: &str| Some((who, text.to_string()));
        assert_eq!(said(1, false, &[]), is(B, "Збірку закінчили інсталятор перевірили на двох машинах."));
        assert_eq!(said(1, false, &[0]), is(B, "Збірку закінчили інсталятор перевірив на двох машинах."));
        assert_eq!(said(1, false, &[1]), is(B, "Збірку закінчили інсталятор перевірили на двох машин."));
        assert_eq!(said(1, false, &[0, 1]), is(B, "Збірку закінчили, інсталятор перевірив на двох машин."), "the whole old line, its comma too");
        assert_eq!((said(2, false, &[]), said(2, false, &[0])), (None, is(Who::Me, "Шлях C:\\Ціна \"старий\"")));
        assert_eq!(said(3, false, &[]), is(B, "Тексти на сторінці і знімки екрана візьму на себе."));
        assert_eq!(said(3, true, &[]), is(Who::Speaker(3), "Тексти на сторінці і знімки екрана візьму на себе."));
        assert_eq!((said(5, false, &[]), said(5, false, &[0])), (is(Who::Me, "Добре."), None));

        let root = std::env::temp_dir().join(format!("movo-take-some-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let begin = || {
            let mut r = crate::create(&root, std::time::SystemTime::now()).unwrap();
            std::fs::write(r.dir.join("record.md"), crate::markdown::record_markdown("T", &old)).unwrap();
            r.update_meta(|m| (m.state, m.names, m.people) = (State::Done, meta.names.clone(), meta.people.clone())).unwrap();
            let pass = Meta { model: Some("parakeet-uk".into()), ..r.meta.clone() };
            keep(&r, &New { markdown: crate::markdown::record_markdown("Нова", &new), meta: pass }).unwrap();
            r
        };
        let mut r = begin();
        take_some(&mut r, &[Pick { change: 1, speaker: false, corrections: vec![0] }, Pick { change: 2, speaker: false, corrections: vec![0] }, Pick { change: 3, speaker: true, corrections: vec![] }, Pick { change: 5, speaker: false, corrections: vec![0] }]).unwrap();
        let (title, lines, _) = crate::view::text(&r);
        assert_eq!(title, "Нова");
        assert_eq!(lines.iter().map(|l| (l.who, l.text.as_str())).collect::<Vec<_>>(), [
            (Who::Me, "добрий день усі"),
            (B, "Збірку закінчили інсталятор перевірив на двох машинах."),
            (Who::Me, "Шлях C:\\Ціна \"старий\""),
            (Who::Speaker(3), "Тексти на сторінці і знімки екрана візьму на себе."),
            (B, "Дякую усім за роботу сьогодні."),
        ]);
        assert_eq!((lines[2].start, lines[2].end), (12.0, Some(17.0)));
        assert_eq!((r.meta.speakers, r.meta.model.as_deref(), is_waiting(&r)), (2, Some("parakeet-uk"), false));
        assert_eq!((r.meta.names.len(), r.meta.people.clone()), (2, [("speaker:3".to_string(), 7)].into()));
        // nothing picked is the whole new text, and a voice it lacks leaves no name
        let mut r = begin();
        take_some(&mut r, &[]).unwrap();
        let lines = crate::view::text(&r).1;
        assert_eq!(lines, new);
        assert_eq!((r.meta.names.keys().cloned().collect::<Vec<_>>(), r.meta.people.len()), (vec!["speaker:2".to_string()], 0));
        let _ = std::fs::remove_dir_all(&root);
    }
}
