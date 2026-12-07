//! Push-to-talk input: the trigger (a mouse button or key with modifiers) seen through low-level hooks, hold vs
//! click, learning a new trigger, reading the text around the caret and pasting the text at the cursor.

pub mod caret;
pub mod hooks;
#[cfg(test)]
mod live_tests;
pub mod paste;
pub mod step;
pub mod trigger;

pub use step::{Action, Input, State, Step};
pub use trigger::{Button, Edge, LearnEvent, Learner, Matcher, Mod, Mods, Part, Trigger};
pub use hooks::{LearnLine, Listener, Signal, learn, listen};
