//! Small Windows helpers: message box, single instance, console for the modes that print.

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AllocConsole, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_ICONWARNING, MESSAGEBOX_STYLE, MessageBoxW};
use windows::core::{PCWSTR, w};

pub const TITLE: &str = "tinyasr dictation";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn boxed(text: &str, style: MESSAGEBOX_STYLE) {
    let (t, c) = (wide(text), wide(TITLE));
    // SAFETY: valid strings, no owner window.
    unsafe { MessageBoxW(None, PCWSTR(t.as_ptr()), PCWSTR(c.as_ptr()), style) };
}

pub fn error_box(text: &str) {
    boxed(text, MB_ICONERROR);
}

pub fn warning_box(text: &str) {
    boxed(text, MB_ICONWARNING);
}

/// Holds the named mutex for the process's life; false if another copy holds it.
pub fn single_instance() -> bool {
    // SAFETY: plain calls.
    unsafe {
        let h = CreateMutexW(None, false, w!(r"Local\tinyasr-ptt"));
        let exists = GetLastError() == ERROR_ALREADY_EXISTS;
        h.is_ok() && !exists // the handle is never closed: the mutex lives as long as the process
    }
}

/// Output goes to the console the program was started from, unless it is already redirected (pipes, files).
pub fn attach_parent_console() {
    // SAFETY: plain queries; attaching fails harmlessly when there is no parent console.
    unsafe {
        let out = GetStdHandle(STD_OUTPUT_HANDLE).unwrap_or_default();
        if out == HANDLE::default() || out.is_invalid() {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

/// A console window of its own (the program is a windowed one).
pub fn own_console() {
    // SAFETY: plain call.
    let _ = unsafe { AllocConsole() };
}
