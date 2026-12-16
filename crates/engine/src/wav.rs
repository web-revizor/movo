//! Minimal WAV reader: PCM 16/24/32-bit or float32, any channel count -> mono f32 at the file's rate.

/// (samples, rate)
pub fn read(path: &str) -> Result<(Vec<f32>, u32), String> {
    let b = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err(format!("{path}: not a WAV file"));
    }
    let (mut fmt, mut data) = (None, None);
    let mut i = 12;
    while i + 8 <= b.len() {
        let id = &b[i..i + 4];
        let n = u32::from_le_bytes(b[i + 4..i + 8].try_into().unwrap()) as usize;
        let body = &b[i + 8..(i + 8 + n).min(b.len())];
        match id {
            b"fmt " => fmt = Some(body),
            b"data" => data = Some(body),
            _ => {}
        }
        i += 8 + n + (n & 1);
    }
    let fmt = fmt.filter(|f| f.len() >= 16).ok_or(format!("{path}: no complete fmt chunk"))?;
    let data = data.ok_or(format!("{path}: no data chunk"))?;
    let u16at = |o: usize| u16::from_le_bytes([fmt[o], fmt[o + 1]]);
    let mut tag = u16at(0);
    let ch = u16at(2) as usize;
    let rate = u32::from_le_bytes(fmt[4..8].try_into().unwrap());
    let bits = u16at(14);
    if tag == 0xFFFE && fmt.len() >= 26 {
        tag = u16at(24); // WAVE_FORMAT_EXTENSIBLE: sub-format GUID starts with the real tag
    }
    let bps = (bits / 8) as usize;
    if ch == 0 || bps == 0 {
        return Err(format!("{path}: bad fmt chunk"));
    }
    let sample = |s: &[u8]| -> Option<f32> {
        Some(match (tag, bits) {
            (1, 16) => i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0,
            (1, 24) => (i32::from_le_bytes([0, s[0], s[1], s[2]]) >> 8) as f32 / 8_388_608.0,
            (1, 32) => i32::from_le_bytes(s[..4].try_into().unwrap()) as f32 / 2_147_483_648.0,
            (3, 32) => f32::from_le_bytes(s[..4].try_into().unwrap()),
            _ => return None,
        })
    };
    let frame = ch * bps;
    let mut mono = Vec::with_capacity(data.len() / frame);
    for f in data.chunks_exact(frame) {
        let mut sum = 0.0;
        for c in f.chunks_exact(bps) {
            sum += sample(c).ok_or_else(|| format!("{path}: unsupported format tag {tag}, {bits} bits"))?;
        }
        mono.push(sum / ch as f32);
    }
    Ok((mono, rate))
}

#[cfg(test)]
mod tests {
    #[test]
    fn short_fmt_chunk_is_an_error_not_a_panic() {
        let p = std::env::temp_dir().join(format!("engine-wav-short-fmt-{}.wav", std::process::id()));
        std::fs::write(&p, b"RIFF\x18\0\0\0WAVEfmt \x04\0\0\0\x01\0\x01\0data\0\0\0\0").unwrap();
        let r = std::panic::catch_unwind(|| super::read(&p.to_string_lossy()));
        let _ = std::fs::remove_file(&p);
        assert!(matches!(r, Ok(Err(_))), "{r:?}");
    }
}
