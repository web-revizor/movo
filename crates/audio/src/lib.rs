//! Microphone for the dictation: one input stream (open all the time with a pre-roll, or only while recording), the
//! recording's audio on a channel, device loss reported, the start / stop beeps; audio files decoded (`decode`).

pub mod beep;
pub mod decode;
pub mod device;
pub mod feed;
pub mod mic;
pub mod playback;
pub mod process;

pub use feed::{Feed, Msg};
pub use mic::Mic;
pub use process::{ProcessStream, open_process_loopback, process_loopback_supported};

/// Either kind of open capture, for holders that record the whole output or one program; closed when dropped.
pub enum Capture {
    Device(device::Stream),
    Process(ProcessStream),
}
