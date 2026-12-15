//! Where downloaded models live: one folder per model, `<store>/<id>`, holding its catalog files, `<name>.part`
//! while a file downloads, and `ready.json`, the record of each file checked against its SHA-256 (size and change
//! time at that moment). The store is the user's data folder (`%AppData%\Movo\models`, or beside a portable copy's
//! settings), never the program folder an update replaces.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::Model;

pub const RECORD: &str = "ready.json";
pub const PART: &str = ".part";

/// A model's state on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// ships with the program
    BuiltIn,
    /// not (fully) downloaded; `have` bytes of it are already on disk (a download goes on from there)
    Missing { have: u64 },
    /// all files there and checked
    Ready,
    /// it was downloaded, but a file is gone or changed, or the catalog has a newer version: download it again
    Broken,
}

/// Models in use (a record being processed with them): not deleted meanwhile. Counted per id.
static IN_USE: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Models downloading now (one download per model).
static LOADING: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Holds a model in use until dropped.
pub struct Lease(String);

impl Drop for Lease {
    fn drop(&mut self) {
        let mut g = IN_USE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(i) = g.iter().position(|x| *x == self.0) {
            g.remove(i);
        }
    }
}

/// Marks a model as downloading until dropped.
pub(crate) struct Loading(String);

impl Loading {
    pub(crate) fn take(id: &str) -> Option<Loading> {
        let mut g = LOADING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if g.iter().any(|x| x == id) {
            return None;
        }
        g.push(id.to_string());
        Some(Loading(id.to_string()))
    }
}

impl Drop for Loading {
    fn drop(&mut self) {
        LOADING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|x| *x != self.0);
    }
}

pub fn in_use(id: &str) -> bool {
    IN_USE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().any(|x| x == id)
}

pub fn downloading(id: &str) -> bool {
    LOADING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().any(|x| x == id)
}

#[derive(Debug, PartialEq, Eq)]
pub enum DeleteError {
    /// a record is being processed with it
    InUse,
    /// its download is running: cancel it first
    Downloading,
    BuiltIn,
    Io(String),
}

#[derive(Clone, Debug)]
pub struct Store {
    pub dir: PathBuf,
}

/// What `ready.json` says of one file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Seen {
    size: u64,
    /// change time, ns since 1970
    changed: u64,
}

fn changed(p: &Path) -> Option<u64> {
    let t = std::fs::metadata(p).ok()?.modified().ok()?;
    Some(t.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos() as u64)
}

fn seen(p: &Path) -> Option<Seen> {
    let m = std::fs::metadata(p).ok().filter(std::fs::Metadata::is_file)?;
    Some(Seen { size: m.len(), changed: changed(p)? })
}

/// SHA-256 of a file, lower-case hex.
pub fn sha256(p: &Path) -> std::io::Result<String> {
    let mut h = Sha256::new();
    feed(&mut std::fs::File::open(p)?, &mut h)?;
    Ok(hex(&h.finalize()))
}

