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
mod shared;
mod track;
mod view;
mod wav;

pub use access::{Access, Level};
pub use compare::{Change, New, Part, Pick, Voices, changes, drop_new, is_waiting, names_in, same_seen, take, take_some, waiting};
pub use folder::{How, MAX_VOICES, Meta, Record, State, create, import, list, open, root, today, write_atomic};
pub use markdown::{Line, Who, clock, heard, title, to_markdown, to_text, who};
pub use pass::{Ended, PassOptions, Recognize, Speakers, lines, run};
pub use people::{Book, Category, Person, assign, follow_person, forget_category, set_categories};
pub use progress::{Progress, Shown, Step, plan};
pub use search::{Searchable, fold, hits};
pub use recorder::{Clock, DRAFT_EVERY, Recorder, Stream};
pub use shared::{on_changed, tell_changed};
pub use track::{Draft, Track};
pub use view::{MAX_TITLE, delete, delete_all, delete_audio, export, heading, name, parse_draft, parse_markdown, processed_at, rename, rename_by_agent, render, retitle, retitle_by_agent, title_back, speaker_key, speaker_name, summary, text, when};
pub use wav::{WavWriter, read, repair_header};
