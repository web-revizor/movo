//! Voice fingerprints of every speaker turn, for choosing how the pass joins the pieces of one voice.
//! voices <wav> --seg <onnx> --emb <onnx> [--threshold 0.75] [--threads 4]
//! Prints JSON lines {"start", "end", "speaker", "voice": [numbers; empty for turns under 0.5 s]}.

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let usage = "usage: voices <wav> --seg <onnx> --emb <onnx> [--threshold 0.75] [--threads 4]";
    let args: Vec<String> = std::env::args().skip(1).collect();
    let get = |n: &str| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1)).cloned();
    let (wav, seg, emb) = (args.first().ok_or(usage)?, get("--seg").ok_or(usage)?, get("--emb").ok_or(usage)?);
    let threshold = get("--threshold").map_or(Ok(0.75), |v| v.parse().map_err(|e| format!("--threshold: {e}")))?;
    let threads: usize = get("--threads").map_or(Ok(4), |v| v.parse().map_err(|e| format!("--threads: {e}")))?;
    let (x, rate) = engine::wav::read(wav)?;
    if rate != 16000 {
        return Err(format!("{wav}: {rate} Hz, needs 16000"));
    }
    let d = diarize::Diarizer::new(&diarize::Config {
        segmentation: seg.into(),
        embedding: emb.clone().into(),
        threshold,
        threads,
        speakers: 0,
        min_on: diarize::Config::MIN_ON,
        min_off: diarize::Config::MIN_OFF,
    })?;
    let e = sherpa_onnx::SpeakerEmbeddingExtractor::create(&sherpa_onnx::SpeakerEmbeddingExtractorConfig {
        model: Some(emb),
        num_threads: threads as i32,
        ..Default::default()
    })
    .ok_or("the voice model did not load")?;
    for t in d.turns(&x)? {
        let at = |s: f32| ((s.max(0.0) * 16000.0) as usize).min(x.len());
        let piece = &x[at(t.start)..at(t.end)];
        let voice = if piece.len() < 8000 {
            vec![]
        } else {
            let s = e.create_stream().ok_or("no stream")?;
            s.accept_waveform(16000, piece);
            s.input_finished();
            if e.is_ready(&s) { e.compute(&s).unwrap_or_default() } else { vec![] }
        };
        let v: Vec<String> = voice.iter().map(|n| format!("{n:.5}")).collect();
        println!("{{\"start\": {:.3}, \"end\": {:.3}, \"speaker\": {}, \"voice\": [{}]}}", t.start, t.end, t.speaker, v.join(","));
    }
    Ok(())
}
