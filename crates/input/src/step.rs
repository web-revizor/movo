//! Hold vs click. Held longer than `click` s: push-to-talk, release stops. A shorter click (mouse macros press and
//! release at once) latches: recording goes on until the next press. "Stop" (the pill's stop button) ends a
//! recording in either state. "Cancel" (Esc while recording, the pill's cancel button) ends it without pasting.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    Holding,
    Latched,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Press,
    Release,
    Stop,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Begin,
    /// stop and paste
    End,
    /// stop, paste nothing
    Cancel,
}

#[derive(Clone, Copy, Debug)]
pub struct Step {
    pub state: State,
    /// when the current recording began (s)
    pub started: f64,
    pub click: f64,
}

impl Step {
    pub fn new(click: f64) -> Step {
        Step { state: State::Idle, started: 0.0, click }
    }

    /// The action an input at time `t` (s) causes, if any.
    pub fn on(&mut self, input: Input, t: f64) -> Option<Action> {
        match (input, self.state) {
            (Input::Stop, State::Holding | State::Latched) | (Input::Press, State::Latched) => {
                self.state = State::Idle;
                Some(Action::End)
            }
            (Input::Cancel, State::Holding | State::Latched) => {
                self.state = State::Idle;
                Some(Action::Cancel)
            }
            (Input::Press, State::Idle) => {
                self.state = State::Holding;
                self.started = t;
                Some(Action::Begin)
            }
            (Input::Release, State::Holding) if t - self.started < self.click => {
                self.state = State::Latched;
                None
            }
            (Input::Release, State::Holding) => {
                self.state = State::Idle;
                Some(Action::End)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Input::*;

    fn run(events: &[(Input, f64)]) -> (State, Vec<(Action, f64)>) {
        let mut s = Step::new(0.3);
        let mut acts = vec![];
        for &(i, t) in events {
            if let Some(a) = s.on(i, t) {
                acts.push((a, ((t - s.started) * 100.0).round() / 100.0));
            }
        }
        (s.state, acts)
    }

    #[test]
    fn hold_begins_and_release_ends() {
        assert_eq!(run(&[(Press, 10.0), (Release, 12.0)]), (State::Idle, vec![(Action::Begin, 0.0), (Action::End, 2.0)]));
    }

    #[test]
    fn macro_click_latches_until_next_click() {
        assert_eq!(
            run(&[(Press, 10.0), (Release, 10.01), (Press, 15.0), (Release, 15.01)]),
            (State::Idle, vec![(Action::Begin, 0.0), (Action::End, 5.0)])
        );
    }

    #[test]
    fn one_click_keeps_recording() {
        assert_eq!(run(&[(Press, 10.0), (Release, 10.05)]), (State::Latched, vec![(Action::Begin, 0.0)]));
    }

    #[test]
    fn repeat_press_while_holding_is_ignored() {
        assert_eq!(run(&[(Press, 10.0), (Press, 10.5), (Release, 11.0)]), (State::Idle, vec![(Action::Begin, 0.0), (Action::End, 1.0)]));
    }

    #[test]
    fn stray_release_when_idle_is_ignored() {
        assert_eq!(run(&[(Release, 3.0)]), (State::Idle, vec![]));
    }

    #[test]
    fn stop_button_while_latched_ends() {
        assert_eq!(run(&[(Press, 10.0), (Release, 10.01), (Stop, 14.0)]), (State::Idle, vec![(Action::Begin, 0.0), (Action::End, 4.0)]));
    }

    #[test]
    fn stop_button_while_held_ends_and_later_release_is_ignored() {
        assert_eq!(run(&[(Press, 10.0), (Stop, 12.0), (Release, 13.0)]), (State::Idle, vec![(Action::Begin, 0.0), (Action::End, 2.0)]));
    }

    #[test]
    fn cancel_while_held_drops_and_later_release_is_ignored() {
        assert_eq!(run(&[(Press, 10.0), (Cancel, 11.0), (Release, 12.0)]), (State::Idle, vec![(Action::Begin, 0.0), (Action::Cancel, 1.0)]));
    }

    #[test]
    fn cancel_while_latched_drops() {
        assert_eq!(run(&[(Press, 10.0), (Release, 10.01), (Cancel, 13.0)]), (State::Idle, vec![(Action::Begin, 0.0), (Action::Cancel, 3.0)]));
    }

    #[test]
    fn cancel_when_idle_is_ignored() {
        assert_eq!(run(&[(Cancel, 3.0)]), (State::Idle, vec![]));
    }

    #[test]
    fn stop_button_when_idle_is_ignored() {
        assert_eq!(run(&[(Stop, 3.0)]), (State::Idle, vec![]));
    }
}
