//! The app's side of conversation records: the live draft of one stream (its own thread and model copy) and the clean
//! pass with the speech and speaker models.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use engine::{AutoGain, Models, Options, Pipeline};

use crate::settings::Settings;

/// Where the models are; the speaker models sit beside the speech model unless given.
pub struct Paths {
    pub model: PathBuf,
    pub seg: PathBuf,
    pub emb: PathBuf,
    pub threshold: f32,
}

impl Paths {
    pub fn beside(model: &Path) -> Paths {
        Paths {
            model: model.to_path_buf(),
            seg: model.with_file_name("segmentation.onnx"),
            emb: model.with_file_name("embedding.onnx"),
            threshold: 0.6,
        }
    }

    /// Beside the speech model; where they are not, the repository's `models/diarize` under `dir` (dev builds).
    pub fn find(model: &Path, dir: &Path) -> Paths {
        let mut p = Paths::beside(model);
        let dev = dir.join("models").join("diarize");
        if !p.seg.is_file() && dev.join("segmentation.onnx").is_file() {
            p.seg = dev.join("segmentation.onnx");
            p.emb = dev.join("3dspeaker-campp.onnx");
        }
        p
    }
}

fn load(model: &Path, threads: usize) -> Result<Models, String> {
    let bytes = std::fs::read(model).map_err(|e| format!("{}: {e}", model.display()))?;
    Models::load(&bytes, threads)
}

fn langs(s: &str) -> Vec<&str> {
    s.split(',').map(str::trim).filter(|l| !l.is_empty()).collect()
}

/// tinyasr file mode on each piece.
struct FileMode<'a> {
    m: &'a Models,
    langs: Vec<&'a str>,
    beam: usize,
}

impl records::Recognize for FileMode<'_> {
    fn text(&self, piece: &[f32]) -> Option<String> {
        Some(engine::file::recognize(self.m, piece, &self.langs, self.beam))
    }
}

struct Voices(diarize::Diarizer);

impl records::Speakers for Voices {
    fn turns(&self, audio: &[f32]) -> Result<Vec<diarize::Turn>, String> {
        self.0.turns(audio)
    }
}

/// Seconds of 16 kHz 16-bit audio in a WAV, from its size.
fn seconds(p: &Path) -> f64 {
    std::fs::metadata(p).map_or(0.0, |m| m.len().saturating_sub(44) as f64 / 32000.0)
}

/// Why a file cannot be imported, in the user's words.
pub fn import_error(file: &Path, e: &audio::decode::DecodeError) -> String {
    use audio::decode::DecodeError;
    match e {
        DecodeError::NoAudio => texts::tr("У цьому файлі немає звуку").into(),
        DecodeError::Unsupported => {
            let ext = file.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            if ["ogg", "oga", "opus", "webm", "weba", "mka"].contains(&ext.as_str()) {
                texts::tr("Щоб відкривати такі файли, встановіть безкоштовне розширення «Web Media Extensions» з Microsoft Store").into()
            } else {
                texts::tr("Windows не вміє відкривати файли такого формату").into()
            }
        }
        DecodeError::Failed(why) => texts::trf("Файл не вдалося прочитати: {}", &[why]),
    }
}

/// An imported record whose audio is not in its folder: the file decoded into `them.wav` (everyone in it is the other
/// side). False: stopped meanwhile (the record is Stopped, nothing left behind).
fn decode_import(rec: &mut records::Record, stop: &std::sync::atomic::AtomicBool) -> Result<bool, String> {
    if rec.meta.file.is_none() || rec.has_audio() {
        return Ok(true);
    }
    let src = rec.source_file().ok_or_else(|| texts::tr("Файлу, з якого імпортовано запис, уже немає").to_string())?;
    let out = rec.dir.join("them.wav");
    let mut w = records::WavWriter::create(&out)?;
    let r = audio::decode::decode(&src, stop, |x| w.write(x));
    let written = w.finish();
    match (r, written) {
        (Ok(audio::decode::Decoded::Done(_)), Ok(())) => Ok(true),
        (r, written) => {
            let _ = std::fs::remove_file(&out);
            match r {
                Ok(audio::decode::Decoded::Stopped) => {
                    rec.update_meta(|m| m.state = records::State::Stopped)?;
                    Ok(false)
                }
                Ok(audio::decode::Decoded::Done(_)) => Err(written.err().unwrap_or_default()),
                Err(e) => Err(import_error(&src, &e)),
            }
        }
    }
}

/// The diarizer for a pass: none without the speaker models, with speakers off (unless the user gave a number for this
/// record) or with one voice asked for; `voices` > 1 splits into exactly that many.
fn diarizer(s: &Settings, p: &Paths, voices: u32) -> Result<Option<Voices>, String> {
    let models = p.seg.is_file() && p.emb.is_file();
    if !models || voices == 1 || (voices == 0 && !s.records_speakers) {
        return Ok(None);
    }
    let c = diarize::Config { segmentation: p.seg.clone(), embedding: p.emb.clone(), threshold: p.threshold, threads: s.cpu_threads(), speakers: voices };
    diarize::Diarizer::new(&c).map(|d| Some(Voices(d)))
}

