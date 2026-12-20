//! The record folder: `meta.json`, listing, atomic writes.

use std::path::{Path, PathBuf};
use std::time::SystemTime;
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::Storage::FileSystem::{MOVEFILE_COPY_ALLOWED, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::core::HSTRING;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Recording,
    Processing,
    Done,
    Failed,
    /// its pass was stopped by the user: the draft is shown, the audio kept for another pass
    Stopped,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Meta {
    pub version: u32,
    /// UTC, ISO 8601: "2026-12-06T12:05:00Z".
    pub started: String,
    pub app: Option<String>,
    /// "process" | "endpoint"
    pub source: String,
    pub duration_s: f64,
    pub state: State,
    pub speakers: u32,
    pub audio: bool,
    pub discard_audio: bool,
    pub capture_loss: [Option<f64>; 2],
    /// processed again at the user's request: its pass keeps the audio whatever the setting says
    pub keep_audio: bool,
    /// names the user gave speakers of this record, by `view::speaker_key`
    pub names: std::collections::BTreeMap<String, String>,
    /// who of the user's people (`people::Book`) speaks, by `view::speaker_key`; their names are in `names` too
    pub people: std::collections::BTreeMap<String, u32>,
    /// the categories given to it by hand; none: those of its people
    pub categories: Option<Vec<u32>>,
    /// an imported record: the audio file it was made from (its audio is decoded from there again when needed)
    pub file: Option<String>,
    /// how many voices the other side has, as the user said (an imported file: everyone in it); 0: found by the pass
    pub voices: u32,
    /// the model chosen for the pass (a catalog id) when it could not be used and the built-in one wrote the text
    pub fallback: Option<String>,
    /// the name the user gave the record; none: its program's (`view::name`)
    pub title: Option<String>,
    /// the name is an agent's: what it was before ("": none of its own), to give it back
    pub title_was: Option<String>,
    /// its last pass: when it ended (UTC, as `started`), how long it took, the model (a catalog id) and the languages
    /// (ISO 639-1) that wrote the text; none in a record whose pass was before these were kept
    pub processed: Option<String>,
    pub pass_s: Option<f64>,
    pub model: Option<String>,
    pub langs: Vec<String>,
    /// the settings of its last pass
    pub how: Option<How>,
    /// processed again while it has its text: the new one waits beside it (`compare`)
    pub again: bool,
    /// its last pass was another one and wrote the same text; the user has not seen that yet
    pub same: bool,
}

/// The settings of a pass that change its text, besides the model and the languages.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct How {
    pub drop_echo: bool,
    pub gain: bool,
    /// the built-in model's search width; none: another model wrote the text
    pub beam: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub dir: PathBuf,
    pub meta: Meta,
}

/// `MOVO_RECORDS_DIR`, else `%APPDATA%\Movo\records`.
pub fn root() -> PathBuf {
    if let Some(d) = std::env::var_os("MOVO_RECORDS_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(d);
    }
    let app_data = std::env::var_os("APPDATA").map_or_else(|| PathBuf::from("."), PathBuf::from);
    app_data.join("Movo").join("records")
}

