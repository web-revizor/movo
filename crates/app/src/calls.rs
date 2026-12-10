//! Notices programs starting and ending calls, polled every 3 s from two sources:
//! - the capture sessions of every active microphone (Core Audio): a process capturing now, by its exe path;
//! - the privacy log HKCU\…\CapabilityAccessManager\ConsentStore\microphone (packaged apps by family name, others
//!   under `NonPackaged` by path with `#` for `\`; in use when `LastUsedTimeStart` is set and `LastUsedTimeStop` is
//!   0). Newer Windows 11 builds stopped updating it, so the sessions are the main source.
//!
//! Both give keys of the log's shape, so a program seen by either is one program.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const POLL: Duration = Duration::from_secs(3);

/// One program's row in the registry.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// subkey under `microphone`: a package family name or `NonPackaged\<path>`
    pub key: String,
    pub start: u64,
    pub stop: u64,
}

impl Entry {
    fn in_use(&self) -> bool {
        self.start != 0 && self.stop == 0
    }
}

/// A program that took the microphone.
#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub key: String,
    pub name: String,
    pub exe: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Started(App),
    /// the program with this key released the microphone
    Stopped(String),
}

/// Programs that held the microphone at the last poll.
#[derive(Default)]
pub struct Calls {
    using: BTreeSet<String>,
}

impl Calls {
    /// What changed since the last poll; `me` (Movo's own exe) is never reported. A program already using the
    /// microphone at the first poll counts as started.
    pub fn poll(&mut self, entries: &[Entry], me: &Path) -> Vec<Change> {
        let me = me.to_string_lossy().to_lowercase();
        let now: BTreeSet<String> = entries
            .iter()
            .filter(|e| e.in_use() && exe(&e.key).is_none_or(|p| p.to_string_lossy().to_lowercase() != me))
            .map(|e| e.key.clone())
            .collect();
        let mut out: Vec<Change> = self.using.difference(&now).map(|k| Change::Stopped(k.clone())).collect();
        out.extend(now.difference(&self.using).map(|k| Change::Started(App { key: k.clone(), name: name(k), exe: exe(k) })));
        self.using = now;
        out
    }
}

/// The program's path for `NonPackaged\C:#…#app.exe` keys; None for packaged apps.
pub fn exe(key: &str) -> Option<PathBuf> {
    key.strip_prefix(r"NonPackaged\").map(|p| PathBuf::from(p.replace('#', r"\")))
}

/// Programs people know by another name than their exe or package (matched in lower case).
const KNOWN: &[(&str, &str)] = &[
    ("telegram", "Telegram"),
    ("zoom", "Zoom"),
    ("teams", "Microsoft Teams"),
    ("msedge", "Microsoft Edge"),
    ("chrome", "Google Chrome"),
    ("firefox", "Firefox"),
    ("whatsapp", "WhatsApp"),
    ("discord", "Discord"),
    ("skype", "Skype"),
    ("viber", "Viber"),
    ("signal", "Signal"),
    ("slack", "Slack"),
    ("brave", "Brave"),
    ("opera", "Opera"),
];

/// A name people know the program by.
pub fn name(key: &str) -> String {
    // the exe's stem, or the package's name between the publisher prefix and the hash
    let own = match exe(key) {
        Some(p) => p.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned()),
        None => {
            let family = key.split('_').next().unwrap_or(key);
            family.rsplit('.').next().unwrap_or(family).to_string()
        }
    };
    let low = own.to_lowercase();
    KNOWN.iter().find(|(k, _)| low.contains(k)).map_or(own, |(_, n)| (*n).to_string())
}

const MIC: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";

/// Every program's row under the microphone key (an unreadable key reads as no rows).
pub fn read_registry() -> Vec<Entry> {
    let mut out = vec![];
    for k in subkeys(MIC) {
        if k == "NonPackaged" {
            for n in subkeys(&format!(r"{MIC}\NonPackaged")) {
                out.extend(entry(format!(r"NonPackaged\{n}")));
            }
        } else {
            out.extend(entry(k));
        }
    }
    out
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn subkeys(path: &str) -> Vec<String> {
    use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegEnumKeyExW, RegOpenKeyExW};
    use windows::core::{PCWSTR, PWSTR};
    let p = wide(path);
    let mut h = HKEY::default();
    // SAFETY: p is NUL-terminated and outlives the call; h is closed below
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(p.as_ptr()), None, KEY_READ, &mut h) }.is_err() {
        return vec![];
    }
    let mut out = vec![];
    for i in 0.. {
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        // SAFETY: buf and len describe a writable buffer of len UTF-16 units
        let r = unsafe { RegEnumKeyExW(h, i, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None) };
        if r.is_err() {
            break;
        }
        out.push(String::from_utf16_lossy(&buf[..len as usize]));
    }
    // SAFETY: h was opened above
    unsafe {
        let _ = RegCloseKey(h);
    }
    out
}

