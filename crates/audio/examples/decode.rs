//! Decodes an audio file as an import does and prints its length and peak; `--wav <out>` also writes the 16 kHz mono
//! result as a 16-bit WAV.
//! decode <file> [--wav out.wav]

use std::io::Write;
use std::sync::atomic::AtomicBool;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(file) = args.first() else {
        eprintln!("usage: decode <file> [--wav out.wav]");
        std::process::exit(2);
    };
    let wav = args.iter().position(|a| a == "--wav").and_then(|i| args.get(i + 1));
    let mut pcm: Vec<u8> = vec![];
    let mut peak = 0f32;
    let t = std::time::Instant::now();
    let r = audio::decode::decode(std::path::Path::new(file), &AtomicBool::new(false), |x| {
        for v in x {
            peak = peak.max(v.abs());
            if wav.is_some() {
                pcm.extend_from_slice(&((v * 32768.0).round().clamp(-32768.0, 32767.0) as i16).to_le_bytes());
            }
        }
        Ok(())
    });
    match r {
        Ok(d) => println!("{file}: {d:?}, peak {peak:.3}, {:.2} s to decode", t.elapsed().as_secs_f64()),
        Err(e) => {
            println!("{file}: {e:?}");
            std::process::exit(1);
        }
    }
    if let Some(out) = wav {
        let n = pcm.len() as u32;
        let mut h = Vec::with_capacity(44);
        h.extend_from_slice(b"RIFF");
        h.extend_from_slice(&(36 + n).to_le_bytes());
        h.extend_from_slice(b"WAVEfmt ");
        h.extend_from_slice(&16u32.to_le_bytes());
        h.extend_from_slice(&1u16.to_le_bytes());
        h.extend_from_slice(&1u16.to_le_bytes());
        h.extend_from_slice(&16000u32.to_le_bytes());
        h.extend_from_slice(&32000u32.to_le_bytes());
        h.extend_from_slice(&2u16.to_le_bytes());
        h.extend_from_slice(&16u16.to_le_bytes());
        h.extend_from_slice(b"data");
        h.extend_from_slice(&n.to_le_bytes());
        let mut f = std::fs::File::create(out).expect("create the WAV");
        f.write_all(&h).and_then(|()| f.write_all(&pcm)).expect("write the WAV");
    }
}
