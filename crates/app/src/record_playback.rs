use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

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
    waveform: Option<Arc<AtomicBool>>,
}

impl Drop for Player {
    fn drop(&mut self) {
        if let Some(cancel) = &self.waveform {
            cancel.store(true, Ordering::Relaxed);
        }
    }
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

    pub fn prepare_waveform(&mut self, record: &Record) {
        self.new_record(&crate::records_ui::key(record));
        if let Some(cancel) = &self.waveform {
            cancel.store(true, Ordering::Relaxed);
        }
        let paths = sources(record);
        let duration = record.meta.duration_s;
        let key = self.key.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        self.waveform = Some(cancel.clone());
        let _ = std::thread::Builder::new().name("record-waveform".into()).spawn(move || {
            // SAFETY: the pseudo-handle refers to this worker; decoding must yield to audio capture.
            unsafe {
                use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
            }
            let waveform = audio::playback::waveform(&paths, duration, &cancel);
            pill::on_ui(move || {
                if !cancel.load(Ordering::Relaxed) {
                    settings_window::record_waveform(&key, waveform);
                }
            });
        });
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
            PlaybackAction::Prepare | PlaybackAction::Leave => return,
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
    let audio: Vec<_> = ["me.wav", "them.wav"].iter().map(|name| r.dir.join(name)).filter(|path| path.is_file()).collect();
    if audio.is_empty() {
        r.source_file().into_iter().collect()
    } else {
        audio
    }
}
