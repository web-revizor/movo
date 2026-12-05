//! Transcribes WAV files with tinyasr and prints the same timing lines as tools/bench.py.
//!
//! tinyasr-cli <model.tzf> <audio.wav>... [--vad earshot|none]
//!             [--mode file|live] [--lang uk|uk,ru|...] [--beam 4] [--threads N]
//!
//! --lang: one fixes the language; several (comma-separated): each full-context pass runs in each and keeps the
//! transcript the model is surest of, as the Telegram app does with the user's languages.
//!
//! --mode file (default): tinyasr's Transcription (full-context pass over pieces of at most 20 s); live: a Session fed
//! 320 ms pieces as from a microphone (streaming pass plus re-decodes of the open sentence), as the Telegram app dictates.
//! --vad earshot: earshot VAD (file mode: speech marks, live: the session's VAD); none: all audio counts as speech.
//! Default: earshot.

use std::process::ExitCode;
use std::time::Instant;

use engine::{resample, vad, wav};

const FRAME: usize = 640; // tinyasr's 40 ms speech-mark frame at 16 kHz

struct Args {
    model: String,
    audio: Vec<String>,
    vad: String,
    lang: String,
    beam: usize,
    threads: usize,
    live: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut it = std::env::args().skip(1);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let mut a = Args { model: String::new(), audio: vec![], vad: "earshot".into(), lang: "uk".into(), beam: tinyasr::DEFAULT_BEAM, threads, live: false };
    let mut pos = vec![];
    while let Some(x) = it.next() {
        let mut val = |name: &str| it.next().ok_or(format!("{name} needs a value"));
        match x.as_str() {
            "--vad" => a.vad = val("--vad")?,
            "--mode" => {
                a.live = match val("--mode")?.as_str() {
                    "live" => true,
                    "file" => false,
                    o => return Err(format!("--mode must be file or live, not {o}")),
                }
            }
            "--lang" => a.lang = val("--lang")?,
            "--beam" => a.beam = val("--beam")?.parse().map_err(|e| format!("--beam: {e}"))?,
            "--threads" => a.threads = val("--threads")?.parse().map_err(|e| format!("--threads: {e}"))?,
            _ if x.starts_with("--") => return Err(format!("unknown option {x}")),
            _ => pos.push(x),
        }
    }
    if pos.len() < 2 {
        return Err("usage: tinyasr-cli <model.tzf> <audio.wav>... [--vad earshot|none] [--lang uk] [--beam 4] [--threads N]".into());
    }
    if !["earshot", "none"].contains(&a.vad.as_str()) {
        return Err(format!("--vad must be earshot or none, not {}", a.vad));
    }
    a.model = pos.remove(0);
    a.audio = pos;
    Ok(a)
}

fn text_of(words: &[tinyasr::Word]) -> String {
    let mut s = String::new();
    for w in words {
        if !s.is_empty() && !w.join {
            s.push(' ');
        }
        s.push_str(&w.text);
    }
    s
}

/// P(speech) of one chunk, as the session's VAD hook takes it.
type VadHook = Box<dyn FnMut(&[f32]) -> f32>;

/// Live mode: the audio fed in 320 ms pieces as from a microphone; the session's committed words.
fn transcribe_live(m: &tinyasr::Models, a: &Args, audio: &[f32]) -> Result<String, String> {
    let langs: Vec<&str> = a.lang.split(',').collect();
    // the session's VAD: earshot through the host hook, or none (all speech)
    let vad: Option<VadHook> = match a.vad.as_str() {
        "earshot" => {
            let mut v = vad::Stream::new();
            Some(Box::new(move |x: &[f32]| v.chunk(x)))
        }
        _ => None,
    };
    let opt = tinyasr::Options { beam: a.beam, start_lang: langs[0].into(), vad, ..Default::default() };
    let mut s = tinyasr::Session::new(m, &langs, opt);
    let mut words = vec![];
    let mut take = |ev: Vec<tinyasr::Event>| {
        for e in ev {
            if let tinyasr::Event::Commit(w) = e {
                words.extend(w);
            }
        }
    };
    for piece in audio.chunks(5120) {
        take(s.push(piece));
    }
    take(s.finish());
    Ok(text_of(&words))
}

fn transcribe(m: &tinyasr::Models, a: &Args, audio: &[f32]) -> Result<String, String> {
    if a.live {
        return transcribe_live(m, a, audio);
    }
    let langs: Vec<&str> = a.lang.split(',').collect();
    let t = match a.vad.as_str() {
        "earshot" => {
            let marks = vad::speech_frames(audio, FRAME);
            tinyasr::Transcription::with_speech(m, audio, &marks, &langs, a.beam)
        }
        _ => tinyasr::Transcription::with_speech(m, audio, &vec![true; audio.len().div_ceil(FRAME)], &langs, a.beam),
    };
    let words: Vec<tinyasr::Word> = t.flatten().collect();
    Ok(text_of(&words))
}

fn run() -> Result<(), String> {
    let a = parse_args()?;
    let t0 = Instant::now();
    let asr = std::fs::read(&a.model).map_err(|e| format!("{}: {e}", a.model))?;
    let mut m = tinyasr::Models::load(tinyasr::Files { asr: &asr, vad: &[] })?;
    m.set_threads(a.threads);
    if !a.lang.split(',').all(|x| m.langs().iter().any(|l| l.eq_ignore_ascii_case(x))) {
        return Err(format!("model has no language {}; it has {:?}", a.lang, m.langs()));
    }
    let mode = if a.live { "live" } else { "file" };
    println!("engine=tinyasr mode={mode} vad={} beam={} threads={}  load: {:.2}s", a.vad, a.beam, a.threads, t0.elapsed().as_secs_f64());
    for path in &a.audio {
        let (audio, rate) = wav::read(path)?;
        let mut rs = resample::Resampler::new(rate, resample::RATE)?;
        let mut audio = rs.push(&audio);
        audio.extend(rs.finish());
        let dur = audio.len() as f64 / 16000.0;
        let mut text = String::new();
        for label in ["cold", "warm"] {
            let t0 = Instant::now();
            text = transcribe(&m, &a, &audio)?;
            let dt = t0.elapsed().as_secs_f64();
            println!("[{label}] {path}  audio={dur:.1}s  time={dt:.2}s  rtf={:.3}", dt / dur);
        }
        println!("  text: {text}\n");
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