/// The clean pass of a stopped (or interrupted) record with the settings' language, beam, threads, speakers and
/// keep-audio choice; an imported record's file is decoded first. `stop` set ends it early (the record becomes
/// Stopped).
pub fn run(rec: &mut records::Record, s: &Settings, p: &Paths, stop: Arc<std::sync::atomic::AtomicBool>) -> Result<(), String> {
    match decode_import(rec, &stop) {
        Ok(true) => {}
        Ok(false) => return Ok(()),
        Err(e) => {
            let _ = rec.update_meta(|m| m.state = records::State::Failed);
            return Err(e);
        }
    }
    let m = load(&p.model, s.cpu_threads())?;
    // without the speaker models the other side is one «Вони»
    let voices = diarizer(s, p, rec.meta.voices)?;
    let speakers = voices.is_some();
    let audio_s = seconds(&rec.dir.join("me.wav")).max(seconds(&rec.dir.join("them.wav")));
    let folder = rec.dir.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
    let o = records::PassOptions {
        speakers,
        // an imported file is still where it was: no copy of its audio is kept
        keep_audio: rec.meta.keep_audio || (s.records_keep_audio && rec.meta.file.is_none()),
        gain: s.auto_gain,
        stop,
        title: records::title(rec.meta.app.as_deref(), &folder, audio_s),
    };
    let r = FileMode { m: &m, langs: langs(&s.lang), beam: s.beam };
    records::run(rec, &r, voices.as_ref().map(|v| v as &dyn records::Speakers), &o)
}

/// The live draft of one stream: a thread with its own model copy and pipeline; `push` hands it audio and returns the
/// newest text it has.
pub struct LiveDraft {
    tx: Option<SyncSender<Vec<f32>>>,
    text: Arc<Mutex<(u64, String)>>,
    seen: u64,
    worker: Option<JoinHandle<String>>,
}

impl LiveDraft {
    /// `wall_clock`: re-decodes spaced by real time (a live recording); false: by an estimate (a fast check run).
    pub fn start(s: &Settings, model: &Path, threads: usize, wall_clock: bool) -> Result<LiveDraft, String> {
        let m = load(model, threads.max(1))?;
        let (lang, beam) = (s.lang.clone(), s.beam);
        let mut gain = s.auto_gain.then(AutoGain::default);
        Pipeline::new(&m, 16000, &langs(&lang), Options { beam, wall_clock })?;
        LiveDraft::spawn(move |rx, shared| {
            let Ok(mut p) = Pipeline::new(&m, 16000, &langs(&lang), Options { beam, wall_clock }) else { return String::new() };
            for x in rx {
                if let Some(u) = p.push(&x, gain.as_mut())
                    && let Ok(mut g) = shared.lock()
                {
                    *g = (g.0 + 1, u.text);
                }
            }
            p.finish(gain.as_mut())
        })
    }

    /// The draft thread runs `work` on the audio queue; the text it sets (with a change count) is what `push` returns.
    fn spawn(work: impl FnOnce(Receiver<Vec<f32>>, Arc<Mutex<(u64, String)>>) -> String + Send + 'static) -> Result<LiveDraft, String> {
        let (tx, rx) = sync_channel::<Vec<f32>>(BACKLOG);
        let text = Arc::new(Mutex::new((0u64, String::new())));
        let shared = text.clone();
        let worker = std::thread::Builder::new().name("record-draft-asr".into()).spawn(move || work(rx, shared)).map_err(|e| e.to_string())?;
        Ok(LiveDraft { tx: Some(tx), text, seen: 0, worker: Some(worker) })
    }
}

/// Audio blocks the draft may lag behind (device blocks are 10-20 ms: 15-30 s). Beyond that blocks are left out of
/// the draft only: the WAV and the clean pass have them all.
const BACKLOG: usize = 1500;

impl records::Draft for LiveDraft {
    fn push(&mut self, x16: &[f32]) -> Option<String> {
        if let Some(tx) = &self.tx
            && let Err(TrySendError::Disconnected(_)) = tx.try_send(x16.to_vec())
        {
            self.tx = None;
        }
        let g = self.text.lock().ok()?;
        if g.0 == self.seen {
            return None;
        }
        self.seen = g.0;
        Some(g.1.clone())
    }

    fn finish(mut self: Box<Self>) -> String {
        self.tx = None;
        self.worker.take().and_then(|w| w.join().ok()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use records::Draft;

    #[test]
    fn draft_backlog_is_bounded_and_push_never_waits() {
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let d = LiveDraft::spawn(move |rx, _| {
            let _ = wait.recv(); // a draft far behind the recording
            rx.iter().count().to_string()
        })
        .unwrap();
        let mut d: Box<dyn Draft> = Box::new(d);
        let t = std::time::Instant::now();
        for _ in 0..BACKLOG * 3 {
            d.push(&[0.0; 320]);
        }
        assert!(t.elapsed() < std::time::Duration::from_secs(2), "push waited for the draft");
        go.send(()).unwrap();
        let queued: usize = d.finish().parse().unwrap();
        assert!(queued <= BACKLOG, "{queued} blocks kept in memory");
    }
}
