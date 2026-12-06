//! Small Windows helpers: message box, single instance, console for the modes that print.

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_ICONWARNING, MESSAGEBOX_STYLE, MessageBoxW};
use windows::core::PCWSTR;

pub const TITLE: &str = "Movo";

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
pub fn single_instance(settings: &std::path::Path) -> bool {
    let name = instance_name(settings);
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: plain calls; `wide` outlives them.
    unsafe {
        let h = CreateMutexW(None, false, PCWSTR(wide.as_ptr()));
        let exists = GetLastError() == ERROR_ALREADY_EXISTS;
        h.is_ok() && !exists // the handle is never closed: the mutex lives as long as the process
    }
}

/// One copy per user, whatever folder it runs from. Only the checks (`MOVO_SEPARATE=1`) get one name per settings file,
/// so a copy with its own settings runs beside the daily one.
fn instance_name(settings: &std::path::Path) -> String {
    use std::hash::{Hash, Hasher};
    if std::env::var_os("MOVO_SEPARATE").is_none() {
        return r"Local\movo-app".into();
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    settings.to_string_lossy().to_lowercase().hash(&mut h);
    format!(r"Local\movo-{:016x}", h.finish())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_name_per_user_unless_separate() {
        let one = |p: &str| instance_name(std::path::Path::new(p));
        // SAFETY: the only test touching this variable.
        unsafe { std::env::remove_var("MOVO_SEPARATE") };
        assert_eq!(one(r"F:\Apps\movo.json"), one(r"C:\Temp\other\movo.json"), "other folder, same user");
        unsafe { std::env::set_var("MOVO_SEPARATE", "1") };
        let a = instance_name(std::path::Path::new(r"F:\Apps\Dictation\movo.json"));
        assert_eq!(a, instance_name(std::path::Path::new(r"f:\apps\dictation\MOVO.json")), "same file, other case");
        assert_ne!(a, instance_name(std::path::Path::new(r"C:\Temp\check\movo.json")));
        assert!(a.starts_with(r"Local\movo-") && !a.contains('\t'), "{a:?}");
        unsafe { std::env::remove_var("MOVO_SEPARATE") };
    }
}
