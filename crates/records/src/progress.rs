//! How far a record's pass is: the share of its work done, and the time left once the speed so far makes it worth
//! showing.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The steps of a pass, in the order they run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// an imported file decoded into `them.wav`
    Decode,
    /// the other side split by voice
    Voices,
    /// the other side's text
    Them,
    /// the user's own text
    Me,
}

const STEPS: usize = 4;

impl Step {
    fn at(self) -> usize {
        self as usize
    }
}

/// What the window shows of a pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    /// 0..=99: 100 is never shown, the record is done then
    pub percent: u8,
    /// seconds left; None until the estimate can be trusted
    pub left_s: Option<u64>,
}

/// How long each step takes for a second of audio, against recognising it: only the split between steps rests on
/// these, the time left comes from the speed measured.
const DECODE_COST: f64 = 0.03;
const VOICES_COST: f64 = 0.35;

/// The weight of each step of a pass: `file_s` the length of an imported file still to decode (None when there is
/// none), `me_s` and `them_s` the length of the streams, `voices` whether the other side is split by voice.
pub fn plan(file_s: Option<f64>, me_s: f64, them_s: f64, voices: bool) -> Vec<(Step, f64)> {
    let them_s = file_s.unwrap_or(them_s).max(0.0);
    let mut out = vec![];
    if let Some(f) = file_s {
        out.push((Step::Decode, f.max(0.0) * DECODE_COST));
    }
    if voices {
        out.push((Step::Voices, them_s * VOICES_COST));
    }
    out.push((Step::Them, them_s));
    out.push((Step::Me, me_s.max(0.0)));
    out
}

/// The speed is measured over this much of the latest work.
const WINDOW_S: f64 = 60.0;
/// The time left is shown only once the pass has run this long, is this far and the speed was measured this long.
const SURE_AFTER_S: f64 = 15.0;
const SURE_SHARE: f64 = 0.02;
const SURE_SPAN_S: f64 = 10.0;
/// A new estimate moves the shown one this much of the way, so it does not jump with every piece.
const SMOOTH: f64 = 0.3;

/// The share done and the time left, from what each step reports; `t` in every call is seconds since the pass began.
#[derive(Debug, Default)]
pub struct Estimate {
    weight: [f64; STEPS],
    done: [f64; STEPS],
    /// the highest share given out: the share never goes back
    top: f64,
    seen: VecDeque<(f64, f64)>,
    left: Option<f64>,
}

impl Estimate {
    pub fn new(plan: &[(Step, f64)]) -> Estimate {
        let mut e = Estimate::default();
        for &(s, w) in plan {
            e.weight[s.at()] = if w.is_finite() { w.max(0.0) } else { 0.0 };
        }
        e
    }

    /// `done` (0..=1) of `step` finished; the steps before it are finished whole. A step never goes back.
    pub fn set(&mut self, step: Step, done: f64) {
        let done = if done.is_finite() { done.clamp(0.0, 1.0) } else { 0.0 };
        for d in &mut self.done[..step.at()] {
            *d = 1.0;
        }
        let d = &mut self.done[step.at()];
        *d = d.max(done);
    }

    /// The share of the whole pass done, 0..1; it stays below 1 until the pass ends.
    pub fn share(&self) -> f64 {
        let total: f64 = self.weight.iter().sum();
        let now = if total > 0.0 { self.weight.iter().zip(&self.done).map(|(w, d)| w * d).sum::<f64>() / total } else { 0.0 };
        now.max(self.top).min(0.99)
    }

    /// What to show at `t`.
    pub fn at(&mut self, t: f64) -> Shown {
        let s = self.share();
        self.top = s;
        self.seen.push_back((t, s));
        while self.seen.len() > 2 && self.seen.front().is_some_and(|&(t0, _)| t0 < t - WINDOW_S) {
            self.seen.pop_front();
        }
        let &(t0, s0) = self.seen.front().unwrap_or(&(t, s));
        if t - t0 >= SURE_SPAN_S && s > s0 {
            if t >= SURE_AFTER_S && s >= SURE_SHARE {
                let fresh = (1.0 - s) * (t - t0) / (s - s0);
                self.left = Some(self.left.map_or(fresh, |l| l + (fresh - l) * SMOOTH));
            }
        } else if t - t0 >= SURE_SPAN_S {
            // nothing moved for a while: no speed to tell the time by
            self.left = None;
        }
        Shown { percent: (s * 100.0).floor() as u8, left_s: self.left.map(|l| l.max(0.0).round() as u64) }
    }
}

/// The window is told at most this often.
const EVERY: Duration = Duration::from_millis(300);

/// One pass's progress, moved by the pass from its thread and told to the window at most `EVERY`.
pub struct Progress {
    start: Instant,
    state: Mutex<(Estimate, Option<Instant>)>,
    tell: Box<dyn Fn(Shown) + Send + Sync>,
}

