//! Live recognition of every line of the other side of a test call, fed in 20 ms blocks at speaking pace, for
//! tools/asr_live.py (errors, delay, rewrites, load).
//! asr_live <dialog dir> --tinyasr <model.tzf> | --online <sherpa-onnx streaming transducer dir> | --times <offline dir>
//!     [--threads 4] [--lang uk]
//! One model per run, so its memory and processor time can be measured from outside. Prints one JSON object per line
//! of truth.tsv: {"line", "dur", "busy": seconds spent recognizing, "wait": seconds from the last block to the final
//! text, "shown": [[seconds, text], ...], "text"}. --times prints {"line", "words": [[end second, word], ...]} of an
//! offline Parakeet instead: when each word was said.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const RATE: usize = 16000;
const BLOCK: usize = RATE / 50;

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn json_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn file(dir: &Path, name: &str) -> Option<String> {
    let p = dir.join(name);
    p.is_file().then(|| p.to_string_lossy().into_owned())
}

/// Feeds `x` at speaking pace; `push` returns the text shown after a block, `finish` the final one.
fn live(i: usize, x: &[f32], mut push: impl FnMut(&[f32]) -> String, finish: impl FnOnce() -> String) {
    let (t0, mut busy) = (Instant::now(), 0.0);
    let mut shown: Vec<(f64, String)> = vec![];
    for (n, block) in x.chunks(BLOCK).enumerate() {
        // the microphone gives a block once it has been spoken
        let due = Duration::from_secs_f64(((n + 1) * BLOCK) as f64 / RATE as f64);
        if let Some(wait) = due.checked_sub(t0.elapsed()) {
            std::thread::sleep(wait);
        }
        let t = Instant::now();
        let text = push(block);
        busy += t.elapsed().as_secs_f64();
        if shown.last().map_or(!text.is_empty(), |s| s.1 != text) {
            shown.push((t0.elapsed().as_secs_f64(), text));
        }
    }
    let t = Instant::now();
    let text = finish();
    let wait = t.elapsed().as_secs_f64();
    busy += wait;
    shown.push((t0.elapsed().as_secs_f64(), text.clone()));
    let list: Vec<String> = shown.iter().map(|(t, s)| format!("[{t:.3}, {}]", json_str(s))).collect();
    println!(
        "{{\"line\": {i}, \"dur\": {:.3}, \"busy\": {busy:.3}, \"wait\": {wait:.3}, \"shown\": [{}], \"text\": {}}}",
        x.len() as f64 / RATE as f64,
        list.join(", "),
        json_str(&text)
    );
}

fn online(dir: &Path, threads: usize) -> Result<sherpa_onnx::OnlineRecognizer, String> {
    let mut c = sherpa_onnx::OnlineRecognizerConfig::default();
    let m = &mut c.model_config;
    m.transducer.encoder = file(dir, "encoder.int8.onnx");
    m.transducer.decoder = file(dir, "decoder.int8.onnx");
    m.transducer.joiner = file(dir, "joiner.int8.onnx");
    m.tokens = file(dir, "tokens.txt");
    m.num_threads = threads as i32;
    m.provider = Some("cpu".into());
    c.decoding_method = Some("greedy_search".into());
    sherpa_onnx::OnlineRecognizer::create(&c).ok_or(format!("the model in {} did not load", dir.display()))
}

fn offline(dir: &Path, threads: usize) -> Result<sherpa_onnx::OfflineRecognizer, String> {
    let mut c = sherpa_onnx::OfflineRecognizerConfig::default();
    let m = &mut c.model_config;
    m.transducer.encoder = file(dir, "encoder.int8.onnx");
    m.transducer.decoder = file(dir, "decoder.int8.onnx");
    m.transducer.joiner = file(dir, "joiner.int8.onnx");
    m.tokens = file(dir, "tokens.txt");
    m.model_type = Some("nemo_transducer".into());
    m.num_threads = threads as i32;
    m.provider = Some("cpu".into());
    c.decoding_method = Some("greedy_search".into());
    sherpa_onnx::OfflineRecognizer::create(&c).ok_or(format!("the model in {} did not load", dir.display()))
}

