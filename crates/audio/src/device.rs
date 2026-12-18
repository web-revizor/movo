//! Input streams through cpal (WASAPI shared mode): the named microphone or the system default, or the loopback of the
//! default output device; every channel mixed to mono f32, fed into a `Feed`.

use std::sync::Arc;
use std::time::Instant;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat};
pub use cpal::Stream;

use crate::feed::Feed;

/// Names of the microphones Windows lists now.
pub fn list() -> Vec<String> {
    let host = cpal::default_host();
    host.input_devices().map(|ds| ds.filter_map(|d| d.description().ok().map(|x| x.name().to_string())).collect()).unwrap_or_default()
}

/// Id of the current default microphone (changes when Windows switches the default).
pub fn default_id() -> Option<String> {
    cpal::default_host().default_input_device().and_then(|d| d.id().ok()).map(|i| i.to_string())
}

fn find(name: Option<&str>) -> Result<Device, String> {
    let host = cpal::default_host();
    match name.filter(|n| !n.is_empty()) {
        None => host.default_input_device().ok_or_else(|| "Windows has no microphone".to_string()),
        Some(n) => host
            .input_devices()
            .map_err(|e| format!("microphones: {e}"))?
            .find(|d| d.description().is_ok_and(|x| x.name() == n))
            .ok_or_else(|| format!("microphone \"{n}\" not found")),
    }
}

/// An open, playing stream for `name` (None or "" = the default microphone); closed when dropped.
/// (stream, id of the device it opened)
pub fn open(name: Option<&str>, feed: Arc<Feed>) -> Result<(Stream, Option<String>), String> {
    let dev = find(name)?;
    let cfg = dev.default_input_config().map_err(|e| format!("microphone settings: {e}"))?;
    let stream = play(&dev, cfg, feed, "microphone")?;
    Ok((stream, dev.id().ok().map(|i| i.to_string())))
}

/// What the PC plays on its default output device, recorded (WASAPI loopback); closed when dropped. (stream, rate)
/// While nothing plays, Windows may deliver no packets at all.
pub fn open_loopback(feed: Arc<Feed>) -> Result<(Stream, u32), String> {
    let dev = cpal::default_host().default_output_device().ok_or_else(|| "Windows has no output device".to_string())?;
    let cfg = dev.default_output_config().map_err(|e| format!("output device settings: {e}"))?;
    let rate = cfg.sample_rate();
    Ok((play(&dev, cfg, feed, "output device")?, rate))
}

/// An input stream of `dev` (an output device: loopback), mixed to mono into `feed`, started.
fn play(dev: &Device, cfg: cpal::SupportedStreamConfig, feed: Arc<Feed>, what: &str) -> Result<Stream, String> {
    let ch = cfg.channels() as usize;
    feed.reset(cfg.sample_rate());
    let mut sc = cfg.config();
    sc.buffer_size = cpal::BufferSize::Default;
    let f_err = feed.clone();
    let on_err = move |e: cpal::Error| {
        if !matches!(e.kind(), cpal::ErrorKind::Xrun) {
            f_err.error(e.to_string());
        }
    };
    let stream = match cfg.sample_format() {
        SampleFormat::F32 => dev.build_input_stream::<f32, _, _>(sc, move |x, info| feed.audio_at(&mono(x, ch, |v| v), capture_time(info)), on_err, None),
        SampleFormat::I16 => dev.build_input_stream::<i16, _, _>(sc, move |x, info| feed.audio_at(&mono(x, ch, |v| v as f32 / 32_768.0), capture_time(info)), on_err, None),
        SampleFormat::I32 => dev.build_input_stream::<i32, _, _>(sc, move |x, info| feed.audio_at(&mono(x, ch, |v| v as f32 / 2_147_483_648.0), capture_time(info)), on_err, None),
        other => return Err(format!("{what} sample format {other:?} is not supported")),
    }
    .map_err(|e| format!("{what}: {e}"))?;
    stream.play().map_err(|e| format!("{what}: {e}"))?;
    Ok(stream)
}

fn capture_time(info: &cpal::InputCallbackInfo) -> Option<Instant> {
    let stamp = info.timestamp();
    Instant::now().checked_sub(stamp.callback.duration_since(stamp.capture))
}

fn mono<T: Copy>(x: &[T], ch: usize, f: impl Fn(T) -> f32) -> Vec<f32> {
    if ch <= 1 {
        return x.iter().map(|&v| f(v)).collect();
    }
    x.chunks_exact(ch).map(|fr| fr.iter().map(|&v| f(v)).sum::<f32>() / ch as f32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_are_averaged() {
        assert_eq!(mono(&[1.0f32, 0.0, 0.5, 0.5], 2, |v| v), vec![0.5, 0.5]);
        assert_eq!(mono(&[16_384i16], 1, |v| v as f32 / 32_768.0), vec![0.5]);
    }
}

/// Opens the real default microphone for half a second; nothing is kept but the sample count.
#[cfg(test)]
mod live_tests {
    use super::*;

    #[test]
    fn default_microphone_delivers_audio() {
        let feed = Arc::new(Feed::default());
        let (stream, id) = open(None, feed.clone()).expect("open the default microphone");
        let (rate, rx) = feed.begin();
        std::thread::sleep(std::time::Duration::from_millis(500));
        feed.end();
        drop(stream);
        let n: usize = rx.try_iter().map(|m| if let crate::Msg::Audio(a) = m { a.len() } else { 0 }).sum();
        assert!(id.is_some());
        assert_eq!(default_id(), id);
        assert!(rate >= 8_000, "rate {rate}");
        assert!(n as f32 > rate as f32 * 0.3, "{n} samples in 0.5 s at {rate} Hz");
        assert!(!list().is_empty());
    }

    #[test]
    fn loopback_of_default_output_opens() {
        let feed = Arc::new(Feed::default());
        let (stream, rate) = open_loopback(feed.clone()).expect("open the loopback of the default output");
        let (got, _rx) = feed.begin();
        feed.end();
        drop(stream);
        assert!(rate >= 8_000, "rate {rate}");
        assert_eq!(got, rate);
    }
}
