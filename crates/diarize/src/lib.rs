//! Speaker labels for one recorded stream: who speaks when, speakers numbered by first appearance. The only code
//! that knows sherpa-onnx; voice fingerprints live in memory only.

use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    pub start: f32,
    pub end: f32,
    pub speaker: u32,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub segmentation: PathBuf,
    pub embedding: PathBuf,
    pub threshold: f32,
    pub threads: usize,
}

pub struct Diarizer(sherpa_onnx::OfflineSpeakerDiarization);

fn path(p: &std::path::Path) -> Result<String, String> {
    if !p.is_file() {
        return Err(format!("{}: no such model file", p.display()));
    }
    p.to_str().map(str::to_string).ok_or(format!("{}: path is not valid Unicode", p.display()))
}

/// The DLLs sherpa-onnx needs, loaded once by full path from the first folder above the program that has both.
fn load_dlls() -> Result<(), String> {
    use std::sync::OnceLock;
    static DONE: OnceLock<Result<(), String>> = OnceLock::new();
    DONE.get_or_init(|| {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let names = ["onnxruntime.dll", "sherpa-onnx-c-api.dll"];
        let dir = exe
            .ancestors()
            .skip(1)
            .find(|d| names.iter().all(|n| d.join(n).is_file()))
            .ok_or("onnxruntime.dll and sherpa-onnx-c-api.dll are missing next to the program")?;
        for n in names {
            let wide: Vec<u16> = dir.join(n).as_os_str().encode_wide_z();
            // SAFETY: a NUL-terminated path; the module stays loaded for the life of the process.
            unsafe {
                windows::Win32::System::LibraryLoader::LoadLibraryExW(
                    windows::core::PCWSTR(wide.as_ptr()),
                    None,
                    windows::Win32::System::LibraryLoader::LOAD_WITH_ALTERED_SEARCH_PATH,
                )
            }
            .map_err(|e| format!("{}: {e}", dir.join(n).display()))?;
        }
        Ok(())
    })
    .clone()
}

trait WideZ {
    fn encode_wide_z(&self) -> Vec<u16>;
}

impl WideZ for std::ffi::OsStr {
    fn encode_wide_z(&self) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        self.encode_wide().chain([0]).collect()
    }
}

impl Diarizer {
    pub fn new(c: &Config) -> Result<Diarizer, String> {
        use sherpa_onnx::*;
        load_dlls()?;
        let threads = c.threads.max(1) as i32;
        let cfg = OfflineSpeakerDiarizationConfig {
            segmentation: OfflineSpeakerSegmentationModelConfig {
                pyannote: OfflineSpeakerSegmentationPyannoteModelConfig { model: Some(path(&c.segmentation)?), ..Default::default() },
                num_threads: threads,
                ..Default::default()
            },
            embedding: SpeakerEmbeddingExtractorConfig { model: Some(path(&c.embedding)?), num_threads: threads, ..Default::default() },
            clustering: FastClusteringConfig { num_clusters: -1, threshold: c.threshold, ..Default::default() },
            min_duration_on: 0.3,
            min_duration_off: 0.5,
        };
        let d = OfflineSpeakerDiarization::create(&cfg).ok_or("the speaker models could not be loaded")?;
        if d.sample_rate() != 16000 {
            return Err(format!("speaker models expect {} Hz, not 16000", d.sample_rate()));
        }
        Ok(Diarizer(d))
    }

    /// `audio_16k`: mono 16 kHz. Empty audio or no speech gives no turns.
    pub fn turns(&self, audio_16k: &[f32]) -> Result<Vec<Turn>, String> {
        if audio_16k.is_empty() {
            return Ok(vec![]);
        }
        let r = self.0.process(audio_16k).ok_or("speaker labelling failed")?;
        let mut ids: Vec<i32> = vec![];
        Ok(r.sort_by_start_time()
            .into_iter()
            .filter(|s| s.end > s.start)
            .map(|s| {
                let speaker = ids.iter().position(|&k| k == s.speaker).unwrap_or_else(|| {
                    ids.push(s.speaker);
                    ids.len() - 1
                }) as u32;
                Turn { start: s.start, end: s.end, speaker }
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn models() -> Option<Config> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../models/diarize");
        if !dir.join("segmentation.onnx").exists() || !dir.join("wespeaker-campp.onnx").exists() {
            println!("SKIP: models/diarize missing (tools/fetch_diarize_models.py)");
            return None;
        }
        Some(Config { segmentation: dir.join("segmentation.onnx"), embedding: dir.join("wespeaker-campp.onnx"), threshold: 0.5, threads: 2 })
    }

    #[test]
    fn turns_of_silence_is_empty() {
        let Some(c) = models() else { return };
        let d = Diarizer::new(&c).unwrap();
        assert_eq!(d.turns(&vec![0.0; 32000]).unwrap(), vec![]);
        assert_eq!(d.turns(&[]).unwrap(), vec![]);
    }

    #[test]
    fn numbers_by_first_appearance() {
        let Some(c) = models() else { return };
        let wav = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/dialog/uk-mixed/them.wav");
        let (x, rate) = engine::wav::read(wav.to_str().unwrap()).unwrap();
        assert_eq!(rate, 16000);
        let t = Diarizer::new(&c).unwrap().turns(&x).unwrap();
        assert!(t.len() > 10, "{} turns", t.len());
        assert_eq!(t[0].speaker, 0);
        let mut seen = 0;
        for w in &t {
            assert!(w.start < w.end && w.speaker <= seen, "{w:?} after {seen} speakers");
            seen = seen.max(w.speaker + 1);
        }
        assert!(t.windows(2).all(|p| p[0].start <= p[1].start), "sorted by start");
    }
}
