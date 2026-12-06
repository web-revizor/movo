//! Recordings of conversations: one folder per recording under `%AppData%\Movo\records`, named by its start time.

mod folder;
mod wav;

pub use folder::{Meta, Record, State, create, list, root, write_atomic};
pub use wav::{WavWriter, read, repair_header};
