use std::path::PathBuf;

use audio::playback::Playback;
use records::Record;
use settings_window::{PlaybackAction, PlaybackView};
use texts::tr;

#[derive(Default)]
pub struct Player {
    key: String,
    position: f64,
    duration: f64,
    rate: usize,
    audio: Option<Playback>,
    error: bool,
    ended: bool,
}

impl Player {
    pub fn new_record(&mut self, key: &str) {
        if key != self.key {
            *self = Self::default();
            self.key.push_str(key);
        }
    }

    pub fn active(&self) -> bool {
        self.audio.is_some()
    }

    pub fn depart(&mut self, key: &str) {
        if self.key == key {
            *self = Self::default();
        }
    }

    pub fn is_for(&self, key: &str) -> bool {
        self.key == key
    }

    pub fn pause(&mut self) {
        self.poll();
        self.audio = None;
    }

    pub fn poll(&mut self) {
        if let Some(audio) = &self.audio {
            let state = audio.position();
            self.position = state.seconds;
            if state.finished {
                self.ended = state.error.is_none();
                self.audio = None;
                if let Some(error) = state.error {
                    self.failed(&error);
                }
            }
        }
    }

    pub fn action(&mut self, r: &Record, action: PlaybackAction) {
        self.new_record(&crate::records_ui::key(r));
        self.duration = r.meta.duration_s;
        self.poll();
        let was_playing = self.active();
        self.error = false;
        let play = match action {
            PlaybackAction::Toggle if was_playing => {
                self.audio = None;
                return;
            }
            PlaybackAction::Toggle => {
                if self.ended {
                    self.position = 0.0;
                }
                true
            }
            PlaybackAction::Seek(seconds) | PlaybackAction::FromLine(seconds) => {
                if !seconds.is_finite() {
                    return;
                }
                self.position = f64::from(seconds).clamp(0.0, self.duration.max(0.0));
                was_playing || matches!(action, PlaybackAction::FromLine(_))
            }
            PlaybackAction::Skip(seconds) => {
                self.position = (self.position + f64::from(seconds)).clamp(0.0, self.duration.max(0.0));
                was_playing
            }
            PlaybackAction::Speed(index) => {
                self.rate = index.min(2);
                was_playing
            }
            PlaybackAction::Leave => return,
        };
        self.ended = false;
        self.audio = None;
        if play && self.position < self.duration {
            let sources = sources(r);
            match Playback::start(sources, self.position, [1.0, 1.5, 2.0][self.rate]) {
                Ok(audio) => self.audio = Some(audio),
                Err(error) => self.failed(&error),
            }
        } else if self.position >= self.duration {
            self.ended = true;
        }
    }

    pub fn view(&self) -> PlaybackView {
        PlaybackView {
            key: self.key.clone(),
            position: self.position as f32,
            time: records::clock(self.position),
            playing: self.active(),
            speed: self.rate as i32,
            error: if self.error { tr("Не вдалося відтворити аудіо.").into() } else { String::new() },
        }
    }

    fn failed(&mut self, message: &str) {
        eprintln!("playback: {message}");
        self.error = true;
    }
}

fn sources(r: &Record) -> Vec<PathBuf> {
    // first the imported file itself: a pass may be still decoding it into the record's folder
    r.source_file().map_or_else(
        || ["me.wav", "them.wav"].iter().map(|name| r.dir.join(name)).filter(|path| path.is_file()).collect(),
        |file| vec![file],
    )
}
