//! Recordings of conversations: one folder per recording under `%AppData%\Movo\records`, named by its start time.

mod access;
mod compare;
mod folder;
mod markdown;
mod pass;
mod people;
mod progress;
mod recorder;
mod search;
mod track;
mod view;
mod wav;

pub use access::{Access, Level};
pub use compare::{Change, New, Part, changes, drop_new, is_waiting, names_in, take, waiting};
pub use folder::{How, MAX_VOICES, Meta, Record, State, create, import, list, open, root, today, write_atomic};
pub use markdown::{Line, Who, clock, title, to_markdown, to_text, who};
pub use pass::{Ended, PassOptions, Recognize, Speakers, lines, run};
pub use people::{Book, Category, Person, assign, follow_person, forget_category, set_categories};
pub use progress::{Progress, Shown, Step, plan};
pub use search::{Searchable, fold, hits};
pub use recorder::{Clock, DRAFT_EVERY, Recorder, Stream};
pub use track::{Draft, Track};
pub use view::{MAX_TITLE, delete, delete_all, delete_audio, export, heading, name, parse_draft, parse_markdown, processed_at, rename, render, retitle, speaker_key, speaker_name, summary, text, when};
pub use wav::{WavWriter, read, repair_header};
