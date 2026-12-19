//! The clean pass: after a recording stops, both streams are recognised again in file mode, the other side split by
//! voice, and the result written to `record.md`.

use crate::folder::{How, Record, State, write_atomic};
use crate::markdown::{Line, Who};
use crate::progress::{Progress, Step};
use crate::wav::{read, repair_header};
use std::sync::atomic::{AtomicBool, Ordering};
use texts::tr;

/// Text of one piece of speech (at most 20 s); None when recognition failed.
pub trait Recognize {
    fn text(&self, piece: &[f32]) -> Option<String>;
}

/// Who speaks when in the other side's stream.
pub trait Speakers {
    fn turns(&self, audio: &[f32]) -> Result<Vec<diarize::Turn>, String>;
    /// As `turns`, telling `done` (0..=1) how far it is where it can.
    fn turns_with(&self, audio: &[f32], done: &(dyn Fn(f64) + Sync)) -> Result<Vec<diarize::Turn>, String> {
        let _ = done;
        self.turns(audio)
    }
}

pub struct PassOptions {
    pub speakers: bool,
    pub keep_audio: bool,
    /// «Я» lines that repeat what the other side says at that moment are dropped: the microphone heard the speakers
    pub drop_echo: bool,
    /// quiet streams raised before recognition, as dictation's auto gain does
    pub gain: bool,
    pub title: String,
    /// set from elsewhere: the pass stops at its next step and the record becomes Stopped, its audio kept
    pub stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// told how far the pass is
    pub progress: Option<std::sync::Arc<Progress>>,
    /// what the record keeps of its pass: the model and the languages that wrote the text, when the pass began
    /// (an imported file's decoding counts)
    pub model: Option<String>,
    pub langs: Vec<String>,
    pub began: std::time::Instant,
    /// see `Meta::fallback`; the built-in model's search width, none with another one
    pub fallback: Option<String>,
    pub beam: Option<u32>,
}

/// How a pass without an error ended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ended {
    Done,
    Stopped,
}

/// Lines of both streams by start time. `s` None: the other side is one «Вони».
pub fn lines(me: &[f32], them: &[f32], r: &dyn Recognize, s: Option<&dyn Speakers>) -> Result<Vec<Line>, String> {
    lines_told(me, them, r, s, true, engine::vad::speech_runs, &|_, _| {})
}

#[cfg(test)]
pub(crate) fn lines_by(
    me: &[f32],
    them: &[f32],
    r: &dyn Recognize,
    s: Option<&dyn Speakers>,
    runs: fn(&[f32]) -> Vec<(usize, usize)>,
) -> Result<Vec<Line>, String> {
    lines_told(me, them, r, s, true, runs, &|_, _| {})
}

