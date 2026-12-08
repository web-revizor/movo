//! Diagnostics, off by default: every dictation's microphone audio (as the recognizer got it, before auto gain) is
//! saved as `<time>.wav`, with `<time>.txt` holding the languages and the text written; the newest `KEEP` dictations
//! stay. On with the `keep_dictations` setting (folder `%AppData%\Movo\dictations`) or `MOVO_KEEP_DICTATIONS=<folder>`
//! (dev runs; wins over the setting). Replay with `movo.exe --wav <time>.wav --lang <langs> --realtime --clock real`.

use std::path::{Path, PathBuf};

pub const ENV: &str = "MOVO_KEEP_DICTATIONS";
/// Dictations kept; older ones are deleted after each save.
const KEEP: usize = 50;

/// Where the setting keeps dictations.
pub fn default_dir() -> PathBuf {
    let app_data = std::env::var_os("APPDATA").map_or_else(|| PathBuf::from("."), PathBuf::from);
    app_data.join("Movo").join("dictations")
}

/// The folder dictations go to: the variable's, else the setting's when it is on, else none.
pub fn folder(setting: bool) -> Option<PathBuf> {
    match std::env::var_os(ENV).filter(|d| !d.is_empty()) {
        Some(d) => Some(PathBuf::from(d)),
        None => setting.then(default_dir),
    }
}

pub struct Keeper {
    dir: PathBuf,
    rate: u32,
    audio: Vec<f32>,
}

impl Keeper {
    pub fn new(dir: PathBuf, rate: u32) -> Keeper {
        Keeper { dir, rate, audio: Vec::new() }
    }

    pub fn push(&mut self, x: &[f32]) {
        self.audio.extend_from_slice(x);
    }

    /// Writes the audio and the text; errors go to stderr (a diagnostic must not stop dictation).
    pub fn save(self, langs: &[String], text: &str) {
        let stamp = stamp();
        let r = std::fs::create_dir_all(&self.dir)
            .map_err(|e| e.to_string())
            .and_then(|_| write_wav(&self.dir.join(format!("{stamp}.wav")), self.rate, &self.audio))
            .and_then(|_| {
                let body = format!("langs: {}\nrate: {}\n\n{text}\n", langs.join(","), self.rate);
                std::fs::write(self.dir.join(format!("{stamp}.txt")), body).map_err(|e| e.to_string())
            });
        if let Err(e) = r {
            eprintln!("keeping the dictation: {e}");
        }
        prune(&self.dir, KEEP);
    }
}

/// Whether `name` is one of the files a dictation is saved as (`<YYYY-MM-DD_HH-MM-SS-mmm>.wav` or `.txt`).
fn ours(name: &str) -> Option<&str> {
    let stem = name.strip_suffix(".wav").or_else(|| name.strip_suffix(".txt"))?;
    let shape = stem.len() == 23 && stem.char_indices().all(|(i, c)| match i {
        4 | 7 | 13 | 16 | 19 => c == '-',
        10 => c == '_',
        _ => c.is_ascii_digit(),
    });
    shape.then_some(stem)
}

/// Deletes all but the newest `keep` dictations in `dir`; other files are never touched.
fn prune(dir: &Path, keep: usize) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<(String, PathBuf)> =
        rd.flatten().filter_map(|e| Some((ours(e.file_name().to_str()?)?.to_string(), e.path()))).collect();
    let mut stems: Vec<&String> = files.iter().map(|(s, _)| s).collect();
    stems.sort();
    stems.dedup();
    let Some(cut) = stems.len().checked_sub(keep).filter(|&n| n > 0).map(|n| stems[n - 1].clone()) else { return };
    files.retain(|(s, _)| *s <= cut);
    for (_, p) in files {
        if let Err(e) = std::fs::remove_file(&p) {
            eprintln!("{}: {e}", p.display());
        }
    }
}

fn stamp() -> String {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    // SAFETY: GetLocalTime only fills the returned struct.
    let t = unsafe { GetLocalTime() };
    format!("{:04}-{:02}-{:02}_{:02}-{:02}-{:02}-{:03}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds)
}

/// Mono 16-bit PCM WAV at `rate`.
fn write_wav(p: &Path, rate: u32, x: &[f32]) -> Result<(), String> {
    let data = u32::try_from(x.len() * 2).map_err(|e| e.to_string())?;
    let mut b = Vec::with_capacity(44 + data as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&1u16.to_le_bytes()); // mono
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for v in x {
        b.extend_from_slice(&(((v * 32768.0).round().clamp(-32768.0, 32767.0)) as i16).to_le_bytes());
    }
    std::fs::write(p, b).map_err(|e| format!("{}: {e}", p.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_wav_reads_back() {
        let dir = std::env::temp_dir().join(format!("movo-keep-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a.wav");
        let x: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.01).sin() * 0.5).collect();
        write_wav(&p, 48000, &x).unwrap();
        let (y, rate) = engine::wav::read(p.to_str().unwrap()).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!((rate, y.len()), (48000, x.len()));
        assert!(x.iter().zip(&y).all(|(a, b)| (a - b).abs() < 1e-3));
    }

    #[test]
    fn only_the_newest_dictations_stay_and_other_files_are_left_alone() {
        let dir = std::env::temp_dir().join(format!("movo-prune-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let stems = ["2026-12-08_03-33-10-752", "2026-12-08_03-34-23-449", "2026-12-08_03-34-34-570", "2026-12-09_00-00-00-000"];
        for s in stems {
            std::fs::write(dir.join(format!("{s}.wav")), b"").unwrap();
            std::fs::write(dir.join(format!("{s}.txt")), b"").unwrap();
        }
        for other in ["notes.txt", "2026-12-08.wav", "2026-12-01_00-00-00-000.wav.bak"] {
            std::fs::write(dir.join(other), b"").unwrap();
        }
        prune(&dir, 2);
        let mut left: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
        left.sort();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            left,
            [
                "2026-12-01_00-00-00-000.wav.bak",
                "2026-12-08.wav",
                "2026-12-08_03-34-34-570.txt",
                "2026-12-08_03-34-34-570.wav",
                "2026-12-09_00-00-00-000.txt",
                "2026-12-09_00-00-00-000.wav",
                "notes.txt",
            ]
        );
    }
}
