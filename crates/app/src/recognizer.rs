//! The recognition thread: holds the model, takes one recording at a time from the microphone's channel, reports the
//! text heard so far while it runs and the outcome at the end. Auto gain is kept across recordings (it learns the
//! microphone's level).

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use audio::Msg;
use engine::{AutoGain, Models, Options, Pipeline};

use crate::control::Outcome;

pub struct Job {
    pub rate: u32,
    pub audio: Receiver<Msg>,
    /// set: the text is not wanted; the job ends without finishing the recognition
    pub cancel: Arc<AtomicBool>,
    pub langs: Vec<String>,
    pub beam: usize,
    pub gain: bool,
    /// line and paragraph breaks in a long text (when the paragraph model was found)
    pub paragraphs: bool,
}

pub type OnText = Box<dyn Fn(&str, &str) + Send>;
pub type OnDone = Box<dyn Fn(Outcome) + Send>;

pub struct Recognizer {
    jobs: Sender<Job>,
    /// the languages the model knows
    pub langs: Vec<String>,
}

impl Recognizer {
    /// Loads the model (blocks until done); fails if it cannot be read or does not know one of `langs`. `para`: the
    /// paragraph model, used by jobs that ask for it; a file that is missing or unreadable means no breaks.
    pub fn start(model: &Path, para: &Path, threads: usize, langs: &[&str], on_text: OnText, on_done: OnDone) -> Result<Recognizer, String> {
        let bytes = std::fs::read(model).map_err(|e| texts::trf("Не вдалося прочитати модель {}: {}", &[&model.display(), &e]))?;
        let mut m = Models::load(&bytes, threads).map_err(|e| texts::trf("Модель {} не підходить: {}", &[&model.display(), &e]))?;
        let para = std::fs::read(para).ok().filter(|b| m.set_paragraphs(Some(b)).is_ok());
        let _ = m.set_paragraphs(None);
        drop(bytes);
        let known = m.langs();
        let model_langs = known.clone();
        if let Some(l) = langs.iter().find(|l| !known.iter().any(|k| k == *l)) {
            return Err(texts::trf("Модель не знає мови «{}»; є: {}", &[&l, &known.join(", ")]));
        }
        let (jobs, rx) = channel::<Job>();
        std::thread::Builder::new()
            .name("recognizer".into())
            .spawn(move || {
                let mut gain: Option<AutoGain> = None;
                let mut bound = false;
                for job in rx {
                    let want = job.paragraphs && para.is_some();
                    if want != bound {
                        bound = m.set_paragraphs(if want { para.as_deref() } else { None }).is_ok() && want;
                    }
                    if job.gain {
                        gain.get_or_insert_with(AutoGain::default);
                    } else {
                        gain = None;
                    }
                    on_done(run(&m, job, gain.as_mut(), &on_text));
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Recognizer { jobs, langs: model_langs })
    }

    pub fn submit(&self, job: Job) {
        let _ = self.jobs.send(job);
    }
}

fn run(m: &Models, job: Job, mut gain: Option<&mut AutoGain>, on_text: &OnText) -> Outcome {
    if job.rate == 0 {
        return Outcome::Failed(texts::tr("Мікрофон не дав звуку").into());
    }
    let langs: Vec<&str> = job.langs.iter().map(String::as_str).collect();
    let mut p = match Pipeline::new(m, job.rate, &langs, Options { beam: job.beam, wall_clock: true }) {
        Ok(p) => p,
        Err(e) => return Outcome::Failed(e),
    };
    let mut shown = (String::new(), String::new());
    loop {
        match job.audio.recv() {
            Ok(Msg::Audio(x)) => {
                if job.cancel.load(Ordering::SeqCst) {
                    continue; // the channel closes soon; nothing more to hear
                }
                if let Some(u) = p.push(&x, gain.as_deref_mut()) {
                    let (sure, draft) = u.parts();
                    if (sure, draft) != (shown.0.as_str(), shown.1.as_str()) {
                        on_text(sure, draft);
                        shown = (sure.to_string(), draft.to_string());
                    }
                }
            }
            Ok(Msg::Lost(e)) => return Outcome::Lost(e),
            Err(_) => break, // the recording ended
        }
    }
    if job.cancel.load(Ordering::SeqCst) {
        return Outcome::Cancelled;
    }
    Outcome::Text(p.finish(gain))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Duration;

    const MODEL: &str = "F:/Models/stt/tinyasr/en-ru-uk.tzf";
    const WAV: &str = "../../samples/tg-crop-12-32.wav";
    const LONG_WAV: &str = "../../samples/tg-2026-12-03.wav";

    /// The model and a private sample are needed; without them the test says so and fails (a skip is not a pass).
    fn setup() -> (Recognizer, Arc<Mutex<Vec<String>>>, std::sync::mpsc::Receiver<Outcome>) {
        assert!(Path::new(MODEL).exists() && Path::new(WAV).exists(), "needs {MODEL} and {WAV}");
        let texts = Arc::new(Mutex::new(vec![]));
        let t = texts.clone();
        let (tx, rx) = channel();
        let tx = Mutex::new(tx);
        let r = Recognizer::start(
            Path::new(MODEL),
            &Path::new(MODEL).with_file_name(crate::settings::PARAGRAPH_MODEL),
            4,
            &["uk"],
            Box::new(move |s, d| t.lock().unwrap().push(format!("{s}|{d}"))),
            Box::new(move |o| {
                let _ = tx.lock().unwrap().send(o);
            }),
        )
        .unwrap();
        (r, texts, rx)
    }

    fn feed(cancel: bool) -> (Job, Sender<Msg>, Vec<f32>) {
        feed_wav(WAV, cancel)
    }

    fn feed_wav(wav: &str, cancel: bool) -> (Job, Sender<Msg>, Vec<f32>) {
        let (x, rate) = engine::wav::read(wav).unwrap();
        let (tx, rx) = channel();
        let c = Arc::new(AtomicBool::new(cancel));
        (Job { rate, audio: rx, cancel: c, langs: vec!["uk".into()], beam: 4, gain: true, paragraphs: false }, tx, x)
    }

    #[test]
    fn recording_gives_text_and_live_updates() {
        let (r, texts, done) = setup();
        let (job, tx, x) = feed(false);
        r.submit(job);
        for b in x.chunks(320) {
            tx.send(Msg::Audio(b.to_vec())).unwrap();
        }
        drop(tx);
        let Outcome::Text(t) = done.recv_timeout(Duration::from_secs(60)).unwrap() else { panic!("no text") };
        assert!(t.split_whitespace().count() > 20, "{t}");
        assert!(!texts.lock().unwrap().is_empty(), "text so far was reported");
        // a cancelled one and a lost one, on the same thread afterwards
        let (job, tx, x) = feed(true);
        r.submit(job);
        tx.send(Msg::Audio(x[..16000].to_vec())).unwrap();
        drop(tx);
        assert_eq!(done.recv_timeout(Duration::from_secs(10)).unwrap(), Outcome::Cancelled);
        let (job, tx, _) = feed(false);
        r.submit(job);
        tx.send(Msg::Lost("gone".into())).unwrap();
        assert_eq!(done.recv_timeout(Duration::from_secs(10)).unwrap(), Outcome::Lost("gone".into()));
    }

    /// Each recording asks for breaks or not; the same recognizer serves both, one after another.
    #[test]
    fn paragraphs_are_chosen_per_recording() {
        assert!(Path::new(LONG_WAV).exists(), "needs {LONG_WAV}");
        let (r, _, done) = setup();
        let text = |paragraphs: bool| {
            let (mut job, tx, x) = feed_wav(LONG_WAV, false);
            job.paragraphs = paragraphs;
            r.submit(job);
            for b in x.chunks(320) {
                tx.send(Msg::Audio(b.to_vec())).unwrap();
            }
            drop(tx);
            let Outcome::Text(t) = done.recv_timeout(Duration::from_secs(120)).unwrap() else { panic!("no text") };
            t
        };
        assert!(text(true).contains('\n'), "a long text gets a break");
        assert!(!text(false).contains('\n'), "none when not asked for");
        assert!(text(true).contains('\n'), "and again when asked");
    }

    #[test]
    fn unknown_language_is_refused() {
        assert!(Path::new(MODEL).exists(), "needs {MODEL}");
        let e = Recognizer::start(Path::new(MODEL), Path::new("none"), 1, &["xx"], Box::new(|_, _| {}), Box::new(|_| {})).err().unwrap();
        assert!(e.contains("«xx»"), "{e}");
    }
}
