//! The app's side of conversation records: the live draft of one stream (its own thread and model copy) and the clean
//! pass with the speech and speaker models.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use engine::{AutoGain, Models, Options, Pipeline};

use crate::settings::Settings;
use crate::voices_apart::Voices;

/// Where the models are; the speaker models sit beside the speech model unless given.
pub struct Paths {
    pub model: PathBuf,
    pub seg: PathBuf,
    pub emb: PathBuf,
    pub threshold: f32,
    /// the models the user downloaded (`Settings::models_store`); None: the built-in one only
    pub store: Option<catalog::store::Store>,
    /// where the user's replacements of words are; None: the text stays as heard
    pub replacements: Option<PathBuf>,
}

impl Paths {
    pub fn beside(model: &Path) -> Paths {
        Paths {
            model: model.to_path_buf(),
            seg: model.with_file_name("segmentation.onnx"),
            emb: model.with_file_name("embedding.onnx"),
            threshold: 0.75,
            store: None,
            replacements: None,
        }
    }

    /// Beside the speech model; where they are not, the repository's `models/diarize` under `dir` (dev builds). The
    /// downloaded models are those of the settings folder `dir`.
    pub fn find(model: &Path, dir: &Path) -> Paths {
        let mut p = Paths::beside(model);
        p.store = Some(Settings::models_store(dir));
        p.replacements = Some(dir.to_path_buf());
        let dev = dir.join("models").join("diarize");
        if !p.seg.is_file() && dev.join("segmentation.onnx").is_file() {
            p.seg = dev.join("segmentation.onnx");
            p.emb = dev.join("3dspeaker-campp-vox.onnx");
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

/// A downloaded transducer (Parakeet) on each piece; a piece of noise only («Mm-hmm», «Okay») gives no text.
struct Transducer(diarize::asr::Transducer);

impl records::Recognize for Transducer {
    fn text(&self, piece: &[f32]) -> Option<String> {
        self.0.text(piece).map(catalog::fillers::clean)
    }
}

/// The words the user wants written their way, in each piece's text.
struct Swapped<'a>(&'a dyn records::Recognize, texts::swap::Swaps);

impl records::Recognize for Swapped<'_> {
    fn text(&self, piece: &[f32]) -> Option<String> {
        self.0.text(piece).map(|t| self.1.apply(&t))
    }
}

/// The model a pass writes the text with.
enum Speech {
    BuiltIn(Box<Models>),
    /// held in use (not deleted) and in memory until the pass ends
    Transducer(Transducer, catalog::store::Lease),
}

/// The chosen model for the records (`records_model`) when it is downloaded and whole, else the built-in one; the
/// second value is the id of a chosen model that could not be used (the record tells the user).
fn speech(s: &Settings, p: &Paths) -> Result<(Speech, Option<String>), String> {
    let builtin = || load(&p.model, s.cpu_threads()).map(|m| Speech::BuiltIn(Box::new(m)));
    let id = s.records_model.as_str();
    if id == catalog::BUILT_IN {
        return Ok((builtin()?, None));
    }
    let model = catalog::find(id).filter(|m| m.does(catalog::Task::Records) && !m.built_in);
    let ready = match (model, &p.store) {
        (Some(m), Some(store)) if m.engine == catalog::Engine::NemoTransducer => store.lease(m).ok(),
        _ => None,
    };
    if let Some((dir, lease)) = ready
        && let Ok(t) = diarize::asr::Transducer::new(&dir, s.cpu_threads())
    {
        return Ok((Speech::Transducer(Transducer(t), lease), None));
    }
    Ok((builtin()?, Some(id.to_string())))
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
fn decode_import(rec: &mut records::Record, stop: &std::sync::atomic::AtomicBool, progress: &records::Progress, file_s: f64) -> Result<bool, String> {
    if rec.meta.file.is_none() || rec.has_audio() {
        return Ok(true);
    }
    let src = rec.source_file().ok_or_else(|| texts::tr("Файлу, з якого імпортовано запис, уже немає").to_string())?;
    let out = rec.dir.join("them.wav");
    let mut w = records::WavWriter::create(&out)?;
    let mut decoded = 0usize;
    let r = audio::decode::decode(&src, stop, |x| {
        decoded += x.len();
        progress.set(records::Step::Decode, decoded as f64 / 16000.0 / file_s.max(1.0));
        w.write(x)
    });
    let written = w.finish();
    match (r, written) {
        (Ok(audio::decode::Decoded::Done(_)), Ok(())) => Ok(true),
        (r, written) => {
            let _ = std::fs::remove_file(&out);
            match r {
                Ok(audio::decode::Decoded::Stopped) => {
                    rec.pass_left(records::State::Stopped)?;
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
fn diarizer(s: &Settings, p: &Paths, voices: u32, stop: &Arc<AtomicBool>) -> Option<Voices> {
    if !splits(s, p, voices) {
        return None;
    }
    let config = diarize::Config { segmentation: p.seg.clone(), embedding: p.emb.clone(), threshold: p.threshold, threads: s.cpu_threads(), speakers: voices, min_on: diarize::Config::MIN_ON, min_off: diarize::Config::MIN_OFF };
    Some(Voices { config, stop: stop.clone() })
}

/// Whether a pass splits the other side by voice.
fn splits(s: &Settings, p: &Paths, voices: u32) -> bool {
    let models = p.seg.is_file() && p.emb.is_file();
    models && voices != 1 && (voices != 0 || s.records_speakers)
}

/// How long an imported file plays: as the file says, or guessed from its size at a common bit rate.
fn file_seconds(f: &Path) -> f64 {
    audio::decode::length(f).unwrap_or_else(|| std::fs::metadata(f).map_or(0.0, |m| m.len() as f64 / 16000.0))
}

/// The clean pass of a stopped (or interrupted) record with the settings' language, beam, threads, speakers and
/// keep-audio choice; an imported record's file is decoded first. `stop` set ends it early (the record becomes
/// Stopped).
pub fn run(
    rec: &mut records::Record,
    s: &Settings,
    p: &Paths,
    stop: Arc<std::sync::atomic::AtomicBool>,
    tell: impl Fn(records::Shown) + Send + Sync + 'static,
) -> Result<records::Ended, String> {
    let began = std::time::Instant::now();
    let file_s = if rec.meta.file.is_some() && !rec.has_audio() { rec.source_file().map(|f| file_seconds(&f)) } else { None };
    let plan = records::plan(file_s, seconds(&rec.dir.join("me.wav")), seconds(&rec.dir.join("them.wav")), splits(s, p, rec.meta.voices));
    let progress = Arc::new(records::Progress::new(&plan, tell));
    match decode_import(rec, &stop, &progress, file_s.unwrap_or_default()) {
        Ok(true) => {}
        Ok(false) => return Ok(records::Ended::Stopped),
        Err(e) => {
            let _ = rec.pass_left(records::State::Failed);
            return Err(e);
        }
    }
    let (speech, fallback) = speech(s, p)?;
    // without the speaker models the other side is one «Вони»
    let voices = diarizer(s, p, rec.meta.voices, &stop);
    let speakers = voices.is_some();
    let audio_s = seconds(&rec.dir.join("me.wav")).max(seconds(&rec.dir.join("them.wav")));
    let folder = rec.dir.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
    // the model that writes the text, as the record's details name it
    let (model, languages) = match &speech {
        Speech::BuiltIn(_) => (catalog::BUILT_IN.to_string(), langs(s.records_langs()).into_iter().map(str::to_string).collect()),
        Speech::Transducer(..) => (s.records_model.clone(), catalog::find(&s.records_model).map(|m| m.languages.clone()).unwrap_or_default()),
    };
    let o = records::PassOptions {
        speakers,
        // an imported file is still where it was: no copy of its audio is kept
        keep_audio: rec.meta.keep_audio || (s.records_keep_audio && rec.meta.file.is_none()),
        drop_echo: s.records_drop_echo,
        gain: s.auto_gain,
        stop,
        progress: Some(progress),
        title: records::title(rec.meta.app.as_deref(), &folder, audio_s),
        model: Some(model),
        langs: languages,
        began,
        fallback,
        beam: matches!(speech, Speech::BuiltIn(_)).then(|| u32::try_from(s.beam).unwrap_or(u32::MAX)),
    };
    let speakers = voices.as_ref().map(|v| v as &dyn records::Speakers);
    let swaps = p.replacements.as_deref().map(crate::replacements::records).unwrap_or_default();
    match &speech {
        Speech::BuiltIn(m) => records::run(rec, &Swapped(&FileMode { m, langs: langs(s.records_langs()), beam: s.beam }, swaps), speakers, &o),
        // the model leaves memory (and may be deleted) once the pass ends
        Speech::Transducer(t, _lease) => records::run(rec, &Swapped(t, swaps), speakers, &o),
    }
}

/// The live draft of one stream: a thread with its own model copy and pipeline; `push` hands it audio and returns the
/// newest text it has.
pub struct LiveDraft {
    tx: Option<SyncSender<Vec<f32>>>,
    text: Arc<Mutex<(u64, String)>>,
    seen: u64,
    /// set at the stop: the draft thread ends after its current block
    quit: Arc<AtomicBool>,
}

impl LiveDraft {
    /// `wall_clock`: re-decodes spaced by real time (a live recording); false: by an estimate (a fast check run).
    pub fn start(s: &Settings, model: &Path, threads: usize, wall_clock: bool) -> Result<LiveDraft, String> {
        let m = load(model, threads.max(1))?;
        let (lang, beam) = (s.lang.clone(), s.beam);
        let mut gain = s.auto_gain.then(AutoGain::default);
        Pipeline::new(&m, 16000, &langs(&lang), Options { beam, wall_clock })?;
        LiveDraft::spawn(move |rx, shared, quit| {
            let Ok(mut p) = Pipeline::new(&m, 16000, &langs(&lang), Options { beam, wall_clock }) else { return };
            for x in rx {
                if quit.load(Ordering::SeqCst) {
                    return;
                }
                if let Some(u) = p.push(&x, gain.as_mut())
                    && let Ok(mut g) = shared.lock()
                {
                    *g = (g.0 + 1, u.text);
                }
            }
        })
    }

    /// The draft thread runs `work` on the audio queue until `quit`; the text it sets (with a change count) is what
    /// `push` and `finish` return.
    fn spawn(work: impl FnOnce(Receiver<Vec<f32>>, Arc<Mutex<(u64, String)>>, Arc<AtomicBool>) + Send + 'static) -> Result<LiveDraft, String> {
        let (tx, rx) = sync_channel::<Vec<f32>>(BACKLOG);
        let text = Arc::new(Mutex::new((0u64, String::new())));
        let quit = Arc::new(AtomicBool::new(false));
        let (shared, q) = (text.clone(), quit.clone());
        std::thread::Builder::new().name("record-draft-asr".into()).spawn(move || work(rx, shared, q)).map_err(|e| e.to_string())?;
        Ok(LiveDraft { tx: Some(tx), text, seen: 0, quit })
    }
}

/// No live recognition: the text comes from the pass after the recording.
pub struct NoDraft;

impl records::Draft for NoDraft {
    fn push(&mut self, _: &[f32]) -> Option<String> {
        None
    }

    fn finish(self: Box<Self>) -> String {
        String::new()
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

    /// The text shown so far, at once: a draft behind the recording is not caught up (the pass writes the text),
    /// so the stop never waits for it.
    fn finish(mut self: Box<Self>) -> String {
        self.quit.store(true, Ordering::SeqCst);
        self.tx = None;
        self.text.lock().map(|g| g.1.clone()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use records::Draft;

    #[test]
    fn a_piece_is_written_the_users_way() {
        struct Says;
        impl records::Recognize for Says {
            fn text(&self, piece: &[f32]) -> Option<String> {
                (!piece.is_empty()).then(|| "Верцель, верцелю".into())
            }
        }
        let swaps = texts::swap::Swaps::new(&[texts::swap::Swap { heard: vec!["верцель".into()], write: "Vercel".into() }]);
        use records::Recognize;
        assert_eq!(Swapped(&Says, swaps.clone()).text(&[0.1]).as_deref(), Some("Vercel, верцелю"));
        assert_eq!(Swapped(&Says, swaps).text(&[]), None);
        assert_eq!(Swapped(&Says, Default::default()).text(&[0.1]).as_deref(), Some("Верцель, верцелю"));
    }

    #[test]
    fn draft_backlog_is_bounded_and_push_never_waits() {
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let (count, counted) = std::sync::mpsc::channel::<usize>();
        let d = LiveDraft::spawn(move |rx, _, _| {
            let _ = wait.recv(); // a draft far behind the recording
            let _ = count.send(rx.iter().count());
        })
        .unwrap();
        let mut d: Box<dyn Draft> = Box::new(d);
        let t = std::time::Instant::now();
        for _ in 0..BACKLOG * 3 {
            d.push(&[0.0; 320]);
        }
        assert!(t.elapsed() < std::time::Duration::from_secs(2), "push waited for the draft");
        go.send(()).unwrap();
        d.finish();
        let queued = counted.recv().unwrap();
        assert!(queued <= BACKLOG, "{queued} blocks kept in memory");
    }

    #[test]
    fn finish_does_not_wait_for_a_draft_behind_the_recording() {
        let d = LiveDraft::spawn(move |rx, shared, _| {
            for _ in rx {
                std::thread::sleep(std::time::Duration::from_millis(100)); // slower than the audio
                if let Ok(mut g) = shared.lock() {
                    *g = (g.0 + 1, "shown".into());
                }
            }
        })
        .unwrap();
        let mut d: Box<dyn Draft> = Box::new(d);
        for _ in 0..200 {
            d.push(&[0.0; 320]);
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
        let t = std::time::Instant::now();
        let text = d.finish();
        assert!(t.elapsed() < std::time::Duration::from_millis(500), "stop waited {:?} for the draft", t.elapsed());
        assert_eq!(text, "shown");
    }
}
