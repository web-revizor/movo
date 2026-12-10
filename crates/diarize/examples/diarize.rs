//! Prints who speaks when in a 16 kHz WAV as RTTM lines (for tools/check_diarize.py).
//! diarize <wav> --seg <segmentation.onnx> --emb <embedding.onnx> [--threshold 0.5] [--threads 4] [--speakers N] [--min-on 0.3] [--min-off 0.5]

use std::path::PathBuf;
use std::time::Instant;

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mut wav, mut seg, mut emb, mut threshold, mut threads) = (None, None, None, 0.5f32, 4usize);
    let mut speakers = 0u32;
    let (mut min_on, mut min_off) = (diarize::Config::MIN_ON, diarize::Config::MIN_OFF);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().cloned().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--seg" => seg = Some(PathBuf::from(val()?)),
            "--emb" => emb = Some(PathBuf::from(val()?)),
            "--threshold" => threshold = val()?.parse().map_err(|e| format!("--threshold: {e}"))?,
            "--speakers" => speakers = val()?.parse().map_err(|e| format!("--speakers: {e}"))?,
            "--min-on" => min_on = val()?.parse().map_err(|e| format!("--min-on: {e}"))?,
            "--min-off" => min_off = val()?.parse().map_err(|e| format!("--min-off: {e}"))?,
            "--threads" => threads = val()?.parse().map_err(|e| format!("--threads: {e}"))?,
            o if !o.starts_with("--") && wav.is_none() => wav = Some(o.to_string()),
            o => return Err(format!("unknown option {o}")),
        }
    }
    let usage = "usage: diarize <wav> --seg <onnx> --emb <onnx> [--threshold 0.5] [--threads 4] [--speakers N] [--min-on 0.3] [--min-off 0.5]";
    let (wav, seg, emb) = (wav.ok_or(usage)?, seg.ok_or(usage)?, emb.ok_or(usage)?);
    let (x, rate) = engine::wav::read(&wav)?;
    if rate != 16000 {
        return Err(format!("{wav}: {rate} Hz, needs 16000"));
    }
    let t0 = Instant::now();
    let d = diarize::Diarizer::new(&diarize::Config { segmentation: seg, embedding: emb, threshold, threads, speakers, min_on, min_off })?;
    let turns = d.turns(&x)?;
    let name = std::path::Path::new(&wav).file_stem().map_or("x".into(), |s| s.to_string_lossy().into_owned());
    for t in &turns {
        println!("SPEAKER {name} 1 {:.3} {:.3} <NA> <NA> spk{} <NA> <NA>", t.start, t.end - t.start, t.speaker);
    }
    eprintln!("{:.1} s audio in {:.2} s", x.len() as f64 / 16000.0, t0.elapsed().as_secs_f64());
    Ok(())
}
