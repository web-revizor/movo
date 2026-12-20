//! Notices programs starting and ending calls from two sources:
//! - the capture sessions of every active microphone (`mic_watch`): a process capturing now, by its exe path, read
//!   when Windows signals a change and at least every 3 s;
//! - the privacy log HKCU\…\CapabilityAccessManager\ConsentStore\microphone (packaged apps by family name, others
//!   under `NonPackaged` by path with `#` for `\`; in use when `LastUsedTimeStart` is set and `LastUsedTimeStop` is
//!   0). Newer Windows 11 builds stopped updating it, so it counts only for programs the sessions never showed: an
//!   old row would keep a call going for ever.
//!
//! Both give keys of the log's shape, so a program seen by either is one program.
//!
//! A program on the microphone is a call only once the same program also plays sound that lasts, as a voice does
//! (its render sessions' meters, sampled while it waits): recording a voice message takes the microphone but plays
//! nothing, or only short message tones; what was played before it took the microphone does not count.
//!
//! A program that leaves the microphone may be back in a moment (another headset): its call is over once it has been
//! away and silent for OVER_AFTER, or away for OVER_AT_MOST whatever it plays.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const POLL: Duration = Duration::from_secs(3);
/// The same while the meters are read: a program may open another sound session.
pub const POLL_LISTENING: Duration = Duration::from_secs(1);
/// Signals come in bursts (a call opens several sessions): the read waits this long after the first.
const SETTLE: Duration = Duration::from_millis(60);
pub const OVER_AFTER: Duration = Duration::from_secs(3);
pub const OVER_AT_MOST: Duration = Duration::from_secs(10);
/// How often the playing programs' meters are read while a program on the microphone waits for sound.
pub const SAMPLE: Duration = Duration::from_millis(100);
/// A meter's peak (0..1, linear) above this is sound.
pub const FLOOR: f32 = 0.01;
/// Sound heard this long before the poll still counts.
pub const HEARD_FOR: Duration = Duration::from_secs(10);
/// Less sound than this is message tones or clicks, not someone talking.
pub const MIN_RUN: Duration = Duration::from_secs(3);
/// Silence up to this long (between words) counts as sound.
const WORDS: Duration = Duration::from_millis(600);
/// Silence up to this long (between phrases and speakers; a call's quiet speech falls under FLOOR) keeps the sound one
/// stretch, but is not counted as sound itself: two message tones do not add up to a voice.
pub const GAP: Duration = Duration::from_millis(1250);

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
    /// its call is over: it did not take the microphone back
    Over(String),
    /// the programs on the microphone that are not in a call (yet)
    Waiting(Vec<String>),
}

/// One program's latest stretch of sound.
#[derive(Clone, Copy, Debug)]
struct Sound {
    /// how much of the stretch was sound
    lasted: Duration,
    last: Instant,
    /// the last moment its sound had lasted MIN_RUN: a voice
    voice: Option<Instant>,
}

/// Programs in a call, programs on the microphone waiting for sound, and each program's sound.
#[derive(Default)]
pub struct Calls {
    using: BTreeSet<String>,
    waiting: BTreeSet<String>,
    /// programs that were in a call and left the microphone then
    left: BTreeMap<String, Instant>,
    heard: BTreeMap<String, Sound>,
}

/// A program on the microphone is in a call when it played a voice-long sound within HEARD_FOR before `now`.
pub fn two_way(voice: Option<Instant>, now: Instant) -> bool {
    voice.is_some_and(|t| now.saturating_duration_since(t) <= HEARD_FOR)
}

