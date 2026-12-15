//! Downloading a model, only when the user asks: each file goes to `<name>.part`, is checked against its SHA-256, then
//! renamed. A download cut short (network, closed program) keeps its parts and goes on from them next time; a cancel
//! deletes them. Before it starts, there must be room for what is left to download.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::Model;
use crate::store::{Checked, Loading, Store, feed, hex, part, sha256};

/// Room kept free on the disk beyond the download itself.
pub const SPARE: u64 = 200 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// the network failed or the server would not give the file; what came is kept and the download can go on
    Network(String),
    /// not enough free space: `need` bytes more are to be written
    NoSpace { need: u64 },
    /// a file came with other contents than the catalog's; it was deleted (the next try downloads it again)
    Corrupt(String),
    /// the user cancelled; what came is deleted
    Cancelled,
    /// this model is downloading already
    Busy,
    /// writing to the disk failed
    Io(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Network(e) => write!(f, "network: {e}"),
            Error::NoSpace { need } => write!(f, "no space: {need} bytes needed"),
            Error::Corrupt(name) => write!(f, "{name}: checksum mismatch"),
            Error::Cancelled => write!(f, "cancelled"),
            Error::Busy => write!(f, "already downloading"),
            Error::Io(e) => write!(f, "disk: {e}"),
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error::Io(e.to_string())
    }
}

/// A response body: `from` is the offset its first byte has in the file (the asked offset, or 0 when the server sends
/// the whole file).
pub struct Body {
    pub reader: Box<dyn Read + Send>,
    pub from: u64,
}

/// Gets a file from offset `from` on.
pub trait Fetch {
    fn get(&self, url: &str, from: u64) -> Result<Body, Error>;
}

/// HTTPS with ureq (the system proxy from the environment, as ureq does by default).
pub struct Http {
    agent: ureq::Agent,
}

impl Default for Http {
    fn default() -> Http {
        let config = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            // a stalled connection fails (and the download can go on) instead of hanging
            .timeout_per_read(Some(Duration::from_secs(60)))
            .http_status_as_error(false)
            .user_agent(concat!("Movo/", env!("CARGO_PKG_VERSION")))
            .build();
        Http { agent: config.into() }
    }
}

impl Fetch for Http {
    fn get(&self, url: &str, from: u64) -> Result<Body, Error> {
        let mut req = self.agent.get(url).header("Accept-Encoding", "identity");
        if from > 0 {
            req = req.header("Range", format!("bytes={from}-"));
        }
        let res = req.call().map_err(|e| Error::Network(e.to_string()))?;
        let status = res.status().as_u16();
        let start = match status {
            206 if from > 0 => {
                // "Content-Range: bytes <from>-<end>/<size>": the part must start where asked
                let range = res.headers().get("content-range").and_then(|v| v.to_str().ok()).unwrap_or_default();
                let got = range.strip_prefix("bytes ").and_then(|r| r.split('-').next()).and_then(|s| s.trim().parse::<u64>().ok());
                if got != Some(from) {
                    return Err(Error::Network(format!("unexpected range {range:?}")));
                }
                from
            }
            200 => 0,
            416 if from > 0 => return Err(Error::Network("range not satisfiable".into())),
            _ => return Err(Error::Network(format!("HTTP {status}"))),
        };
        Ok(Body { reader: Box::new(res.into_body().into_reader()), from: start })
    }
}

/// Free bytes on the disk that holds `dir` (or its nearest existing parent); None where unknown.
pub fn free_space(dir: &Path) -> Option<u64> {
    let mut d = dir;
    while !d.exists() {
        d = d.parent()?;
    }
    free_at(d)
}

#[cfg(windows)]
fn free_at(d: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = d.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut free = 0u64;
    // SAFETY: a NUL-terminated path and a valid out pointer
    unsafe {
        windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            windows::core::PCWSTR(wide.as_ptr()),
            Some(&mut free),
            None,
            None,
        )
        .ok()?;
    }
    Some(free)
}

#[cfg(not(windows))]
fn free_at(_: &Path) -> Option<u64> {
    None
}

/// What a download is at: bytes on disk of all the model's files, and their total.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
}

