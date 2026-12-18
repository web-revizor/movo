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
pub(crate) struct Reader {
    reader: IMFSourceReader,
    _mf: Mf,
}

const FIRST: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

pub(crate) fn open(path: &Path) -> Result<Reader, DecodeError> {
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

pub(crate) struct Block {
    pub time: i64,
    pub samples: Vec<f32>,
    pub end: bool,
}

impl Reader {
    pub(crate) fn duration(&self) -> Option<f64> {
        // SAFETY: this reader belongs to the current thread.
        let value = unsafe { self.reader.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION) }.ok()?;
        u64::try_from(&value).ok().filter(|&d| d > 0).map(|d| d as f64 / 1e7)
    }

    pub(crate) fn seek(&self, time: i64) -> Result<(), DecodeError> {
        // SAFETY: this reader has no asynchronous requests. The position is in 100 ns units.
        unsafe { self.reader.SetCurrentPosition(&windows::core::GUID::zeroed(), &time.into()) }.map_err(failed)
    }

    pub(crate) fn block(&self) -> Result<Block, DecodeError> {
        let (mut flags, mut time) = (0u32, 0i64);
        let mut sample: Option<IMFSample> = None;
        // SAFETY: COM calls on objects owned here; data remains valid until Unlock.
        let samples = unsafe {
            self.reader.ReadSample(FIRST, 0, None, Some(&mut flags), Some(&mut time), Some(&mut sample)).map_err(failed)?;
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                return Err(DecodeError::Failed("the file could not be read to its end".into()));
            }
            if let Some(sample) = sample {
                let buf = sample.ConvertToContiguousBuffer().map_err(failed)?;
                let (mut data, mut len) = (std::ptr::null_mut::<u8>(), 0u32);
                buf.Lock(&mut data, None, Some(&mut len)).map_err(failed)?;
                let floats = if data.is_null() {
                    Vec::new()
                } else {
                    std::slice::from_raw_parts(data, len as usize).as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect()
                };
                let _ = buf.Unlock();
                floats
            } else {
                Vec::new()
            }
        };
        Ok(Block { time, samples, end: flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 })
    }
}

/// Whether `path` can be decoded: Windows reads it and has a decoder for its sound (nothing is decoded yet).
pub fn probe(path: &Path) -> Result<(), DecodeError> {
    open(path).map(|_| ())
}

/// How long `path` plays, in seconds, as the file itself says; None when it does not say.
pub fn length(path: &Path) -> Option<f64> {
    open(path).ok()?.duration()
}

/// Decodes the first audio track of `path`, handing `out` blocks of 16 kHz mono samples as they come; stops between
/// blocks once `stop` is set. An error from `out` ends it with that error.
pub fn decode(path: &Path, stop: &AtomicBool, mut out: impl FnMut(&[f32]) -> Result<(), String>) -> Result<Decoded, DecodeError> {
    let r = open(path)?;
    let mut samples = 0u64;
    while !stop.load(Ordering::SeqCst) {
        let block = r.block()?;
        if !block.samples.is_empty() {
            samples += block.samples.len() as u64;
            out(&block.samples).map_err(DecodeError::Failed)?;
        }
        if block.end {
            return Ok(Decoded::Done(samples as f64 / f64::from(RATE)));
        }
    }
    Ok(Decoded::Stopped)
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
