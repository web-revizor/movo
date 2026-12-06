//! 16 kHz mono 16-bit WAV, written while recording and repaired after a crash.

use std::path::Path;

const RATE: u32 = 16000;

pub struct WavWriter {
    f: std::io::BufWriter<std::fs::File>,
    samples: u64,
}

fn header(data_bytes: u32) -> [u8; 44] {
    let mut h = [0u8; 44];
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&(36 + data_bytes).to_le_bytes());
    h[8..16].copy_from_slice(b"WAVEfmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes()); // PCM
    h[22..24].copy_from_slice(&1u16.to_le_bytes()); // mono
    h[24..28].copy_from_slice(&RATE.to_le_bytes());
    h[28..32].copy_from_slice(&(RATE * 2).to_le_bytes());
    h[32..34].copy_from_slice(&2u16.to_le_bytes());
    h[34..36].copy_from_slice(&16u16.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data_bytes.to_le_bytes());
    h
}

/// Writes the RIFF size and the size of the data chunk whose id starts at `data_at`.
fn sizes(f: &mut std::fs::File, data_at: u64, data_bytes: u64) -> std::io::Result<()> {
    use std::io::{Seek, SeekFrom, Write};
    let riff = u32::try_from(data_at + 8 + data_bytes - 8).unwrap_or(u32::MAX);
    let d = u32::try_from(data_bytes).unwrap_or(u32::MAX - 36);
    f.seek(SeekFrom::Start(4))?;
    f.write_all(&riff.to_le_bytes())?;
    f.seek(SeekFrom::Start(data_at + 4))?;
    f.write_all(&d.to_le_bytes())?;
    f.seek(SeekFrom::End(0))?;
    Ok(())
}

impl WavWriter {
    pub fn create(p: &Path) -> Result<WavWriter, String> {
        use std::io::Write;
        let err = |e: std::io::Error| format!("{}: {e}", p.display());
        let mut f = std::io::BufWriter::new(std::fs::File::create(p).map_err(err)?);
        f.write_all(&header(0)).map_err(err)?;
        Ok(WavWriter { f, samples: 0 })
    }

    pub fn write(&mut self, x: &[f32]) -> Result<(), String> {
        use std::io::Write;
        let bytes: Vec<u8> =
            x.iter().flat_map(|v| ((v * 32768.0).round().clamp(-32768.0, 32767.0) as i16).to_le_bytes()).collect();
        self.f.write_all(&bytes).map_err(|e| e.to_string())?;
        self.samples += x.len() as u64;
        Ok(())
    }

    /// Writes the sizes into the header and flushes.
    pub fn finish(self) -> Result<(), String> {
        let mut f = self.f.into_inner().map_err(|e| e.to_string())?;
        sizes(&mut f, 36, self.samples * 2).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())
    }
}

/// Sets the header's sizes from the file length (a crash leaves them 0 or stale) and drops a trailing odd byte.
/// Returns the number of samples.
pub fn repair_header(p: &Path) -> Result<u64, String> {
    use std::io::Read;
    let err = |e: std::io::Error| format!("{}: {e}", p.display());
    let mut f = std::fs::OpenOptions::new().read(true).write(true).open(p).map_err(err)?;
    let mut head = vec![0u8; 64 * 1024];
    let n = f.read(&mut head).map_err(err)?;
    head.truncate(n);
    if n < 12 || &head[0..4] != b"RIFF" || &head[8..12] != b"WAVE" {
        return Err(format!("{}: not a WAV file", p.display()));
    }
    // the data chunk: the first chunk named "data" (its stored size may be 0 or stale, so it ends the walk)
    let mut at = 12usize;
    let data_at = loop {
        if at + 8 > head.len() {
            return Err(format!("{}: no data chunk", p.display()));
        }
        if &head[at..at + 4] == b"data" {
            break at as u64;
        }
        let size = u32::from_le_bytes(head[at + 4..at + 8].try_into().unwrap_or_default()) as usize;
        at += 8 + size + (size & 1);
    };
    let len = f.metadata().map_err(err)?.len();
    let mut data = len - (data_at + 8);
    if data % 2 == 1 {
        data -= 1;
        f.set_len(data_at + 8 + data).map_err(err)?;
    }
    sizes(&mut f, data_at, data).map_err(err)?;
    f.sync_all().map_err(err)?;
    Ok(data / 2)
}

/// Mono f32 at 16 kHz.
pub fn read(p: &Path) -> Result<Vec<f32>, String> {
    let (x, rate) = engine::wav::read(&p.to_string_lossy())?;
    if rate != RATE {
        return Err(format!("{}: {rate} Hz, needs {RATE}", p.display()));
    }
    Ok(x)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Seek, SeekFrom, Write};

    fn temp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("movo-wav-test-{name}-{}.wav", std::process::id()))
    }

    fn sine() -> Vec<f32> {
        (0..16000).map(|i| (i as f32 * 0.05).sin() * 0.5).collect()
    }

    fn write_sine(p: &Path) {
        let mut w = WavWriter::create(p).unwrap();
        let x = sine();
        w.write(&x[..7000]).unwrap();
        w.write(&x[7000..]).unwrap();
        w.finish().unwrap();
    }

    #[test]
    fn writer_output_reads_back() {
        let p = temp("back");
        write_sine(&p);
        let y = read(&p).unwrap();
        assert_eq!(y.len(), 16000);
        assert!(sine().iter().zip(&y).all(|(a, b)| (a - b).abs() <= 1.5 / 32768.0));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn repair_fixes_zero_sizes() {
        let p = temp("zero");
        write_sine(&p);
        let mut f = std::fs::OpenOptions::new().write(true).open(&p).unwrap();
        for at in [4u64, 40] {
            f.seek(SeekFrom::Start(at)).unwrap();
            f.write_all(&[0; 4]).unwrap();
        }
        drop(f);
        assert_eq!(repair_header(&p).unwrap(), 16000);
        assert_eq!(read(&p).unwrap().len(), 16000);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn repair_drops_odd_byte() {
        let p = temp("odd");
        write_sine(&p);
        std::fs::OpenOptions::new().append(true).open(&p).unwrap().write_all(&[7]).unwrap();
        assert_eq!(repair_header(&p).unwrap(), 16000);
        assert_eq!(std::fs::metadata(&p).unwrap().len(), 44 + 32000);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn repair_finds_data_after_other_chunks() {
        // as ffmpeg writes it: a LIST chunk between fmt and data, data size left 0 by a crash
        let p = temp("list");
        let mut b = header(0)[..36].to_vec();
        b.extend_from_slice(b"LIST");
        b.extend_from_slice(&6u32.to_le_bytes());
        b.extend_from_slice(b"INFOab");
        b.extend_from_slice(b"data");
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend(std::iter::repeat_n(0x11u8, 3201));
        std::fs::write(&p, &b).unwrap();
        assert_eq!(repair_header(&p).unwrap(), 1600);
        assert_eq!(read(&p).unwrap().len(), 1600);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn repair_of_header_only_file_is_zero_samples() {
        let p = temp("empty");
        WavWriter::create(&p).unwrap();
        assert_eq!(repair_header(&p).unwrap(), 0);
        assert_eq!(read(&p).unwrap(), Vec::<f32>::new());
        let _ = std::fs::remove_file(&p);
    }
}
