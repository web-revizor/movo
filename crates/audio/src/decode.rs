//! Audio files decoded by Windows Media Foundation into 16 kHz mono: MP3, M4A / AAC, WMA, FLAC, WAV, the sound of MP4
//! and other videos, and whatever else Windows has a decoder for (OGG / Opus only with the Web Media Extensions).

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::core::HSTRING;

/// The rate the file is turned into.
pub const RATE: u32 = 16000;

#[derive(Debug, PartialEq)]
pub enum DecodeError {
    /// Windows has no reader or decoder for this file
    Unsupported,
    /// the file has no sound
    NoAudio,
    /// it could not be opened or read: why
    Failed(String),
}

/// How a decode ended.
#[derive(Debug, PartialEq)]
pub enum Decoded {
    /// the whole file, this many seconds
    Done(f64),
    /// `stop` was set
    Stopped,
}

/// Media Foundation (and COM on this thread, when not set up yet) for the life of the value.
struct Mf {
    com: bool,
}

impl Mf {
    fn start() -> Result<Mf, DecodeError> {
        // SAFETY: plain start-up calls; each successful one is undone once in drop.
        unsafe {
            let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) {
                if com {
                    CoUninitialize();
                }
                return Err(DecodeError::Failed(e.message()));
            }
            Ok(Mf { com })
        }
    }
}

impl Drop for Mf {
    fn drop(&mut self) {
        // SAFETY: matches the successful calls of start.
        unsafe {
            let _ = MFShutdown();
            if self.com {
                CoUninitialize();
            }
        }
    }
}

fn failed(e: windows::core::Error) -> DecodeError {
    DecodeError::Failed(e.message())
}

/// A reader of a file's first audio track set to give 16 kHz mono floats; dropped before Media Foundation is shut.
struct Reader {
    reader: IMFSourceReader,
    _mf: Mf,
}

const FIRST: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

fn open(path: &Path) -> Result<Reader, DecodeError> {
    if !path.is_file() {
        return Err(DecodeError::Failed(format!("{}: no such file", path.display())));
    }
    let mf = Mf::start()?;
    let first = FIRST;
    // SAFETY: COM calls on objects owned here.
    unsafe {
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None).map_err(|e| match e.code() {
            MF_E_UNSUPPORTED_BYTESTREAM_TYPE | MF_E_UNSUPPORTED_FORMAT | MF_E_INVALID_FORMAT => DecodeError::Unsupported,
            _ => failed(e),
        })?;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false).map_err(failed)?;
        reader.SetStreamSelection(first, true).map_err(|e| match e.code() {
            MF_E_INVALIDSTREAMNUMBER => DecodeError::NoAudio,
            _ => failed(e),
        })?;
        let t = MFCreateMediaType().map_err(failed)?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).map_err(failed)?;
        t.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float).map_err(failed)?;
        t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 1).map_err(failed)?;
        t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE).map_err(failed)?;
        t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 32).map_err(failed)?;
        t.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4).map_err(failed)?;
        t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE * 4).map_err(failed)?;
        // the reader adds the decoder, the channel mix-down and the resampler itself
        reader.SetCurrentMediaType(first, None, &t).map_err(|e| match e.code() {
            MF_E_TOPO_CODEC_NOT_FOUND | MF_E_INVALIDMEDIATYPE | MF_E_UNSUPPORTED_FORMAT => DecodeError::Unsupported,
            _ => failed(e),
        })?;
        Ok(Reader { reader, _mf: mf })
    }
}

/// Whether `path` can be decoded: Windows reads it and has a decoder for its sound (nothing is decoded yet).
pub fn probe(path: &Path) -> Result<(), DecodeError> {
    open(path).map(|_| ())
}

/// How long `path` plays, in seconds, as the file itself says; None when it does not say.
pub fn length(path: &Path) -> Option<f64> {
    let r = open(path).ok()?;
    // SAFETY: a COM call on the reader owned here.
    let pv = unsafe { r.reader.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION) }.ok()?;
    // in units of 100 ns
    u64::try_from(&pv).ok().filter(|&d| d > 0).map(|d| d as f64 / 1e7)
}

