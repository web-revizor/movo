//! When Movo asks «X почав дзвінок — Записати розмову?» and when a call's recording stops: one prompt at a time; a
//! program is asked once until it releases the microphone; programs that start a call while a prompt shows wait their
//! turn; no prompt unless Movo is idle and the setting is on; a recording of a program stops 10 s after it released
//! the microphone (it took it back meanwhile: the recording goes on). «Записати розмову» started by hand records the
//! call when exactly one program is in a call, as if its prompt was answered; otherwise the whole PC's sound.

use std::time::{Duration, Instant};

use crate::calls::{App, Change};

pub const STOP_AFTER: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Show(App),
    Hide,
}

#[derive(Default)]
pub struct Offers {
    /// asked about and still on the microphone: not asked again
    asked: Vec<String>,
    showing: Option<App>,
    waiting: Vec<App>,
    /// the program being recorded and when it released the microphone
    recording: Option<(String, Option<Instant>)>,
    /// programs in a call now, asked about or not
    calls: Vec<App>,
}

impl Offers {
    /// A program is in a call now.
    pub fn in_call(&self) -> bool {
        !self.calls.is_empty()
    }

    /// A change from the call watcher; `may_ask`: Movo is idle and «Пропонувати запис…» is on.
    pub fn change(&mut self, ch: Change, may_ask: bool, now: Instant) -> Vec<Do> {
        match &ch {
            Change::Started(app) if !self.calls.iter().any(|a| a.key == app.key) => self.calls.push(app.clone()),
            Change::Started(_) => {}
            Change::Stopped(key) => self.calls.retain(|a| a.key != *key),
        }
        match ch {
            Change::Started(app) => {
                if let Some((k, released)) = &mut self.recording
                    && *k == app.key
                {
                    *released = None;
                    return vec![];
                }
                if !may_ask || self.asked.contains(&app.key) {
                    return vec![];
                }
                if self.showing.is_some() {
                    self.waiting.push(app);
                    return vec![];
                }
                self.asked.push(app.key.clone());
                self.showing = Some(app.clone());
                vec![Do::Show(app)]
            }
            Change::Stopped(key) => {
                self.asked.retain(|k| *k != key);
                self.waiting.retain(|a| a.key != key);
                if let Some((k, released)) = &mut self.recording
                    && *k == key
                {
                    *released = Some(now);
                }
                if self.showing.as_ref().is_some_and(|a| a.key == key) {
                    self.showing = None;
                    return vec![Do::Hide];
                }
                vec![]
            }
        }
    }

    /// The prompt's answer (`yes`: Записати); the program to record, if any. `may_ask` as in `change`, for the
    /// next waiting program.
    pub fn answered(&mut self, yes: bool, may_ask: bool) -> (Option<App>, Vec<Do>) {
        let Some(app) = self.showing.take() else { return (None, vec![]) };
        if yes {
            self.recording = Some((app.key.clone(), None));
            return (Some(app), vec![]);
        }
        if !may_ask || self.waiting.is_empty() {
            return (None, vec![]);
        }
        let next = self.waiting.remove(0);
        self.asked.push(next.key.clone());
        self.showing = Some(next.clone());
        (None, vec![Do::Show(next)])
    }

    /// «Записати розмову» by hand: with exactly one program in a call, that program to record (stopped as after its
    /// prompt's «Записати»); otherwise None, the whole PC's sound.
    pub fn manual(&mut self) -> Option<App> {
        let [app] = &self.calls[..] else { return None };
        self.recording = Some((app.key.clone(), None));
        Some(app.clone())
    }

    /// The recording of the program ended (by the user or by `due`).
    pub fn recording_ended(&mut self) {
        self.recording = None;
    }

