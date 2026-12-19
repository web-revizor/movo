use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

use crate::decode::{self, RATE};

const BLOCK: usize = 1024;
const BUFFER: usize = BLOCK * 6;
const TICKS_PER_SAMPLE: i64 = 10_000_000 / RATE as i64;
const WAVEFORM_BINS: usize = 120;

pub fn waveform(paths: &[PathBuf], duration: f64, stop: &AtomicBool) -> Vec<f32> {
    let frames = (duration * f64::from(RATE)).round() as usize;
    if !duration.is_finite() || frames == 0 || paths.is_empty() || stop.load(Ordering::Relaxed) {
        return Vec::new();
    }
    let bins = frames.min(WAVEFORM_BINS);
    let mut peaks = vec![0.0f32; bins];
    let mut decoded = false;
    for path in paths {
        let mut index = 0usize;
        let mut track = vec![0.0f32; bins];
        let result = decode::decode(path, stop, |samples| {
            for &sample in samples.iter().take(frames.saturating_sub(index)) {
                // Map samples on both tracks to the same clock; do not pile an overhang into the final bin.
                let bin = ((index as u128 * bins as u128) / frames as u128) as usize;
                if sample.is_finite() {
                    track[bin] = track[bin].max(sample.abs());
                }
                index += 1;
            }
            Ok(())
        });
        if stop.load(Ordering::Relaxed) {
            return Vec::new();
        }
        if result.is_ok() && index > 0 {
            decoded = true;
            for (peak, value) in peaks.iter_mut().zip(track) {
                *peak = peak.max(value);
            }
        }
    }
    if !decoded {
        return Vec::new();
    }
    let max_peak = peaks.iter().copied().fold(0.0f32, f32::max).max(1e-6);
    peaks.into_iter().map(|p| (p / max_peak).sqrt()).collect()
}

#[derive(Clone, Debug)]
pub struct Position {
    pub seconds: f64,
    pub finished: bool,
    pub error: Option<String>,
}

pub struct Playback {
    stream: Option<cpal::Stream>,
    closed: Arc<AtomicBool>,
    output: Arc<Mutex<Output>>,
    start: f64,
}

#[derive(Default)]
struct Output {
    samples: VecDeque<f32>,
    cursor: f64,
    played: f64,
    end: bool,
    error: Option<String>,
}

impl Output {
    fn take(&mut self, step: f64) -> f32 {
        if !self.end && self.cursor + step > self.samples.len() as f64 {
            return 0.0;
        }
        let index = self.cursor as usize;
        let Some(&a) = self.samples.get(index) else { return 0.0 };
        let Some(&b) = self.samples.get(index + 1).or(self.end.then_some(&a)) else { return 0.0 };
        let value = a + (b - a) * (self.cursor - index as f64) as f32;
        let advanced = if self.end { step.min(self.samples.len() as f64 - self.cursor) } else { step };
        self.played += advanced;
        self.cursor += advanced;
        let consumed = (self.cursor as usize).min(self.samples.len());
        self.samples.drain(..consumed);
        self.cursor -= consumed as f64;
        value
    }
}