impl Progress {
    pub fn new(plan: &[(Step, f64)], tell: impl Fn(Shown) + Send + Sync + 'static) -> Progress {
        Progress { start: Instant::now(), state: Mutex::new((Estimate::new(plan), None)), tell: Box::new(tell) }
    }

    /// `done` (0..=1) of `step` finished. Never panics: it is called from inside the speaker model, where a panic
    /// would end the program.
    pub fn set(&self, step: Step, done: f64) {
        let now = Instant::now();
        let shown = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.0.set(step, done);
            if st.1.is_some_and(|last| now.duration_since(last) < EVERY) {
                return;
            }
            st.1 = Some(now);
            st.0.at(now.duration_since(self.start).as_secs_f64())
        };
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (self.tell)(shown)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_share_never_goes_back() {
        let mut e = Estimate::new(&plan(None, 100.0, 100.0, true));
        let mut last = 0;
        let mut t = 0.0;
        // a step reported out of order, a lower value later, and nonsense: the percent only grows
        for (step, d) in [(Step::Them, 0.5), (Step::Them, 0.2), (Step::Voices, 0.9), (Step::Me, 0.1), (Step::Me, f64::NAN), (Step::Me, -1.0), (Step::Me, 0.6)] {
            t += 1.0;
            e.set(step, d);
            let p = e.at(t).percent;
            assert!(p >= last, "{p} after {last}");
            last = p;
        }
    }

    #[test]
    fn a_hundred_only_when_done() {
        let mut e = Estimate::new(&plan(Some(60.0), 0.0, 0.0, true));
        e.set(Step::Me, 1.0);
        assert_eq!(e.at(1.0).percent, 99, "everything reported done still leaves the end to the record itself");
        let mut empty = Estimate::new(&[]);
        assert_eq!(empty.at(1.0), Shown { percent: 0, left_s: None }, "a pass with nothing to weigh shows nothing");
    }

    #[test]
    fn earlier_steps_count_as_done() {
        let mut e = Estimate::new(&plan(Some(100.0), 0.0, 0.0, true));
        e.set(Step::Them, 0.0);
        let d = DECODE_COST * 100.0;
        let v = VOICES_COST * 100.0;
        assert_eq!(e.at(1.0).percent, ((d + v) / (d + v + 100.0) * 100.0).floor() as u8);
    }

    #[test]
    fn an_import_is_weighed_by_its_file() {
        let p = plan(Some(600.0), 0.0, 0.0, false);
        assert_eq!(p, vec![(Step::Decode, 600.0 * DECODE_COST), (Step::Them, 600.0), (Step::Me, 0.0)]);
    }

    #[test]
    fn time_left_waits_for_a_steady_speed() {
        // a step a second for 100 s of steps: after a while the time left is close to what remains
        let mut e = Estimate::new(&[(Step::Them, 100.0)]);
        let mut first = None;
        for t in 1..=60 {
            e.set(Step::Them, t as f64 / 100.0);
            let s = e.at(t as f64);
            if s.left_s.is_some() && first.is_none() {
                first = Some(t);
            }
        }
        assert!(first.is_some_and(|t| t as f64 >= SURE_AFTER_S), "not before the pass ran a while: {first:?}");
        let left = e.at(60.0).left_s.unwrap();
        assert!((35..=45).contains(&left), "about 40 s left: {left}");
    }

    #[test]
    fn time_left_goes_when_nothing_moves() {
        let mut e = Estimate::new(&[(Step::Them, 100.0)]);
        for t in 1..=30 {
            e.set(Step::Them, t as f64 / 100.0);
            e.at(t as f64);
        }
        assert!(e.at(30.0).left_s.is_some());
        // the speaker model's silent part: no report for a while
        let mut gone = false;
        for t in 31..=100 {
            gone |= e.at(t as f64).left_s.is_none();
        }
        assert!(gone, "a stall without any progress hides the estimate");
    }

    #[test]
    fn the_window_is_told_at_most_every_300_ms() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let told = Arc::new(AtomicUsize::new(0));
        let n = told.clone();
        let p = Progress::new(&[(Step::Them, 1.0)], move |_| {
            n.fetch_add(1, Ordering::SeqCst);
        });
        for i in 0..1000 {
            p.set(Step::Them, i as f64 / 1000.0);
        }
        assert_eq!(told.load(Ordering::SeqCst), 1, "a burst of reports is told once");
        std::thread::sleep(EVERY + Duration::from_millis(20));
        p.set(Step::Them, 1.0);
        assert_eq!(told.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_panic_where_it_is_told_stays_there() {
        let p = Progress::new(&[(Step::Them, 1.0)], |_| panic!("the window is gone"));
        p.set(Step::Them, 0.5);
        p.set(Step::Me, 0.5);
    }
}