/// What the download needs from its surroundings.
pub struct Job<'a> {
    pub store: &'a Store,
    pub fetch: &'a dyn Fetch,
    /// set by the user's Cancel; checked between reads
    pub cancel: &'a AtomicBool,
    /// free bytes at a folder (see `free_space`)
    pub free: &'a dyn Fn(&Path) -> Option<u64>,
    pub progress: &'a mut dyn FnMut(Progress),
}

/// Downloads `m` into the store and returns its folder once every file is there and checked. Files already there and
/// checked are kept, parts go on from where they stopped.
pub fn download(m: &Model, job: Job) -> Result<PathBuf, Error> {
    let store = job.store;
    let folder = store.folder(m);
    if m.built_in {
        return Ok(folder);
    }
    let _loading = Loading::take(&m.id).ok_or(Error::Busy)?;
    let r = run(m, &folder, job);
    if r == Err(Error::Cancelled) {
        for f in &m.files {
            let _ = std::fs::remove_file(part(&folder.join(&f.name)));
        }
        let _ = std::fs::remove_dir(&folder); // only when nothing else is in it
    }
    r.map(|()| folder)
}

fn run(m: &Model, folder: &Path, job: Job) -> Result<(), Error> {
    std::fs::create_dir_all(folder)?;
    let checked = Checked::read(folder);

    // files already whole: checked before, or checked now
    let mut todo = Vec::new();
    for f in &m.files {
        let p = folder.join(&f.name);
        let whole = std::fs::metadata(&p).is_ok_and(|md| md.is_file() && md.len() == f.size);
        if whole && checked.holds(folder, m, &f.name) {
            continue;
        }
        if whole && sha256(&p).ok().as_deref() == Some(f.sha256.as_str()) {
            Checked::add(folder, m, &f.name)?;
            continue;
        }
        if p.exists() {
            std::fs::remove_file(&p)?; // another version or a broken copy
        }
        todo.push(f);
    }

    let part_len = |p: &Path| std::fs::metadata(part(p)).map_or(0, |md| md.len());
    let mut done: u64 = m.disk_bytes - todo.iter().map(|f| f.size).sum::<u64>();
    done += todo.iter().map(|f| part_len(&folder.join(&f.name)).min(f.size)).sum::<u64>();
    let need = m.disk_bytes - done;
    if let Some(free) = (job.free)(folder)
        && free < need + SPARE
    {
        return Err(Error::NoSpace { need: need + SPARE - free });
    }
    let progress = job.progress;
    progress(Progress { done, total: m.disk_bytes });

    for f in todo {
        if job.cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let p = folder.join(&f.name);
        let tmp = part(&p);
        let mut have = part_len(&p);
        if have > f.size {
            std::fs::remove_file(&tmp)?;
            done -= f.size;
            have = 0;
        }
        if have < f.size {
            let body = match (job.fetch.get(&f.url, have), &f.mirror) {
                (Err(Error::Network(_)), Some(m)) => job.fetch.get(m, have)?,
                (r, _) => r?,
            };
            if body.from != have {
                // the server sent the whole file: start this one over
                done -= have;
                have = 0;
            }
            let mut out = std::fs::OpenOptions::new().create(true).read(true).write(true).truncate(false).open(&tmp)?;
            out.set_len(have)?;
            let mut hash = Sha256::new();
            if have > 0 {
                feed(&mut (&mut out).take(have), &mut hash)?;
            }
            out.seek(SeekFrom::Start(have))?;
            let mut reader = body.reader;
            let mut buf = vec![0u8; 256 * 1024];
            loop {
                if job.cancel.load(Ordering::Relaxed) {
                    return Err(Error::Cancelled);
                }
                let n = match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => {
                        out.flush()?;
                        return Err(Error::Network(e.to_string()));
                    }
                };
                if have + n as u64 > f.size {
                    drop(out);
                    std::fs::remove_file(&tmp)?;
                    return Err(Error::Corrupt(f.name.clone()));
                }
                out.write_all(&buf[..n]).map_err(|e| match e.raw_os_error() {
                    // ERROR_DISK_FULL, ERROR_HANDLE_DISK_FULL, ENOSPC
                    Some(112 | 39 | 28) => Error::NoSpace { need: f.size - have },
                    _ => Error::Io(e.to_string()),
                })?;
                hash.update(&buf[..n]);
                have += n as u64;
                done += n as u64;
                progress(Progress { done, total: m.disk_bytes });
            }
            out.flush()?;
            out.sync_all()?;
            if have < f.size {
                return Err(Error::Network(format!("{}: connection closed early", f.name)));
            }
            drop(out);
            if hex(&hash.finalize()) != f.sha256 {
                std::fs::remove_file(&tmp)?;
                return Err(Error::Corrupt(f.name.clone()));
            }
        } else if sha256(&tmp)? != f.sha256 {
            // a part already full (the program closed before the rename)
            std::fs::remove_file(&tmp)?;
            return Err(Error::Corrupt(f.name.clone()));
        }
        std::fs::rename(&tmp, &p)?;
        Checked::add(folder, m, &f.name)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Status;
    use crate::store::tests::{small, temp};
    use std::collections::HashMap;
    use std::sync::Mutex;

    const FILES: [&[u8]; 4] = [b"encoder: a longer file, in a few reads", b"decoder bytes", b"joiner bytes", b"tokens"];

    /// Serves the files from memory, `chunk` bytes per read; can break off after `cut` bytes of a body, or send the
    /// whole file instead of a range.
    #[derive(Default)]
    struct Mem {
        files: HashMap<String, Vec<u8>>,
        chunk: usize,
        cut: Mutex<Option<usize>>,
        ignore_range: bool,
        asked: Mutex<Vec<(String, u64)>>,
    }

    struct Reader {
        data: Vec<u8>,
        at: usize,
        chunk: usize,
        cut: Option<usize>,
    }

    impl Read for Reader {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.cut.is_some_and(|c| self.at >= c) {
                return Err(std::io::Error::new(std::io::ErrorKind::ConnectionReset, "reset"));
            }
            let mut n = self.chunk.min(buf.len()).min(self.data.len() - self.at);
            if let Some(c) = self.cut {
                n = n.min(c - self.at);
            }
            buf[..n].copy_from_slice(&self.data[self.at..self.at + n]);
            self.at += n;
            Ok(n)
        }
    }

    impl Mem {
        fn new(m: &crate::Model, contents: &[&[u8]]) -> Mem {
            Mem {
                files: m.files.iter().zip(contents).map(|(f, c)| (f.url.clone(), c.to_vec())).collect(),
                chunk: 5,
                ..Mem::default()
            }
        }
    }

    impl Fetch for Mem {
        fn get(&self, url: &str, from: u64) -> Result<Body, Error> {
            self.asked.lock().unwrap().push((url.rsplit('/').next().unwrap().to_string(), from));
            let data = self.files.get(url).ok_or_else(|| Error::Network("HTTP 404".into()))?;
            let from = if self.ignore_range { 0 } else { from };
            let cut = self.cut.lock().unwrap().take();
            Ok(Body {
                reader: Box::new(Reader { data: data[from as usize..].to_vec(), at: 0, chunk: self.chunk, cut }),
                from,
            })
        }
    }

    fn get(s: &Store, m: &crate::Model, fetch: &dyn Fetch, cancel: &AtomicBool, free: Option<u64>) -> (Result<PathBuf, Error>, Vec<Progress>) {
        let mut seen = Vec::new();
        let r = download(m, Job { store: s, fetch, cancel, free: &|_| free, progress: &mut |p| seen.push(p) });
        (r, seen)
    }

    #[test]
    fn downloads_checks_and_reports_progress() {
        let s = Store::new(temp("dl-whole"));
        let m = small("dl-whole", &FILES);
        let net = Mem::new(&m, &FILES);
        let (r, seen) = get(&s, &m, &net, &AtomicBool::new(false), None);
        assert_eq!(r.unwrap(), s.folder(&m));
        assert_eq!(s.status(&m), Status::Ready);
        assert_eq!(seen.first(), Some(&Progress { done: 0, total: m.disk_bytes }));
        assert_eq!(seen.last(), Some(&Progress { done: m.disk_bytes, total: m.disk_bytes }));
        assert!(seen.windows(2).all(|w| w[0].done <= w[1].done));
        for (f, c) in m.files.iter().zip(FILES) {
            assert_eq!(std::fs::read(s.folder(&m).join(&f.name)).unwrap(), c);
            assert!(!part(&s.folder(&m).join(&f.name)).exists());
        }
        // again: nothing to fetch
        net.asked.lock().unwrap().clear();
        assert!(get(&s, &m, &net, &AtomicBool::new(false), None).0.is_ok());
        assert!(net.asked.lock().unwrap().is_empty());
    }

    #[test]
    fn a_broken_connection_keeps_what_came_and_goes_on_from_there() {
        let s = Store::new(temp("dl-resume"));
        let m = small("dl-resume", &FILES);
        let net = Mem::new(&m, &FILES);
        *net.cut.lock().unwrap() = Some(12);
        let (r, _) = get(&s, &m, &net, &AtomicBool::new(false), None);
        assert!(matches!(r, Err(Error::Network(_))), "{r:?}");
        let enc = s.folder(&m).join("encoder.onnx");
        assert_eq!(std::fs::metadata(part(&enc)).unwrap().len(), 12);
        assert_eq!(s.status(&m), Status::Missing { have: 12 });

        let (r, seen) = get(&s, &m, &net, &AtomicBool::new(false), None);
        assert!(r.is_ok(), "{r:?}");
        assert_eq!(seen[0].done, 12, "progress starts from what is there");
        assert_eq!(net.asked.lock().unwrap()[1], ("encoder.onnx".to_string(), 12), "asked for the rest only");
        assert_eq!(std::fs::read(&enc).unwrap(), FILES[0]);
        assert_eq!(s.status(&m), Status::Ready);
    }

    #[test]
    fn a_server_without_ranges_starts_the_file_over() {
        let s = Store::new(temp("dl-norange"));
        let m = small("dl-norange", &FILES);
        let mut net = Mem::new(&m, &FILES);
        *net.cut.lock().unwrap() = Some(12);
        assert!(get(&s, &m, &net, &AtomicBool::new(false), None).0.is_err());
        net.ignore_range = true;
        assert!(get(&s, &m, &net, &AtomicBool::new(false), None).0.is_ok());
        assert_eq!(std::fs::read(s.folder(&m).join("encoder.onnx")).unwrap(), FILES[0]);
    }

    #[test]
    fn the_mirror_is_asked_when_the_address_does_not_answer() {
        let s = Store::new(temp("dl-mirror"));
        let mut m = small("dl-mirror", &FILES);
        let mut net = Mem::new(&m, &FILES);
        // the first address of the decoder is gone
        let gone = std::mem::replace(&mut m.files[1].url, "https://gone.invalid/decoder.onnx".into());
        assert!(matches!(get(&s, &m, &net, &AtomicBool::new(false), None).0, Err(Error::Network(_))), "no mirror");
        m.files[1].mirror = Some(gone);
        net.asked.get_mut().unwrap().clear();
        assert!(get(&s, &m, &net, &AtomicBool::new(false), None).0.is_ok());
        assert_eq!(s.status(&m), Status::Ready);
        let asked = net.asked.lock().unwrap();
        assert_eq!(asked.iter().filter(|a| a.0 == "decoder.onnx").count(), 2);
        assert_eq!(asked.iter().filter(|a| a.0 == "joiner.onnx").count(), 1, "the mirror only when needed");
    }

    #[test]
    fn a_wrong_file_is_deleted_and_reported() {
        let s = Store::new(temp("dl-corrupt"));
        let m = small("dl-corrupt", &FILES);
        let mut bad = FILES;
        bad[1] = b"DECODER BYTES";
        let net = Mem::new(&m, &bad);
        let (r, _) = get(&s, &m, &net, &AtomicBool::new(false), None);
        assert_eq!(r, Err(Error::Corrupt("decoder.onnx".into())));
        assert!(!part(&s.folder(&m).join("decoder.onnx")).exists());
        assert!(!s.folder(&m).join("decoder.onnx").exists());
        assert!(s.folder(&m).join("encoder.onnx").exists(), "the good file stays");
        // a longer file than the catalog's
        let mut long = FILES;
        long[1] = b"decoder bytes and more";
        let (r, _) = get(&s, &m, &Mem::new(&m, &long), &AtomicBool::new(false), None);
        assert_eq!(r, Err(Error::Corrupt("decoder.onnx".into())));
        // a right one now
        assert!(get(&s, &m, &Mem::new(&m, &FILES), &AtomicBool::new(false), None).0.is_ok());
    }

    #[test]
    fn cancel_deletes_the_parts() {
        let s = Store::new(temp("dl-cancel"));
        let m = small("dl-cancel", &FILES);
        let cancel = AtomicBool::new(false);
        let mut seen = 0;
        let net = Mem::new(&m, &FILES);
        let r = download(
            &m,
            Job {
                store: &s,
                fetch: &net,
                cancel: &cancel,
                free: &|_| None,
                progress: &mut |p| {
                    seen += 1;
                    if p.done >= 10 {
                        cancel.store(true, Ordering::Relaxed);
                    }
                },
            },
        );
        assert_eq!(r, Err(Error::Cancelled));
        assert!(seen > 1);
        assert!(!s.folder(&m).exists(), "nothing left behind");
        assert_eq!(s.status(&m), Status::Missing { have: 0 });
    }

    #[test]
    fn no_room_stops_before_downloading() {
        let s = Store::new(temp("dl-space"));
        let m = small("dl-space", &FILES);
        let net = Mem::new(&m, &FILES);
        let (r, _) = get(&s, &m, &net, &AtomicBool::new(false), Some(SPARE));
        assert_eq!(r, Err(Error::NoSpace { need: m.disk_bytes }));
        assert!(net.asked.lock().unwrap().is_empty());
        assert!(get(&s, &m, &net, &AtomicBool::new(false), Some(SPARE + m.disk_bytes)).0.is_ok());
    }

    #[test]
    fn one_download_per_model_and_no_delete_meanwhile() {
        let s = Store::new(temp("dl-busy"));
        let m = small("busy", &FILES);
        let net = Mem::new(&m, &FILES);
        let mut inner = None;
        let mut deleted = None;
        let r = download(
            &m,
            Job {
                store: &s,
                fetch: &net,
                cancel: &AtomicBool::new(false),
                free: &|_| None,
                progress: &mut |_| {
                    if inner.is_none() {
                        inner = Some(get(&s, &m, &net, &AtomicBool::new(false), None).0);
                        deleted = Some(s.delete(&m));
                    }
                },
            },
        );
        assert!(r.is_ok());
        assert_eq!(inner, Some(Err(Error::Busy)));
        assert_eq!(deleted, Some(Err(crate::store::DeleteError::Downloading)));
    }

    /// The real HTTP path against a local server: ranges, a whole-file answer, a missing file.
    #[test]
    fn http_asks_for_ranges() {
        use std::net::TcpListener;
        let data: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let served = data.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let mut req = Vec::new();
                let mut b = [0u8; 1];
                while !req.ends_with(b"\r\n\r\n") && stream.read(&mut b).unwrap_or(0) == 1 {
                    req.push(b[0]);
                }
                let req = String::from_utf8_lossy(&req).to_lowercase();
                let path = req.split_whitespace().nth(1).unwrap_or("").to_string();
                let range = req.lines().find_map(|l| l.strip_prefix("range: bytes=")).and_then(|r| r.trim_end_matches('-').parse::<usize>().ok());
                let head = if path == "/missing" {
                    "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_string()
                } else if let (Some(from), "/ranged") = (range, path.as_str()) {
                    format!(
                        "HTTP/1.1 206 Partial Content\r\ncontent-range: bytes {from}-{}/{}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                        served.len() - 1,
                        served.len(),
                        served.len() - from
                    )
                } else {
                    format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", served.len())
                };
                let from = if path == "/ranged" { range.unwrap_or(0) } else { 0 };
                let _ = stream.write_all(head.as_bytes());
                if path != "/missing" {
                    let _ = stream.write_all(&served[from..]);
                }
            }
        });
        let http = Http::default();
        let read = |b: Body| {
            let mut v = Vec::new();
            let mut r = b.reader;
            r.read_to_end(&mut v).unwrap();
            (b.from, v)
        };
        let base = format!("http://{addr}");
        let whole = read(http.get(&format!("{base}/ranged"), 0).unwrap());
        assert_eq!(whole, (0, data.clone()));
        let rest = read(http.get(&format!("{base}/ranged"), 1234).unwrap());
        assert_eq!(rest, (1234, data[1234..].to_vec()));
        let again = read(http.get(&format!("{base}/plain"), 1234).unwrap());
        assert_eq!(again, (0, data.clone()), "a server without ranges sends the whole file");
        assert!(matches!(http.get(&format!("{base}/missing"), 0), Err(Error::Network(_))));
    }
}