/// A new folder named by the local start time `YYYY-MM-DD_HH-MM-SS` (`-2`, `-3`… when taken), with its meta.json.
pub fn create(root: &Path, started: SystemTime) -> Result<Record, String> {
    std::fs::create_dir_all(root).map_err(|e| format!("{}: {e}", root.display()))?;
    let (utc, local) = times(started)?;
    let base = format!(
        "{:04}-{:02}-{:02}_{:02}-{:02}-{:02}",
        local.wYear, local.wMonth, local.wDay, local.wHour, local.wMinute, local.wSecond
    );
    for n in 1..1000 {
        let dir = root.join(if n == 1 { base.clone() } else { format!("{base}-{n}") });
        match std::fs::create_dir(&dir) {
            Ok(()) => {
                let r = Record { dir, meta: Meta::new(&utc) };
                r.save_meta()?;
                return Ok(r);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        }
    }
    Err(format!("{}: no free folder name for {base}", root.display()))
}

/// A record made from the audio file `file` (its name is the record's title), started now and waiting for its pass.
pub fn import(root: &Path, file: &Path, now: SystemTime) -> Result<Record, String> {
    let mut r = create(root, now)?;
    let name = file.file_stem().map(|n| n.to_string_lossy().into_owned()).filter(|n| !n.trim().is_empty());
    let path = file.to_string_lossy().into_owned();
    let res = r.update_meta(|m| {
        m.app = name;
        m.source = "file".into();
        m.file = Some(path);
        m.state = State::Processing;
    });
    if let Err(e) = res {
        let _ = std::fs::remove_dir_all(&r.dir);
        return Err(e);
    }
    Ok(r)
}

/// Today's local date (year, month, day).
pub fn today() -> (i32, u32, u32) {
    times(SystemTime::now()).map_or((1970, 1, 1), |(_, l)| (i32::from(l.wYear), u32::from(l.wMonth), u32::from(l.wDay)))
}

/// `t` in UTC as meta.json keeps times: "2026-12-06T12:05:00Z".
pub(crate) fn stamp(t: SystemTime) -> Option<String> {
    let (u, _) = times(t).ok()?;
    Some(format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", u.wYear, u.wMonth, u.wDay, u.wHour, u.wMinute, u.wSecond))
}

/// A time as meta.json keeps it, in local time: (year, month, day, hour, minute).
pub fn local(stamp: &str) -> Option<(i32, u32, u32, u32, u32)> {
    let num = |r: std::ops::Range<usize>| stamp.get(r).and_then(|v| v.parse::<i64>().ok());
    let (y, m, d, h, min, s) = (num(0..4)?, num(5..7)?, num(8..10)?, num(11..13)?, num(14..16)?, num(17..19)?);
    if stamp.len() != 20 || !(1..=12).contains(&m) || !(1..=31).contains(&d) || h > 23 || min > 59 || s > 60 {
        return None;
    }
    // days since 1970-01-01 of a date (Howard Hinnant's days_from_civil)
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    let secs = u64::try_from(days * 86_400 + h * 3600 + min * 60 + s).ok()?;
    let (_, l) = times(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs)).ok()?;
    Some((i32::from(l.wYear), u32::from(l.wMonth), u32::from(l.wDay), u32::from(l.wHour), u32::from(l.wMinute)))
}

/// (UTC, local) calendar time of `t`.
fn times(t: SystemTime) -> Result<(SYSTEMTIME, SYSTEMTIME), String> {
    const UNIX_TO_FILETIME: u64 = 11_644_473_600; // seconds from 1601-01-01 to 1970-01-01
    let secs = t.duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?.as_secs();
    let ticks = (secs + UNIX_TO_FILETIME) * 10_000_000;
    let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: plain conversions between stack values.
    unsafe {
        FileTimeToSystemTime(&ft, &mut utc).map_err(|e| e.to_string())?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).map_err(|e| e.to_string())?;
    }
    Ok((utc, local))
}

/// The record in `dir`; a folder without meta.json (audio copied in by hand) gets one, started `started`.
pub fn open(dir: &Path, started: SystemTime) -> Result<Record, String> {
    if let Ok(text) = std::fs::read_to_string(dir.join("meta.json")) {
        let meta = Meta::from_json(&text).ok_or(format!("{}: unreadable meta.json", dir.display()))?;
        return Ok(Record { dir: dir.to_path_buf(), meta });
    }
    if !dir.is_dir() {
        return Err(format!("{}: no such folder", dir.display()));
    }
    let (utc, _) = times(started)?;
    let r = Record { dir: dir.to_path_buf(), meta: Meta::new(&utc) };
    r.save_meta()?;
    Ok(r)
}

/// Every record under `root`, newest first; folders without a readable meta.json are skipped.
pub fn list(root: &Path) -> Vec<Record> {
    let Ok(entries) = std::fs::read_dir(root) else { return vec![] };
    let mut out: Vec<Record> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| {
            let dir = e.path();
            let text = std::fs::read_to_string(dir.join("meta.json")).ok()?;
            Some(Record { meta: Meta::from_json(&text)?, dir })
        })
        .collect();
    out.sort_by(|a, b| (&b.meta.started, &b.dir).cmp(&(&a.meta.started, &a.dir)));
    out
}