    /// The recorded program released the microphone STOP_AFTER ago: the recording stops now (once).
    pub fn due(&mut self, now: Instant) -> bool {
        let due = self.recording.as_ref().is_some_and(|(_, r)| r.is_some_and(|t| now.duration_since(t) >= STOP_AFTER));
        if due {
            self.recording = None;
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(k: &str) -> App {
        App { key: k.into(), name: k.to_uppercase(), exe: None }
    }

    fn started(k: &str) -> Change {
        Change::Started(app(k))
    }

    fn stopped(k: &str) -> Change {
        Change::Stopped(k.into())
    }

    #[test]
    fn asks_only_when_idle_and_allowed() {
        let t = Instant::now();
        assert_eq!(Offers::default().change(started("tg"), false, t), vec![], "dictation, a recording or the setting off: no prompt");
        assert_eq!(Offers::default().change(started("tg"), true, t), vec![Do::Show(app("tg"))]);
    }

    #[test]
    fn not_now_is_not_asked_again_until_the_microphone_is_released() {
        let (mut o, t) = (Offers::default(), Instant::now());
        o.change(started("obs"), true, t);
        assert_eq!(o.answered(false, true), (None, vec![]));
        // the watcher reports a program once per start; a program that holds the microphone for hours stays quiet
        assert_eq!(o.change(stopped("obs"), true, t), vec![]);
        assert_eq!(o.change(started("obs"), true, t), vec![Do::Show(app("obs"))], "a new call: asked again");
    }

    #[test]
    fn two_programs_at_once_are_asked_one_after_the_other() {
        let (mut o, t) = (Offers::default(), Instant::now());
        assert_eq!(o.change(started("edge"), true, t), vec![Do::Show(app("edge"))]);
        assert_eq!(o.change(started("tg"), true, t), vec![], "one prompt at a time");
        assert_eq!(o.answered(false, true), (None, vec![Do::Show(app("tg"))]), "the next one's turn");
        assert_eq!(o.answered(true, true), (Some(app("tg")), vec![]));
    }

    #[test]
    fn a_recording_asks_nobody_else() {
        let (mut o, t) = (Offers::default(), Instant::now());
        o.change(started("edge"), true, t);
        o.change(started("tg"), true, t);
        assert_eq!(o.answered(true, false), (Some(app("edge")), vec![]), "recording now: the waiting one is not shown");
        assert_eq!(o.change(started("zoom"), false, t), vec![]);
    }

    #[test]
    fn a_program_that_leaves_takes_its_prompt_with_it() {
        let (mut o, t) = (Offers::default(), Instant::now());
        o.change(started("edge"), true, t);
        o.change(started("tg"), true, t);
        assert_eq!(o.change(stopped("tg"), true, t), vec![], "a waiting one just leaves the queue");
        assert_eq!(o.change(stopped("edge"), true, t), vec![Do::Hide]);
        assert_eq!(o.answered(false, true), (None, vec![]), "a late answer to a hidden prompt does nothing");
    }

    #[test]
    fn recording_stops_ten_seconds_after_the_program_releases_the_microphone() {
        let (mut o, t) = (Offers::default(), Instant::now());
        o.change(started("tg"), true, t);
        o.answered(true, true);
        assert!(!o.due(t + Duration::from_secs(60)), "still on the microphone");
        o.change(stopped("tg"), false, t);
        assert!(!o.due(t + Duration::from_secs(9)));
        // the program took it back (a short drop): goes on
        o.change(started("tg"), false, t + Duration::from_secs(5));
        assert!(!o.due(t + Duration::from_secs(30)));
        o.change(stopped("tg"), false, t + Duration::from_secs(40));
        assert!(o.due(t + Duration::from_secs(50)));
        assert!(!o.due(t + Duration::from_secs(51)), "once");
    }

    #[test]
    fn another_program_leaving_does_not_stop_the_recording() {
        let (mut o, t) = (Offers::default(), Instant::now());
        o.change(started("tg"), true, t);
        o.answered(true, true);
        o.change(stopped("edge"), false, t);
        assert!(!o.due(t + Duration::from_secs(60)));
        o.recording_ended();
        o.change(stopped("tg"), true, t);
        assert!(!o.due(t + Duration::from_secs(60)), "ended by the user: nothing to stop");
    }

    #[test]
    fn by_hand_records_the_one_call() {
        let (mut o, t) = (Offers::default(), Instant::now());
        assert_eq!(o.manual(), None, "no call: the whole PC's sound");
        // asked or not (setting off, dictation): still a call
        o.change(started("tg"), false, t);
        assert_eq!(o.manual(), Some(app("tg")));
        o.recording_ended();
        o.change(started("tg"), true, t);
        assert_eq!(o.manual(), Some(app("tg")), "reported twice: still one call");
        o.recording_ended();
        o.change(started("edge"), true, t);
        assert_eq!(o.manual(), None, "two calls: the whole PC's sound");
        o.change(stopped("edge"), true, t);
        assert_eq!(o.manual(), Some(app("tg")), "the other one ended");
        o.recording_ended();
        o.change(stopped("tg"), true, t);
        assert_eq!(o.manual(), None, "every call ended");
    }

    #[test]
    fn by_hand_a_call_recording_stops_after_the_call() {
        let (mut o, t) = (Offers::default(), Instant::now());
        o.change(started("tg"), true, t);
        o.manual();
        o.change(stopped("tg"), false, t);
        assert!(o.due(t + STOP_AFTER));
        let mut whole = Offers::default();
        whole.manual();
        assert!(!whole.due(t + Duration::from_secs(60)), "the whole PC's sound: stopped only by hand");
    }
}
