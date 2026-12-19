//! What happens on the trigger's presses and when the text is ready: one recording at a time, in order. The side
//! effects (microphone, recognition, paste, what the user sees) go through `Parts`, so the rules are checked with fakes.

use input::caret::Around;
use input::paste::Pasted;
use input::{Action, Input, Step};
use texts::swap::Swaps;
use texts::tr;

use crate::settings::Settings;
use crate::text_edges::{TextEnd, TextStart, fit};

/// How a recording's recognition ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Text(String),
    /// the microphone stopped working during the recording
    Lost(String),
    Cancelled,
    Failed(String),
}

/// What the user is shown.
#[derive(Clone, Debug, PartialEq)]
pub enum Show {
    Recording,
    Processing,
    Success,
    Failure(String),
    /// the text was not pasted and waits on the clipboard
    OnClipboard(String),
    Cancelled,
}

pub trait Parts {
    /// Opens the microphone if needed and starts a recording with its recognition.
    fn start(&mut self) -> Result<(), String>;
    /// Ends the recording; `cancel`: its text is not wanted (recognition stops early, nothing is pasted).
    fn stop(&mut self, cancel: bool);
    /// The text around the caret where the text will go (read only for the «Auto» start or end).
    fn around(&mut self) -> Option<Around>;
    fn paste(&mut self, text: &str) -> Result<Pasted, String>;
    fn show(&mut self, s: Show);
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Idle,
    Recording { t0: f64 },
    /// waiting for the text; trigger presses are ignored until it comes
    Finishing { spoken: f64, cancelled: bool },
}

pub struct Rules {
    pub click_seconds: f64,
    pub min_seconds: f64,
    pub trailing_space: bool,
    /// `text_edges::fit`; trailing_space, text_start and text_end apply when it is off
    pub fit: bool,
    pub text_start: TextStart,
    pub text_end: TextEnd,
}

impl Rules {
    pub fn of(s: &Settings) -> Rules {
        Rules {
            click_seconds: s.click_seconds,
            min_seconds: s.min_seconds,
            trailing_space: s.trailing_space,
            fit: s.fit_text,
            text_start: TextStart::from_setting(&s.text_start),
            text_end: TextEnd::from_setting(&s.text_end),
        }
    }
}

pub struct Controller<P: Parts> {
    pub parts: P,
    pub rules: Rules,
    /// the words the user wants written their way
    pub swaps: Swaps,
    step: Step,
    phase: Phase,
}

/// The text was not pasted but is on the clipboard.
pub fn on_clipboard() -> String {
    tr("Не вдалося вставити. Ctrl+V вставить").into()
}

pub fn nothing_heard() -> String {
    tr("Нічого не почуто").into()
}

pub fn mic_lost() -> String {
    tr("Мікрофон перестав працювати").into()
}

impl<P: Parts> Controller<P> {
    pub fn new(parts: P, rules: Rules) -> Controller<P> {
        let step = Step::new(rules.click_seconds);
        Controller { parts, rules, swaps: Swaps::default(), step, phase: Phase::Idle }
    }

    pub fn is_idle(&self) -> bool {
        self.phase == Phase::Idle
    }

    /// A trigger press / release, the stop button or Esc, at time `t` (s).
    pub fn input(&mut self, i: Input, t: f64) {
        if matches!(self.phase, Phase::Finishing { .. }) {
            return; // the previous recording is still being finished: one at a time
        }
        match self.step.on(i, t) {
            Some(Action::Begin) => match self.parts.start() {
                Ok(()) => {
                    self.phase = Phase::Recording { t0: t };
                    self.parts.show(Show::Recording);
                }
                Err(e) => {
                    self.step = Step::new(self.rules.click_seconds);
                    self.parts.show(Show::Failure(e));
                }
            },
            Some(Action::End) => {
                if let Phase::Recording { t0 } = self.phase {
                    self.parts.stop(false);
                    self.parts.show(Show::Processing);
                    self.phase = Phase::Finishing { spoken: t - t0, cancelled: false };
                }
            }
            Some(Action::Cancel) => {
                self.parts.stop(true);
                self.parts.show(Show::Cancelled);
                self.phase = Phase::Finishing { spoken: 0.0, cancelled: true };
            }
            None => {}
        }
    }