impl State {
    fn name(self) -> &'static str {
        match self {
            State::Recording => "recording",
            State::Processing => "processing",
            State::Done => "done",
            State::Failed => "failed",
            State::Stopped => "stopped",
        }
    }

    fn from_name(s: &str) -> Option<State> {
        [State::Recording, State::Processing, State::Done, State::Failed, State::Stopped].into_iter().find(|v| v.name() == s)
    }
}

impl Meta {
    fn new(utc: &SYSTEMTIME) -> Meta {
        Meta {
            version: 1,
            started: format!(
                "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
                utc.wYear, utc.wMonth, utc.wDay, utc.wHour, utc.wMinute, utc.wSecond
            ),
            app: None,
            source: String::new(),
            duration_s: 0.0,
            state: State::Recording,
            speakers: 0,
            audio: false,
            discard_audio: false,
            capture_loss: [None, None],
            keep_audio: false,
            names: Default::default(),
            people: Default::default(),
            categories: None,
            file: None,
            voices: 0,
            fallback: None,
            title: None,
            title_was: None,
            processed: None,
            pass_s: None,
            model: None,
            langs: vec![],
            how: None,
            again: false,
            same: false,
        }
    }

    /// What a pass says of the text it wrote, from `new`.
    pub(crate) fn take_pass(&mut self, new: &Meta) {
        self.speakers = new.speakers;
        self.fallback.clone_from(&new.fallback);
        self.processed.clone_from(&new.processed);
        self.pass_s = new.pass_s;
        self.model.clone_from(&new.model);
        self.langs.clone_from(&new.langs);
        self.how = new.how;
    }

    pub(crate) fn to_json(&self) -> String {
        let mut v = serde_json::json!({
            "version": self.version,
            "started": self.started,
            "app": self.app,
            "source": self.source,
            "duration_s": self.duration_s,
            "state": self.state.name(),
            "speakers": self.speakers,
            "audio": self.audio,
            "keep_audio": self.keep_audio,
            "names": self.names,
            "file": self.file,
            "voices": self.voices,
            "fallback": self.fallback,
        });
        // only when given: meta.json of a record nobody named stays as before
        if let Some(t) = &self.title {
            v["title"] = t.as_str().into();
        }
        if let Some(t) = &self.title_was {
            v["title_was"] = t.as_str().into();
        }
        if !self.people.is_empty() {
            v["people"] = serde_json::json!(self.people);
        }
        if let Some(c) = &self.categories {
            v["categories"] = c.clone().into();
        }
        if self.discard_audio {
            v["discard_audio"] = true.into();
        }
        if self.capture_loss.iter().any(Option::is_some) {
            v["capture_loss"] = serde_json::json!(self.capture_loss);
        }
        if let Some(p) = &self.processed {
            v["processed"] = p.as_str().into();
        }
        if let Some(s) = self.pass_s {
            v["pass_s"] = s.into();
        }
        if let Some(m) = &self.model {
            v["model"] = m.as_str().into();
        }
        if !self.langs.is_empty() {
            v["langs"] = self.langs.clone().into();
        }
        if let Some(h) = self.how {
            v["how"] = serde_json::json!({ "drop_echo": h.drop_echo, "gain": h.gain, "beam": h.beam });
        }
        if self.again {
            v["again"] = true.into();
        }
        if self.same {
            v["same"] = true.into();
        }
        serde_json::to_string_pretty(&v).unwrap_or_default() + "\n"
    }

