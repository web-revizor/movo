//! What one program plays, as Windows mixes it, into a 16-bit mono WAV. For checks of sound a program makes.
//! hear <pid> <seconds> <out.wav>
//! hear --outputs: the names of the output devices

use std::io::Write;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args == ["--outputs"] {
        audio::playback::outputs().iter().for_each(|o| println!("{o}"));
        return Ok(());
    }
    let [pid, seconds, out] = &args[..] else { return Err("usage: hear <pid> <seconds> <out.wav>".into()) };
    let pid = pid.parse().map_err(|e| format!("pid: {e}"))?;
    let length = Duration::from_secs_f64(seconds.parse().map_err(|e| format!("seconds: {e}"))?);
    let feed = Arc::new(audio::Feed::default());
    let (_stream, _) = audio::open_process_loopback(pid, feed.clone())?;
    let (rate, rx) = feed.begin();
    let began = Instant::now();
    let mut pcm: Vec<u8> = vec![];
    while let Some(left) = length.checked_sub(began.elapsed()) {
        match rx.recv_timeout(left) {
            Ok(audio::Msg::Audio(x) | audio::Msg::TimedAudio(x, _)) => {
                pcm.extend(x.iter().flat_map(|v| ((v * 32768.0).round().clamp(-32768.0, 32767.0) as i16).to_le_bytes()));
            }
            Ok(audio::Msg::Lost(e)) => return Err(e),
            Err(_) => break,
        }
    }
    let n = pcm.len() as u32;
    let mut h = Vec::with_capacity(44);
    h.extend(b"RIFF");
    h.extend((36 + n).to_le_bytes());
    h.extend(b"WAVEfmt ");
    h.extend(16u32.to_le_bytes());
    h.extend([1, 0, 1, 0]);
    h.extend(rate.to_le_bytes());
    h.extend((rate * 2).to_le_bytes());
    h.extend([2, 0, 16, 0]);
    h.extend(b"data");
    h.extend(n.to_le_bytes());
    let mut f = std::fs::File::create(out).map_err(|e| format!("{out}: {e}"))?;
    f.write_all(&h).and_then(|()| f.write_all(&pcm)).map_err(|e| format!("{out}: {e}"))
}
