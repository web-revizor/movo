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
    pub parts: Vec<(Part, String)>,
}

impl Change {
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
        let mut add = |part: Part, w: &str| match parts.last_mut() {
            Some(p) if p.0 == part => p.1 = format!("{} {w}", p.1),
            _ => parts.push((part, w.to_string())),
        };
        let range = new_words[line].clone();
        let mut heard: Vec<(Who, usize)> = vec![];
        if range.clone().all(|j| m.of_new[j].is_none()) {
            // said at the same time with no word in common: one line heard differently
            let at = gone.iter().position(|&g| (old[g].who == Who::Me) == (l.who == Who::Me) && together(old, g, new, line));
            if let Some(g) = at.map(|at| gone.remove(at)) {
                old_words[g].clone().for_each(|i| add(Part::Removed, &m.old[i].raw));
                heard.push((old[g].who, 1));
            }
            range.for_each(|j| add(Part::Added, &m.new[j].raw));
        } else {
            let mut fresh: Vec<usize> = vec![];
            for j in range {
                let Some(i) = m.of_new[j] else {
                    fresh.push(j);
                    continue;
                };
                before.remove(&j).into_iter().flatten().for_each(|i| add(Part::Removed, &m.old[i].raw));
                fresh.drain(..).for_each(|j| add(Part::Added, &m.new[j].raw));
                add(Part::Same, &m.new[j].raw);
                after.remove(&j).into_iter().flatten().for_each(|i| add(Part::Removed, &m.old[i].raw));
                let who = old[m.old[i].line].who;
                match heard.iter_mut().find(|h| h.0 == who) {
                    Some(h) => h.1 += 1,
                    None => heard.push((who, 1)),
                }
            }
            fresh.into_iter().for_each(|j| add(Part::Added, &m.new[j].raw));
        }
        let was = heard.iter().max_by_key(|h| h.1).map(|h| h.0);
        let voice = m.voices.get(&crate::view::speaker_key(l.who)).copied().unwrap_or(l.who);
        out.push(Change { start: l.start, end: end(new, line), old: was, new: Some(l.who), moved: was.is_some_and(|w| w != voice), parts });
    }
    for g in gone {
        let l = &old[g];
        let line = Change { start: l.start, end: end(old, g), old: Some(l.who), new: None, moved: false, parts: vec![(Part::Removed, l.text.clone())] };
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
}
