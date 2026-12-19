//! When Movo asks «X почав дзвінок — Записати розмову?» and when a call's recording stops: one prompt at a time; a
//! program is asked once per call; programs that start a call while a prompt shows wait their turn; no prompt unless
//! Movo is idle and the setting is on; a recording of a program stops when its call is over. «Записати розмову»
//! started by hand records the call when exactly one program is in a call, as if its prompt was answered; otherwise
//! the whole PC's sound, and then it stops with the call that a program already on the microphone turns out to be in.
//! A recording with nobody heard for long asks whether the conversation is over; it never stops by that alone.

use std::time::Duration;

use crate::calls::{App, Change};

/// Nobody heard for this long: Movo asks whether the conversation is over.
pub const QUIET: Duration = Duration::from_secs(3 * 60);
/// ... and again after this much more silence.
pub const QUIET_AGAIN: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Show(App),
    Hide,
    /// asks whether the conversation being recorded is over; minutes of silence
    AskOver(u64),
    /// the recording stops now
    Stop,
}

#[derive(Default)]
pub struct Offers {
    /// asked about and still on the microphone: not asked again
    asked: Vec<String>,
    showing: Option<App>,
    waiting: Vec<App>,
    /// the program whose call is recorded
    recording: Option<String>,
    /// programs on the microphone, not in a call (yet)
    waiting_mic: Vec<String>,
    /// the whole PC is recorded, started by hand with these on the microphone
    may_be: Vec<String>,
    /// the prompt on screen asks whether the conversation is over
    asking_over: bool,
    /// the silence at which to ask next (None: QUIET)
    next_quiet: Option<Duration>,
    /// programs in a call now, asked about or not
    calls: Vec<App>,
}

impl Offers {
    /// A program is in a call now.
    pub fn in_call(&self) -> bool {
        !self.calls.is_empty()
    }

