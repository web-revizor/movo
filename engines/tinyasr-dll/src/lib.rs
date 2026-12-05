//! tinyasr.dll for Python (ctypes): live dictation sessions with TEN VAD (vendor/ten-vad) as the session's VAD.
//!
//! C API (all strings UTF-8, NUL-terminated; a returned string lives until the next call on the same object):
//!   ptt_load(asr, asr_len, threads, err, err_len) -> models       recognizer .tzf bytes (copied); null on error
//!   ptt_free(models)
//!   ptt_session_new(models, langs, beam) -> session               langs "uk" or "uk,ru"; beam 0 = default (4)
//!   ptt_session_push(session, pcm, n) -> text                     16 kHz f32; everything heard so far
//!   ptt_session_committed(session) -> n                          leading bytes of the last returned text that are sure
//!                                                                 (final words + the re-decode of the open sentence)
//!   ptt_session_finish(session) -> text                           the final text
//!   ptt_session_free(session)
#![allow(clippy::missing_safety_doc)]

use std::ffi::{CStr, CString, c_char, c_void};

use tinyasr::{Event, Files, Models, Options, Session, Word};

#[link(name = "ten_vad")]
unsafe extern "C" {
    fn ten_vad_create(handle: *mut *mut c_void, hop_size: usize, threshold: f32) -> i32;
    fn ten_vad_process(handle: *mut c_void, audio: *const i16, len: usize, prob: *mut f32, flag: *mut i32) -> i32;
    fn ten_vad_destroy(handle: *mut *mut c_void) -> i32;
}

const TEN_HOP: usize = 256; // 16 ms

/// One TEN VAD instance; P(speech) of a 512-sample chunk = the higher of its two hops.
struct Ten(*mut c_void);

impl Ten {
    fn new() -> Option<Ten> {
        let mut h = std::ptr::null_mut();
        // SAFETY: plain C constructor; the handle is destroyed in Drop.
        (unsafe { ten_vad_create(&mut h, TEN_HOP, 0.5) } == 0 && !h.is_null()).then_some(Ten(h))
    }

    fn chunk(&mut self, x: &[f32]) -> f32 {
        let mut best = 0.0f32;
        for hop in x.chunks(TEN_HOP) {
            let mut buf = [0i16; TEN_HOP];
            for (d, s) in buf.iter_mut().zip(hop) {
                *d = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
            }
            let (mut p, mut f) = (0.0f32, 0i32);
            // SAFETY: buf holds TEN_HOP samples; p and f are valid.
            if unsafe { ten_vad_process(self.0, buf.as_ptr(), TEN_HOP, &mut p, &mut f) } == 0 {
                best = best.max(p);
            }
        }
        best
    }
}

impl Drop for Ten {
    fn drop(&mut self) {
        // SAFETY: the handle came from ten_vad_create.
        unsafe { ten_vad_destroy(&mut self.0) };
    }
}

pub struct PttModels(Models);

pub struct PttSession {
    s: Session<'static>,
    words: Vec<Word>,
    partial: Vec<Word>,
    out: CString,
    committed: usize,
    open: usize, // how many leading words of `partial` come from the full-context re-decode
}

fn join(words: &[Word]) -> String {
    let mut s = String::new();
    for w in words {
        if !s.is_empty() && !w.join {
            s.push(' ');
        }
        s.push_str(&w.text);
    }
    s
}

impl PttSession {
    fn take(&mut self, ev: Vec<Event>) -> *const c_char {
        for e in ev {
            match e {
                Event::Commit(w) => {
                    self.words.extend(w);
                    self.partial.clear();
                    self.open = 0;
                }
                Event::Partial { open, tail } => {
                    self.open = open.len();
                    self.partial = open.into_iter().chain(tail).collect();
                }
                _ => {}
            }
        }
        let all: Vec<Word> = self.words.iter().chain(&self.partial).cloned().collect();
        let text = join(&all).replace('\0', "");
        // committed words plus the full-context re-decode of the open sentence; only the streaming tail is unsure
        let sure = join(&all[..self.words.len() + self.open]).replace('\0', "");
        self.committed = if text.starts_with(&sure) { sure.len() } else { 0 };
        self.out = CString::new(text).unwrap_or_default();
        self.out.as_ptr()
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ptt_load(asr: *const u8, asr_len: usize, threads: u32, err: *mut c_char, err_len: usize) -> *mut PttModels {
    // SAFETY: the caller passes asr_len readable bytes.
    let bytes = unsafe { std::slice::from_raw_parts(asr, asr_len) };
    match Models::load(Files { asr: bytes, vad: &[] }) {
        Ok(mut m) => {
            m.set_threads(threads.max(1) as usize);
            Box::into_raw(Box::new(PttModels(m)))
        }
        Err(e) => {
            if !err.is_null() && err_len > 0 {
                let n = e.len().min(err_len - 1);
                // SAFETY: err has err_len bytes.
                unsafe {
                    std::ptr::copy_nonoverlapping(e.as_ptr(), err as *mut u8, n);
                    *err.add(n) = 0;
                }
            }
            std::ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ptt_free(m: *mut PttModels) {
    if !m.is_null() {
        // SAFETY: m came from ptt_load; no session uses it any more (the caller's contract).
        drop(unsafe { Box::from_raw(m) });
    }
}

/// Null if TEN VAD cannot start or `m` is null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ptt_session_new(m: *const PttModels, langs: *const c_char, beam: u32) -> *mut PttSession {
    // SAFETY: m came from ptt_load and outlives the session (the caller's contract).
    let Some(m): Option<&'static PttModels> = (unsafe { m.as_ref() }) else { return std::ptr::null_mut() };
    let Some(mut ten) = Ten::new() else { return std::ptr::null_mut() };
    // SAFETY: null or NUL-terminated.
    let langs = if langs.is_null() { String::new() } else { unsafe { CStr::from_ptr(langs) }.to_string_lossy().into_owned() };
    let list: Vec<&str> = langs.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
    let start = std::time::Instant::now();
    let opt = Options {
        start_lang: list.first().copied().unwrap_or("").into(),
        clock: Some(Box::new(move || start.elapsed().as_secs_f64())),
        beam: if beam == 0 { tinyasr::DEFAULT_BEAM } else { beam as usize },
        vad: Some(Box::new(move |x: &[f32]| ten.chunk(x))),
        ..Default::default()
    };
    let s = Session::new(&m.0, &list, opt);
    Box::into_raw(Box::new(PttSession { s, words: vec![], partial: vec![], out: CString::default(), committed: 0, open: 0 }))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ptt_session_push(s: *mut PttSession, pcm: *const f32, n: usize) -> *const c_char {
    // SAFETY: s came from ptt_session_new; pcm points to n floats.
    let Some(s) = (unsafe { s.as_mut() }) else { return std::ptr::null() };
    let x = if pcm.is_null() || n == 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(pcm, n) } };
    let ev = s.s.push(x);
    s.take(ev)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ptt_session_committed(s: *const PttSession) -> usize {
    // SAFETY: s came from ptt_session_new.
    unsafe { s.as_ref() }.map_or(0, |s| s.committed)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ptt_session_finish(s: *mut PttSession) -> *const c_char {
    // SAFETY: s came from ptt_session_new.
    let Some(s) = (unsafe { s.as_mut() }) else { return std::ptr::null() };
    let ev = s.s.finish();
    let p = s.take(ev);
    s.partial.clear();
    p
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ptt_session_free(s: *mut PttSession) {
    if !s.is_null() {
        // SAFETY: s came from ptt_session_new.
        drop(unsafe { Box::from_raw(s) });
    }
}