fn run() -> Result<(), String> {
    let usage = "usage: asr_live <dialog dir> --tinyasr <tzf> | --online <dir> | --times <dir> [--threads 4] [--lang uk]";
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mut dialog, mut model, mut threads, mut lang) = (None, None, 4usize, "uk".to_string());
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().cloned().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--tinyasr" | "--online" | "--times" => model = Some((a.as_str(), PathBuf::from(val()?))),
            "--threads" => threads = val()?.parse().map_err(|e| format!("--threads: {e}"))?,
            "--lang" => lang = val()?,
            o if !o.starts_with("--") && dialog.is_none() => dialog = Some(PathBuf::from(o)),
            o => return Err(format!("unknown option {o}")),
        }
    }
    let (dialog, (kind, path)) = (dialog.ok_or(usage)?, model.ok_or(usage)?);
    let (x, rate) = engine::wav::read(&dialog.join("them.wav").to_string_lossy())?;
    if rate as usize != RATE {
        return Err(format!("them.wav: {rate} Hz, needs {RATE}"));
    }
    let truth = std::fs::read_to_string(dialog.join("truth.tsv")).map_err(|e| format!("truth.tsv: {e}"))?;
    let pieces: Vec<&[f32]> = truth
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            (f.len() >= 4 && f[2] != "me").then(|| Some((f[0].parse().ok()?, f[1].parse().ok()?))).flatten()
        })
        .map(|(s, d): (f64, f64)| {
            let (a, b) = ((s - 0.2).max(0.0) * RATE as f64, (s + d + 0.2) * RATE as f64);
            let b = (b as usize).min(x.len());
            &x[(a as usize).min(b)..b]
        })
        .collect();
    match kind {
        "--tinyasr" => {
            let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let m = engine::session::Models::load(&bytes, threads)?;
            for (i, x) in pieces.iter().enumerate() {
                let s = std::cell::RefCell::new(Some(engine::session::Session::new(&m, &[&lang], 4, true)));
                live(
                    i,
                    x,
                    |b| s.borrow_mut().as_mut().map(|s| s.push(b).text).unwrap_or_default(),
                    || s.borrow_mut().take().map(|s| s.finish()).unwrap_or_default(),
                );
            }
        }
        "--online" => {
            diarize::load_dlls()?;
            let r = online(&path, threads)?;
            for (i, x) in pieces.iter().enumerate() {
                let s = r.create_stream();
                s.set_option("language", &lang);
                let text = || {
                    while r.is_ready(&s) {
                        r.decode(&s);
                    }
                    r.get_result(&s).map(|r| r.text.trim().to_string()).unwrap_or_default()
                };
                live(
                    i,
                    x,
                    |b| {
                        s.accept_waveform(RATE as i32, b);
                        text()
                    },
                    || {
                        // the last words need the model's look-ahead after them
                        s.accept_waveform(RATE as i32, &vec![0.0; RATE * 6 / 10]);
                        s.input_finished();
                        text()
                    },
                );
            }
        }
        _ => {
            diarize::load_dlls()?;
            let r = offline(&path, threads)?;
            for (i, x) in pieces.iter().enumerate() {
                let s = r.create_stream();
                s.accept_waveform(RATE as i32, x);
                r.decode(&s);
                let Some(res) = s.get_result() else { continue };
                let mut words: Vec<(f32, String)> = vec![];
                for (tok, t) in res.tokens.iter().zip(res.timestamps.iter().flatten()) {
                    match words.last_mut() {
                        Some(w) if !tok.starts_with([' ', '▁']) => *w = (*t, w.1.clone() + tok),
                        _ => words.push((*t, tok.trim_start_matches([' ', '▁']).to_string())),
                    }
                }
                let list: Vec<String> = words.iter().map(|(t, w)| format!("[{t:.2}, {}]", json_str(w))).collect();
                println!("{{\"line\": {i}, \"words\": [{}]}}", list.join(", "));
            }
        }
    }
    Ok(())
}