    /// A change from the call watcher; `may_ask`: Movo is idle and «Пропонувати запис…» is on.
    pub fn change(&mut self, ch: Change, may_ask: bool) -> Vec<Do> {
        match &ch {
            Change::Started(app) if !self.calls.iter().any(|a| a.key == app.key) => self.calls.push(app.clone()),
            Change::Started(_) => {}
            Change::Stopped(key) => self.calls.retain(|a| a.key != *key),
            Change::Over(_) | Change::Waiting(_) => {}
        }
        match ch {
            Change::Started(app) => {
                if self.recording.is_none() && self.may_be.contains(&app.key) {
                    self.may_be.clear();
                    self.recording = Some(app.key);
                    return vec![];
                }
                if self.recording.as_ref() == Some(&app.key) {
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
                self.waiting.retain(|a| a.key != key);
                if self.showing.as_ref().is_some_and(|a| a.key == key) {
                    self.showing = None;
                    // not answered: asked again if it comes back
                    self.asked.retain(|k| *k != key);
                    return vec![Do::Hide];
                }
                vec![]
            }
            Change::Over(key) => {
                self.asked.retain(|k| *k != key);
                if self.recording.as_ref() == Some(&key) {
                    self.recording = None;
                    return vec![Do::Stop];
                }
                vec![]
            }
            Change::Waiting(keys) => {
                self.waiting_mic = keys;
                vec![]
            }
        }
    }

    /// The prompt's answer (`yes`: Записати); the program to record, if any. `may_ask` as in `change`, for the
    /// next waiting program.
    pub fn answered(&mut self, yes: bool, may_ask: bool) -> (Option<App>, Vec<Do>) {
        if std::mem::take(&mut self.asking_over) {
            return (None, if yes { vec![Do::Stop] } else { vec![] });
        }
        let Some(app) = self.showing.take() else { return (None, vec![]) };
        if yes {
            self.recording = Some(app.key.clone());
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
        let [app] = &self.calls[..] else {
            self.may_be = if self.calls.is_empty() { self.waiting_mic.clone() } else { vec![] };
            return None;
        };
        self.recording = Some(app.key.clone());
        Some(app.clone())
    }

    /// Nothing is recorded (any more).
    pub fn recording_ended(&mut self) -> Vec<Do> {
        self.recording = None;
        self.may_be.clear();
        self.next_quiet = None;
        if std::mem::take(&mut self.asking_over) { vec![Do::Hide] } else { vec![] }
    }

    /// Neither side of the recording was heard for `quiet`.
    pub fn quiet(&mut self, quiet: Duration) -> Vec<Do> {
        if quiet < QUIET {
            self.next_quiet = None;
            return if std::mem::take(&mut self.asking_over) { vec![Do::Hide] } else { vec![] };
        }
        if self.asking_over || quiet < self.next_quiet.unwrap_or(QUIET) {
            return vec![];
        }
        self.asking_over = true;
        self.next_quiet = Some(quiet + QUIET_AGAIN);
        vec![Do::AskOver(quiet.as_secs() / 60)]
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

    fn over(k: &str) -> Change {
        Change::Over(k.into())
    }

    #[test]
    fn asks_only_when_idle_and_allowed() {
        assert_eq!(Offers::default().change(started("tg"), false), vec![], "dictation, a recording or the setting off: no prompt");
        assert_eq!(Offers::default().change(started("tg"), true), vec![Do::Show(app("tg"))]);
    }

    #[test]
    fn not_now_is_not_asked_again_until_the_microphone_is_released() {
        let mut o = Offers::default();
        o.change(started("obs"), true);
        assert_eq!(o.answered(false, true), (None, vec![]));
        // the watcher reports a program once per start; a program that holds the microphone for hours stays quiet
        assert_eq!(o.change(stopped("obs"), true), vec![]);
        assert_eq!(o.change(started("obs"), true), vec![], "back in a moment: the same call");
        o.change(stopped("obs"), true);
        o.change(over("obs"), true);
        assert_eq!(o.change(started("obs"), true), vec![Do::Show(app("obs"))], "a new call: asked again");
    }

    #[test]
    fn two_programs_at_once_are_asked_one_after_the_other() {
        let mut o = Offers::default();
        assert_eq!(o.change(started("edge"), true), vec![Do::Show(app("edge"))]);
        assert_eq!(o.change(started("tg"), true), vec![], "one prompt at a time");
        assert_eq!(o.answered(false, true), (None, vec![Do::Show(app("tg"))]), "the next one's turn");
        assert_eq!(o.answered(true, true), (Some(app("tg")), vec![]));
    }

    #[test]
    fn a_recording_asks_nobody_else() {
        let mut o = Offers::default();
        o.change(started("edge"), true);
        o.change(started("tg"), true);
        assert_eq!(o.answered(true, false), (Some(app("edge")), vec![]), "recording now: the waiting one is not shown");
        assert_eq!(o.change(started("zoom"), false), vec![]);
    }

    #[test]
    fn a_program_that_leaves_takes_its_prompt_with_it() {
        let mut o = Offers::default();
        o.change(started("edge"), true);
        o.change(started("tg"), true);
        assert_eq!(o.change(stopped("tg"), true), vec![], "a waiting one just leaves the queue");
        assert_eq!(o.change(stopped("edge"), true), vec![Do::Hide]);
        assert_eq!(o.answered(false, true), (None, vec![]), "a late answer to a hidden prompt does nothing");
    }

    #[test]
    fn recording_stops_when_the_call_is_over() {
        let mut o = Offers::default();
        o.change(started("tg"), true);
        o.answered(true, true);
        assert_eq!(o.change(stopped("tg"), false), vec![], "away for a moment");
        assert_eq!(o.change(started("tg"), false), vec![]);
        o.change(stopped("tg"), false);
        assert_eq!(o.change(over("tg"), false), vec![Do::Stop]);
        assert_eq!(o.change(over("tg"), false), vec![], "once");
    }

    #[test]
    fn another_program_leaving_does_not_stop_the_recording() {
        let mut o = Offers::default();
        o.change(started("tg"), true);
        o.answered(true, true);
        assert_eq!(o.change(over("edge"), false), vec![]);
        assert_eq!(o.recording_ended(), vec![]);
        assert_eq!(o.change(over("tg"), true), vec![], "ended by the user: nothing to stop");
    }

    #[test]
    fn by_hand_records_the_one_call() {
        let mut o = Offers::default();
        assert_eq!(o.manual(), None, "no call: the whole PC's sound");
        // asked or not (setting off, dictation): still a call
        o.change(started("tg"), false);
        assert_eq!(o.manual(), Some(app("tg")));
        o.recording_ended();
        o.change(started("tg"), true);
        assert_eq!(o.manual(), Some(app("tg")), "reported twice: still one call");
        o.recording_ended();
        o.change(started("edge"), true);
        assert_eq!(o.manual(), None, "two calls: the whole PC's sound");
        o.change(stopped("edge"), true);
        assert_eq!(o.manual(), Some(app("tg")), "the other one ended");
        o.recording_ended();
        o.change(stopped("tg"), true);
        assert_eq!(o.manual(), None, "every call ended");
    }

    #[test]
    fn by_hand_a_call_recording_stops_after_the_call() {
        let mut o = Offers::default();
        o.change(started("tg"), true);
        o.manual();
        assert_eq!(o.change(over("tg"), false), vec![Do::Stop]);
    }

    #[test]
    fn by_hand_before_the_call_is_noticed_it_stops_with_that_call() {
        let mut o = Offers::default();
        o.change(Change::Waiting(vec!["tg".into()]), true);
        assert_eq!(o.manual(), None, "the whole PC's sound");
        assert_eq!(o.change(started("edge"), false), vec![]);
        assert_eq!(o.change(over("edge"), false), vec![], "a call that came later is not what was recorded");
        o.change(started("tg"), false);
        assert_eq!(o.change(over("tg"), false), vec![Do::Stop]);
        let mut whole = Offers::default();
        whole.manual();
        whole.change(Change::Waiting(vec!["tg".into()]), false);
        whole.change(started("tg"), false);
        assert_eq!(whole.change(over("tg"), false), vec![], "nobody was on the microphone: stopped only by hand");
    }

    #[test]
    fn a_long_silence_asks_and_only_yes_stops() {
        let m = |n: u64| Duration::from_secs(n * 60);
        let mut o = Offers::default();
        o.manual();
        assert_eq!(o.quiet(m(2)), vec![]);
        assert_eq!(o.quiet(m(3)), vec![Do::AskOver(3)]);
        assert_eq!(o.quiet(m(3)), vec![], "one question");
        assert_eq!(o.answered(false, false), (None, vec![]));
        assert_eq!(o.quiet(m(12)), vec![]);
        assert_eq!(o.quiet(m(13)), vec![Do::AskOver(13)]);
        assert_eq!(o.quiet(m(0)), vec![Do::Hide], "someone talks: the question goes");
        assert_eq!(o.quiet(m(3)), vec![Do::AskOver(3)]);
        assert_eq!(o.answered(true, false), (None, vec![Do::Stop]));
        o.recording_ended();
        o.quiet(m(3));
        assert_eq!(o.recording_ended(), vec![Do::Hide], "stopped by hand meanwhile");
    }
}
