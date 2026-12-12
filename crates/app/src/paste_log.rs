//! The log of pastes that did not reach the target (`paste-failures.log` beside the settings file): for each, when it
//! happened and which programs read or took the clipboard meanwhile. Holds no dictated text. Keeps the last `KEEP`.

use std::path::Path;

pub const FILE: &str = "paste-failures.log";
const KEEP: usize = 50;

/// Adds one failed paste (`trace`: its events, one per line) and drops the oldest beyond `KEEP`.
pub fn add(path: &Path, stamp: &str, trace: &[String]) {
    let old = std::fs::read_to_string(path).unwrap_or_default();
    let text = with_entry(&old, stamp, trace);
    if let Err(e) = std::fs::write(path, text) {
        eprintln!("{}: {e}", path.display());
    }
}

fn with_entry(old: &str, stamp: &str, trace: &[String]) -> String {
    let mut entries: Vec<String> = old.split("\n\n").map(str::trim).filter(|e| !e.is_empty()).map(String::from).collect();
    let mut e = stamp.to_string();
    for line in trace {
        e.push_str("\n  ");
        e.push_str(line);
    }
    entries.push(e);
    let skip = entries.len().saturating_sub(KEEP);
    entries[skip..].join("\n\n") + "\n"
}

pub fn now() -> String {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    // SAFETY: GetLocalTime only fills the returned struct.
    let t = unsafe { GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_last_entries_in_order() {
        let mut log = String::new();
        for i in 0..KEEP + 3 {
            log = with_entry(&log, &format!("t{i}"), &[format!("+0 ms target a.exe ({i})"), "+1500 ms left on the clipboard".into()]);
        }
        let entries: Vec<&str> = log.trim_end().split("\n\n").collect();
        assert_eq!(entries.len(), KEEP);
        assert!(entries[0].starts_with("t3\n  +0 ms target a.exe (3)"), "{}", entries[0]);
        assert_eq!(entries[KEEP - 1], format!("t{}\n  +0 ms target a.exe ({})\n  +1500 ms left on the clipboard", KEEP + 2, KEEP + 2));
    }
}
