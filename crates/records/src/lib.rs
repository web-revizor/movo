//! Recordings of conversations: one folder per recording under `%AppData%\Movo\records`, named by its start time.

mod folder;
mod markdown;
mod pass;
mod recorder;
mod track;
mod wav;

pub use folder::{Meta, Record, State, create, list, open, root, write_atomic};
pub use markdown::{Line, Who, title, to_markdown, to_text};
pub use pass::{PassOptions, Recognize, Speakers, lines, run};
pub use recorder::{Clock, Recorder, Stream};
pub use track::{Draft, Track};
pub use wav::{WavWriter, read, repair_header};