    pub(crate) fn from_json(text: &str) -> Option<Meta> {
        let v: serde_json::Value = serde_json::from_str(text).ok()?;
        Some(Meta {
            version: v["version"].as_u64()? as u32,
            started: v["started"].as_str()?.to_string(),
            app: v["app"].as_str().map(str::to_string),
            source: v["source"].as_str().unwrap_or_default().to_string(),
            duration_s: v["duration_s"].as_f64().unwrap_or(0.0),
            state: State::from_name(v["state"].as_str()?)?,
            speakers: v["speakers"].as_u64().unwrap_or(0) as u32,
            audio: v["audio"].as_bool().unwrap_or(false),
            discard_audio: v["discard_audio"].as_bool().unwrap_or(false),
            capture_loss: [0, 1].map(|i| v["capture_loss"][i].as_f64().filter(|s| *s >= 0.0)),
            keep_audio: v["keep_audio"].as_bool().unwrap_or(false),
            names: v["names"]
                .as_object()
                .map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())
                .unwrap_or_default(),
            people: v["people"]
                .as_object()
                .map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), u32::try_from(v.as_u64()?).ok()?))).collect())
                .unwrap_or_default(),
            categories: v["categories"].as_array().map(|a| a.iter().filter_map(|c| u32::try_from(c.as_u64()?).ok()).collect()),
            file: v["file"].as_str().map(str::to_string),
            voices: v["voices"].as_u64().unwrap_or(0).min(u64::from(MAX_VOICES)) as u32,
            fallback: v["fallback"].as_str().filter(|s| !s.is_empty()).map(str::to_string),
            title: v["title"].as_str().filter(|s| !s.trim().is_empty()).map(str::to_string),
            title_was: v["title_was"].as_str().map(str::to_string),
            processed: v["processed"].as_str().filter(|s| local(s).is_some()).map(str::to_string),
            pass_s: v["pass_s"].as_f64().filter(|s| s.is_finite() && *s >= 0.0),
            model: v["model"].as_str().filter(|s| !s.is_empty()).map(str::to_string),
            how: v["how"]["drop_echo"].as_bool().zip(v["how"]["gain"].as_bool()).map(|(drop_echo, gain)| How {
                drop_echo,
                gain,
                beam: v["how"]["beam"].as_u64().and_then(|b| u32::try_from(b).ok()),
            }),
            again: v["again"].as_bool().unwrap_or(false),
            same: v["same"].as_bool().unwrap_or(false),
            langs: v["langs"].as_array().map(|a| a.iter().filter_map(|l| l.as_str()).map(str::to_string).collect()).unwrap_or_default(),
        })
    }
}

/// The most voices the user can ask a pass for.
pub const MAX_VOICES: u32 = 8;

/// Meta changes of this process, one at a time (the recorder, the pass and the window change the same file).
static META: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl Record {
    /// Writes the meta held here as it is: only for a record nobody else writes yet (made or opened just now).
    pub fn save_meta(&self) -> Result<(), String> {
        let _one = META.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let _both = crate::shared::Lock::take()?;
        write_atomic(&self.dir.join("meta.json"), self.meta.to_json().as_bytes())
    }

    /// Changes the meta as it is on disk now (the held copy when the file cannot be read) and writes it; the held
    /// copy becomes the result. Each step changes only its own fields, so the others' changes stay.
    pub fn update_meta(&mut self, change: impl FnOnce(&mut Meta)) -> Result<(), String> {
        let _one = META.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let _both = crate::shared::Lock::take()?;
        let path = self.dir.join("meta.json");
        let mut meta = std::fs::read_to_string(&path).ok().and_then(|t| Meta::from_json(&t)).unwrap_or_else(|| self.meta.clone());
        change(&mut meta);
        write_atomic(&path, meta.to_json().as_bytes())?;
        self.meta = meta;
        Ok(())
    }

    /// Recording or processing: stopped before its text was written (a crash, a power cut).
    pub fn unfinished(&self) -> bool {
        matches!(self.meta.state, State::Recording | State::Processing)
    }

    /// Its own audio (the recorded streams, or an imported file decoded) is in the folder.
    pub fn has_audio(&self) -> bool {
        ["me.wav", "them.wav"].iter().any(|n| self.dir.join(n).is_file())
    }

    pub fn discard_finished_audio(&mut self) -> Result<(), String> {
        if !self.meta.discard_audio {
            return Ok(());
        }
        let dir = self.dir.clone();
        self.update_meta(|m| {
            if m.state != State::Done || !m.discard_audio {
                return;
            }
            let mut pending = false;
            for name in ["me.wav", "them.wav"] {
                match std::fs::remove_file(dir.join(name)) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(_) => pending = true,
                }
            }
            m.audio = pending && ["me.wav", "them.wav"].iter().any(|name| dir.join(name).is_file());
            m.discard_audio = pending;
        })
    }

    /// The imported file it was made from, while that file is still there.
    pub fn source_file(&self) -> Option<PathBuf> {
        self.meta.file.as_deref().map(PathBuf::from).filter(|p| p.is_file())
    }

    /// Its audio is whole and still there (its own, or the imported file), also while a pass makes the text.
    pub fn can_play(&self) -> bool {
        self.meta.state != State::Recording && (self.has_audio() || self.source_file().is_some())
    }

    /// Not in work and its audio still there: it can be processed again.
    pub fn can_retry(&self) -> bool {
        !self.unfinished() && self.can_play()
    }

    /// Marks the record for another pass with `voices` on the other side (0: found by the pass): processing, a
    /// recording's audio kept after it. A record that has its text keeps it, names and all, until the user takes the
    /// new one; else the names given to numbered speakers are dropped (the pass may number the voices differently),
    /// «Я» and «Вони» keep theirs.
    pub fn process_again(&mut self, voices: u32) -> Result<(), String> {
        if !self.can_retry() {
            return Err(texts::tr("Аудіо цього запису вже немає").into());
        }
        let again = self.dir.join("record.md").is_file();
        self.update_meta(|m| {
            m.state = State::Processing;
            m.again = again;
            m.same = false;
            m.discard_audio = false;
            // an imported file is still where it was: no copy of its audio is kept
            m.keep_audio = m.file.is_none();
            m.voices = voices.min(MAX_VOICES);
            if !again {
                m.names.retain(|k, _| !k.starts_with("speaker:"));
                m.people.retain(|k, _| !k.starts_with("speaker:"));
            }
        })
    }
}

