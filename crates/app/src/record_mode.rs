//! Offline clean pass: `movo --record <dir> [--speakers on|off] [--keep-audio] [--model f.tzf] [--seg f.onnx]
//! [--emb f.onnx] [--threshold 0.5] [--lang uk] [--beam 4] [--threads 4] [--engine file|live]` runs the pass of a
//! finished recording on a folder holding `me.wav` / `them.wav` (meta.json is made when missing) and writes
//! `record.md` there. Speaker models default to `segmentation.onnx` / `embedding.onnx` beside the speech model.

use std::path::{Path, PathBuf};
use std::time::Instant;

use engine::{Models, Options, Pipeline};

use crate::settings::Settings;

struct RecordArgs {
    dir: PathBuf,
    speakers: bool,
    keep_audio: bool,
    model: PathBuf,
    seg: Option<PathBuf>,
    emb: Option<PathBuf>,
    threshold: f32,
    lang: String,
    beam: usize,
    threads: usize,
    live: bool,
}

fn parse(args: &[String], s: &Settings, dir: &Path) -> Result<RecordArgs, String> {
    let exe_dir = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)).unwrap_or_default();
    let mut a = RecordArgs {
        dir: PathBuf::new(),
        speakers: true,
        keep_audio: false,
        model: s.model_path(dir, &exe_dir),
        seg: None,
        emb: None,
        threshold: 0.5,
        lang: s.lang.clone(),
        beam: s.beam,
        threads: s.threads,
        live: false,
    };
    let mut it = args.iter();
    while let Some(x) = it.next() {
        let mut val = |name: &str| it.next().cloned().ok_or(format!("{name} needs a value"));
        match x.as_str() {
            "--record" => a.dir = PathBuf::from(val("--record")?),
            "--speakers" => {
                a.speakers = match val("--speakers")?.as_str() {
                    "on" => true,
                    "off" => false,
                    o => return Err(format!("--speakers must be on or off, not {o}")),
                }
            }
            "--keep-audio" => a.keep_audio = true,
            "--model" => a.model = PathBuf::from(val("--model")?),
            "--seg" => a.seg = Some(PathBuf::from(val("--seg")?)),
            "--emb" => a.emb = Some(PathBuf::from(val("--emb")?)),
            "--threshold" => a.threshold = val("--threshold")?.parse().map_err(|e| format!("--threshold: {e}"))?,
            "--lang" => a.lang = val("--lang")?,
            "--beam" => a.beam = val("--beam")?.parse().map_err(|e| format!("--beam: {e}"))?,
            "--threads" => a.threads = val("--threads")?.parse().map_err(|e| format!("--threads: {e}"))?,
            "--engine" => {
                a.live = match val("--engine")?.as_str() {
                    "file" => false,
                    "live" => true,
                    o => return Err(format!("--engine must be file or live, not {o}")),
                }
            }
            o => return Err(format!("unknown option {o}")),
        }
    }
    if a.dir.as_os_str().is_empty() {
        return Err("usage: movo --record <dir> [--speakers on|off] [--keep-audio] [--model f.tzf] [--seg f.onnx] [--emb f.onnx] [--threshold 0.5] [--lang uk] [--beam 4] [--threads 4] [--engine file|live]".into());
    }
    Ok(a)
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

/// The live pipeline fed each piece as fast as it takes it.
struct LiveMode<'a> {
    m: &'a Models,
    langs: Vec<&'a str>,
    beam: usize,
}

impl records::Recognize for LiveMode<'_> {
    fn text(&self, piece: &[f32]) -> Option<String> {
        let mut p = Pipeline::new(self.m, 16000, &self.langs, Options { beam: self.beam, wall_clock: false }).ok()?;
        for block in piece.chunks(320) {
            p.push(block, None);
        }
        Some(p.finish(None))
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

pub fn run(args: &[String], s: &Settings, dir: &Path) -> Result<(), String> {
    let a = parse(args, s, dir)?;
    let t0 = Instant::now();
    let bytes = std::fs::read(&a.model).map_err(|e| format!("{}: {e}", a.model.display()))?;
    let m = Models::load(&bytes, a.threads)?;
    drop(bytes);
    let voices = if a.speakers {
        let seg = a.seg.clone().unwrap_or_else(|| a.model.with_file_name("segmentation.onnx"));
        let emb = a.emb.clone().unwrap_or_else(|| a.model.with_file_name("embedding.onnx"));
        let c = diarize::Config { segmentation: seg, embedding: emb, threshold: a.threshold, threads: a.threads };
        Some(Voices(diarize::Diarizer::new(&c)?))
    } else {
        None
    };
    println!("models loaded in {:.2}s", t0.elapsed().as_secs_f64());

    let mut rec = records::open(&a.dir, std::time::SystemTime::now())?;
    let audio_s = seconds(&a.dir.join("me.wav")).max(seconds(&a.dir.join("them.wav")));
    let folder = a.dir.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
    let o = records::PassOptions {
        speakers: a.speakers,
        keep_audio: a.keep_audio,
        title: records::title(rec.meta.app.as_deref(), &folder, audio_s),
    };
    let langs: Vec<&str> = a.lang.split(',').map(str::trim).filter(|l| !l.is_empty()).collect();
    let (file, live) = (FileMode { m: &m, langs: langs.clone(), beam: a.beam }, LiveMode { m: &m, langs, beam: a.beam });
    let r: &dyn records::Recognize = if a.live { &live } else { &file };
    let t1 = Instant::now();
    records::run(&mut rec, r, voices.as_ref().map(|v| v as &dyn records::Speakers), &o)?;
    println!("pass: {:.2} s for {audio_s:.1} s audio", t1.elapsed().as_secs_f64());
    println!("{}", a.dir.join("record.md").display());
    Ok(())
}
