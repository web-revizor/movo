//! Start with Windows: one value in the current user's Run key. Another copy's value is never taken over while that
//! copy exists; `refresh` only repoints a value whose program is gone (the folder was moved).

use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegGetValueW, RegOpenKeyExW,
    RegSetValueExW, REG_OPTION_NON_VOLATILE,
};
use windows::core::PCWSTR;

pub const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const NAME: &str = "tinyasr dictation";

/// A value in a key under HKEY_CURRENT_USER (checks use their own key).
pub struct RunValue {
    pub key: String,
    pub name: String,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// The command that starts this exe.
pub fn command_for(exe: &std::path::Path) -> String {
    format!("\"{}\"", exe.display())
}

/// The program a Run command starts (the first, possibly quoted, part).
pub fn program_of(cmd: &str) -> &str {
    let cmd = cmd.trim();
    match cmd.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or(""),
        None => cmd.split(' ').next().unwrap_or(""),
    }
}

impl RunValue {
    pub fn real() -> RunValue {
        RunValue { key: RUN.into(), name: NAME.into() }
    }

    pub fn read(&self) -> Option<String> {
        let (k, n) = (wide(&self.key), wide(&self.name));
        let mut len = 0u32;
        // SAFETY: size query, then a buffer of that size.
        unsafe {
            if RegGetValueW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), PCWSTR(n.as_ptr()), RRF_RT_REG_SZ, None, None, Some(&mut len)).is_err() {
                return None;
            }
            let mut buf = vec![0u16; len as usize / 2 + 1];
            let mut len = (buf.len() * 2) as u32;
            RegGetValueW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), PCWSTR(n.as_ptr()), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut len))
                .ok()
                .ok()?;
            let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            Some(String::from_utf16_lossy(&buf[..end]))
        }
    }

    /// On for this copy (the value starts `cmd`).
    pub fn is_on(&self, cmd: &str) -> bool {
        self.read().is_some_and(|v| v.eq_ignore_ascii_case(cmd))
    }

    pub fn enable(&self, cmd: &str) -> Result<(), String> {
        let (k, n, v) = (wide(&self.key), wide(&self.name), wide(cmd));
        let mut h = HKEY::default();
        // SAFETY: the key is opened for writing and closed below.
        unsafe {
            RegCreateKeyExW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), None, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None, &mut h, None)
                .ok()
                .map_err(|e| format!("Run key: {e}"))?;
            let bytes = std::slice::from_raw_parts(v.as_ptr().cast::<u8>(), v.len() * 2);
            let r = RegSetValueExW(h, PCWSTR(n.as_ptr()), None, REG_SZ, Some(bytes)).ok();
            let _ = RegCloseKey(h);
            r.map_err(|e| format!("Run value: {e}"))
        }
    }

    /// Removes the value if it starts this copy (another copy's value stays).
    pub fn disable(&self, cmd: &str) -> Result<(), String> {
        if !self.is_on(cmd) {
            return Ok(());
        }
        let (k, n) = (wide(&self.key), wide(&self.name));
        let mut h = HKEY::default();
        // SAFETY: opened for writing, closed below.
        unsafe {
            RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), None, KEY_SET_VALUE, &mut h).ok().map_err(|e| format!("Run key: {e}"))?;
            let r = RegDeleteValueW(h, PCWSTR(n.as_ptr()));
            let _ = RegCloseKey(h);
            if r.is_err() && r != ERROR_FILE_NOT_FOUND {
                return Err(format!("Run value: {}", r.to_hresult().message()));
            }
        }
        Ok(())
    }

    /// The value's program no longer exists (this copy's folder was moved): point it at `cmd`. Returns whether it did.
    pub fn refresh(&self, cmd: &str) -> Result<bool, String> {
        let Some(v) = self.read() else { return Ok(false) };
        if v.eq_ignore_ascii_case(cmd) || std::path::Path::new(program_of(&v)).exists() {
            return Ok(false);
        }
        self.enable(cmd).map(|()| true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Registry::RegDeleteTreeW;

    /// A key of its own under HKCU\Software, deleted on drop.
    struct TestKey(RunValue);

    impl TestKey {
        fn new(tag: &str) -> TestKey {
            TestKey(RunValue { key: format!(r"Software\tinyasr-ptt-test-{}-{tag}", std::process::id()), name: NAME.into() })
        }
    }

    impl Drop for TestKey {
        fn drop(&mut self) {
            let k = wide(&self.0.key);
            // SAFETY: deletes the test's own key.
            let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr())) };
            let _ = unsafe { windows::Win32::System::Registry::RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr())) };
            assert!(self.0.read().is_none());
        }
    }

    #[test]
    fn program_is_parsed() {
        assert_eq!(program_of(r#""C:\a b\x.exe" --y"#), r"C:\a b\x.exe");
        assert_eq!(program_of(r"C:\x.exe --y"), r"C:\x.exe");
    }

    #[test]
    fn enable_disable_on_a_test_key() {
        let t = TestKey::new("onoff");
        let me = r#""C:\here\tinyasr-ptt.exe""#;
        assert!(!t.0.is_on(me));
        t.0.enable(me).unwrap();
        assert!(t.0.is_on(me));
        t.0.disable(me).unwrap();
        assert_eq!(t.0.read(), None);
    }

    #[test]
    fn another_copy_is_not_taken_over() {
        let t = TestKey::new("other");
        let exe = std::env::current_exe().unwrap(); // a program that exists
        let other = command_for(&exe);
        t.0.enable(&other).unwrap();
        let me = r#""C:\here\tinyasr-ptt.exe""#;
        assert!(!t.0.refresh(me).unwrap(), "the other copy still exists");
        t.0.disable(me).unwrap();
        assert_eq!(t.0.read().as_deref(), Some(other.as_str()), "disable leaves another copy's value");
    }

    #[test]
    fn moved_folder_is_repointed() {
        let t = TestKey::new("moved");
        t.0.enable(r#""Z:\gone\tinyasr-ptt.exe""#).unwrap();
        let me = r#""C:\here\tinyasr-ptt.exe""#;
        assert!(t.0.refresh(me).unwrap());
        assert!(t.0.is_on(me));
        assert!(!t.0.refresh(me).unwrap());
    }
}