impl Playback {
    pub fn start(paths: Vec<PathBuf>, start: f64, speed: f64) -> Result<Self, String> {
        if paths.is_empty() || !start.is_finite() || start < 0.0 || !matches!(speed, 1.0 | 1.5 | 2.0) {
            return Err("invalid playback request".into());
        }
        let dev = cpal::default_host().default_output_device().ok_or("no audio output device")?;
        let cfg = dev.default_output_config().map_err(|e| e.to_string())?;
        let config = cfg.config();
        let channels = usize::from(config.channels);
        let step = f64::from(RATE) * speed / f64::from(config.sample_rate);
        let output = Arc::new(Mutex::new(Output { samples: VecDeque::with_capacity(BUFFER + BLOCK), ..Default::default() }));
        let closed = Arc::new(AtomicBool::new(false));
        let play = match cfg.sample_format() {
            SampleFormat::F32 => stream::<f32>(&dev, &config, Arc::clone(&output), channels, step),
            SampleFormat::F64 => stream::<f64>(&dev, &config, Arc::clone(&output), channels, step),
            SampleFormat::I16 => stream::<i16>(&dev, &config, Arc::clone(&output), channels, step),
            SampleFormat::I24 => stream::<cpal::I24>(&dev, &config, Arc::clone(&output), channels, step),
            SampleFormat::I32 => stream::<i32>(&dev, &config, Arc::clone(&output), channels, step),
            SampleFormat::U16 => stream::<u16>(&dev, &config, Arc::clone(&output), channels, step),
            format => return Err(format!("unsupported output format {format:?}")),
        }?;
        play.play().map_err(|e| e.to_string())?;
        let end = Arc::clone(&closed);
        let queue = Arc::clone(&output);
        std::thread::Builder::new().name("record-playback".into()).spawn(move || {
            let result = fill(&paths, start, &queue, &end);
            if let Ok(mut state) = queue.lock() {
                state.end = true;
                if let Err(error) = result {
                    state.error = Some(error);
                }
            }
        }).map_err(|e| e.to_string())?;
        Ok(Self { stream: Some(play), closed, output, start })
    }

    pub fn position(&self) -> Position {
        let state = self.output.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Position {
            seconds: self.start + state.played / f64::from(RATE),
            finished: (state.end && state.samples.is_empty()) || state.error.is_some(),
            error: state.error.clone(),
        }
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
        drop(self.stream.take());
    }
}

fn stream<T: SizedSample + FromSample<f32>>(
    dev: &cpal::Device,
    config: &cpal::StreamConfig,
    output: Arc<Mutex<Output>>,
    channels: usize,
    step: f64,
) -> Result<cpal::Stream, String> {
    let errors = Arc::clone(&output);
    dev.build_output_stream(*config, move |dst: &mut [T], _| {
        if let Ok(mut state) = output.try_lock() {
            for frame in dst.chunks_mut(channels) {
                frame.fill(T::from_sample(state.take(step)));
            }
        } else {
            dst.fill(T::from_sample(0.0));
        }
    }, move |e: cpal::Error| {
        if let Ok(mut state) = errors.lock() {
            state.error = Some(e.to_string());
        }
    }, None).map_err(|e| e.to_string())
}

struct Track {
    reader: decode::Reader,
    block: Vec<f32>,
    index: usize,
    target: Option<i64>,
    skip: usize,
    end: bool,
}

impl Track {
    fn open(path: &Path, at: f64, closed: &AtomicBool) -> Result<Self, String> {
        let reader = decode::open(path).map_err(|e| format!("{e:?}"))?;
        let end = reader.duration().is_some_and(|duration| at >= duration);
        let mut track = Self { reader, block: Vec::new(), index: 0, target: None, skip: 0, end };
        if end {
            return Ok(track);
        }
        while !closed.load(Ordering::Acquire) {
            let block = track.reader.block().map_err(|e| format!("{e:?}"))?;
            track.end = block.end;
            if !block.samples.is_empty() {
                let target = block.time.saturating_add((at * 10_000_000.0).round() as i64);
                if at > 0.0 && track.reader.seek(target).is_ok() {
                    track.target = Some(target);
                    track.end = false;
                } else {
                    let skip = (at * f64::from(RATE)).round() as usize;
                    track.index = skip.min(block.samples.len());
                    track.skip = skip - track.index;
                    track.block = block.samples;
                }
                break;
            }
            if track.end {
                break;
            }
        }
        Ok(track)
    }