/// Writes `bytes` to a temporary file beside `path`, then renames it over `path`.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let name = path.file_name().map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned());
    let n = WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_file_name(format!("{name}.{}-{n}.tmp", std::process::id()));
    let res = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        move_over(&tmp, path)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res.map_err(|e| format!("{}: {e}", path.display()))
}

/// Renames `from` over `to`; where Windows refuses with ERROR_NOT_SAME_DEVICE (encrypted folders), moves by copying,
/// written through to the disk.
fn move_over(from: &Path, to: &Path) -> std::io::Result<()> {
    const ERROR_NOT_SAME_DEVICE: i32 = 17;
    match std::fs::rename(from, to) {
        Err(e) if e.raw_os_error() == Some(ERROR_NOT_SAME_DEVICE) => {
            let flags = MOVEFILE_REPLACE_EXISTING | MOVEFILE_COPY_ALLOWED | MOVEFILE_WRITE_THROUGH;
            // SAFETY: both paths are valid wide strings for the call's duration.
            unsafe { MoveFileExW(&HSTRING::from(from), &HSTRING::from(to), flags) }.map_err(std::io::Error::from)
        }
        r => r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("movo-records-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    const T: u64 = 1_796_558_700; // 2026-12-06T12:05:00Z

    #[test]
    fn create_names_by_start_time_and_avoids_clash() {
        let r = temp("create");
        let t = UNIX_EPOCH + Duration::from_secs(T);
        let a = create(&r, t).unwrap();
        let b = create(&r, t).unwrap();
        let name = a.dir.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(name.len(), "2026-12-06_14-05-00".len(), "{name}");
        assert!(name.starts_with("2026-12-0") && name.ends_with("-05-00"), "{name}");
        assert_eq!(b.dir.file_name().unwrap().to_string_lossy(), format!("{name}-2"));
        assert_eq!(a.meta.started, "2026-12-06T12:05:00Z");
        assert_eq!(a.meta.state, State::Recording);
        assert!(a.dir.join("meta.json").is_file());
        let _ = std::fs::remove_dir_all(&r);
    }

    #[test]
    fn meta_round_trips() {
        let r = temp("meta");
        let mut a = create(&r, UNIX_EPOCH + Duration::from_secs(T)).unwrap();
        a.meta = Meta { version: 1, started: a.meta.started.clone(), app: Some("Telegram".into()), source: "process".into(), duration_s: 61.5, state: State::Done, speakers: 3, audio: true, discard_audio: false, capture_loss: [Some(21.5), None], keep_audio: false, names: [("speaker:1".to_string(), "Олена".to_string())].into(), people: [("speaker:1".to_string(), 7)].into(), categories: Some(vec![1, 3]), file: None, voices: 2, fallback: Some("parakeet-uk".into()), title: Some("План «Q1» з \"Олена\" — п'ятниця ’ʼ C:\\temp".into()), title_was: None, processed: Some("2026-12-06T12:40:10Z".into()), pass_s: Some(95.5), model: Some("parakeet-uk".into()), langs: vec!["uk".into(), "en".into()], how: Some(How { drop_echo: false, gain: true, beam: Some(6) }), again: true, same: true };
        a.save_meta().unwrap();
        let back = list(&r);
        assert_eq!(back, vec![a.clone()]);
        assert!(!back[0].unfinished());
        let _ = std::fs::remove_dir_all(&r);
    }

    #[test]
    fn list_is_newest_first() {
        let r = temp("list");
        let old = create(&r, UNIX_EPOCH + Duration::from_secs(T)).unwrap();
        let new = create(&r, UNIX_EPOCH + Duration::from_secs(T + 3600)).unwrap();
        std::fs::create_dir_all(r.join("not-a-record")).unwrap();
        let l = list(&r);
        assert_eq!(l.iter().map(|x| x.dir.clone()).collect::<Vec<_>>(), vec![new.dir, old.dir]);
        assert!(l[0].unfinished());
        assert!(list(&r.join("missing")).is_empty());
        let _ = std::fs::remove_dir_all(&r);
    }

    #[test]
    fn open_reads_meta_or_writes_one() {
        let r = temp("open");
        let a = create(&r, UNIX_EPOCH + Duration::from_secs(T)).unwrap();
        assert_eq!(open(&a.dir, SystemTime::now()).unwrap(), a);
        let bare = r.join("by-hand");
        std::fs::create_dir_all(&bare).unwrap();
        let b = open(&bare, UNIX_EPOCH + Duration::from_secs(T)).unwrap();
        assert_eq!((b.meta.started.as_str(), b.meta.state), ("2026-12-06T12:05:00Z", State::Recording));
        assert!(bare.join("meta.json").is_file());
        assert!(open(&r.join("missing"), SystemTime::now()).is_err());
        let _ = std::fs::remove_dir_all(&r);
    }

    #[test]
    fn root_follows_the_override() {
        // SAFETY: tests that read MOVO_RECORDS_DIR run in this one test only.
        unsafe { std::env::set_var("MOVO_RECORDS_DIR", "C:/x/records") };
        assert_eq!(root(), PathBuf::from("C:/x/records"));
        unsafe { std::env::remove_var("MOVO_RECORDS_DIR") };
        assert!(root().ends_with("Movo\\records") || root().ends_with("Movo/records"), "{}", root().display());
    }

    #[test]
    fn meta_saved_from_two_threads_at_once_is_never_torn_or_refused() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::sync::Arc;
        let r = temp("tear");
        let rec = create(&r, UNIX_EPOCH + Duration::from_secs(T)).unwrap();
        let (refused, torn, stop) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
        // the pass saves one copy, the window a longer one (a renamed speaker)
        let mut long = rec.clone();
        long.meta.names.insert("them".into(), "П".repeat(300));
        let writers: Vec<_> = [rec.clone(), long]
            .into_iter()
            .map(|copy| {
                let refused = refused.clone();
                std::thread::spawn(move || {
                    for _ in 0..300 {
                        if copy.save_meta().is_err() {
                            refused.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                })
            })
            .collect();
        let reader = {
            let (dir, torn, stop) = (rec.dir.clone(), torn.clone(), stop.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    if let Ok(t) = std::fs::read_to_string(dir.join("meta.json"))
                        && Meta::from_json(&t).is_none()
                    {
                        torn.fetch_add(1, Ordering::SeqCst);
                    }
                }
            })
        };
        for w in writers {
            w.join().unwrap();
        }
        stop.store(true, Ordering::SeqCst);
        reader.join().unwrap();
        let after = Meta::from_json(&std::fs::read_to_string(rec.dir.join("meta.json")).unwrap());
        let _ = std::fs::remove_dir_all(&r);
        assert_eq!((refused.load(Ordering::SeqCst), torn.load(Ordering::SeqCst)), (0, 0), "saves refused, torn reads");
        assert!(after.is_some(), "meta.json left unreadable: the record disappears from the list");
    }

    #[test]
    fn a_done_record_with_audio_is_processed_again_keeping_it_and_dropping_numbered_names() {
        let root = std::env::temp_dir().join(format!("movo-records-again-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut r = create(&root, std::time::SystemTime::now()).unwrap();
        r.update_meta(|m| {
            m.state = State::Done;
            m.names = [("me", "Богдан"), ("them", "Клієнт"), ("speaker:1", "Олена")].map(|(k, v)| (k.to_string(), v.to_string())).into();
        })
        .unwrap();
        assert!(!r.can_retry() && r.process_again(0).is_err(), "no audio: nothing to process");
        std::fs::write(r.dir.join("them.wav"), b"RIFF").unwrap();
        assert!(r.can_retry(), "a done record with its audio");
        r.process_again(3).unwrap();
        let back = open(&r.dir, std::time::SystemTime::now()).unwrap();
        assert_eq!((back.meta.state, back.meta.keep_audio, back.meta.voices), (State::Processing, true, 3));
        assert_eq!(back.meta.names.keys().map(String::as_str).collect::<Vec<_>>(), ["me", "them"]);
        assert!(!back.can_retry(), "in work: not twice");
        let mut back = back;
        back.update_meta(|m| m.state = State::Done).unwrap();
        back.process_again(99).unwrap();
        assert_eq!(back.meta.voices, MAX_VOICES, "capped");
        back.update_meta(|m| m.state = State::Done).unwrap();
        back.process_again(0).unwrap();
        assert_eq!(back.meta.voices, 0, "back to found by the pass");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_imported_file_is_a_record_named_by_it_that_can_be_processed_again_while_the_file_is_there() {
        let root = temp("import");
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("Нарада з клієнтом.mp3");
        std::fs::write(&file, b"x").unwrap();
        let mut r = import(&root.join("records"), &file, UNIX_EPOCH + Duration::from_secs(T)).unwrap();
        let back = open(&r.dir, std::time::SystemTime::now()).unwrap();
        assert_eq!(back.meta.app.as_deref(), Some("Нарада з клієнтом"));
        assert_eq!((back.meta.source.as_str(), back.meta.state), ("file", State::Processing));
        assert_eq!(back.meta.file.as_deref(), Some(file.to_string_lossy().as_ref()));
        assert!(!back.has_audio() && !back.can_retry(), "queued: in work");
        r.update_meta(|m| m.state = State::Done).unwrap();
        assert!(r.can_retry(), "no copy of its audio, but the file is there");
        r.process_again(2).unwrap();
        assert_eq!((r.meta.keep_audio, r.meta.voices), (false, 2), "no copy of an imported file's audio is kept");
        r.update_meta(|m| m.state = State::Done).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert!(!r.can_retry() && r.process_again(0).is_err(), "the file is gone");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_time_kept_in_meta_reads_back_in_local_time() {
        let t = UNIX_EPOCH + Duration::from_secs(T);
        let s = stamp(t).unwrap();
        assert_eq!(s, "2026-12-06T12:05:00Z");
        let (_, l) = times(t).unwrap();
        assert_eq!(local(&s), Some((i32::from(l.wYear), u32::from(l.wMonth), u32::from(l.wDay), u32::from(l.wHour), u32::from(l.wMinute))));
        for bad in ["", "2026-13-01T00:00:00Z", "2026-12-06 12:05", "2026-12-06T12:05:00Zx", "абвгґдеєжзиіїйклмн'\\"] {
            assert_eq!(local(bad), None, "{bad}");
        }
    }

    #[test]
    fn meta_of_an_older_version_reads_without_file_and_voices() {
        let m = Meta::from_json(r#"{"version":1,"started":"2026-12-06T12:05:00Z","state":"done"}"#).unwrap();
        assert_eq!((m.file.as_deref(), m.voices, m.title.as_deref()), (None, 0, None));
        assert!(!m.to_json().contains("\"title\""), "a record nobody named keeps its meta.json as it was");
        assert_eq!((m.processed.as_deref(), m.pass_s, m.model.as_deref(), m.langs.len()), (None, None, None, 0), "nothing made up for an older pass");
        for k in ["processed", "pass_s", "model", "langs"] {
            assert!(!m.to_json().contains(&format!("\"{k}\"")), "{k}");
        }
        let mut m = m;
        m.file = Some("C:/a b.m4a".into());
        m.voices = 4;
        assert_eq!(Meta::from_json(&m.to_json()), Some(m));
    }

}
