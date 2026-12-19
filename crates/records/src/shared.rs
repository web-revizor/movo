//! What two programs working on the same records need (Movo and movo-cli): one change at a time, and word of a change.

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, INFINITE, ReleaseMutex, SetEvent, WaitForSingleObject};
use windows::core::w;

/// Held while a record's meta is read, changed and written.
pub(crate) struct Lock(HANDLE);

impl Lock {
    /// Waits for the other program, which holds it for one small write at a time.
    pub(crate) fn take() -> Result<Lock, String> {
        // SAFETY: plain calls; the handle is closed by `drop` (or here, when the wait gave nothing).
        unsafe {
            let h = CreateMutexW(None, false, w!("Local\\movo-records-change")).map_err(|e| e.to_string())?;
            match WaitForSingleObject(h, 10_000) {
                // abandoned: the other one ended while it held it; files are replaced whole, so nothing is half done
                WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Lock(h)),
                _ => {
                    let _ = CloseHandle(h);
                    Err("the records are busy".into())
                }
            }
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // SAFETY: taken by this thread in `take`.
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

/// The event one program sets and the other waits for.
fn changed_event() -> Result<HANDLE, String> {
    // SAFETY: plain call; the caller closes the handle.
    unsafe { CreateEventW(None, false, false, w!("Local\\movo-records-changed")) }.map_err(|e| e.to_string())
}

/// Tells a running Movo that records were changed by another program.
pub fn tell_changed() {
    if let Ok(h) = changed_event() {
        // SAFETY: an open event handle.
        unsafe {
            let _ = SetEvent(h);
            let _ = CloseHandle(h);
        }
    }
}

/// Calls `changed` after each `tell_changed` of another program, on a thread of its own, while it gives true.
pub fn on_changed(changed: impl Fn() -> bool + Send + 'static) {
    let _ = std::thread::Builder::new().name("records-changed".into()).spawn(move || {
        let Ok(h) = changed_event() else { return };
        // SAFETY: an open event handle, closed after the loop.
        unsafe {
            while WaitForSingleObject(h, INFINITE) == WAIT_OBJECT_0 && changed() {}
            let _ = CloseHandle(h);
        }
    });
}
