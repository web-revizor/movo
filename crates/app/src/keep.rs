//! Diagnostics, off by default: with `MOVO_KEEP_DICTATIONS=<folder>` every dictation's microphone audio (as the
//! recognizer got it, before auto gain) is saved there as `<time>.wav`, with `<time>.txt` holding the languages and
//! the text written. Replay with `movo.exe --wav <time>.wav --lang <langs> --realtime --clock real`.

use std::path::{Path, PathBuf};

pub const ENV: &str = "MOVO_KEEP_DICTATIONS";

pub struct Keeper {
    dir: PathBuf,
    rate: u32,
    audio: Vec<f32>,
}

impl Keeper {
    /// A keeper when the variable names a folder, else None.
    pub fn from_env(rate: u32) -> Option<Keeper> {
        let dir = std::env::var_os(ENV).filter(|d| !d.is_empty())?;
        Some(Keeper { dir: PathBuf::from(dir), rate, audio: Vec::new() })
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
            eprintln!("{ENV}: {e}");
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
}