    /// Recognition of the current recording ended.
    pub fn done(&mut self, o: Outcome) {
        match self.phase {
            Phase::Idle => {}
            Phase::Recording { .. } => {
                // ended on its own (microphone lost, recognition failed): the trigger's next press starts afresh
                self.step = Step::new(self.rules.click_seconds);
                self.parts.stop(true);
                self.phase = Phase::Idle;
                self.parts.show(Show::Failure(failure(&o)));
            }
            Phase::Finishing { spoken, cancelled } => {
                self.phase = Phase::Idle;
                if cancelled {
                    return;
                }
                let show = match o {
                    Outcome::Text(t) => {
                        let t = t.trim();
                        if spoken < self.rules.min_seconds || t.is_empty() {
                            Show::Failure(nothing_heard())
                        } else {
                            let r = &self.rules;
                            let auto = r.fit || r.text_start == TextStart::Auto || r.text_end == TextEnd::Auto;
                            let around = if auto { self.parts.around() } else { None };
                            let around = around.as_ref();
                            let text = if r.fit {
                                fit(t, around)
                            } else {
                                let t = r.text_end.resolve(around).apply(&r.text_start.resolve(around).apply(t));
                                // a space already follows the caret: a second one would double it
                                let spaced = around.is_some_and(|a| a.after.starts_with(char::is_whitespace));
                                if r.trailing_space && !spaced { format!("{t} ") } else { t }
                            };
                            // last, so nothing changes how the user writes the word
                            let text = self.swaps.apply(&text);
                            match self.parts.paste(&text) {
                                Ok(Pasted::Done) => Show::Success,
                                Ok(Pasted::OnClipboard) => Show::OnClipboard(on_clipboard()),
                                Err(e) => {
                                    eprintln!("paste: {e}");
                                    Show::Failure(tr("Не вдалося вставити: буфер обміну зайняла інша програма").into())
                                }
                            }
                        }
                    }
                    Outcome::Cancelled => return,
                    o => Show::Failure(failure(&o)),
                };
                self.parts.show(show);
            }
        }
    }
}

