//! Microphone for the dictation: one input stream (open all the time with a pre-roll, or only while recording), the
//! recording's audio on a channel, device loss reported, the start / stop beeps.

pub mod beep;
pub mod device;
pub mod feed;
pub mod mic;

pub use feed::{Feed, Msg};
pub use mic::Mic;