/// As `lines`, telling `tell` how far each step is: recognition by the seconds of audio recognised. `drop_echo`: see
/// `PassOptions`.
fn lines_told(
    me: &[f32],
    them: &[f32],
    r: &dyn Recognize,
    s: Option<&dyn Speakers>,
    drop_echo: bool,
    runs: fn(&[f32]) -> Vec<(usize, usize)>,
    tell: &(dyn Fn(Step, f64) + Sync),
) -> Result<Vec<Line>, String> {
    const MAX_PIECE_S: f32 = 20.0; // tinyasr's file mode loses words past this
    const ECHO_SHARE: f64 = 0.6;
    // samples recognised so far of the step's whole
    let heard = std::cell::Cell::new(0usize);
    let text = |x: &[f32], range: (usize, usize), step: Step, whole: usize| -> String {
        engine::vad::cut(x, range, MAX_PIECE_S)
            .into_iter()
            .map(|(a, b)| {
                let t = r.text(&x[a..b]).unwrap_or_else(|| tr("[не розпізнано]").to_string());
                heard.set(heard.get() + (b - a));
                tell(step, heard.get() as f64 / whole.max(1) as f64);
                t
            })
            .filter(|t| !t.trim().is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    };

    // the other side: (start, end, who, text)
    let units: Vec<(usize, usize, Who)> = match s {
        Some(s) => {
            let turns = s.turns_with(them, &|d| tell(Step::Voices, d))?;
            let mut order: Vec<u32> = vec![];
            for t in &turns {
                if !order.contains(&t.speaker) {
                    order.push(t.speaker);
                }
            }
            let at = |t: f32| ((t.max(0.0) as f64 * 16000.0).round() as usize).min(them.len());
            turns
                .iter()
                .map(|t| {
                    let n = order.iter().position(|&v| v == t.speaker).unwrap_or(0) as u32 + 1;
                    (at(t.start), at(t.end), if order.len() > 1 { Who::Speaker(n) } else { Who::Them })
                })
                .filter(|(a, b, _)| a < b)
                .collect()
        }
        None => runs(them).into_iter().map(|(a, b)| (a, b, Who::Them)).collect(),
    };
    let whole: usize = units.iter().map(|u| u.1 - u.0).sum();
    tell(Step::Them, 0.0);
    let theirs: Vec<(usize, usize, Who, String)> = units
        .into_iter()
        .map(|(a, b, w)| (a, b, w, text(them, (a, b), Step::Them, whole)))
        .filter(|u| !u.3.is_empty())
        .collect();

    // «Я»: each speech run is split where the other side starts or stops speaking, so an echo of their words that
    // runs straight into the user's own reply is judged apart from it
    const MIN_PART: usize = 16000 * 3 / 10;
    let mut out: Vec<Line> = vec![];
    let mine = runs(me);
    let whole: usize = mine.iter().map(|&(a, b)| b - a).sum();
    heard.set(0);
    tell(Step::Me, 0.0);
    for (a, b) in mine {
        let mut edges: Vec<usize> = theirs
            .iter()
            .flat_map(|u| [u.0, u.1])
            .filter(|&e| e >= a + MIN_PART && e + MIN_PART <= b)
            .collect();
        edges.sort_unstable();
        edges.dedup();
        let bounds: Vec<usize> = std::iter::once(a).chain(edges).chain(std::iter::once(b)).collect();
        let mut kept: Option<(usize, usize, Vec<String>)> = None;
        for part in bounds.windows(2) {
            let (pa, pb) = (part[0], part[1]);
            let t = text(me, (pa, pb), Step::Me, whole);
            if t.is_empty() {
                continue;
            }
            let mine = words(&t);
            let heard: Vec<String> =
                theirs.iter().filter(|u| u.0 < pb && pa < u.1).flat_map(|u| words(&u.3)).collect();
            let found = mine.iter().filter(|w| heard.contains(w)).count();
            if drop_echo && !mine.is_empty() && found as f64 >= ECHO_SHARE * mine.len() as f64 {
                continue; // the microphone heard the speakers
            }
            let retained = kept.get_or_insert_with(|| (pa, pb, vec![]));
            retained.1 = pb;
            retained.2.push(t);
        }
        if let Some((start, end, texts)) = kept {
            out.push(Line { start: start as f64 / 16000.0, end: Some(end as f64 / 16000.0), who: Who::Me, text: texts.join(" ") });
        }
    }
    out.extend(theirs.into_iter().map(|(a, b, who, text)| Line { start: a as f64 / 16000.0, end: Some(b as f64 / 16000.0), who, text }));
    out.sort_by(|x, y| x.start.total_cmp(&y.start));
    Ok(out)
}

/// Lower-case words, letters only; apostrophes inside words dropped («зв'язку» = «звʼязку»).
fn words(t: &str) -> Vec<String> {
    t.to_lowercase()
        .chars()
        .filter(|c| !matches!(c, '\'' | '\u{2019}' | '\u{02BC}' | '`'))
        .collect::<String>()
        .split(|c: char| !c.is_alphabetic())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Processes a stopped recording: `record.md` written, audio deleted unless kept, state Done; on any error state
/// Failed, and when `o.stop` is set state Stopped, both with the audio kept for another pass. A record processed again
/// keeps its text: the new one waits beside it (`compare`), and an error or a stop leaves the record Done as it was.
pub fn run(rec: &mut Record, r: &dyn Recognize, s: Option<&dyn Speakers>, o: &PassOptions) -> Result<Ended, String> {
    rec.update_meta(|m| m.state = State::Processing)?;
    let res = process(rec, r, s, o);
    if res.is_err() {
        let _ = rec.pass_left(State::Failed);
    }
    res
}

const STREAMS: [&str; 2] = ["me.wav", "them.wav"];

/// A quiet microphone's speech is otherwise not found as speech at all: each stream is raised by one gain for the
/// whole of it (`engine::raise_whole`). Dictation's adaptive gain raised the line noise of the other side's long pauses
/// here, which the speaker model and the recognizer took for speech.
fn louder(x: &mut [f32]) {
    engine::raise_whole(x);
}

/// Recognition that does no more work once the pass is stopped (its pieces come back empty and are thrown away).
struct Halting<'a> {
    r: &'a dyn Recognize,
    stop: &'a AtomicBool,
}

impl Recognize for Halting<'_> {
    fn text(&self, piece: &[f32]) -> Option<String> {
        if self.stop.load(Ordering::SeqCst) { Some(String::new()) } else { self.r.text(piece) }
    }
}

