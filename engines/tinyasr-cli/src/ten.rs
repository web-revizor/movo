//! TEN VAD (vendor/ten-vad, ten_vad.dll): speech marks per tinyasr frame.

use std::ffi::c_void;

#[link(name = "ten_vad")]
unsafe extern "C" {
    fn ten_vad_create(handle: *mut *mut c_void, hop_size: usize, threshold: f32) -> i32;
    fn ten_vad_process(handle: *mut c_void, audio: *const i16, len: usize, prob: *mut f32, flag: *mut i32) -> i32;
    fn ten_vad_destroy(handle: *mut *mut c_void) -> i32;
}

const HOP: usize = 256; // 16 ms at 16 kHz, TEN's recommended hop
const ON: f32 = 0.5; // speech starts above this probability
const OFF: f32 = 0.35; // and ends at or below this one (tinyasr's default hysteresis)

/// A TEN instance for a live session: P(speech) of each chunk = the highest of its hops.
pub struct Stream(*mut c_void);

impl Stream {
    pub fn new() -> Result<Stream, String> {
        let mut h: *mut c_void = std::ptr::null_mut();
        // SAFETY: plain C constructor; destroyed in Drop.
        if unsafe { ten_vad_create(&mut h, HOP, ON) } != 0 || h.is_null() {
            return Err("ten_vad_create failed".into());
        }
        Ok(Stream(h))
    }

    pub fn chunk(&mut self, x: &[f32]) -> f32 {
        let mut best = 0.0f32;
        for hop in x.chunks(HOP) {
            let mut buf = [0i16; HOP];
            for (d, s) in buf.iter_mut().zip(hop) {
                *d = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
            }
            let (mut p, mut f) = (0.0f32, 0i32);
            // SAFETY: buf holds HOP samples; p and f are valid out pointers.
            if unsafe { ten_vad_process(self.0, buf.as_ptr(), HOP, &mut p, &mut f) } == 0 {
                best = best.max(p);
            }
        }
        best
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: the handle came from ten_vad_create.
        unsafe { ten_vad_destroy(&mut self.0) };
    }
}

/// Speech flag per `frame` samples: a frame is speech when any TEN hop inside it is.
pub fn speech_frames(audio: &[f32], frame: usize) -> Result<Vec<bool>, String> {
    let mut h: *mut c_void = std::ptr::null_mut();
    // SAFETY: plain C API; the handle is destroyed below on every path.
    if unsafe { ten_vad_create(&mut h, HOP, ON) } != 0 || h.is_null() {
        return Err("ten_vad_create failed".into());
    }
    let mut hops = Vec::with_capacity(audio.len() / HOP + 1);
    let mut on = false;
    let mut buf = [0i16; HOP];
    let mut err = None;
    for chunk in audio.chunks(HOP) {
        for (k, s) in buf.iter_mut().enumerate() {
            *s = (chunk.get(k).copied().unwrap_or(0.0).clamp(-1.0, 1.0) * 32767.0) as i16;
        }
        let (mut p, mut f) = (0.0f32, 0i32);
        // SAFETY: buf holds HOP samples; p and f are valid out pointers.
        if unsafe { ten_vad_process(h, buf.as_ptr(), HOP, &mut p, &mut f) } != 0 {
            err = Some("ten_vad_process failed");
            break;
        }
        on = p > ON || (on && p > OFF);
        hops.push(on);
    }
    // SAFETY: h came from ten_vad_create.
    unsafe { ten_vad_destroy(&mut h) };
    if let Some(e) = err {
        return Err(e.into());
    }
    let n = audio.len().div_ceil(frame);
    Ok((0..n)
        .map(|i| {
            let (a, b) = (i * frame / HOP, ((i + 1) * frame).div_ceil(HOP).min(hops.len()));
            hops.get(a..b).is_some_and(|s| s.iter().any(|&v| v))
        })
        .collect())
}
