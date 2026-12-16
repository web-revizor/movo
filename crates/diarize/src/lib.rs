//! Speaker labels for one recorded stream (who speaks when, speakers numbered by first appearance) and speech to text
//! with a downloaded transducer model (`asr`). The only code that knows sherpa-onnx; voice fingerprints live in memory
//! only.

pub mod asr;
pub mod voices;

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

pub struct Diarizer {
    d: sherpa_onnx::OfflineSpeakerDiarization,
    voice: sherpa_onnx::SpeakerEmbeddingExtractor,
    speakers: usize,
    min_off: f32,
}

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

/// Seconds the segments of a second of sound take to find (4 threads).
const FINDING_PER_S: f64 = 0.021;

/// How far a silent part is after `x` of its usual time: even at first, then ever slower, never whole.
fn silent_share(x: f64) -> f64 {
    const EVEN: f64 = 0.85;
    if x < EVEN { x.max(0.0) } else { 1.0 - (1.0 - EVEN) * (-(x - EVEN) / (1.0 - EVEN)).exp() }
}

/// Runs `work`, calling `tick` with the seconds passed a few times a second until `work` calls what it is given (it
/// tells its progress itself from then on) or ends.
fn while_telling<R>(tick: impl Fn(f64) + Sync, work: impl FnOnce(&dyn Fn()) -> R) -> R {
    use std::sync::mpsc::{RecvTimeoutError, channel};
    let (stop, stopped) = channel::<()>();
    std::thread::scope(|s| {
        s.spawn(|| {
            let began = std::time::Instant::now();
            let stopped = stopped;
            while stopped.recv_timeout(std::time::Duration::from_millis(400)) == Err(RecvTimeoutError::Timeout) {
                tick(began.elapsed().as_secs_f64());
            }
        });
        // dropped when `work` ends, also by a panic: the ticking ends with it
        let stop = stop;
        work(&|| {
            let _ = stop.send(());
        })
    })
}

impl Diarizer {
    pub fn new(c: &Config) -> Result<Diarizer, String> {
        use sherpa_onnx::*;
        load_dlls()?;
        let threads = c.threads.max(1) as i32;
        let embedding = SpeakerEmbeddingExtractorConfig { model: Some(path(&c.embedding)?), num_threads: threads, ..Default::default() };
        let cfg = OfflineSpeakerDiarizationConfig {
            segmentation: OfflineSpeakerSegmentationModelConfig {
                pyannote: OfflineSpeakerSegmentationPyannoteModelConfig { model: Some(path(&c.segmentation)?), ..Default::default() },
                num_threads: threads,
                ..Default::default()
            },
            embedding: embedding.clone(),
            clustering: FastClusteringConfig {
                num_clusters: -1, // `voices::join` keeps to the told count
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
        let voice = SpeakerEmbeddingExtractor::create(&embedding).ok_or("the voice model could not be loaded")?;
        Ok(Diarizer { d, voice, speakers: c.speakers as usize, min_off: c.min_off })
    }

    /// `audio_16k`: mono 16 kHz. Empty audio or no speech gives no turns.
    pub fn turns(&self, audio_16k: &[f32]) -> Result<Vec<Turn>, String> {
        self.turns_with(audio_16k, &|_| {})
    }

    /// As `turns`, telling `done` (0..=1) how far it is. The model reports only while it fingerprints its segments:
    /// finding them before is silent, so that part is told by the time it usually takes (about a minute and a quarter
    /// for an hour of sound); grouping them after is given a fixed share.
    pub fn turns_with(&self, audio_16k: &[f32], done: &(dyn Fn(f64) + Sync)) -> Result<Vec<Turn>, String> {
        const FOUND: f64 = 0.55; // segments found
        const GROUPED: f64 = 0.85; // the model's own pass over
        if audio_16k.is_empty() {
            return Ok(vec![]);
        }
        let usual = audio_16k.len() as f64 / 16000.0 * FINDING_PER_S;
        let r = while_telling(|t| done(FOUND * silent_share(t / usual)), |told| {
            self.d.process_with_callback(audio_16k, |n, total| {
                told();
                // a panic here would end the whole program: the model calls back from C
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    done(FOUND + (GROUPED - FOUND) * f64::from(n) / f64::from(total.max(1)));
                }));
            })
        })
        .ok_or("speaker labelling failed")?;
        done(GROUPED);
        let segments: Vec<_> = r.sort_by_start_time().into_iter().filter(|s| s.end > s.start).collect();
        let count = segments.len().max(1) as f64;
        let pieces: Vec<voices::Piece> = segments
            .into_iter()
            .enumerate()
            .map(|(i, s)| {
                let p = voices::Piece { start: s.start, end: s.end, voice: self.fingerprint(audio_16k, s.start, s.end) };
                done(GROUPED + (1.0 - GROUPED) * (i + 1) as f64 / count);
                p
            })
            .collect();
        let of = voices::join(&pieces, self.speakers);
        let mut ids: Vec<usize> = vec![];
        let mut turns: Vec<Turn> = vec![];
        for (p, k) in pieces.iter().zip(of) {
            let speaker = ids.iter().position(|&x| x == k).unwrap_or_else(|| {
                ids.push(k);
                ids.len() - 1
            }) as u32;
            match turns.last_mut() {
                // pieces of one voice the diarizer took for two
                Some(t) if t.speaker == speaker && p.start - t.end <= self.min_off => t.end = t.end.max(p.end),
                _ => turns.push(Turn { start: p.start, end: p.end, speaker }),
            }
        }
        Ok(turns)
    }

    /// The voice of one turn; empty when it is too short to tell.
    fn fingerprint(&self, x: &[f32], start: f32, end: f32) -> Vec<f32> {
        const MIN: usize = 8000; // 0.5 s
        let at = |s: f32| ((s.max(0.0) as f64 * 16000.0) as usize).min(x.len());
        let piece = &x[at(start)..at(end)];
        if piece.len() < MIN {
            return vec![];
        }
        let Some(s) = self.voice.create_stream() else { return vec![] };
        s.accept_waveform(16000, piece);
        s.input_finished();
        if self.voice.is_ready(&s) { self.voice.compute(&s).unwrap_or_default() } else { vec![] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_silent_part_moves_on_and_never_ends_by_itself() {
        let at: Vec<f64> = (0..60).map(|i| silent_share(f64::from(i) / 10.0)).collect();
        assert!(at.windows(2).all(|w| w[1] > w[0]), "{at:?}");
        assert_eq!(at[0], 0.0);
        assert!((at[5] - 0.5).abs() < 1e-9 && at[59] < 1.0);
    }

    #[test]
    fn ticking_stops_once_the_work_tells_its_own_progress() {
        let ticks = std::sync::atomic::AtomicUsize::new(0);
        let count = || ticks.load(std::sync::atomic::Ordering::SeqCst);
        let pause = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
        let r = while_telling(
            |_| {
                ticks.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            },
            |told| {
                pause(1000);
                assert!(count() >= 1, "told while the work is silent");
                told();
                pause(100);
                let n = count();
                pause(900);
                assert_eq!(count(), n);
                7
            },
        );
        assert_eq!(r, 7);
    }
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
