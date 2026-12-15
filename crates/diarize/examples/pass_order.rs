//! The other side of a call recognized in two orders, for tools/pass_order.py: "turns" as the clean pass does it (each
//! speaker turn on its own) and "phrases" (whole speech runs, then each word goes to the speaker talking at its time).
//! pass_order <them.wav> --tinyasr <tzf> --seg <onnx> --emb <onnx> [--threshold 0.75] [--speakers N] [--threads 4]
//!     [--lang uk] [--beam 4]
//! Prints JSON lines: {"mode", "start", "speaker", "text"}; times of each step to stderr.

use std::time::Instant;

const MAX_PIECE_S: f32 = 20.0;

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn print(mode: &str, start: f64, speaker: u32, text: &str) {
    if text.trim().is_empty() {
        return;
    }
    let text = text.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', " ");
    println!("{{\"mode\": \"{mode}\", \"start\": {start:.2}, \"speaker\": {speaker}, \"text\": \"{text}\"}}");
}

/// The speaker talking at `t`, or the one whose turn is nearest to it.
fn speaker_at(turns: &[diarize::Turn], t: f32) -> u32 {
    let far = |x: &diarize::Turn| (x.start - t).max(t - x.end).max(0.0);
    turns.iter().min_by(|a, b| far(a).total_cmp(&far(b))).map_or(0, |x| x.speaker)
}

fn run() -> Result<(), String> {
    let usage = "usage: pass_order <them.wav> --tinyasr <tzf> --seg <onnx> --emb <onnx> [--threshold 0.75] [--speakers N] [--threads 4] [--lang uk] [--beam 4]";
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mut wav, mut tzf, mut seg, mut emb) = (None, None, None, None);
    let (mut threshold, mut speakers, mut threads, mut lang, mut beam) = (0.75f32, 0u32, 4usize, "uk".to_string(), 4usize);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().cloned().ok_or(format!("{a} needs a value"));
        let bad = |e: String| format!("{a}: {e}");
        match a.as_str() {
            "--tinyasr" => tzf = Some(val()?),
            "--seg" => seg = Some(val()?),
            "--emb" => emb = Some(val()?),
            "--threshold" => threshold = val()?.parse().map_err(|e| bad(format!("{e}")))?,
            "--speakers" => speakers = val()?.parse().map_err(|e| bad(format!("{e}")))?,
            "--threads" => threads = val()?.parse().map_err(|e| bad(format!("{e}")))?,
            "--beam" => beam = val()?.parse().map_err(|e| bad(format!("{e}")))?,
            "--lang" => lang = val()?,
            o if !o.starts_with("--") && wav.is_none() => wav = Some(o.to_string()),
            o => return Err(format!("unknown option {o}")),
        }
    }
    let (wav, tzf, seg, emb) = (wav.ok_or(usage)?, tzf.ok_or(usage)?, seg.ok_or(usage)?, emb.ok_or(usage)?);
    let langs: Vec<&str> = lang.split(',').collect();
    let (mut x, rate) = engine::wav::read(&wav)?;
    if rate != 16000 {
        return Err(format!("{wav}: {rate} Hz, needs 16000"));
    }
    engine::gain::raise_whole(&mut x);
    let m = engine::session::Models::load(&std::fs::read(&tzf).map_err(|e| format!("{tzf}: {e}"))?, threads)?;
    diarize::load_dlls()?;
    let t = Instant::now();
    let d = diarize::Diarizer::new(&diarize::Config {
        segmentation: seg.into(),
        embedding: emb.into(),
        threshold,
        threads,
        speakers,
        min_on: diarize::Config::MIN_ON,
        min_off: diarize::Config::MIN_OFF,
    })?;
    let turns = d.turns(&x)?;
    eprintln!("speakers {:.1} s", t.elapsed().as_secs_f64());

    let t = Instant::now();
    for u in &turns {
        let at = |s: f32| ((s.max(0.0) as f64 * 16000.0).round() as usize).min(x.len());
        let text: Vec<String> = engine::vad::cut(&x, (at(u.start), at(u.end)), MAX_PIECE_S)
            .into_iter()
            .map(|(a, b)| engine::file::recognize(&m, &x[a..b], &langs, beam))
            .collect();
        print("turns", u.start as f64, u.speaker, &text.join(" "));
    }
    eprintln!("turns {:.1} s", t.elapsed().as_secs_f64());

    let t = Instant::now();
    for run in engine::vad::speech_runs(&x) {
        for (a, b) in engine::vad::cut(&x, run, MAX_PIECE_S) {
            let mut line: Option<(f64, u32, Vec<_>)> = None;
            for w in engine::file::words(&m, &x[a..b], &langs, beam) {
                let at = a as f64 / 16000.0;
                let who = speaker_at(&turns, (at + (w.start as f64 + w.end as f64) / 2.0) as f32);
                match &mut line {
                    Some(l) if l.1 == who || w.join => l.2.push(w),
                    _ => {
                        if let Some(l) = line.take() {
                            print("phrases", l.0, l.1, &engine::session::join(&l.2));
                        }
                        line = Some((at + w.start as f64, who, vec![w]));
                    }
                }
            }
            if let Some(l) = line {
                print("phrases", l.0, l.1, &engine::session::join(&l.2));
            }
        }
    }
    eprintln!("phrases {:.1} s", t.elapsed().as_secs_f64());
    Ok(())
}
