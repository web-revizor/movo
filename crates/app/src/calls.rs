//! Notices programs starting and ending calls, polled every 3 s from two sources:
//! - the capture sessions of every active microphone (Core Audio): a process capturing now, by its exe path;
//! - the privacy log HKCU\…\CapabilityAccessManager\ConsentStore\microphone (packaged apps by family name, others
//!   under `NonPackaged` by path with `#` for `\`; in use when `LastUsedTimeStart` is set and `LastUsedTimeStop` is
//!   0). Newer Windows 11 builds stopped updating it, so the sessions are the main source.
//!
//! Both give keys of the log's shape, so a program seen by either is one program.
//!
//! A program on the microphone is a call only once the same program also plays sound (its render sessions'
//! meters, sampled while it waits): recording a voice message takes the microphone but plays nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const POLL: Duration = Duration::from_secs(3);
/// How often the playing programs' meters are read while a program on the microphone waits for sound.
pub const SAMPLE: Duration = Duration::from_millis(250);
/// A meter's peak (0..1, linear) above this is sound.
pub const FLOOR: f32 = 0.01;
/// Sound heard this long before the poll still counts.
pub const HEARD_FOR: Duration = Duration::from_secs(10);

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

/// Programs in a call, programs on the microphone waiting for sound, and when each program last played sound.
#[derive(Default)]
pub struct Calls {
    using: BTreeSet<String>,
    waiting: BTreeSet<String>,
    heard: BTreeMap<String, Instant>,
}

/// A program on the microphone is in a call when it played sound within HEARD_FOR before `now`.
pub fn two_way(heard: Option<Instant>, now: Instant) -> bool {
    heard.is_some_and(|t| now.saturating_duration_since(t) <= HEARD_FOR)
}

impl Calls {
    /// What changed since the last poll; `me` (Movo's own exe) is never reported. A program on the microphone
    /// starts a call once it also played sound (`heard`), at this poll or a later one; it stays in the call until it
    /// releases the microphone, however long it is silent. A program already in a call at the first poll counts as
    /// started.
    pub fn poll(&mut self, entries: &[Entry], me: &Path, now: Instant) -> Vec<Change> {
        let me = me.to_string_lossy().to_lowercase();
        let on: BTreeSet<String> = entries
            .iter()
            .filter(|e| e.in_use() && exe(&e.key).is_none_or(|p| p.to_string_lossy().to_lowercase() != me))
            .map(|e| e.key.clone())
            .collect();
        let mut out: Vec<Change> = self.using.difference(&on).map(|k| Change::Stopped(k.clone())).collect();
        self.using.retain(|k| on.contains(k));
        self.heard.retain(|_, t| two_way(Some(*t), now));
        self.waiting.clear();
        for k in on.difference(&self.using.clone()) {
            if two_way(self.heard.get(k).copied(), now) {
                self.using.insert(k.clone());
                out.push(Change::Started(App { key: k.clone(), name: name(k), exe: exe(k) }));
            } else {
                self.waiting.insert(k.clone());
            }
        }
        out
    }

    /// A program with these keys played sound at `at`.
    pub fn heard(&mut self, keys: &[String], at: Instant) {
        for k in keys {
            self.heard.insert(k.clone(), at);
        }
    }