fn entry(key: String) -> Option<Entry> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_QWORD, RegGetValueW};
    use windows::core::PCWSTR;
    let path = wide(&format!(r"{MIC}\{key}"));
    let qword = |name: &str| -> Option<u64> {
        let n = wide(name);
        let mut v = 0u64;
        let mut len = 8u32;
        // SAFETY: v is 8 writable bytes, len says so; strings are NUL-terminated
        unsafe { RegGetValueW(HKEY_CURRENT_USER, PCWSTR(path.as_ptr()), PCWSTR(n.as_ptr()), RRF_RT_REG_QWORD, None, Some((&raw mut v).cast()), Some(&mut len)) }
            .ok()
            .ok()?;
        Some(v)
    };
    Some(Entry { start: qword("LastUsedTimeStart")?, stop: qword("LastUsedTimeStop").unwrap_or(0), key })
}

/// The log's key of a program not packaged: `NonPackaged\C:#…#app.exe`.
fn key_of(exe: &str) -> String {
    format!(r"NonPackaged\{}", exe.replace('\\', "#"))
}

/// Programs capturing from any active microphone now, as log rows in use (COM initialized on this thread).
pub fn read_sessions() -> Vec<Entry> {
    use windows::Win32::Media::Audio::{AudioSessionStateActive, DEVICE_STATE_ACTIVE, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, MMDeviceEnumerator, eCapture};
    use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
    use windows::core::Interface;
    let mut pids = std::collections::BTreeSet::new();
    // SAFETY: COM calls on interfaces owned here; every result is checked
    unsafe {
        let Ok(en) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else { return vec![] };
        let Ok(devs) = en.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE) else { return vec![] };
        for i in 0..devs.GetCount().unwrap_or(0) {
            let Ok(m) = devs.Item(i).and_then(|d| d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)) else { continue };
            let Ok(list) = m.GetSessionEnumerator() else { continue };
            for j in 0..list.GetCount().unwrap_or(0) {
                let Ok(c) = list.GetSession(j) else { continue };
                if c.GetState().is_ok_and(|st| st == AudioSessionStateActive)
                    && let Ok(pid) = c.cast::<IAudioSessionControl2>().and_then(|c2| c2.GetProcessId())
                    && pid != 0
                {
                    pids.insert(pid);
                }
            }
        }
    }
    let procs = crate::procs::list();
    let mut keys: Vec<String> = procs.iter().filter(|(pid, _, _)| pids.contains(pid)).map(|(_, _, exe)| key_of(exe)).collect();
    keys.sort();
    keys.dedup();
    keys.into_iter().map(|key| Entry { key, start: 1, stop: 0 }).collect()
}