/// Decodes the first audio track of `path`, handing `out` blocks of 16 kHz mono samples as they come; stops between
/// blocks once `stop` is set. An error from `out` ends it with that error.
pub fn decode(path: &Path, stop: &AtomicBool, mut out: impl FnMut(&[f32]) -> Result<(), String>) -> Result<Decoded, DecodeError> {
    let r = open(path)?;
    let (reader, first) = (&r.reader, FIRST);
    // SAFETY: COM calls on objects owned here; the locked buffer is read only between Lock and Unlock.
    unsafe {
        let mut samples: u64 = 0;
        loop {
            if stop.load(Ordering::SeqCst) {
                return Ok(Decoded::Stopped);
            }
            let mut flags = 0u32;
            let mut sample: Option<IMFSample> = None;
            reader.ReadSample(first, 0, None, Some(&mut flags), None, Some(&mut sample)).map_err(failed)?;
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                return Err(DecodeError::Failed("the file could not be read to its end".into()));
            }
            if let Some(s) = sample {
                let buf = s.ConvertToContiguousBuffer().map_err(failed)?;
                let (mut p, mut len) = (std::ptr::null_mut::<u8>(), 0u32);
                buf.Lock(&mut p, None, Some(&mut len)).map_err(failed)?;
                let n = len as usize / 4;
                let r = if p.is_null() || n == 0 {
                    Ok(())
                } else {
                    // the buffer holds 32-bit floats, as the output type asked; copied so an unaligned one is fine
                    let x: Vec<f32> = std::slice::from_raw_parts(p, n * 4).as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
                    samples += n as u64;
                    out(&x)
                };
                let _ = buf.Unlock();
                r.map_err(DecodeError::Failed)?;
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(Decoded::Done(samples as f64 / f64::from(RATE)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples").join(name)
    }

    fn all(path: &Path) -> Result<(Vec<f32>, Decoded), DecodeError> {
        let mut x = vec![];
        let d = decode(path, &AtomicBool::new(false), |b| {
            x.extend_from_slice(b);
            Ok(())
        })?;
        Ok((x, d))
    }

    #[test]
    fn a_48k_wav_comes_out_at_16k_mono_and_full_length() {
        let p = sample("tg-crop-12-32-48k.wav");
        let (x, d) = all(&p).unwrap();
        let secs = std::fs::metadata(&p).unwrap().len() as f64 / (48000.0 * 2.0);
        let Decoded::Done(s) = d else { panic!("{d:?}") };
        assert!((s - secs).abs() < 0.1, "{s} s decoded, about {secs} s in the file");
        assert_eq!(x.len() as f64, (s * 16000.0).round());
        let peak = x.iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.01 && peak <= 1.0, "peak {peak}");
    }

    #[test]
    fn not_audio_is_unsupported_and_a_missing_file_fails() {
        let dir = std::env::temp_dir().join(format!("movo-decode-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let junk = dir.join("notes.mp3");
        std::fs::write(&junk, b"just some text, not audio at all").unwrap();
        let r = all(&junk).map(|_| ());
        assert!(matches!(r, Err(DecodeError::Unsupported | DecodeError::Failed(_))), "{r:?}");
        assert!(matches!(all(&dir.join("none.mp3")), Err(DecodeError::Failed(_))));
        assert_eq!(probe(&junk), all(&junk).map(|_| ()), "probe says what decode would");
        assert_eq!(probe(&sample("tg-crop-12-32.wav")), Ok(()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_set_stop_ends_it_before_any_block() {
        let mut blocks = 0;
        let r = decode(&sample("tg-crop-12-32.wav"), &AtomicBool::new(true), |_| {
            blocks += 1;
            Ok(())
        });
        assert_eq!((r, blocks), (Ok(Decoded::Stopped), 0));
    }
}
