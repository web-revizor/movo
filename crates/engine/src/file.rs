//! File mode: one finished piece of audio (at most 20 s) recognized at once.

use crate::session::Models;

/// tinyasr's speech-mark frame: 40 ms at 16 kHz.
const FRAME: usize = 640;

/// `piece`: 16 kHz mono, at most 20 s (tinyasr cuts longer input and loses words at the cut).
pub fn recognize(m: &Models, piece: &[f32], langs: &[&str], beam: usize) -> String {
    crate::session::join(&words(m, piece, langs, beam))
}

/// The same with each word's time, seconds from the start of `piece`.
pub fn words(m: &Models, piece: &[f32], langs: &[&str], beam: usize) -> Vec<tinyasr::Word> {
    if piece.is_empty() {
        return vec![];
    }
    let marks = crate::vad::speech_frames(piece, FRAME);
    tinyasr::Transcription::with_speech(m.inner(), piece, &marks, langs, beam).flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(s: &str) -> Vec<String> {
        s.to_lowercase().split(|c: char| !c.is_alphanumeric() && c != '\'').filter(|w| !w.is_empty()).map(str::to_string).collect()
    }

    fn wer(r: &[String], h: &[String]) -> f32 {
        let mut prev: Vec<usize> = (0..=h.len()).collect();
        for (i, a) in r.iter().enumerate() {
            let mut cur = vec![i + 1; h.len() + 1];
            for (j, b) in h.iter().enumerate() {
                cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + usize::from(a != b));
            }
            prev = cur;
        }
        prev[h.len()] as f32 / r.len() as f32
    }

    #[test]
    fn recognize_matches_reference() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
        let model_path = std::env::var("MOVO_TEST_MODEL").unwrap_or(format!("{root}/models/en-ru-uk.tzf"));
        let (Ok(model), Ok(expected)) = (std::fs::read(&model_path), std::fs::read_to_string(format!("{root}/samples/expected.json"))) else {
            println!("SKIP: {model_path} or samples/expected.json missing (MOVO_TEST_MODEL names the .tzf)");
            return;
        };
        let key = "\"samples/tg-crop-12-32.wav --gain off\": \"";
        let start = expected.find(key).expect("reference text") + key.len();
        let reference = &expected[start..start + expected[start..].find('"').unwrap()];
        let (x, rate) = crate::wav::read(&format!("{root}/samples/tg-crop-12-32.wav")).unwrap();
        assert_eq!(rate, 16000);
        let m = Models::load(&model, 4).unwrap();
        let text = recognize(&m, &x, &["uk"], 4);
        let e = wer(&words(reference), &words(&text));
        assert!(e <= 0.10, "WER {e:.3}: {text}");
    }
}
