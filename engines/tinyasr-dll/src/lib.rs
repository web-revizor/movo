//! tinyasr.dll for Python (ctypes): live dictation sessions with earshot as the session's VAD.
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

use std::ffi::{CStr, CString, c_char};

use engine::{Models, Session, Update};

pub struct PttModels(Models);

pub struct PttSession {
    s: Option<Session<'static>>,
    out: CString,
    committed: usize,
}

impl PttSession {
    fn show(&mut self, u: Update) -> *const c_char {
        let (sure, _) = u.parts();
        let sure = sure.replace('\0', "");
        let text = u.text.replace('\0', "");
        self.committed = if text.starts_with(&sure) { sure.len() } else { 0 };
        self.out = CString::new(text).unwrap_or_default();
        self.out.as_ptr()
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ptt_load(asr: *const u8, asr_len: usize, threads: u32, err: *mut c_char, err_len: usize) -> *mut PttModels {
    // SAFETY: the caller passes asr_len readable bytes.
    let bytes = unsafe { std::slice::from_raw_parts(asr, asr_len) };
    match Models::load(bytes, threads as usize) {
        Ok(m) => Box::into_raw(Box::new(PttModels(m))),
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

/// Null if `m` is null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ptt_session_new(m: *const PttModels, langs: *const c_char, beam: u32) -> *mut PttSession {
    // SAFETY: m came from ptt_load and outlives the session (the caller's contract).
    let Some(m): Option<&'static PttModels> = (unsafe { m.as_ref() }) else { return std::ptr::null_mut() };
    // SAFETY: null or NUL-terminated.
    let langs = if langs.is_null() { String::new() } else { unsafe { CStr::from_ptr(langs) }.to_string_lossy().into_owned() };
    let list: Vec<&str> = langs.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
    let s = Session::new(&m.0, &list, beam as usize, true);
    Box::into_raw(Box::new(PttSession { s: Some(s), out: CString::default(), committed: 0 }))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ptt_session_push(s: *mut PttSession, pcm: *const f32, n: usize) -> *const c_char {
    // SAFETY: s came from ptt_session_new; pcm points to n floats.
    let Some(s) = (unsafe { s.as_mut() }) else { return std::ptr::null() };
    let x = if pcm.is_null() || n == 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(pcm, n) } };
    let Some(sess) = s.s.as_mut() else { return s.out.as_ptr() };
    let u = sess.push(x);
    s.show(u)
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
    if let Some(sess) = s.s.take() {
        let text = sess.finish();
        let n = text.len();
        s.show(Update { text, sure: n });
    }
    s.out.as_ptr()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ptt_session_free(s: *mut PttSession) {
    if !s.is_null() {
        // SAFETY: s came from ptt_session_new.
        drop(unsafe { Box::from_raw(s) });
    }
}
