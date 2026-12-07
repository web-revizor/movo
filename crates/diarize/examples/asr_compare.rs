//! Recognizes every line of the other side of a test call with tinyasr and with sherpa-onnx models, for
//! tools/asr_compare.py (WER of each model and of their word vote).
//! asr_compare <dialog dir> --tinyasr <model.tzf> [--nemo <dir>] [--moonshine <dir>] [--threads 4]
//! <dialog dir> holds them.wav and truth.tsv (tools/make_dialog.py). Prints one JSON object per line:
//! {"line": i, "start": s, "dur": s, "model": name, "secs": recognition time, "text": ...}; load times go to stderr.

use std::path::{Path, PathBuf};
use std::time::Instant;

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

fn sherpa(kind: &str, dir: &Path, threads: usize) -> Result<sherpa_onnx::OfflineRecognizer, String> {
    use sherpa_onnx::*;
    diarize::load_dlls()?;
    let mut c = OfflineRecognizerConfig::default();
    let m = &mut c.model_config;
    m.tokens = file(dir, "tokens.txt");
    m.num_threads = threads as i32;
    m.provider = Some("cpu".into());
    match kind {
        "nemo" => {
            m.transducer.encoder = file(dir, "encoder.int8.onnx");
            m.transducer.decoder = file(dir, "decoder.int8.onnx");
            m.transducer.joiner = file(dir, "joiner.int8.onnx");
            m.model_type = Some("nemo_transducer".into());
            c.decoding_method = Some("greedy_search".into());
        }
        _ => {
            m.moonshine.encoder = file(dir, "encoder_model.ort");
            m.moonshine.merged_decoder = file(dir, "decoder_model_merged.ort");
        }
    }
    OfflineRecognizer::create(&c).ok_or(format!("{kind}: the model in {} did not load", dir.display()))
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mut dialog, mut tiny, mut threads) = (None, None, 4usize);
    let mut others: Vec<(&str, PathBuf)> = vec![];
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().cloned().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--tinyasr" => tiny = Some(val()?),
            "--nemo" => others.push(("nemo", PathBuf::from(val()?))),
            "--moonshine" => others.push(("moonshine", PathBuf::from(val()?))),
            "--threads" => threads = val()?.parse().map_err(|e| format!("--threads: {e}"))?,
            o if !o.starts_with("--") && dialog.is_none() => dialog = Some(PathBuf::from(o)),
            o => return Err(format!("unknown option {o}")),
        }
    }
    let usage = "usage: asr_compare <dialog dir> --tinyasr <tzf> [--nemo <dir>] [--moonshine <dir>] [--threads 4]";
    let (dialog, tiny) = (dialog.ok_or(usage)?, tiny.ok_or(usage)?);
    let (x, rate) = engine::wav::read(&dialog.join("them.wav").to_string_lossy())?;
    if rate != 16000 {
        return Err(format!("them.wav: {rate} Hz, needs 16000"));
    }
    let truth = std::fs::read_to_string(dialog.join("truth.tsv")).map_err(|e| format!("truth.tsv: {e}"))?;
    let lines: Vec<(f64, f64)> = truth
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            (f.len() >= 4 && f[2] != "me").then(|| Some((f[0].parse().ok()?, f[1].parse().ok()?))).flatten()
        })
        .collect();
    let pad = 0.2;
    let piece = |s: f64, d: f64| {
        let a = (((s - pad).max(0.0)) * 16000.0) as usize;
        let b = (((s + d + pad) * 16000.0) as usize).min(x.len());
        &x[a.min(b)..b]
    };

    let t0 = Instant::now();
    let model = std::fs::read(&tiny).map_err(|e| format!("{tiny}: {e}"))?;
    let m = engine::session::Models::load(&model, threads)?;
    eprintln!("tinyasr loaded in {:.2} s", t0.elapsed().as_secs_f64());
    let out = |i: usize, s: f64, d: f64, name: &str, secs: f64, text: &str| {
        println!("{{\"line\": {i}, \"start\": {s:.3}, \"dur\": {d:.3}, \"model\": \"{name}\", \"secs\": {secs:.3}, \"text\": {}}}", json_str(text));
    };
    for (i, &(s, d)) in lines.iter().enumerate() {
        let t = Instant::now();
        let text = engine::file::recognize(&m, piece(s, d), &["uk"], 4);
        out(i, s, d, "tinyasr", t.elapsed().as_secs_f64(), &text);
    }
    drop(m);
    for (kind, dir) in &others {
        let t0 = Instant::now();
        let r = sherpa(kind, dir, threads)?;
        eprintln!("{kind} loaded in {:.2} s", t0.elapsed().as_secs_f64());
        for (i, &(s, d)) in lines.iter().enumerate() {
            let t = Instant::now();
            let st = r.create_stream();
            st.accept_waveform(16000, piece(s, d));
            r.decode(&st);
            let text = st.get_result().map(|r| r.text).unwrap_or_default();
            out(i, s, d, kind, t.elapsed().as_secs_f64(), text.trim());
        }
    }
    Ok(())
}