/// Hashes all `r` gives.
pub(crate) fn feed(r: &mut impl std::io::Read, h: &mut Sha256) -> std::io::Result<()> {
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        match r.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) => h.update(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Writes `bytes` to a temporary file beside `path`, then renames it over `path`.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// The checked files of a model folder: (version, file name -> what it was when checked).
#[derive(Debug, Default)]
pub(crate) struct Checked {
    version: String,
    files: HashMap<String, Seen>,
}

impl Checked {
    pub(crate) fn read(folder: &Path) -> Checked {
        let Ok(text) = std::fs::read_to_string(folder.join(RECORD)) else { return Checked::default() };
        let Ok(v) = serde_json::from_str::<Value>(&text) else { return Checked::default() };
        let files = v["files"]
            .as_object()
            .map(|o| {
                o.iter()
                    .filter_map(|(k, f)| Some((k.clone(), Seen { size: f["size"].as_u64()?, changed: f["changed"].as_u64()? })))
                    .collect()
            })
            .unwrap_or_default();
        Checked { version: v["version"].as_str().unwrap_or_default().to_string(), files }
    }

    fn write(&self, folder: &Path) -> std::io::Result<()> {
        let mut files = Map::new();
        let mut names: Vec<&String> = self.files.keys().collect();
        names.sort();
        for n in names {
            let s = self.files[n];
            files.insert(n.clone(), json!({ "size": s.size, "changed": s.changed }));
        }
        let v = json!({ "version": self.version, "files": files });
        write_atomic(&folder.join(RECORD), (serde_json::to_string_pretty(&v).unwrap_or_default() + "\n").as_bytes())
    }

    /// Records `name` as checked now (for `m`'s version; another version's records are dropped).
    pub(crate) fn add(folder: &Path, m: &Model, name: &str) -> std::io::Result<()> {
        let mut c = Checked::read(folder);
        if c.version != m.version {
            c = Checked { version: m.version.clone(), files: HashMap::new() };
        }
        let s = seen(&folder.join(name)).ok_or_else(|| std::io::Error::other(format!("{name}: gone")))?;
        c.files.insert(name.to_string(), s);
        c.write(folder)
    }

    /// Drops the record of `name`: it is no longer what was checked.
    fn forget(folder: &Path, name: &str) -> std::io::Result<()> {
        let mut c = Checked::read(folder);
        c.files.remove(name);
        c.write(folder)
    }

    /// `name` is there as it was when checked.
    pub(crate) fn holds(&self, folder: &Path, m: &Model, name: &str) -> bool {
        self.version == m.version && self.files.get(name).is_some_and(|s| seen(&folder.join(name)) == Some(*s))
    }
}

impl Store {
    pub fn new(dir: impl Into<PathBuf>) -> Store {
        Store { dir: dir.into() }
    }

    /// The models folder for the settings folder `settings_dir`.
    pub fn beside_settings(settings_dir: &Path) -> Store {
        Store::new(settings_dir.join("models"))
    }

    pub fn folder(&self, m: &Model) -> PathBuf {
        self.dir.join(&m.id)
    }

    /// The model's state from sizes and the check record, without reading the files (quick enough for every redraw).
    pub fn status(&self, m: &Model) -> Status {
        if m.built_in {
            return Status::BuiltIn;
        }
        let folder = self.folder(m);
        let c = Checked::read(&folder);
        let fresh = c.version == m.version;
        let mut have = 0u64;
        let mut whole = 0usize;
        let mut wrong = false;
        for f in &m.files {
            let p = folder.join(&f.name);
            match std::fs::metadata(&p) {
                Ok(md) if md.is_file() => {
                    let known = fresh && c.files.get(&f.name).is_some_and(|s| s.size == f.size);
                    if md.len() == f.size && known {
                        have += f.size;
                        whole += 1;
                    } else {
                        wrong = true;
                    }
                }
                _ => {
                    // once downloaded, a file that is gone breaks the model
                    if fresh && c.files.contains_key(&f.name) {
                        wrong = true;
                    }
                    have += std::fs::metadata(part(&p)).map_or(0, |md| md.len().min(f.size));
                }
            }
        }
        if whole == m.files.len() {
            Status::Ready
        } else if wrong || (!fresh && !c.files.is_empty()) {
            Status::Broken
        } else {
            Status::Missing { have }
        }
    }

    /// Before the model is used: its folder when every file is as checked; a file changed since (its change time) is
    /// checked against its SHA-256 again. Err: the model is broken or not downloaded.
    pub fn ready(&self, m: &Model) -> Result<PathBuf, Status> {
        if m.built_in {
            return Err(Status::BuiltIn);
        }
        let folder = self.folder(m);
        let st = self.status(m);
        if st != Status::Ready {
            return Err(st);
        }
        let c = Checked::read(&folder);
        for f in &m.files {
            if c.holds(&folder, m, &f.name) {
                continue;
            }
            let p = folder.join(&f.name);
            if sha256(&p).ok().as_deref() != Some(f.sha256.as_str()) {
                // `status` shows it broken from now on
                let _ = Checked::forget(&folder, &f.name);
                return Err(Status::Broken);
            }
            let _ = Checked::add(&folder, m, &f.name);
        }
        Ok(folder)
    }

    /// Holds `m` in use (no delete meanwhile) and returns its folder; Err as `ready`.
    pub fn lease(&self, m: &Model) -> Result<(PathBuf, Lease), Status> {
        let lease = {
            IN_USE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(m.id.clone());
            Lease(m.id.clone())
        };
        let folder = self.ready(m)?;
        Ok((folder, lease))
    }

    /// Deletes the model's own files (those the catalog lists, their downloads in progress, the check record), then
    /// its folder if nothing else is left in it.
    pub fn delete(&self, m: &Model) -> Result<(), DeleteError> {
        if m.built_in {
            return Err(DeleteError::BuiltIn);
        }
        if in_use(&m.id) {
            return Err(DeleteError::InUse);
        }
        if downloading(&m.id) {
            return Err(DeleteError::Downloading);
        }
        let folder = self.folder(m);
        let gone = |p: &Path| match std::fs::remove_file(p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(DeleteError::Io(format!("{}: {e}", p.display()))),
            _ => Ok(()),
        };
        // the record first: a delete cut short leaves a broken model, never one that looks ready
        gone(&folder.join(RECORD))?;
        for f in &m.files {
            let p = folder.join(&f.name);
            gone(&p)?;
            gone(&part(&p))?;
        }
        let _ = std::fs::remove_dir(&folder); // only when empty
        Ok(())
    }

    /// Bytes the downloaded models (and their unfinished downloads) take on disk.
    pub fn used_bytes(&self, models: &[Model]) -> u64 {
        models
            .iter()
            .filter(|m| !m.built_in)
            .map(|m| {
                let folder = self.folder(m);
                m.files
                    .iter()
                    .map(|f| {
                        let p = folder.join(&f.name);
                        let len = |p: &Path| std::fs::metadata(p).map_or(0, |md| md.len());
                        len(&p) + len(&part(&p))
                    })
                    .sum::<u64>()
            })
            .sum()
    }
}

/// The download-in-progress name of `p`.
pub fn part(p: &Path) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(PART);
    PathBuf::from(s)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{Credit, Engine, File, License, Task};

    pub fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("movo-catalog-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A downloadable model of small files with the given contents.
    pub fn small(id: &str, contents: &[&[u8]]) -> Model {
        let names = ["encoder.onnx", "decoder.onnx", "joiner.onnx", "tokens.txt"];
        let files: Vec<File> = contents
            .iter()
            .enumerate()
            .map(|(i, c)| File {
                name: names[i].to_string(),
                url: format!("https://example.invalid/{}", names[i]),
                mirror: None,
                size: c.len() as u64,
                sha256: hex(&Sha256::digest(c)),
            })
            .collect();
        Model {
            id: id.into(),
            version: "1".into(),
            name: id.into(),
            engine: Engine::NemoTransducer,
            tasks: vec![Task::Records],
            languages: vec!["uk".into()],
            built_in: false,
            disk_bytes: files.iter().map(|f| f.size).sum(),
            memory_mb: 1,
            memory_long_mb: None,
            memory_records_mb: None,
            license: License { name: "x".into(), url: "u".into() },
            credits: Vec::<Credit>::new(),
            modified: false,
            third_party_build: false,
            files,
        }
    }

    /// Puts `m`'s files in place and records them checked, as a finished download does.
    pub fn install(s: &Store, m: &Model, contents: &[&[u8]]) {
        let folder = s.folder(m);
        std::fs::create_dir_all(&folder).unwrap();
        for (f, c) in m.files.iter().zip(contents) {
            std::fs::write(folder.join(&f.name), c).unwrap();
            Checked::add(&folder, m, &f.name).unwrap();
        }
    }

    const FILES: [&[u8]; 4] = [b"encoder bytes", b"decoder", b"joiner", b"tokens"];

    #[test]
    fn states_follow_the_files() {
        let s = Store::new(temp("states"));
        let m = small("states", &FILES);
        assert_eq!(s.status(&m), Status::Missing { have: 0 });
        assert_eq!(s.status(crate::find(crate::BUILT_IN).unwrap()), Status::BuiltIn);
        install(&s, &m, &FILES);
        assert_eq!(s.status(&m), Status::Ready);
        assert_eq!(s.ready(&m).unwrap(), s.folder(&m));

        // a file with another size: broken at once
        std::fs::write(s.folder(&m).join("joiner.onnx"), b"joiner, longer").unwrap();
        assert_eq!(s.status(&m), Status::Broken);
        install(&s, &m, &FILES);

        // the same size, other bytes: found before use by its checksum
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(s.folder(&m).join("decoder.onnx"), b"DECODER").unwrap();
        assert_eq!(s.ready(&m), Err(Status::Broken));
        assert_eq!(s.status(&m), Status::Broken, "and shown so from then on");

        // a file deleted by hand
        install(&s, &m, &FILES);
        std::fs::remove_file(s.folder(&m).join("tokens.txt")).unwrap();
        assert_eq!(s.status(&m), Status::Broken);

        // a newer version in the catalog
        install(&s, &m, &FILES);
        let mut newer = m.clone();
        newer.version = "2".into();
        assert_eq!(s.status(&newer), Status::Broken);
    }

    #[test]
    fn a_file_touched_but_unchanged_stays_ready() {
        let s = Store::new(temp("touched"));
        let m = small("touched", &FILES);
        install(&s, &m, &FILES);
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(s.folder(&m).join("decoder.onnx"), FILES[1]).unwrap(); // same bytes, new change time
        assert!(s.ready(&m).is_ok());
        assert!(Checked::read(&s.folder(&m)).holds(&s.folder(&m), &m, "decoder.onnx"), "checked again and recorded");
    }

    #[test]
    fn delete_takes_only_the_catalog_files_and_never_one_in_use() {
        let s = Store::new(temp("delete"));
        let m = small("delete", &FILES);
        install(&s, &m, &FILES);
        let mine = s.folder(&m).join("notes.txt");
        std::fs::write(&mine, b"the user's own").unwrap();
        std::fs::write(part(&s.folder(&m).join("encoder.onnx")), b"half").unwrap();
        {
            let (_, _lease) = s.lease(&m).unwrap();
            assert_eq!(s.delete(&m), Err(DeleteError::InUse));
            assert_eq!(s.status(&m), Status::Ready);
        }
        s.delete(&m).unwrap();
        assert!(mine.is_file(), "a file the catalog does not list stays");
        let left: Vec<_> = std::fs::read_dir(s.folder(&m)).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left, [std::ffi::OsString::from("notes.txt")]);
        assert_eq!(s.status(&m), Status::Missing { have: 0 });
        std::fs::remove_file(&mine).unwrap();
        install(&s, &m, &FILES);
        s.delete(&m).unwrap();
        assert!(!s.folder(&m).exists(), "an emptied folder goes too");
        assert_eq!(s.delete(crate::find(crate::BUILT_IN).unwrap()), Err(DeleteError::BuiltIn));
    }

    #[test]
    fn used_bytes_counts_downloads_in_progress() {
        let s = Store::new(temp("used"));
        let m = small("used", &FILES);
        install(&s, &m, &FILES);
        std::fs::write(part(&s.folder(&m).join("tokens.txt")), b"xx").unwrap();
        let total: u64 = FILES.iter().map(|c| c.len() as u64).sum();
        assert_eq!(s.used_bytes(&[m]), total + 2);
    }
}