/// Polls both sources every 3 s on its own thread and reports each change.
pub fn start(report: impl Fn(Change) + Send + 'static) {
    let me = std::env::current_exe().unwrap_or_default();
    let _ = std::thread::Builder::new().name("calls".into()).spawn(move || {
        // SAFETY: once for this thread, before its COM calls
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let mut calls = Calls::default();
        loop {
            let mut rows = read_sessions();
            rows.extend(read_registry());
            for c in calls.poll(&rows, &me) {
                report(c);
            }
            std::thread::sleep(POLL);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHATSAPP: &str = "5319275A.WhatsAppDesktop_cv1g1gvanyjgm";
    const EDGE: &str = r"NonPackaged\C:#Program Files (x86)#Microsoft#Edge#Application#msedge.exe";
    const BROADCAST: &str = r"NonPackaged\C:#Program Files#NVIDIA Corporation#NVIDIA Broadcast#NVIDIA Broadcast.exe";
    const MOVO: &str = r"NonPackaged\C:#Users#u#AppData#Local#movo#current#movo.exe";

    fn e(key: &str, start: u64, stop: u64) -> Entry {
        Entry { key: key.into(), start, stop }
    }

    fn me() -> PathBuf {
        PathBuf::from(r"C:\Users\u\AppData\Local\movo\current\Movo.exe")
    }

    #[test]
    fn names_of_known_programs_and_others() {
        assert_eq!(name(WHATSAPP), "WhatsApp");
        assert_eq!(name(EDGE), "Microsoft Edge");
        assert_eq!(name("TelegramMessengerLLP.TelegramDesktop_t4vj0pshhgkwm"), "Telegram");
        assert_eq!(name("MSTeams_8wekyb3d8bbwe"), "Microsoft Teams");
        assert_eq!(name(r"NonPackaged\C:#Users#u#AppData#Roaming#Zoom#bin#Zoom.exe"), "Zoom");
        assert_eq!(name(r"NonPackaged\C:#Program Files#Google#Chrome#Application#chrome.exe"), "Google Chrome");
        assert_eq!(name(BROADCAST), "NVIDIA Broadcast", "unknown programs by their exe name");
        assert_eq!(name("Microsoft.WindowsSoundRecorder_8wekyb3d8bbwe"), "WindowsSoundRecorder");
    }

    #[test]
    fn exe_of_non_packaged_keys_only() {
        assert_eq!(exe(EDGE), Some(PathBuf::from(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe")));
        assert_eq!(exe(WHATSAPP), None);
    }

    #[test]
    fn first_poll_reports_programs_already_on_the_microphone() {
        let mut c = Calls::default();
        let got = c.poll(&[e(WHATSAPP, 5, 0), e(EDGE, 5, 9)], &me());
        assert_eq!(got, vec![Change::Started(App { key: WHATSAPP.into(), name: "WhatsApp".into(), exe: None })]);
        assert_eq!(c.poll(&[e(WHATSAPP, 5, 0), e(EDGE, 5, 9)], &me()), vec![], "nothing new");
    }

    #[test]
    fn start_and_stop_of_two_programs() {
        let mut c = Calls::default();
        c.poll(&[e(WHATSAPP, 5, 9), e(EDGE, 5, 9)], &me());
        let got = c.poll(&[e(WHATSAPP, 20, 0), e(EDGE, 21, 0)], &me());
        assert_eq!(got.len(), 2);
        assert!(matches!(&got[1], Change::Started(a) if a.name == "Microsoft Edge" && a.exe.is_some()));
        assert_eq!(c.poll(&[e(WHATSAPP, 20, 30), e(EDGE, 21, 0)], &me()), vec![Change::Stopped(WHATSAPP.into())]);
        assert_eq!(c.poll(&[e(EDGE, 21, 0)], &me()), vec![], "a key gone from the registry was already stopped");
        assert_eq!(c.poll(&[], &me()), vec![Change::Stopped(EDGE.into())], "a key that vanishes counts as stopped");
    }

    #[test]
    fn real_registry_reads_without_error() {
        // shape only: keys are package names or NonPackaged paths
        for e in read_registry() {
            assert!(!e.key.is_empty() && (e.key.starts_with(r"NonPackaged\") || !e.key.contains('\\')), "{}", e.key);
        }
    }

    #[test]
    fn a_session_key_is_the_logs_key_of_that_program() {
        assert_eq!(key_of(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"), EDGE);
        assert_eq!(exe(&key_of(r"C:\Program Files\Google\Chrome\Application\chrome.exe")), Some(PathBuf::from(r"C:\Program Files\Google\Chrome\Application\chrome.exe")));
    }

    #[test]
    fn a_program_in_both_sources_starts_once() {
        let mut c = Calls::default();
        let both = [e(EDGE, 1, 0), e(EDGE, 7, 0)];
        assert_eq!(c.poll(&both, &me()).len(), 1);
        assert_eq!(c.poll(&[e(EDGE, 7, 0)], &me()), vec![], "still the same call when one source loses it");
    }

    /// Prints who captures now: `cargo test -p movo real_sessions -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_sessions() {
        // SAFETY: COM for this test thread
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        for e in read_sessions() {
            println!("capturing: {} ({})", name(&e.key), e.key);
        }
    }

    #[test]
    fn movo_itself_is_skipped() {
        let mut c = Calls::default();
        assert_eq!(c.poll(&[e(MOVO, 5, 0)], &me()), vec![], "paths compared without case");
    }
}