fn process(rec: &mut Record, r: &dyn Recognize, s: Option<&dyn Speakers>, o: &PassOptions) -> Result<Ended, String> {
    // Older builds could remove the streams before marking the saved transcript done.
    if !rec.has_audio() && rec.dir.join("record.md").is_file() {
        rec.update_meta(|m| {
            m.audio = false;
            m.again = false;
            m.state = State::Done;
        })?;
        return Ok(Ended::Done);
    }
    let stream = |name: &str| -> Result<Vec<f32>, String> {
        let p = rec.dir.join(name);
        if !p.exists() {
            return Ok(vec![]);
        }
        repair_header(&p)?;
        read(&p)
    };
    let stopped = || o.stop.load(Ordering::SeqCst);
    // the audio stays for another pass, the draft is what the record shows
    let stop = |rec: &mut Record| {
        rec.update_meta(|m| m.audio = true)?;
        rec.pass_left(State::Stopped)?;
        Ok(Ended::Stopped)
    };
    if stopped() {
        return stop(rec);
    }
    let (mut me, mut them) = (stream(STREAMS[0])?, stream(STREAMS[1])?);
    if o.gain {
        louder(&mut me);
        if !stopped() {
            louder(&mut them);
        }
    }
    // reading and raising an hour of sound takes seconds
    if stopped() {
        return stop(rec);
    }
    let halt = Halting { r, stop: &o.stop };
    let progress = o.progress.as_deref();
    let tell = |step: Step, done: f64| {
        if let Some(p) = progress {
            p.set(step, done);
        }
    };
    let mut lines = lines_told(&me, &them, &halt, if o.speakers { s } else { None }, o.drop_echo, engine::vad::speech_runs, &tell)?;
    if o.speakers && s.is_some() && rec.meta.file.is_some() {
        // an imported file has no «Я» and no «Вони»: one voice in it is a speaker like any other
        for l in &mut lines {
            if l.who == Who::Them {
                l.who = Who::Speaker(1);
            }
        }
    }
    if stopped() {
        return stop(rec);
    }
    let markdown = crate::markdown::record_markdown(&o.title, &lines);
    let mut voices: Vec<u32> = lines.iter().filter_map(|l| if let Who::Speaker(n) = l.who { Some(n) } else { None }).collect();
    voices.sort_unstable();
    voices.dedup();
    let speakers = if voices.is_empty() { u32::from(lines.iter().any(|l| l.who == Who::Them)) } else { voices.len() as u32 };
    let audio = STREAMS.iter().any(|n| rec.dir.join(n).exists());
    let duration_s = me.len().max(them.len()) as f64 / 16000.0;
    let mut pass = rec.meta.clone();
    pass.speakers = speakers;
    pass.fallback.clone_from(&o.fallback);
    pass.processed = crate::folder::stamp(std::time::SystemTime::now());
    pass.pass_s = Some(o.began.elapsed().as_secs_f64());
    pass.model.clone_from(&o.model);
    pass.langs.clone_from(&o.langs);
    pass.how = Some(How { drop_echo: o.drop_echo, gain: o.gain, beam: o.beam });
    // the same text leaves nothing to choose
    let waits = rec.meta.again && crate::view::text(rec).1 != crate::view::parse_markdown(&markdown).1;
    if waits {
        crate::compare::keep(rec, &crate::compare::New { markdown, meta: pass.clone() })?;
    } else {
        write_atomic(&rec.dir.join("record.md"), markdown.as_bytes())?;
        crate::compare::drop_new(rec)?;
    }
    rec.update_meta(|m| {
        if !waits {
            m.take_pass(&pass);
        }
        m.same = m.again && !waits;
        m.again = false;
        m.audio = audio;
        m.discard_audio = audio && !o.keep_audio;
        m.duration_s = duration_s;
        m.state = State::Done;
    })?;
    // A restart retries cleanup if either the deletion or the metadata update fails.
    let _ = rec.discard_finished_audio();
    Ok(Ended::Done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use diarize::Turn;

    const R: f64 = 16000.0;

    /// Pieces are marked by their first sample: id / 100.
    struct Fake;
    impl Recognize for Fake {
        fn text(&self, piece: &[f32]) -> Option<String> {
            let id = (piece[0] * 100.0).round() as u32;
            Some(
                match id {
                    1 => "Добрий день",
                    2 => "Так, чути добре",
                    3 => "Почнімо",
                    10 => "Добрий день, усі на зв'язку?",
                    11 => "добрий день усі на звʼязку",
                    12 => "добрий день як справи",
                    99 => return None,
                    _ => "?",
                }
                .to_string(),
            )
        }
    }

    struct Fixed(Vec<Turn>);
    impl Speakers for Fixed {
        fn turns(&self, _: &[f32]) -> Result<Vec<Turn>, String> {
            Ok(self.0.clone())
        }
    }

    struct Broken;
    impl Speakers for Broken {
        fn turns(&self, _: &[f32]) -> Result<Vec<Turn>, String> {
            Err("model failed".into())
        }
    }

    /// Runs of non-zero samples.
    fn nonzero(x: &[f32]) -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = vec![];
        for (i, v) in x.iter().enumerate() {
            if *v != 0.0 {
                match out.last_mut() {
                    Some(l) if l.1 == i => l.1 = i + 1,
                    _ => out.push((i, i + 1)),
                }
            }
        }
        out
    }

    fn audio(len_s: f64, parts: &[(f64, f64, u32)]) -> Vec<f32> {
        let mut x = vec![0.0f32; (len_s * R) as usize];
        for &(a, b, id) in parts {
            for v in &mut x[(a * R) as usize..(b * R) as usize] {
                *v = id as f32 / 100.0;
            }
        }
        x
    }

    fn turn(start: f32, end: f32, speaker: u32) -> Turn {
        Turn { start, end, speaker }
    }

    fn who(l: &[Line]) -> Vec<Who> {
        l.iter().map(|l| l.who).collect()
    }

    #[test]
    fn lines_merge_by_start_time() {
        let me = audio(30.0, &[(4.0, 6.0, 1), (20.0, 22.0, 3)]);
        let them = audio(30.0, &[(11.0, 13.0, 2)]);
        let l = lines_by(&me, &them, &Fake, None, nonzero).unwrap();
        assert_eq!(who(&l), vec![Who::Me, Who::Them, Who::Me]);
        assert_eq!(l.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), vec!["Добрий день", "Так, чути добре", "Почнімо"]);
        assert!((l[1].start - 11.0).abs() < 0.01);
    }

    #[test]
    fn speakers_numbered_from_one_by_first_appearance() {
        let them = audio(10.0, &[(1.0, 2.0, 2), (3.0, 4.0, 2), (5.0, 6.0, 2)]);
        let s = Fixed(vec![turn(1.0, 2.0, 7), turn(3.0, 4.0, 3), turn(5.0, 6.0, 7)]);
        let l = lines_by(&[], &them, &Fake, Some(&s), nonzero).unwrap();
        assert_eq!(who(&l), vec![Who::Speaker(1), Who::Speaker(2), Who::Speaker(1)]);
    }

    #[test]
    fn one_voice_is_them() {
        let them = audio(10.0, &[(1.0, 2.0, 2), (5.0, 6.0, 2)]);
        let s = Fixed(vec![turn(1.0, 2.0, 5), turn(5.0, 6.0, 5)]);
        assert_eq!(who(&lines_by(&[], &them, &Fake, Some(&s), nonzero).unwrap()), vec![Who::Them, Who::Them]);
    }

    #[test]
    fn speakers_off_is_them() {
        let them = audio(10.0, &[(1.0, 2.0, 2), (5.0, 6.0, 3)]);
        assert_eq!(who(&lines_by(&[], &them, &Fake, None, nonzero).unwrap()), vec![Who::Them, Who::Them]);
    }

    #[test]
    fn silent_them_gives_me_lines_only() {
        let me = audio(10.0, &[(1.0, 2.0, 1)]);
        let them = vec![0.0; 10 * 16000];
        assert_eq!(who(&lines_by(&me, &them, &Fake, None, nonzero).unwrap()), vec![Who::Me]);
        assert_eq!(who(&lines_by(&me, &them, &Fake, Some(&Fixed(vec![])), nonzero).unwrap()), vec![Who::Me]);
    }

    #[test]
    fn empty_streams_give_no_lines() {
        assert!(lines_by(&[], &[], &Fake, None, nonzero).unwrap().is_empty());
        assert!(lines_by(&[], &[], &Fake, Some(&Fixed(vec![])), nonzero).unwrap().is_empty());
    }

    #[test]
    fn failed_piece_says_not_recognised() {
        let me = audio(10.0, &[(1.0, 2.0, 99)]);
        assert_eq!(lines_by(&me, &[], &Fake, None, nonzero).unwrap()[0].text, "[не розпізнано]");
    }

    #[test]
    fn long_turn_is_one_line_of_its_pieces() {
        let mut them = audio(50.0, &[(1.0, 45.0, 2)]);
        for v in &mut them[(20.0 * R) as usize..(20.5 * R) as usize] {
            *v = 0.000_01; // a quiet stretch inside the turn, not a gap
        }
        let l = lines_by(&[], &them, &Fake, Some(&Fixed(vec![turn(1.0, 45.0, 0)])), nonzero).unwrap();
        assert_eq!(l.len(), 1, "{l:?}");
        // 44 s cut into pieces of at most 20 s, their texts joined
        assert!(l[0].text.starts_with("Так, чути добре ") && l[0].text.ends_with(" Так, чути добре"), "{}", l[0].text);
    }

    #[test]
    fn echo_piece_dropped() {
        let them = audio(30.0, &[(10.0, 12.0, 10), (20.0, 22.0, 10)]);
        let me = audio(30.0, &[(10.05, 12.0, 11), (20.05, 22.0, 12)]);
        let l = lines_by(&me, &them, &Fake, None, nonzero).unwrap();
        // the first «Я» piece repeats every word (echo); the second only half of them (a real reply)
        assert_eq!(who(&l), vec![Who::Them, Who::Them, Who::Me], "{l:?}");
        assert_eq!(l[2].text, "добрий день як справи");
    }

    #[test]
    fn echo_is_kept_when_dropping_it_is_off() {
        let them = audio(30.0, &[(10.0, 12.0, 10)]);
        let me = audio(30.0, &[(10.05, 12.0, 11)]);
        let lines = |drop_echo| who(&lines_told(&me, &them, &Fake, None, drop_echo, nonzero, &|_, _| {}).unwrap());
        assert_eq!(lines(true), vec![Who::Them]);
        assert_eq!(lines(false), vec![Who::Them, Who::Me]);
    }

    #[test]
    fn echo_glued_to_own_speech_is_dropped() {
        // the microphone hears the speakers (10-12 s) and the user goes on talking right after: one speech run
        let them = audio(30.0, &[(10.0, 12.0, 10)]);
        let me = audio(30.0, &[(10.05, 12.0, 11), (12.0, 14.0, 3)]);
        let l = lines_by(&me, &them, &Fake, None, nonzero).unwrap();
        assert_eq!(who(&l), vec![Who::Them, Who::Me], "{l:?}");
        assert_eq!(l[1].text, "Почнімо");
        assert!((l[1].start - 12.0).abs() < 0.01, "{}", l[1].start);
    }

    /// What `lines_told` reported, in order.
    fn reported(me: &[f32], them: &[f32], s: Option<&dyn Speakers>) -> Vec<(Step, f64)> {
        let got = std::sync::Mutex::new(vec![]);
        lines_told(me, them, &Fake, s, true, nonzero, &|step, d| got.lock().unwrap().push((step, d))).unwrap();
        got.into_inner().unwrap()
    }

    struct Telling(Vec<Turn>);
    impl Speakers for Telling {
        fn turns(&self, _: &[f32]) -> Result<Vec<Turn>, String> {
            Ok(self.0.clone())
        }
        fn turns_with(&self, a: &[f32], done: &(dyn Fn(f64) + Sync)) -> Result<Vec<Turn>, String> {
            for d in [0.3, 0.6, 1.0] {
                done(d);
            }
            self.turns(a)
        }
    }

    #[test]
    fn progress_goes_through_the_steps_in_order_and_never_back() {
        let them = audio(60.0, &[(1.0, 25.0, 2), (30.0, 32.0, 2)]);
        let me = audio(60.0, &[(40.0, 45.0, 3), (50.0, 51.0, 1)]);
        let got = reported(&me, &them, Some(&Telling(vec![turn(1.0, 25.0, 0), turn(30.0, 32.0, 1)])));
        let order: Vec<Step> = got.iter().map(|g| g.0).fold(vec![], |mut v, s| {
            if v.last() != Some(&s) {
                v.push(s);
            }
            v
        });
        assert_eq!(order, [Step::Voices, Step::Them, Step::Me], "{got:?}");
        for w in got.windows(2) {
            if w[0].0 == w[1].0 {
                assert!(w[1].1 >= w[0].1, "went back: {got:?}");
            }
        }
        for step in [Step::Voices, Step::Them, Step::Me] {
            let last = got.iter().rev().find(|g| g.0 == step).unwrap().1;
            assert!((last - 1.0).abs() < 1e-9, "{step:?} ends whole: {got:?}");
        }
        // recognition is counted by seconds: the 24 s turn is cut in two, each piece moves the share by its length
        let them_steps: Vec<f64> = got.iter().filter(|g| g.0 == Step::Them && g.1 > 0.0).map(|g| g.1).collect();
        assert_eq!(them_steps.len(), 3, "{got:?}");
        assert!(them_steps[0] > 0.3 && them_steps[0] < 0.6, "{them_steps:?}");
    }

    #[test]
    fn nothing_to_recognise_reports_each_step_once() {
        let got = reported(&[], &[], None);
        assert_eq!(got, [(Step::Them, 0.0), (Step::Me, 0.0)]);
    }

    fn told(o: &mut PassOptions) -> std::sync::Arc<std::sync::Mutex<Vec<crate::Shown>>> {
        let seen: std::sync::Arc<std::sync::Mutex<Vec<crate::Shown>>> = Default::default();
        let s = seen.clone();
        o.progress = Some(std::sync::Arc::new(crate::Progress::new(&crate::plan(None, 1.0, 1.0, true), move |p| s.lock().unwrap().push(p))));
        seen
    }

    #[test]
    fn a_pass_with_progress_ends_done_stopped_or_failed_as_without() {
        let root = temp_root("progress");
        let mut rec = record_with_audio(&root);
        let mut o = opts(false);
        let seen = told(&mut o);
        run(&mut rec, &Fake, Some(&Fixed(vec![])), &o).unwrap();
        assert_eq!(crate::folder::list(&root)[0].meta.state, State::Done);
        assert!(seen.lock().unwrap().iter().all(|s| s.percent < 100), "100 is never shown");

        let mut rec = record_with_audio(&root);
        let mut o = opts(false);
        told(&mut o);
        o.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        run(&mut rec, &Fake, Some(&Fixed(vec![])), &o).unwrap();
        assert_eq!(crate::folder::open(&rec.dir, std::time::SystemTime::now()).unwrap().meta.state, State::Stopped);

        let mut rec = record_with_audio(&root);
        let mut o = opts(false);
        told(&mut o);
        assert!(run(&mut rec, &Fake, Some(&Broken), &o).is_err());
        assert_eq!(crate::folder::open(&rec.dir, std::time::SystemTime::now()).unwrap().meta.state, State::Failed);
        let _ = std::fs::remove_dir_all(&root);
    }

    fn temp_root(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("movo-pass-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn record_with_audio(root: &std::path::Path) -> Record {
        let rec = crate::folder::create(root, std::time::SystemTime::now()).unwrap();
        for name in ["me.wav", "them.wav"] {
            let mut w = crate::WavWriter::create(&rec.dir.join(name)).unwrap();
            w.write(&vec![0.0; 16000]).unwrap();
            w.finish().unwrap();
        }
        rec
    }

    fn opts(keep_audio: bool) -> PassOptions {
        PassOptions {
            speakers: true,
            keep_audio,
            drop_echo: true,
            gain: true,
            title: "T".into(),
            stop: Default::default(),
            progress: None,
            model: Some("tinyasr".into()),
            langs: vec!["uk".into(), "en".into()],
            began: std::time::Instant::now(),
            fallback: None,
            beam: None,
        }
    }

    #[test]
    fn another_pass_leaves_the_text_until_the_new_one_is_taken() {
        use crate::compare::{drop_new, is_waiting, take, waiting};
        let root = temp_root("again");
        let mut rec = record_with_audio(&root);
        run(&mut rec, &Fake, Some(&Fixed(vec![])), &opts(true)).unwrap();
        let first = std::fs::read(rec.dir.join("record.md")).unwrap();
        // what the record has by now: an edited text and a name given
        let given = "<!-- movo-time 0 900 -->\n`00:00:00` **Я:** Шлях «C:\\Звіти» і \"лапки\" <b class=\"x\">\n";
        std::fs::write(rec.dir.join("record.md"), format!("# T\n\n{given}")).unwrap();
        let old = std::fs::read(rec.dir.join("record.md")).unwrap();
        crate::view::rename(&mut rec, "speaker:1", "Олена").unwrap();
        let was = rec.meta.clone();
        let read = || crate::folder::list(&root).remove(0);

        // stopped, and failed: as if it had not been processed again
        rec.process_again(0).unwrap();
        assert!(read().meta.again && !is_waiting(&read()), "asked by the next start too when this one is cut short");
        let o = opts(true);
        o.stop.store(true, Ordering::SeqCst);
        assert_eq!(run(&mut rec, &Fake, None, &o), Ok(Ended::Stopped));
        assert_eq!((read().meta.state, read().meta.again, &read().meta.names), (State::Done, false, &was.names));
        rec.process_again(0).unwrap();
        struct Broken;
        impl Speakers for Broken {
            fn turns(&self, _: &[f32]) -> Result<Vec<Turn>, String> {
                Err("broken".into())
            }
        }
        assert!(run(&mut rec, &Fake, Some(&Broken), &opts(true)).is_err());
        assert_eq!((read().meta.state, read().meta.again), (State::Done, false));
        assert_eq!(std::fs::read(rec.dir.join("record.md")).unwrap(), old);

        // done: the new text waits, the record is as it was
        let other = || PassOptions { model: Some("parakeet-uk".into()), drop_echo: false, ..opts(true) };
        rec.process_again(2).unwrap();
        assert_eq!(run(&mut rec, &Fake, Some(&Fixed(vec![])), &other()), Ok(Ended::Done));
        assert_eq!(std::fs::read(rec.dir.join("record.md")).unwrap(), old);
        assert_eq!((read().meta.state, &read().meta.model, &read().meta.names, read().meta.how), (State::Done, &was.model, &was.names, was.how));
        assert!(!read().meta.same);
        let new = waiting(&read()).unwrap();
        assert_eq!(new.markdown.as_bytes(), first);
        assert_eq!((new.meta.model.as_deref(), new.meta.how.map(|h| h.drop_echo)), (Some("parakeet-uk"), Some(false)));

        // not taken: nothing of it stays
        drop_new(&rec).unwrap();
        assert!(!is_waiting(&read()) && waiting(&read()).is_none());
        assert_eq!(std::fs::read(rec.dir.join("record.md")).unwrap(), old);

        // taken: its text and what wrote it
        rec.process_again(0).unwrap();
        run(&mut rec, &Fake, Some(&Fixed(vec![])), &other()).unwrap();
        take(&mut rec).unwrap();
        assert_eq!(std::fs::read(rec.dir.join("record.md")).unwrap(), first);
        assert_eq!((read().meta.model.as_deref(), is_waiting(&read())), (Some("parakeet-uk"), false));

        // the same text once more: nothing to choose
        rec.process_again(0).unwrap();
        run(&mut rec, &Fake, Some(&Fixed(vec![])), &opts(true)).unwrap();
        assert!(!is_waiting(&read()));
        assert_eq!(read().meta.model.as_deref(), Some("tinyasr"));
        assert!(read().meta.same, "and the user hears of it");
        crate::compare::same_seen(&mut rec).unwrap();
        assert!(!read().meta.same);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_stopped_pass_keeps_the_audio_for_another() {
        let root = temp_root("stopped");
        let mut rec = record_with_audio(&root);
        std::fs::write(rec.dir.join("draft.md"), "# T (чернетка)\n\n**Я:** a\n").unwrap();
        let o = opts(false);
        o.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        run(&mut rec, &Fake, Some(&Fixed(vec![])), &o).unwrap();
        let back = crate::folder::list(&root).remove(0);
        assert_eq!(back.meta.state, State::Stopped);
        assert!(!back.unfinished(), "not passed again by itself at the next start");
        assert!(rec.dir.join("me.wav").exists() && rec.dir.join("them.wav").exists(), "kept though the setting drops audio");
        assert!(!rec.dir.join("record.md").exists() && rec.dir.join("draft.md").exists());
        assert!(back.can_retry());
        // the next pass of it runs to the end
        let mut again = back;
        run(&mut again, &Fake, Some(&Fixed(vec![])), &opts(false)).unwrap();
        assert_eq!(crate::folder::list(&root)[0].meta.state, State::Done);
        assert!(!rec.dir.join("me.wav").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_name_given_stays_through_another_pass_and_leads_the_text() {
        let root = temp_root("named");
        let mut rec = record_with_audio(&root);
        let given = "Зустріч «план» і \"бюджет\" о п'ятій ’ʼ C:\\x";
        crate::view::retitle(&mut rec, given).unwrap();
        run(&mut rec, &Fake, Some(&Fixed(vec![])), &opts(true)).unwrap();
        let mut back = crate::folder::list(&root).remove(0);
        assert_eq!(back.meta.title.as_deref(), Some(given));
        back.process_again(0).unwrap();
        run(&mut back, &Fake, Some(&Fixed(vec![])), &opts(true)).unwrap();
        let back = crate::folder::list(&root).remove(0);
        assert_eq!((back.meta.state, back.meta.title.as_deref()), (State::Done, Some(given)));
        // record.md keeps the program's heading; what is copied or saved is headed by the name
        assert!(std::fs::read_to_string(back.dir.join("record.md")).unwrap().starts_with("# T\n"));
        assert!(crate::view::render(&back, false).starts_with(&format!("# {given} · ")), "{}", crate::view::render(&back, false));
        assert!(crate::view::render(&back, true).starts_with(given));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_finished_pass_keeps_what_wrote_the_text_and_a_stopped_one_does_not() {
        let root = temp_root("details");
        let mut rec = record_with_audio(&root);
        let o = opts(true);
        o.stop.store(true, Ordering::SeqCst);
        run(&mut rec, &Fake, Some(&Fixed(vec![])), &o).unwrap();
        let m = &crate::folder::list(&root)[0].meta;
        assert_eq!((m.processed.as_deref(), m.pass_s, m.model.as_deref()), (None, None, None));
        let mut rec = crate::folder::list(&root).remove(0);
        run(&mut rec, &Fake, Some(&Fixed(vec![])), &opts(true)).unwrap();
        let m = &crate::folder::list(&root)[0].meta;
        assert!(crate::view::processed_at(m).is_some(), "{:?}", m.processed);
        assert!(m.pass_s.is_some_and(|s| (0.0..60.0).contains(&s)), "{:?}", m.pass_s);
        assert_eq!((m.model.as_deref(), m.langs.clone()), (Some("tinyasr"), vec!["uk".to_string(), "en".to_string()]));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn one_voice_of_an_imported_file_is_a_numbered_speaker() {
        let root = temp_root("imported");
        let mut rec = crate::folder::create(&root, std::time::SystemTime::now()).unwrap();
        let mut w = crate::WavWriter::create(&rec.dir.join("them.wav")).unwrap();
        w.write(&audio(3.0, &[(1.0, 2.0, 2)])).unwrap();
        w.finish().unwrap();
        let one = Fixed(vec![turn(1.0, 2.0, 4)]);
        run(&mut rec, &Fake, Some(&one), &opts(false)).unwrap();
        let recorded = crate::view::text(&rec).1;
        assert!(recorded.iter().all(|l| l.who == Who::Them), "a recording: the other side is «Вони»");
        rec.update_meta(|m| m.file = Some("x.mp3".into())).unwrap();
        let mut w = crate::WavWriter::create(&rec.dir.join("them.wav")).unwrap();
        w.write(&audio(3.0, &[(1.0, 2.0, 2)])).unwrap();
        w.finish().unwrap();
        run(&mut rec, &Fake, Some(&one), &opts(false)).unwrap();
        let lines = crate::view::text(&rec).1;
        assert!(!lines.is_empty() && lines.iter().all(|l| l.who == Who::Speaker(1)), "{lines:?}");
        assert_eq!(rec.meta.speakers, 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Stops the pass while the speaker model runs; counts the pieces recognised after that.
    struct StopsIt<'a>(&'a std::sync::atomic::AtomicBool);
    impl Speakers for StopsIt<'_> {
        fn turns(&self, _: &[f32]) -> Result<Vec<Turn>, String> {
            self.0.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(vec![turn(0.0, 0.9, 1)])
        }
    }
    struct Counts(std::cell::Cell<u32>);
    impl Recognize for Counts {
        fn text(&self, _: &[f32]) -> Option<String> {
            self.0.set(self.0.get() + 1);
            Some("слово".into())
        }
    }

    #[test]
    fn stopping_midway_recognises_nothing_more() {
        let root = temp_root("midway");
        let mut rec = record_with_audio(&root);
        let o = opts(true);
        let n = Counts(std::cell::Cell::new(0));
        run(&mut rec, &n, Some(&StopsIt(&o.stop)), &o).unwrap();
        assert_eq!(n.0.get(), 0, "no piece recognised after the stop");
        assert_eq!(crate::folder::list(&root)[0].meta.state, State::Stopped);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The RMS of the stream the pass hands to the speaker model.
    struct Level(std::cell::Cell<f32>);
    impl Speakers for Level {
        fn turns(&self, audio: &[f32]) -> Result<Vec<Turn>, String> {
            self.0.set((audio.iter().map(|v| v * v).sum::<f32>() / audio.len() as f32).sqrt());
            Ok(vec![])
        }
    }

    #[test]
    fn a_quiet_stream_is_raised_as_dictation_raises_it() {
        // a voice 50 dB under full scale (a quiet microphone): too quiet to be found as speech unless raised
        let amp = 10f32.powf(-50.0 / 20.0);
        let tone: Vec<f32> = (0..3 * 16000).map(|i| amp * (std::f32::consts::TAU * 300.0 * i as f32 / 16000.0).sin()).collect();
        let raw = amp / 2f32.sqrt();
        let root = temp_root("gain");
        for gain in [true, false] {
            let rec = crate::folder::create(&root, std::time::SystemTime::now()).unwrap();
            for name in ["me.wav", "them.wav"] {
                let mut w = crate::WavWriter::create(&rec.dir.join(name)).unwrap();
                w.write(&tone).unwrap();
                w.finish().unwrap();
            }
            let mut rec = rec;
            let heard = Level(std::cell::Cell::new(0.0));
            run(&mut rec, &Fake, Some(&heard), &PassOptions { gain, ..opts(false) }).unwrap();
            let db = 20.0 * (heard.0.get() / raw).log10();
            if gain {
                assert!(db > 20.0, "raised by {db:.1} dB");
            } else {
                assert!(db.abs() < 0.5, "left as recorded: {db:.1} dB");
            }
            std::fs::remove_dir_all(&rec.dir).unwrap();
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_noise_of_long_pauses_in_a_normal_call_is_not_raised() {
        // the other side at the usual level for 2 s, then 10 s of line noise while the user talks
        let mut x: Vec<f32> = (0..2 * 16000).map(|i| 0.15 * (std::f32::consts::TAU * 300.0 * i as f32 / 16000.0).sin()).collect();
        x.extend((0..10 * 16000).map(|i| 0.002 * ((i * 7919 % 1000) as f32 / 500.0 - 1.0)));
        let raw = (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
        let root = temp_root("pauses");
        let mut rec = crate::folder::create(&root, std::time::SystemTime::now()).unwrap();
        for name in ["me.wav", "them.wav"] {
            let mut w = crate::WavWriter::create(&rec.dir.join(name)).unwrap();
            w.write(&x).unwrap();
            w.finish().unwrap();
        }
        let heard = Level(std::cell::Cell::new(0.0));
        run(&mut rec, &Fake, Some(&heard), &opts(false)).unwrap();
        let db = 20.0 * (heard.0.get() / raw).log10();
        assert!(db.abs() < 0.5, "a normal call is left as recorded: {db:+.1} dB");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn run_deletes_audio_unless_kept() {
        let root = temp_root("run");
        for keep in [false, true] {
            let mut rec = record_with_audio(&root);
            run(&mut rec, &Fake, Some(&Fixed(vec![])), &opts(keep)).unwrap();
            assert_eq!(std::fs::read_to_string(rec.dir.join("record.md")).unwrap(), "# T\n");
            assert_eq!(rec.dir.join("me.wav").exists(), keep);
            assert_eq!(rec.dir.join("them.wav").exists(), keep);
            let back = crate::folder::list(&root).into_iter().find(|r| r.dir == rec.dir).unwrap();
            assert_eq!((back.meta.state, back.meta.audio), (State::Done, keep));
            assert!((back.meta.duration_s - 1.0).abs() < 0.01);
            std::fs::remove_dir_all(&rec.dir).unwrap();
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn cleanup_resumes_after_interruption_without_reprocessing() {
        let root = temp_root("cleanup");
        let mut rec = record_with_audio(&root);
        let transcript = "# T\n\n`00:00:01` **Я:** Готовий текст.\n";
        write_atomic(&rec.dir.join("record.md"), transcript.as_bytes()).unwrap();
        rec.update_meta(|m| {
            m.state = State::Done;
            m.audio = true;
            m.discard_audio = true;
        }).unwrap();
        std::fs::remove_file(rec.dir.join("me.wav")).unwrap();
        let mut back = crate::folder::list(&root).remove(0);
        assert!(!back.unfinished() && back.meta.discard_audio);
        back.discard_finished_audio().unwrap();
        back.discard_finished_audio().unwrap();
        assert!(!back.has_audio() && !back.meta.audio && !back.meta.discard_audio);
        assert_eq!(std::fs::read_to_string(back.dir.join("record.md")).unwrap(), transcript);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_legacy_interrupted_cleanup_preserves_the_saved_transcript() {
        let root = temp_root("legacy-cleanup");
        let mut rec = crate::folder::create(&root, std::time::SystemTime::now()).unwrap();
        let transcript = "# T\n\n`00:00:01` **Я:** Готовий текст.\n";
        write_atomic(&rec.dir.join("record.md"), transcript.as_bytes()).unwrap();
        rec.update_meta(|m| m.state = State::Processing).unwrap();
        run(&mut rec, &Fake, Some(&Broken), &opts(false)).unwrap();
        assert_eq!(rec.meta.state, State::Done);
        assert_eq!(std::fs::read_to_string(rec.dir.join("record.md")).unwrap(), transcript);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn unfinished_record_is_found_and_passed() {
        let root = temp_root("recover");
        let rec = record_with_audio(&root);
        // a crash leaves the header sizes zero and the state Recording
        for name in ["me.wav", "them.wav"] {
            let p = rec.dir.join(name);
            let mut b = std::fs::read(&p).unwrap();
            b[4..8].fill(0);
            b[40..44].fill(0);
            std::fs::write(&p, b).unwrap();
        }
        let mut found = crate::folder::list(&root).into_iter().find(crate::folder::Record::unfinished).expect("found as unfinished");
        assert_eq!(found.meta.state, State::Recording);
        run(&mut found, &Fake, Some(&Fixed(vec![])), &opts(true)).unwrap();
        let back = crate::folder::list(&root).into_iter().find(|r| r.dir == rec.dir).unwrap();
        assert_eq!(back.meta.state, State::Done);
        assert!(!back.unfinished());
        assert!((back.meta.duration_s - 1.0).abs() < 0.01, "{}", back.meta.duration_s);
        assert!(rec.dir.join("record.md").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn run_failure_keeps_audio_and_marks_failed() {
        let root = temp_root("fail");
        let mut rec = record_with_audio(&root);
        assert!(run(&mut rec, &Fake, Some(&Broken), &opts(false)).is_err());
        assert!(rec.dir.join("me.wav").exists() && rec.dir.join("them.wav").exists());
        assert!(!rec.dir.join("record.md").exists());
        assert_eq!(crate::folder::list(&root)[0].meta.state, State::Failed);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn names_given_during_the_pass_survive_it() {
        let root = temp_root("names");
        let mut rec = record_with_audio(&root);
        // the pass holds `rec`; the window renames a speaker on its own copy meanwhile
        let mut page = crate::folder::list(&root).remove(0);
        crate::view::rename(&mut page, "them", "Петро").unwrap();
        run(&mut rec, &Fake, None, &opts(false)).unwrap();
        let back = crate::folder::list(&root).remove(0);
        assert_eq!(back.meta.state, State::Done);
        assert_eq!(back.meta.names.get("them").map(String::as_str), Some("Петро"), "the pass saved its older copy over the name");
        let _ = std::fs::remove_dir_all(&root);
    }
}
