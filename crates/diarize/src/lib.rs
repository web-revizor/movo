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
    /// how many voices to split into; 0: found from the threshold
    pub speakers: u32,
    /// shortest speech turn kept and shortest pause between two turns of one voice, seconds
    pub min_on: f32,
    pub min_off: f32,
}

impl Config {
    pub const MIN_ON: f32 = 0.3;
    pub const MIN_OFF: f32 = 0.5;
}

pub struct Diarizer(sherpa_onnx::OfflineSpeakerDiarization);

fn path(p: &std::path::Path) -> Result<String, String> {
    if !p.is_file() {
        return Err(format!("{}: no such model file", p.display()));
    }
    p.to_str().map(str::to_string).ok_or(format!("{}: path is not valid Unicode", p.display()))
}

const DLLS: [&str; 2] = ["onnxruntime.dll", "sherpa-onnx-c-api.dll"];

/// Where the DLLs are taken from: the program's own folder; for cargo's test programs (`<profile>\deps\x.exe` or
/// `<profile>\build\<crate>\<hash>\out\x.exe`), the profile folder. Never any other folder above the program (one
/// another account may write to).
fn dll_dir(exe: &std::path::Path, has_dlls: impl Fn(&std::path::Path) -> bool) -> Option<std::path::PathBuf> {
    let own = exe.parent()?;
    let named = |d: &std::path::Path, n: &str| d.file_name().is_some_and(|f| f == n);
    let profile = if named(own, "deps") {
        own.parent()
    } else if named(own, "out") {
        own.ancestors().nth(3).filter(|b| named(b, "build")).and_then(std::path::Path::parent)
    } else {
        None
    };
    [Some(own), profile].into_iter().flatten().find(|d| has_dlls(d)).map(std::path::Path::to_path_buf)
}

/// The DLLs sherpa-onnx needs, loaded once by full path from the program's folder.
pub fn load_dlls() -> Result<(), String> {
    use std::sync::OnceLock;
    static DONE: OnceLock<Result<(), String>> = OnceLock::new();
    DONE.get_or_init(|| {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let names = DLLS;
        let dir = dll_dir(&exe, |d| names.iter().all(|n| d.join(n).is_file()))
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
            clustering: FastClusteringConfig {
                num_clusters: if c.speakers > 0 { c.speakers as i32 } else { -1 },
                threshold: c.threshold,
                ..Default::default()
            },
            min_duration_on: c.min_on,
            min_duration_off: c.min_off,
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
        Some(Config { segmentation: dir.join("segmentation.onnx"), embedding: dir.join("wespeaker-campp.onnx"), threshold: 0.5, threads: 2, speakers: 0, min_on: Config::MIN_ON, min_off: Config::MIN_OFF })
    }

    #[test]
    fn dlls_come_only_from_the_programs_own_folder() {
        let has = |dirs: &'static [&'static str]| move |d: &Path| dirs.iter().any(|x| d == Path::new(x));
        let exe = Path::new(r"D:\tools\movo\movo.exe");
        assert_eq!(dll_dir(exe, has(&[r"D:\tools\movo"])), Some(Path::new(r"D:\tools\movo").to_path_buf()));
        assert_eq!(dll_dir(exe, has(&[r"D:\tools", r"D:\"])), None, "a folder above the program is never used");
        // cargo's test programs sit in deps/ under the folder the build copies the DLLs to
        let test = Path::new(r"F:\p\target\release\deps\diarize-0123.exe");
        assert_eq!(dll_dir(test, has(&[r"F:\p\target\release"])), Some(Path::new(r"F:\p\target\release").to_path_buf()));
        assert_eq!(dll_dir(test, has(&[r"F:\p\target"])), None);
        let test = Path::new(r"F:\p\target\release\build\diarize\0123\out\diarize-0123.exe");
        assert_eq!(dll_dir(test, has(&[r"F:\p\target\release"])), Some(Path::new(r"F:\p\target\release").to_path_buf()));
        let odd = Path::new(r"D:\x\y\z\out\movo.exe");
        assert_eq!(dll_dir(odd, has(&[r"D:\"])), None, "an out folder outside cargo's build tree is not trusted");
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