fn failure(o: &Outcome) -> String {
    match o {
        Outcome::Lost(_) => mic_lost(),
        Outcome::Failed(e) => e.clone(),
        Outcome::Text(_) | Outcome::Cancelled => nothing_heard(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake {
        log: Vec<String>,
        start_fails: bool,
        pasted: Pasted,
        around: Option<Around>,
    }

    impl Default for Fake {
        fn default() -> Fake {
            Fake { log: vec![], start_fails: false, pasted: Pasted::Done, around: None }
        }
    }

    impl Parts for Fake {
        fn start(&mut self) -> Result<(), String> {
            if self.start_fails {
                return Err("no microphone".into());
            }
            self.log.push("start".into());
            Ok(())
        }
        fn stop(&mut self, cancel: bool) {
            self.log.push(if cancel { "stop cancel" } else { "stop" }.into());
        }
        fn around(&mut self) -> Option<Around> {
            self.log.push("around".into());
            self.around.clone()
        }
        fn paste(&mut self, text: &str) -> Result<Pasted, String> {
            self.log.push(format!("paste {text:?}"));
            Ok(self.pasted)
        }
        fn show(&mut self, s: Show) {
            self.log.push(format!("{s:?}"));
        }
    }

    fn rules() -> Rules {
        Rules { click_seconds: 0.3, min_seconds: 0.3, trailing_space: true, fit: false, text_start: TextStart::AsHeard, text_end: TextEnd::AsHeard }
    }

    fn ctl() -> Controller<Fake> {
        Controller::new(Fake::default(), Rules { click_seconds: 0.3, min_seconds: 0.3, trailing_space: true, ..rules() })
    }

    #[test]
    fn the_users_words_are_pasted_as_they_write_them() {
        let swap = |heard: &str, write: &str| texts::swap::Swap { heard: vec![heard.into()], write: write.into() };
        let list = [swap("верцель", "vercel"), swap("пул реквест", "pull \"C:\\нова\"")];
        // before the caret there is text: the first letter is made small, the user's own is not
        for (heard, write, want) in [("Верцель.", "Vercel", "Vercel. "), ("Верцель.", "vercel", "vercel. ")] {
            let mut c = ctl();
            c.swaps = Swaps::new(&[swap("верцель", write)]);
            c.input(Input::Press, 0.0);
            c.input(Input::Release, 2.0);
            c.done(Outcome::Text(heard.into()));
            assert!(c.parts.log.contains(&format!("paste {want:?}")), "{:?}", c.parts.log);
        }
        let mut c = Controller::new(Fake::default(), Rules { text_start: TextStart::Small, ..rules() });
        c.swaps = Swaps::new(&list);
        c.input(Input::Press, 0.0);
        c.input(Input::Release, 2.0);
        c.done(Outcome::Text("Пул реквест і верцель".into()));
        assert!(c.parts.log.contains(&format!("paste {:?}", "pull \"C:\\нова\" і vercel ")), "{:?}", c.parts.log);
    }

    #[test]
    fn hold_speak_release_pastes() {
        let mut c = ctl();
        c.input(Input::Press, 0.0);
        c.input(Input::Release, 2.0);
        c.done(Outcome::Text(" Привіт світ ".into()));
        assert_eq!(c.parts.log, ["start", "Recording", "stop", "Processing", "paste \"Привіт світ \"", "Success"]);
        assert!(c.is_idle());
    }

    #[test]
    fn the_chosen_start_and_end_shape_the_pasted_text() {
        let mut c = Controller::new(Fake::default(), Rules { text_start: TextStart::Small, text_end: TextEnd::Period, ..rules() });
        c.input(Input::Press, 0.0);
        c.input(Input::Release, 2.0);
        c.done(Outcome::Text(" Переносимо на четвер... ".into()));
        assert!(c.parts.log.contains(&"paste \"переносимо на четвер. \"".to_string()), "{:?}", c.parts.log);
    }

    #[test]
    fn auto_shapes_the_text_by_what_is_around_the_caret() {
        let auto = || Rules { text_start: TextStart::Auto, text_end: TextEnd::Auto, ..rules() };
        let pasted = |around: Option<Around>| {
            let mut c = Controller::new(Fake { around, ..Fake::default() }, auto());
            c.input(Input::Press, 0.0);
            c.input(Input::Release, 2.0);
            c.done(Outcome::Text("Переносимо на четвер...".into()));
            c.parts.log.iter().find(|l| l.starts_with("paste")).cloned().unwrap_or_default()
        };
        let at = |b: &str, a: &str| Some(Around { before: b.into(), after: a.into() });
        assert_eq!(pasted(at("", "")), "paste \"Переносимо на четвер. \"", "empty field");
        assert_eq!(pasted(at("Добре, ", " і повідомимо")), "paste \"переносимо на четвер\"", "middle of a sentence");
        assert_eq!(pasted(at("Добре, ", "")), "paste \"переносимо на четвер. \"");
        assert_eq!(pasted(None), "paste \"Переносимо на четвер... \"", "the field gives nothing: as recognized");
    }

    #[test]
    fn fit_reads_around_the_caret_and_shapes_the_text() {
        let pasted = |around: Option<Around>| {
            let mut c = Controller::new(Fake { around, ..Fake::default() }, Rules { fit: true, text_start: TextStart::Small, ..rules() });
            c.input(Input::Press, 0.0);
            c.input(Input::Release, 2.0);
            c.done(Outcome::Text("Завтра?".into()));
            assert!(c.parts.log.contains(&"around".to_string()), "{:?}", c.parts.log);
            c.parts.log.iter().find(|l| l.starts_with("paste")).cloned().unwrap_or_default()
        };
        let at = |b: &str, a: &str| Some(Around { before: b.into(), after: a.into() });
        assert_eq!(pasted(at("Ти прийдеш", "?")), "paste \" завтра\"", "no second mark, no space before it");
        assert_eq!(pasted(None), "paste \"Завтра? \"", "the field gives nothing: a sentence; the fixed choices do not apply");
    }

    #[test]
    fn fixed_choices_do_not_read_around_the_caret() {
        let mut c = Controller::new(Fake::default(), rules());
        c.input(Input::Press, 0.0);
        c.input(Input::Release, 2.0);
        c.done(Outcome::Text("так".into()));
        assert!(!c.parts.log.contains(&"around".to_string()), "{:?}", c.parts.log);
    }

    #[test]
    fn text_left_on_the_clipboard_is_not_shown_as_pasted() {
        let mut c = ctl();
        c.parts.pasted = Pasted::OnClipboard;
        c.input(Input::Press, 0.0);
        c.input(Input::Release, 2.0);
        c.done(Outcome::Text("Привіт".into()));
        assert_eq!(c.parts.log.last().unwrap(), &format!("{:?}", Show::OnClipboard(on_clipboard())));
    }

    #[test]
    fn press_during_finish_is_ignored() {
        let mut c = ctl();
        c.input(Input::Press, 0.0);
        c.input(Input::Release, 2.0);
        // pressed again while the text is still being finished
        c.input(Input::Press, 2.1);
        c.input(Input::Release, 2.2);
        c.input(Input::Press, 2.3);
        c.done(Outcome::Text("раз".into()));
        assert_eq!(c.parts.log.iter().filter(|l| *l == "start").count(), 1, "{:?}", c.parts.log);
        assert!(c.is_idle());
        // its release came while finishing; the next press is a fresh start
        c.input(Input::Press, 3.0);
        assert_eq!(c.parts.log.iter().filter(|l| *l == "start").count(), 2);
    }

    #[test]
    fn cancel_pastes_nothing() {
        let mut c = ctl();
        c.input(Input::Press, 0.0);
        c.input(Input::Cancel, 1.0);
        c.input(Input::Release, 1.2); // the trigger let go after Esc
        c.done(Outcome::Cancelled);
        assert_eq!(c.parts.log, ["start", "Recording", "stop cancel", "Cancelled"]);
        assert!(c.is_idle());
    }

    #[test]
    fn short_or_empty_recording_is_dropped() {
        let mut c = ctl();
        c.input(Input::Press, 0.0);
        c.input(Input::Release, 0.5);
        c.done(Outcome::Text("  ".into()));
        assert_eq!(c.parts.log.last().unwrap(), &format!("{:?}", Show::Failure(nothing_heard())));
        let mut c = Controller::new(Fake::default(), Rules { click_seconds: 0.1, min_seconds: 0.3, trailing_space: false, ..rules() });
        c.input(Input::Press, 0.0);
        c.input(Input::Release, 0.2);
        c.done(Outcome::Text("так".into()));
        assert!(!c.parts.log.iter().any(|l| l.starts_with("paste")), "{:?}", c.parts.log);
    }

    #[test]
    fn microphone_lost_while_recording_resets() {
        let mut c = ctl();
        c.input(Input::Press, 0.0);
        c.done(Outcome::Lost("device gone".into()));
        assert_eq!(c.parts.log, ["start", "Recording", "stop cancel", &format!("{:?}", Show::Failure(mic_lost()))]);
        c.input(Input::Release, 2.0); // the held trigger let go: nothing
        assert_eq!(c.parts.log.len(), 4);
        c.input(Input::Press, 3.0);
        assert_eq!(c.parts.log[4], "start");
    }

    #[test]
    fn start_failure_is_shown_and_next_press_retries() {
        let mut c = ctl();
        c.parts.start_fails = true;
        c.input(Input::Press, 0.0);
        assert_eq!(c.parts.log, [format!("{:?}", Show::Failure("no microphone".into()))]);
        c.parts.start_fails = false;
        c.input(Input::Release, 1.0);
        c.input(Input::Press, 2.0);
        assert_eq!(c.parts.log[1], "start");
    }

    #[test]
    fn click_latches_until_next_press() {
        let mut c = ctl();
        c.input(Input::Press, 0.0);
        c.input(Input::Release, 0.1);
        assert!(!c.parts.log.contains(&"stop".to_string()));
        c.input(Input::Press, 3.0);
        c.done(Outcome::Text("так".into()));
        assert!(c.parts.log.contains(&"paste \"так \"".to_string()), "{:?}", c.parts.log);
    }
}