    fn read(&mut self, dst: &mut [f32], closed: &AtomicBool) -> Result<usize, String> {
        let mut written = 0;
        while written < dst.len() && !closed.load(Ordering::Acquire) {
            if self.index < self.block.len() {
                let count = (dst.len() - written).min(self.block.len() - self.index);
                dst[written..written + count].copy_from_slice(&self.block[self.index..self.index + count]);
                written += count;
                self.index += count;
            } else if self.end {
                break;
            } else {
                let block = self.reader.block().map_err(|e| format!("{e:?}"))?;
                self.index = self.target.map_or(self.skip.min(block.samples.len()), |target| {
                    (target.saturating_sub(block.time).max(0) as u64).div_ceil(TICKS_PER_SAMPLE as u64) as usize
                });
                self.skip = self.skip.saturating_sub(self.index);
                if self.index < block.samples.len() {
                    self.target = None;
                }
                self.block = block.samples;
                self.end = block.end;
            }
        }
        Ok(written)
    }
}

fn fill(paths: &[PathBuf], at: f64, output: &Mutex<Output>, closed: &AtomicBool) -> Result<(), String> {
    let mut tracks = paths.iter().map(|p| Track::open(p, at, closed)).collect::<Result<Vec<_>, _>>()?;
    let gain = 1.0 / tracks.len() as f32;
    while !closed.load(Ordering::Acquire) {
        let ready = output.lock().is_ok_and(|o| o.samples.len() < BUFFER);
        if !ready {
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        let mut mixed = [0.0f32; BLOCK];
        let mut count = 0;
        for track in &mut tracks {
            let mut samples = [0.0f32; BLOCK];
            let read = track.read(&mut samples, closed)?;
            count = count.max(read);
            for (dst, src) in mixed.iter_mut().zip(&samples[..read]) {
                *dst += src * gain;
            }
        }
        if count == 0 {
            break;
        }
        output.lock().map_err(|e| e.to_string())?.samples.extend(&mixed[..count]);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playback_position_follows_samples_consumed_at_selected_speed() {
        let mut output = Output { samples: [0.0, 0.5, 1.0, 0.5].into(), end: true, ..Default::default() };
        assert_eq!(output.take(1.5), 0.0);
        assert_eq!(output.take(1.5), 0.75);
        assert_eq!(output.take(1.5), 0.5);
        assert_eq!(output.take(1.5), 0.0);
        assert_eq!(output.played, 4.0);
        assert!(output.samples.is_empty());
    }

    #[test]
    fn a_saved_wav_can_start_at_a_transcript_offset() {
        use std::io::Write;
        let path = std::env::temp_dir().join(format!("movo-playback-{}.wav", std::process::id()));
        let frames = 2 * RATE;
        let mut wav = std::fs::File::create(&path).unwrap();
        wav.write_all(b"RIFF").unwrap();
        wav.write_all(&(36 + frames * 2).to_le_bytes()).unwrap();
        wav.write_all(b"WAVEfmt ").unwrap();
        wav.write_all(&[16, 0, 0, 0, 1, 0, 1, 0]).unwrap();
        wav.write_all(&RATE.to_le_bytes()).unwrap();
        wav.write_all(&(RATE * 2).to_le_bytes()).unwrap();
        wav.write_all(&[2, 0, 16, 0]).unwrap();
        wav.write_all(b"data").unwrap();
        wav.write_all(&(frames * 2).to_le_bytes()).unwrap();
        wav.write_all(&vec![0; RATE as usize * 2]).unwrap();
        wav.write_all(&8192i16.to_le_bytes().repeat(RATE as usize)).unwrap();
        drop(wav);
        let closed = AtomicBool::new(false);
        let peaks = waveform(std::slice::from_ref(&path), 2.0, &closed);
        assert_eq!(peaks.len(), WAVEFORM_BINS);
        assert!(peaks[..60].iter().all(|v| *v <= 0.001), "{peaks:?}");
        assert!(peaks[60..].iter().all(|v| *v >= 0.999), "{peaks:?}");
        assert!(waveform(std::slice::from_ref(&path), 2.0, &AtomicBool::new(true)).is_empty());
        let mut track = Track::open(&path, 1.25, &closed).unwrap();
        let mut out = [0.0; 64];
        assert_eq!(track.read(&mut out, &closed).unwrap(), out.len());
        assert!(out.iter().all(|v| (*v - 0.25).abs() < 0.001), "{out:?}");
        drop(track);
        let _ = std::fs::remove_file(&path);
    }
}