    /// Some program on the microphone waits for sound: the meters are worth reading.
    pub fn listening(&self) -> bool {
        !self.waiting.is_empty()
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

/// The keys a playing process matches a microphone row by: its log key, and for a packaged app under
/// `WindowsApps\<name>_<version>_<arch>_<resource>_<publisher>\` also its family name `<name>_<publisher>`.
fn keys_of(exe: &str) -> Vec<String> {
    let mut out = vec![key_of(exe)];
    let low = exe.to_lowercase();
    if let Some(i) = low.find(r"\windowsapps\") {
        let dir = exe[i + r"\windowsapps\".len()..].split('\\').next().unwrap_or("");
        let parts: Vec<&str> = dir.split('_').collect();
        if parts.len() >= 5 {
            out.push(format!("{}_{}", parts[0], parts[parts.len() - 1]));
        }
    }
    out
}

/// The render sessions of every active output device: the keys of the process playing and its level meter.
pub fn read_players(procs: &[crate::procs::Proc]) -> Vec<(Vec<String>, windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation)> {
    use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
    use windows::Win32::Media::Audio::{AudioSessionStateExpired, DEVICE_STATE_ACTIVE, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, MMDeviceEnumerator, eRender};
    use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
    use windows::core::Interface;
    let mut out = vec![];
    // SAFETY: COM calls on interfaces owned here; every result is checked
    unsafe {
        let Ok(en) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else { return out };
        let Ok(devs) = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else { return out };
        for i in 0..devs.GetCount().unwrap_or(0) {
            let Ok(m) = devs.Item(i).and_then(|d| d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)) else { continue };
            let Ok(list) = m.GetSessionEnumerator() else { continue };
            for j in 0..list.GetCount().unwrap_or(0) {
                let Ok(c) = list.GetSession(j) else { continue };
                if c.GetState().is_ok_and(|st| st == AudioSessionStateExpired) {
                    continue;
                }
                let Ok(pid) = c.cast::<IAudioSessionControl2>().and_then(|c2| c2.GetProcessId()) else { continue };
                let Some((_, _, exe)) = procs.iter().find(|(p, _, _)| *p == pid && pid != 0) else { continue };
                if let Ok(meter) = c.cast::<IAudioMeterInformation>() {
                    out.push((keys_of(exe), meter));
                }
            }
        }
    }
    out
}

/// Programs capturing from any active microphone now, as log rows in use (COM initialized on this thread).
pub fn read_sessions(procs: &[crate::procs::Proc]) -> Vec<Entry> {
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
    let mut keys: Vec<String> = procs.iter().filter(|(pid, _, _)| pids.contains(pid)).map(|(_, _, exe)| key_of(exe)).collect();
    keys.sort();
    keys.dedup();
    keys.into_iter().map(|key| Entry { key, start: 1, stop: 0 }).collect()
}

/// Polls both sources every 3 s on its own thread and reports each change; while a program on the microphone
/// waits for sound, reads the playing programs' meters every SAMPLE in between.
pub fn start(report: impl Fn(Change) + Send + 'static) {
    let me = std::env::current_exe().unwrap_or_default();
    let _ = std::thread::Builder::new().name("calls".into()).spawn(move || {
        // SAFETY: once for this thread, before its COM calls
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let mut calls = Calls::default();
        loop {
            let procs = crate::procs::list();
            let mut rows = read_sessions(&procs);
            rows.extend(read_registry());
            for c in calls.poll(&rows, &me, Instant::now()) {
                report(c);
            }
            if !calls.listening() {
                std::thread::sleep(POLL);
                continue;
            }
            let players = read_players(&procs);
            let end = Instant::now() + POLL;
            while Instant::now() < end {
                for (keys, meter) in &players {
                    // SAFETY: a meter read from a live interface
                    if unsafe { meter.GetPeakValue() }.is_ok_and(|p| p > FLOOR) {
                        calls.heard(keys, Instant::now());
                    }
                }
                std::thread::sleep(SAMPLE);
            }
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

    /// A poll where every program on the microphone also plays sound.
    fn talking(c: &mut Calls, rows: &[Entry]) -> Vec<Change> {
        let t = Instant::now();
        let keys: Vec<String> = rows.iter().map(|e| e.key.clone()).collect();
        c.heard(&keys, t);
        c.poll(rows, &me(), t)
    }

    fn secs(t: Instant, s: u64) -> Instant {
        t + Duration::from_secs(s)
    }

    const TG: &str = r"NonPackaged\C:#Users#u#AppData#Roaming#Telegram Desktop#Telegram.exe";

    fn tg() -> Change {
        Change::Started(App { key: TG.into(), name: "Telegram".into(), exe: exe(TG) })
    }

    #[test]
    fn microphone_only_is_no_call() {
        // a voice message: the microphone for a minute, nothing played
        let (mut c, t) = (Calls::default(), Instant::now());
        for s in (0..60).step_by(3) {
            assert_eq!(c.poll(&[e(TG, 1, 0)], &me(), secs(t, s)), vec![], "at {s} s");
            assert!(c.listening());
        }
        assert_eq!(c.poll(&[], &me(), secs(t, 63)), vec![], "released: no stop for a call never reported");
        assert!(!c.listening());
    }

    #[test]
    fn microphone_and_sound_is_a_call() {
        let (mut c, t) = (Calls::default(), Instant::now());
        c.heard(&[TG.into()], secs(t, 1));
        assert_eq!(c.poll(&[e(TG, 1, 0)], &me(), secs(t, 3)), vec![tg()]);
        assert!(!c.listening(), "in a call: no more meters");
    }

    #[test]
    fn sound_starting_later_starts_the_call_then() {
        let (mut c, t) = (Calls::default(), Instant::now());
        assert_eq!(c.poll(&[e(TG, 1, 0)], &me(), t), vec![]);
        assert_eq!(c.poll(&[e(TG, 1, 0)], &me(), secs(t, 3)), vec![]);
        c.heard(&[TG.into()], secs(t, 5));
        assert_eq!(c.poll(&[e(TG, 1, 0)], &me(), secs(t, 6)), vec![tg()]);
    }

    #[test]
    fn silence_during_a_call_keeps_it_going() {
        let (mut c, t) = (Calls::default(), Instant::now());
        c.heard(&[TG.into()], t);
        assert_eq!(c.poll(&[e(TG, 1, 0)], &me(), t), vec![tg()]);
        for s in (3..120).step_by(3) {
            assert_eq!(c.poll(&[e(TG, 1, 0)], &me(), secs(t, s)), vec![], "silent the whole time: no new start, no stop");
        }
        assert_eq!(c.poll(&[], &me(), secs(t, 123)), vec![Change::Stopped(TG.into())], "the microphone released: the call ends");
    }

    #[test]
    fn old_sound_does_not_count() {
        // a message tone, then a voice message recorded well after it
        let (mut c, t) = (Calls::default(), Instant::now());
        c.heard(&[TG.into()], t);
        assert_eq!(c.poll(&[e(TG, 1, 0)], &me(), t + HEARD_FOR + Duration::from_secs(1)), vec![]);
        assert!(two_way(Some(t), t + HEARD_FOR));
        assert!(!two_way(None, t));
    }

    #[test]
    fn another_programs_sound_does_not_count() {
        let (mut c, t) = (Calls::default(), Instant::now());
        c.heard(&[EDGE.into()], t);
        assert_eq!(c.poll(&[e(TG, 1, 0)], &me(), t), vec![], "music in the browser while Telegram records a voice message");
    }

    #[test]
    fn a_packaged_app_plays_under_its_family_name() {
        let exe = r"C:\Program Files\WindowsApps\5319275A.WhatsAppDesktop_2.2450.6.0_x64__cv1g1gvanyjgm\WhatsApp.exe";
        let keys = keys_of(exe);
        assert_eq!(keys, vec![key_of(exe), WHATSAPP.to_string()]);
        let (mut c, t) = (Calls::default(), Instant::now());
        c.heard(&keys, t);
        assert!(matches!(&c.poll(&[e(WHATSAPP, 5, 0)], &me(), t)[..], [Change::Started(a)] if a.name == "WhatsApp"), "the registry's row");
        assert_eq!(keys_of(r"C:\Program Files\Google\Chrome\Application\chrome.exe").len(), 1);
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
        let got = talking(&mut c, &[e(WHATSAPP, 5, 0), e(EDGE, 5, 9)]);
        assert_eq!(got, vec![Change::Started(App { key: WHATSAPP.into(), name: "WhatsApp".into(), exe: None })]);
        assert_eq!(talking(&mut c, &[e(WHATSAPP, 5, 0), e(EDGE, 5, 9)]), vec![], "nothing new");
    }

    #[test]
    fn start_and_stop_of_two_programs() {
        let mut c = Calls::default();
        talking(&mut c, &[e(WHATSAPP, 5, 9), e(EDGE, 5, 9)]);
        let got = talking(&mut c, &[e(WHATSAPP, 20, 0), e(EDGE, 21, 0)]);
        assert_eq!(got.len(), 2);
        assert!(matches!(&got[1], Change::Started(a) if a.name == "Microsoft Edge" && a.exe.is_some()));
        assert_eq!(talking(&mut c, &[e(WHATSAPP, 20, 30), e(EDGE, 21, 0)]), vec![Change::Stopped(WHATSAPP.into())]);
        assert_eq!(talking(&mut c, &[e(EDGE, 21, 0)]), vec![], "a key gone from the registry was already stopped");
        assert_eq!(talking(&mut c, &[]), vec![Change::Stopped(EDGE.into())], "a key that vanishes counts as stopped");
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
        assert_eq!(talking(&mut c, &both).len(), 1);
        assert_eq!(talking(&mut c, &[e(EDGE, 7, 0)]), vec![], "still the same call when one source loses it");
    }

    /// Prints who captures now: `cargo test -p movo real_sessions -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_sessions() {
        // SAFETY: COM for this test thread
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        for e in read_sessions(&crate::procs::list()) {
            println!("capturing: {} ({})", name(&e.key), e.key);
        }
    }

    /// Prints, every second for `MOVO_PROBE_SECS` (3; `tools\run_checks.py` runs it too), each program playing sound and the loudest peak of its
    /// render sessions in that second, and who captures: `cargo test -p movo real_players -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_players() {
        // SAFETY: COM for this test thread
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let secs: u64 = std::env::var("MOVO_PROBE_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(3);
        let t0 = Instant::now();
        for s in 0..secs {
            let procs = crate::procs::list();
            let capturing: Vec<String> = read_sessions(&procs).into_iter().map(|e| name(&e.key)).collect();
            let players = read_players(&procs);
            let mut peak: BTreeMap<String, (f32, u32, u32)> = BTreeMap::new();
            while t0.elapsed() < Duration::from_secs(s + 1) {
                for (keys, m) in &players {
                    // SAFETY: a live meter
                    let p = unsafe { m.GetPeakValue() }.unwrap_or(0.0);
                    let row = peak.entry(name(&keys[0])).or_default();
                    row.0 = row.0.max(p);
                    row.1 += u32::from(p > FLOOR);
                    row.2 += 1;
                }
                std::thread::sleep(SAMPLE);
            }
            let rows: Vec<String> = peak.iter().map(|(n, (p, hot, all))| format!("{n} {p:.4} ({hot}/{all})")).collect();
            println!("{s:>3}s mic: {capturing:?} | playing: {}", rows.join(", "));
        }
    }

    #[test]
    fn movo_itself_is_skipped() {
        let mut c = Calls::default();
        assert_eq!(talking(&mut c, &[e(MOVO, 5, 0)]), vec![], "paths compared without case");
    }
}