impl Calls {
    /// What changed since the last poll; `me` (Movo's own exe) is never reported. A program on the microphone
    /// starts a call once it also played sound (`heard`) since it took the microphone; it stays in the call until it
    /// releases the microphone, however long it is silent. Back on the microphone before its call is over, it is in
    /// the same call again at once.
    pub fn poll(&mut self, entries: &[Entry], me: &Path, now: Instant) -> Vec<Change> {
        let me = me.to_string_lossy().to_lowercase();
        let on: BTreeSet<String> = entries
            .iter()
            .filter(|e| e.in_use() && exe(&e.key).is_none_or(|p| p.to_string_lossy().to_lowercase() != me))
            .map(|e| e.key.clone())
            .collect();
        let mut out: Vec<Change> = self.using.difference(&on).map(|k| Change::Stopped(k.clone())).collect();
        self.left.extend(self.using.difference(&on).map(|k| (k.clone(), now)));
        self.using.retain(|k| on.contains(k));
        self.heard.retain(|_, s| two_way(Some(s.last), now));
        let waited = std::mem::take(&mut self.waiting);
        for k in on.difference(&self.using.clone()) {
            // what it played before taking the microphone (a voice message listened to, then answered) is no call
            if !waited.contains(k) && !self.left.contains_key(k) {
                self.heard.remove(k);
            }
            if self.left.remove(k).is_some() || two_way(self.heard.get(k).and_then(|s| s.voice), now) {
                self.using.insert(k.clone());
                out.push(Change::Started(App { key: k.clone(), name: name(k), exe: exe(k) }));
            } else {
                self.waiting.insert(k.clone());
            }
        }
        let since = |t: Instant| now.saturating_duration_since(t);
        let silent = |k: &String| self.heard.get(k).is_none_or(|s| since(s.last) >= OVER_AFTER);
        let over: Vec<String> = self.left.iter().filter(|(k, t)| since(**t) >= OVER_AT_MOST || (since(**t) >= OVER_AFTER && silent(k))).map(|(k, _)| k.clone()).collect();
        for k in over {
            self.left.remove(&k);
            out.push(Change::Over(k));
        }
        if self.waiting != waited {
            out.push(Change::Waiting(self.waiting.iter().cloned().collect()));
        }
        out
    }

    /// A program with these keys played sound at `at` (samples in time order). Sound with gaps up to GAP is one
    /// stretch; a stretch with MIN_RUN of sound in it is a voice.
    pub fn heard(&mut self, keys: &[String], at: Instant) {
        for k in keys {
            let s = self.heard.entry(k.clone()).or_insert(Sound { lasted: Duration::ZERO, last: at, voice: None });
            let silence = at.saturating_duration_since(s.last);
            if silence > GAP {
                s.lasted = Duration::ZERO;
            } else if silence <= WORDS {
                s.lasted += silence;
            }
            s.last = at;
            if s.lasted >= MIN_RUN {
                s.voice = Some(at);
            }
        }
    }

    /// Some program waits for sound, or for its call to be over: the meters are worth reading.
    pub fn listening(&self) -> bool {
        !self.waiting.is_empty() || !self.left.is_empty()
    }

    /// A poll now would change something: a waiting program's sound has lasted as a voice does.
    pub fn ready(&self, now: Instant) -> bool {
        self.waiting.iter().any(|k| two_way(self.heard.get(k).and_then(|s| s.voice), now))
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

/// One render session: the keys of the process playing, the session's id and its level meter.
pub struct Player {
    pub keys: Vec<String>,
    /// only the probe (`real_players`) tells sessions apart
    #[cfg_attr(not(test), allow(dead_code))]
    pub id: String,
    /// it plays something now, silence included
    #[cfg_attr(not(test), allow(dead_code))]
    pub active: bool,
    pub meter: windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation,
}

/// The render sessions of every active output device.
pub fn read_players(procs: &[crate::procs::Proc]) -> Vec<Player> {
    use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
    use windows::Win32::Media::Audio::{AudioSessionStateActive, AudioSessionStateExpired, DEVICE_STATE_ACTIVE, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, MMDeviceEnumerator, eRender};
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
                let state = c.GetState().unwrap_or(AudioSessionStateExpired);
                if state == AudioSessionStateExpired {
                    continue;
                }
                let Ok(c2) = c.cast::<IAudioSessionControl2>() else { continue };
                let Ok(pid) = c2.GetProcessId() else { continue };
                let Some((_, _, exe)) = procs.iter().find(|(p, _, _)| *p == pid && pid != 0) else { continue };
                let id = match c2.GetSessionInstanceIdentifier() {
                    Ok(w) => {
                        let s = w.to_string().unwrap_or_default();
                        windows::Win32::System::Com::CoTaskMemFree(Some(w.0 as _));
                        s
                    }
                    Err(_) => String::new(),
                };
                if let Ok(meter) = c.cast::<IAudioMeterInformation>() {
                    out.push(Player { keys: keys_of(exe), id, active: state == AudioSessionStateActive, meter });
                }
            }
        }
    }
    out
}

/// The processes in `pids` as log rows in use.
fn rows_of(pids: &BTreeSet<u32>, procs: &[crate::procs::Proc]) -> Vec<Entry> {
    let keys: BTreeSet<String> = procs.iter().filter(|(pid, _, _)| pids.contains(pid)).map(|(_, _, exe)| key_of(exe)).collect();
    keys.into_iter().map(|key| Entry { key, start: 1, stop: 0 }).collect()
}

/// Both sources as one list. `seen`: every key of the programs the sessions have shown so far; the log's rows of
/// those are left out.
fn merged(sessions: Vec<Entry>, log: Vec<Entry>, seen: &mut BTreeSet<String>) -> Vec<Entry> {
    seen.extend(sessions.iter().filter_map(|e| exe(&e.key)).flat_map(|p| keys_of(&p.to_string_lossy())));
    let mut out = sessions;
    out.extend(log.into_iter().filter(|e| !seen.contains(&e.key)));
    out
}

/// Watches both sources on its own thread and reports each change; while a program waits for sound, reads the playing
/// programs' meters every SAMPLE in between.
pub fn start(report: impl Fn(Change) + Send + 'static) {
    let me = std::env::current_exe().unwrap_or_default();
    let _ = std::thread::Builder::new().name("calls".into()).spawn(move || {
        // SAFETY: once for this thread, before its COM calls
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let (signal, changed) = std::sync::mpsc::sync_channel(1);
        let mut watch = crate::mic_watch::Watch::new(signal);
        let (mut calls, mut seen) = (Calls::default(), BTreeSet::new());
        // whether a signal came within `wait`
        let signalled = |wait: Duration| {
            let came = changed.recv_timeout(wait).is_ok();
            if came {
                std::thread::sleep(SETTLE);
                while changed.try_recv().is_ok() {}
            }
            came
        };
        loop {
            let procs = crate::procs::list();
            let rows = merged(rows_of(&watch.read(), &procs), read_registry(), &mut seen);
            for c in calls.poll(&rows, &me, Instant::now()) {
                report(c);
            }
            if !calls.listening() {
                signalled(POLL);
                continue;
            }
            let players = read_players(&procs);
            let end = Instant::now() + POLL_LISTENING;
            while Instant::now() < end {
                for p in &players {
                    // SAFETY: a meter read from a live interface
                    if unsafe { p.meter.GetPeakValue() }.is_ok_and(|v| v > FLOOR) {
                        calls.heard(&p.keys, Instant::now());
                    }
                }
                if calls.ready(Instant::now()) || signalled(SAMPLE) {
                    break;
                }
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

    impl Calls {
        /// `poll`'s starts and stops only.
        fn calls_at(&mut self, rows: &[Entry], me: &Path, now: Instant) -> Vec<Change> {
            self.poll(rows, me, now).into_iter().filter(|c| matches!(c, Change::Started(_) | Change::Stopped(_))).collect()
        }
    }

    fn me() -> PathBuf {
        PathBuf::from(r"C:\Users\u\AppData\Local\movo\current\Movo.exe")
    }

    /// Sound sampled every SAMPLE from `from` for `ms`.
    fn play(c: &mut Calls, keys: &[String], from: Instant, ms: u64) {
        let mut t = from;
        while t <= from + Duration::from_millis(ms) {
            c.heard(keys, t);
            t += SAMPLE;
        }
    }

    /// Someone talking for 4 s, ending at `until`.
    fn voice(c: &mut Calls, keys: &[String], until: Instant) {
        play(c, keys, until - Duration::from_secs(4), 4000);
    }

    /// A poll where every program on the microphone also plays a voice.
    fn talking(c: &mut Calls, rows: &[Entry]) -> Vec<Change> {
        let t = Instant::now() + Duration::from_secs(5);
        let keys: Vec<String> = rows.iter().map(|e| e.key.clone()).collect();
        let mut out = c.calls_at(rows, &me(), t - Duration::from_secs(4));
        voice(c, &keys, t);
        out.extend(c.calls_at(rows, &me(), t));
        out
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
            assert_eq!(c.calls_at(&[e(TG, 1, 0)], &me(), secs(t, s)), vec![], "at {s} s");
            assert!(c.listening());
        }
        assert_eq!(c.calls_at(&[], &me(), secs(t, 63)), vec![], "released: no stop for a call never reported");
        assert!(!c.listening());
    }

    #[test]
    fn microphone_and_sound_is_a_call() {
        let (mut c, t) = (Calls::default(), Instant::now());
        assert_eq!(c.calls_at(&[e(TG, 1, 0)], &me(), t), vec![]);
        voice(&mut c, &[TG.into()], secs(t, 4));
        assert_eq!(c.calls_at(&[e(TG, 1, 0)], &me(), secs(t, 4)), vec![tg()]);
        assert!(!c.listening(), "in a call: no more meters");
    }

    #[test]
    fn sound_starting_later_starts_the_call_then() {
        let (mut c, t) = (Calls::default(), Instant::now());
        assert_eq!(c.calls_at(&[e(TG, 1, 0)], &me(), t), vec![]);
        assert_eq!(c.calls_at(&[e(TG, 1, 0)], &me(), secs(t, 3)), vec![]);
        voice(&mut c, &[TG.into()], secs(t, 5));
        assert_eq!(c.calls_at(&[e(TG, 1, 0)], &me(), secs(t, 6)), vec![tg()]);
    }

    #[test]
    fn silence_during_a_call_keeps_it_going() {
        let (mut c, t) = (Calls::default(), Instant::now() + Duration::from_secs(5));
        c.poll(&[e(TG, 1, 0)], &me(), t - Duration::from_secs(4));
        voice(&mut c, &[TG.into()], t);
        assert_eq!(c.calls_at(&[e(TG, 1, 0)], &me(), t), vec![tg()]);
        for s in (3..120).step_by(3) {
            assert_eq!(c.calls_at(&[e(TG, 1, 0)], &me(), secs(t, s)), vec![], "silent the whole time: no new start, no stop");
        }
        assert_eq!(c.calls_at(&[], &me(), secs(t, 123)), vec![Change::Stopped(TG.into())], "the microphone released: the call ends");
    }

    fn in_call(t: Instant) -> Calls {
        let mut c = Calls::default();
        c.poll(&[e(TG, 1, 0)], &me(), t - Duration::from_secs(4));
        voice(&mut c, &[TG.into()], t);
        assert_eq!(c.poll(&[e(TG, 1, 0)], &me(), t), vec![tg(), Change::Waiting(vec![])]);
        c
    }

    #[test]
    fn a_call_is_over_three_silent_seconds_after_the_microphone() {
        let t = Instant::now() + Duration::from_secs(5);
        let mut c = in_call(t);
        assert_eq!(c.poll(&[], &me(), secs(t, 60)), vec![Change::Stopped(TG.into())]);
        assert!(c.listening(), "its sound is listened to until then");
        assert_eq!(c.poll(&[], &me(), secs(t, 62)), vec![]);
        assert_eq!(c.poll(&[], &me(), secs(t, 63)), vec![Change::Over(TG.into())]);
        assert_eq!(c.poll(&[], &me(), secs(t, 70)), vec![], "once");
        assert!(!c.listening());
    }

    #[test]
    fn the_other_side_still_heard_keeps_it_for_ten_seconds_at_most() {
        let t = Instant::now() + Duration::from_secs(5);
        let mut c = in_call(t);
        c.poll(&[], &me(), secs(t, 60));
        play(&mut c, &[TG.into()], secs(t, 60), 9500);
        assert_eq!(c.poll(&[], &me(), secs(t, 69)), vec![]);
        assert_eq!(c.poll(&[], &me(), secs(t, 70)), vec![Change::Over(TG.into())]);
    }

    #[test]
    fn back_on_the_microphone_is_the_same_call() {
        let t = Instant::now() + Duration::from_secs(5);
        let mut c = in_call(t);
        c.poll(&[], &me(), secs(t, 60));
        assert_eq!(c.poll(&[e(TG, 1, 0)], &me(), secs(t, 62)), vec![tg()], "at once, with nobody talking");
        assert_eq!(c.poll(&[e(TG, 1, 0)], &me(), secs(t, 80)), vec![], "never over while it is there");
        c.poll(&[], &me(), secs(t, 90));
        c.poll(&[], &me(), secs(t, 93));
        assert_eq!(c.poll(&[e(TG, 1, 0)], &me(), secs(t, 94)), vec![Change::Waiting(vec![TG.into()])], "after that a new one");
    }

    #[test]
    fn who_waits_is_told_once_and_a_lasting_sound_asks_for_a_poll() {
        let (mut c, t) = (Calls::default(), Instant::now());
        assert_eq!(c.poll(&[e(TG, 1, 0)], &me(), t), vec![Change::Waiting(vec![TG.into()])]);
        assert_eq!(c.poll(&[e(TG, 1, 0)], &me(), secs(t, 1)), vec![]);
        play(&mut c, &[TG.into()], t, 2500);
        assert!(!c.ready(secs(t, 3)));
        play(&mut c, &[TG.into()], t + Duration::from_millis(2600), 400);
        assert!(c.ready(secs(t, 3)));
        assert_eq!(c.poll(&[e(TG, 1, 0)], &me(), secs(t, 3)), vec![tg(), Change::Waiting(vec![])]);
        assert!(!c.ready(secs(t, 3)));
    }

    #[test]
    fn the_logs_rows_count_only_for_programs_never_seen_capturing() {
        let mut seen = BTreeSet::new();
        assert_eq!(merged(vec![], vec![e(TG, 5, 0)], &mut seen), vec![e(TG, 5, 0)]);
        let chat = key_of(r"C:\Program Files\WindowsApps\5319275A.WhatsAppDesktop_2.2450.6.0_x64__cv1g1gvanyjgm\WhatsApp.exe");
        let now = vec![e(TG, 1, 0), e(&chat, 1, 0)];
        assert_eq!(merged(now.clone(), vec![e(TG, 5, 0), e(WHATSAPP, 5, 0), e(EDGE, 5, 0)], &mut seen), [now, vec![e(EDGE, 5, 0)]].concat());
        assert_eq!(merged(vec![], vec![e(TG, 5, 0), e(WHATSAPP, 5, 0)], &mut seen), vec![], "a row left in use after the call");
    }

    #[test]
    fn old_sound_does_not_count() {
        // a long sound, then a voice message recorded well after it
        let (mut c, t) = (Calls::default(), Instant::now() + Duration::from_secs(5));
        voice(&mut c, &[TG.into()], t);
        assert_eq!(c.calls_at(&[e(TG, 1, 0)], &me(), t + HEARD_FOR + Duration::from_secs(1)), vec![]);
        assert!(two_way(Some(t), t + HEARD_FOR));
        assert!(!two_way(None, t));
    }

    #[test]
    fn a_voice_message_answered_at_once_is_no_call() {
        // another program on the microphone keeps the meters read while the message is listened to
        let (mut c, t) = (Calls::default(), Instant::now() + Duration::from_secs(5));
        c.poll(&[e(EDGE, 1, 0)], &me(), t - Duration::from_secs(4));
        voice(&mut c, &[TG.into()], t);
        let rows = [e(EDGE, 1, 0), e(TG, 1, 0)];
        for s in 1..20 {
            assert_eq!(c.calls_at(&rows, &me(), secs(t, s)), vec![], "at {s} s");
        }
    }

    #[test]
    fn two_message_tones_one_after_the_other_are_no_call() {
        let (mut c, t) = (Calls::default(), Instant::now());
        let k = [TG.to_string()];
        c.calls_at(&[e(TG, 1, 0)], &me(), t);
        play(&mut c, &k, t, 1100);
        play(&mut c, &k, t + Duration::from_millis(2200), 1100);
        assert_eq!(c.calls_at(&[e(TG, 1, 0)], &me(), secs(t, 4)), vec![]);
    }

    #[test]
    fn message_tones_during_a_voice_message_are_no_call() {
        // a 2.5 s tone every 3.9 s for a minute (a busy chat with a long custom sound) while the microphone records
        let (mut c, t) = (Calls::default(), Instant::now());
        let k = [TG.to_string()];
        let mut tone = 0;
        for s in (3..60).step_by(3) {
            while tone * 3900 < s * 1000 {
                play(&mut c, &k, t + Duration::from_millis(tone * 3900), 2500);
                tone += 1;
            }
            assert_eq!(c.calls_at(&[e(TG, 1, 0)], &me(), secs(t, s)), vec![], "at {s} s");
        }
    }

    #[test]
    fn speech_with_pauses_between_words_is_a_call() {
        // 0.5 s words with 0.4 s pauses: one stretch of sound
        let (mut c, t) = (Calls::default(), Instant::now());
        let k = [TG.to_string()];
        c.calls_at(&[e(TG, 1, 0)], &me(), t);
        for i in 0..5 {
            play(&mut c, &k, t + Duration::from_millis(900 * i), 500);
        }
        assert_eq!(c.calls_at(&[e(TG, 1, 0)], &me(), secs(t, 6)), vec![tg()]);
    }

    #[test]
    fn phrases_with_a_second_between_them_are_a_call() {
        // a talk as it is: phrases of 1-2 s with the pauses between sentences and speakers
        let (mut c, t) = (Calls::default(), Instant::now());
        let k = [TG.to_string()];
        c.calls_at(&[e(TG, 1, 0)], &me(), t);
        for (from, ms) in [(0, 1000), (2100, 1300), (4500, 900)] {
            play(&mut c, &k, t + Duration::from_millis(from), ms);
        }
        assert_eq!(c.calls_at(&[e(TG, 1, 0)], &me(), secs(t, 6)), vec![tg()]);
    }

    #[test]
    fn a_short_answer_alone_waits_for_more() {
        // «Алло?» (1 s), then the other side talks a few seconds later
        let (mut c, t) = (Calls::default(), Instant::now());
        let k = [TG.to_string()];
        play(&mut c, &k, t, 1000);
        assert_eq!(c.calls_at(&[e(TG, 1, 0)], &me(), secs(t, 3)), vec![]);
        play(&mut c, &k, secs(t, 4), 2500);
        assert_eq!(c.calls_at(&[e(TG, 1, 0)], &me(), secs(t, 7)), vec![], "2.5 s: not yet");
        play(&mut c, &k, secs(t, 7), 2000);
        assert_eq!(c.calls_at(&[e(TG, 1, 0)], &me(), secs(t, 9)), vec![tg()], "the same stretch went on past 3 s");
    }

    #[test]
    fn another_programs_sound_does_not_count() {
        let (mut c, t) = (Calls::default(), Instant::now() + Duration::from_secs(5));
        c.poll(&[e(TG, 1, 0)], &me(), t - Duration::from_secs(4));
        voice(&mut c, &[EDGE.into()], t);
        assert_eq!(c.calls_at(&[e(TG, 1, 0)], &me(), t), vec![], "music in the browser while Telegram records a voice message");
    }

    #[test]
    fn a_packaged_app_plays_under_its_family_name() {
        let exe = r"C:\Program Files\WindowsApps\5319275A.WhatsAppDesktop_2.2450.6.0_x64__cv1g1gvanyjgm\WhatsApp.exe";
        let keys = keys_of(exe);
        assert_eq!(keys, vec![key_of(exe), WHATSAPP.to_string()]);
        let (mut c, t) = (Calls::default(), Instant::now() + Duration::from_secs(5));
        c.poll(&[e(WHATSAPP, 5, 0)], &me(), t - Duration::from_secs(4));
        voice(&mut c, &keys, t);
        assert!(matches!(&c.calls_at(&[e(WHATSAPP, 5, 0)], &me(), t)[..], [Change::Started(a)] if a.name == "WhatsApp"), "the registry's row");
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
        let (signal, _changed) = std::sync::mpsc::sync_channel(1);
        for e in rows_of(&crate::mic_watch::Watch::new(signal).read(), &crate::procs::list()) {
            println!("capturing: {} ({})", name(&e.key), e.key);
        }
    }

    /// Prints for `MOVO_PROBE_SECS` (3; `tools\run_checks.py` runs it too) who takes and releases the microphone and
    /// each stretch of sound of every render session (program, session id tail, start, length, loudest peak; gaps up to
    /// GAP inside), meters read every `MOVO_PROBE_MS` (50): `cargo test -p movo real_players -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_players() {
        // SAFETY: COM for this test thread
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let env = |k: &str, d: u64| std::env::var(k).ok().and_then(|s| s.parse().ok()).unwrap_or(d);
        let (secs, every) = (env("MOVO_PROBE_SECS", 3), Duration::from_millis(env("MOVO_PROBE_MS", 50)));
        let (signal, _changed) = std::sync::mpsc::sync_channel(1);
        let mut watch = crate::mic_watch::Watch::new(signal);
        let t0 = Instant::now();
        let at = |t: Instant| t.duration_since(t0).as_secs_f32();
        // session → (program, start, last, peak)
        let mut runs: BTreeMap<String, (String, Instant, Instant, f32)> = BTreeMap::new();
        let mut mic: Vec<String> = vec![];
        let mut open: BTreeSet<String> = BTreeSet::new();
        let end = |id: &str, r: &(String, Instant, Instant, f32)| {
            let tail = &id[id.len().saturating_sub(12)..];
            println!("{:>7.2}s  {} [{tail}] sound {} ms, peak {:.3}", at(r.1), r.0, (r.2 - r.1).as_millis(), r.3);
        };
        while t0.elapsed() < Duration::from_secs(secs) {
            let procs = crate::procs::list();
            let now: Vec<String> = rows_of(&watch.read(), &procs).into_iter().map(|e| name(&e.key)).collect();
            if now != mic {
                println!("{:>7.2}s  microphone: {now:?}", at(Instant::now()));
                mic = now;
            }
            let players = read_players(&procs);
            let on: BTreeSet<String> = players.iter().filter(|p| p.active).map(|p| format!("{} [{}]", name(&p.keys[0]), &p.id[p.id.len().saturating_sub(12)..])).collect();
            if on != open {
                println!("{:>7.2}s  playing sessions: {on:?}", at(Instant::now()));
                open = on;
            }
            let until = Instant::now() + Duration::from_millis(200);
            while Instant::now() < until {
                let t = Instant::now();
                for p in &players {
                    // SAFETY: a live meter
                    let v = unsafe { p.meter.GetPeakValue() }.unwrap_or(0.0);
                    if v > FLOOR {
                        let r = runs.entry(p.id.clone()).or_insert((name(&p.keys[0]), t, t, 0.0));
                        r.2 = t;
                        r.3 = r.3.max(v);
                    }
                }
                let done: Vec<String> = runs.iter().filter(|(_, r)| t - r.2 > GAP).map(|(k, _)| k.clone()).collect();
                for k in done {
                    if let Some(r) = runs.remove(&k) {
                        end(&k, &r);
                    }
                }
                std::thread::sleep(every);
            }
        }
        for (k, r) in &runs {
            end(k, r);
        }
    }

    #[test]
    fn movo_itself_is_skipped() {
        let mut c = Calls::default();
        assert_eq!(talking(&mut c, &[e(MOVO, 5, 0)]), vec![], "paths compared without case");
    }
}
