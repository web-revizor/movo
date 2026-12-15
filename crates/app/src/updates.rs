//! Updates of a copy installed by Setup.exe or unpacked from its portable zip: looked for soon after the start and
//! once a day (or at once when asked), then offered, or downloaded by itself when so set; the next start applies a
//! downloaded one anyway. Copies made otherwise (dev builds, the plain portable folder) never look.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use velopack::sources::{FileSource, GithubSource, HttpSource};
use velopack::{UpdateCheck, UpdateInfo, UpdateManager, VelopackAsset};

/// Where releases are published (a GitHub repository URL; its releases must be public to be found).
pub const RELEASES_REPO: &str = "https://github.com/web-revizor/movo";
/// For checks: a folder or an http(s) address with releases, used instead of `RELEASES_REPO`, looked at at once.
pub const SOURCE_ENV: &str = "MOVO_UPDATES";

/// The argument the program is started with after an update the person asked for.
pub const BY_HAND: &str = "--updated";

const FIRST_LOOK: Duration = Duration::from_secs(60);
const EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// How the looking goes, as it happens.
#[derive(Clone, Debug)]
pub enum Status {
    Checking,
    Latest,
    /// the look failed (no connection, the server refused): why
    Failed(String),
    /// a newer version is there, not downloaded
    Found(Version),
    Downloading(Version),
    /// the download failed: why
    NotDownloaded(String),
    Ready(Ready),
}

/// A newer version as its release describes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    pub version: String,
    /// its notes as packed, Markdown; empty when it has none
    pub notes: String,
}

impl Version {
    fn of(asset: &VelopackAsset) -> Version {
        Version { version: asset.Version.clone(), notes: asset.NotesMarkdown.clone() }
    }
}

/// A downloaded update, ready to apply.
#[derive(Clone, Debug)]
pub struct Ready {
    pub version: Version,
    asset: VelopackAsset,
}

fn manager() -> Option<UpdateManager> {
    let test = std::env::var(SOURCE_ENV).ok().filter(|s| !s.trim().is_empty());
    let um = match test.as_deref() {
        Some(s) if s.starts_with("http://") || s.starts_with("https://") => UpdateManager::new(HttpSource::new(s), None, None),
        Some(s) => UpdateManager::new(FileSource::new(s), None, None),
        None if !RELEASES_REPO.is_empty() => UpdateManager::new(GithubSource::new(RELEASES_REPO, None, false), None, None),
        None => return None,
    };
    // an error here means the copy was not installed by Velopack: nothing to update
    um.ok()
}

/// The looking for updates, turned on and off by the settings; dropped when the program ends.
pub struct Updates {
    on: Arc<AtomicBool>,
    install: Arc<AtomicBool>,
    kick: Sender<Kick>,
    available: bool,
}

/// What ends a wait early.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kick {
    /// the setting turned on: look if still on
    On,
    /// the person asked: look even with the setting off
    Now,
    /// download the version found
    Download,
}

impl Updates {
    /// `on`: look once a day (turned on, at once); `install`: download what is found without asking.
    pub fn set(&self, on: bool, install: bool) {
        self.install.store(install, Ordering::SeqCst);
        if on && !self.on.swap(true, Ordering::SeqCst) {
            let _ = self.kick.send(Kick::On);
        }
        self.on.store(on, Ordering::SeqCst);
    }

    /// Looks at once, also with the setting off; the answer comes as a `Status`.
    pub fn check_now(&self) {
        let _ = self.kick.send(Kick::Now);
    }

    /// Downloads the version found last: `Downloading`, then `Ready` or `NotDownloaded`.
    pub fn download(&self) {
        let _ = self.kick.send(Kick::Download);
    }

    /// Whether this copy can update itself at all.
    pub fn available(&self) -> bool {
        self.available
    }
}

/// Looks for updates in the background while `on` (or when asked with `check_now`) and downloads what it finds when
/// `install` (or when asked with `download`); `report` gets each step, all of it ends at `Status::Ready`.
pub fn start(on: bool, install: bool, report: impl Fn(Status) + Send + 'static) -> Updates {
    let (kick, rx) = std::sync::mpsc::channel();
    let um = manager();
    let u = Updates { on: Arc::new(AtomicBool::new(on)), install: Arc::new(AtomicBool::new(install)), kick, available: um.is_some() };
    let Some(um) = um else { return u };
    let (flag, install) = (u.on.clone(), u.install.clone());
    let soon = if std::env::var(SOURCE_ENV).is_ok() { Duration::ZERO } else { FIRST_LOOK };
    let _ = std::thread::Builder::new().name("updates".into()).spawn(move || {
        // downloaded before and not applied yet: offered at once
        let pending = |um: &UpdateManager| um.get_update_pending_restart().map(|asset| Ready { version: Version::of(&asset), asset });
        if flag.load(Ordering::SeqCst)
            && let Some(r) = pending(&um)
        {
            report(Status::Ready(r));
            return;
        }
        let mut found: Option<UpdateInfo> = None;
        watch(&flag, &rx, soon, EVERY, |download| {
            if !download {
                if let Some(r) = pending(&um) {
                    report(Status::Ready(r));
                    return true;
                }
                found = look(&um, &report);
            }
            match &found {
                Some(info) if download || install.load(Ordering::SeqCst) => get(&um, info, &report),
                Some(info) => {
                    report(Status::Found(Version::of(&info.TargetFullRelease)));
                    false
                }
                None => false,
            }
        });
    });
    u
}

/// Waits `first`, then `every` between looks, looking (`act(false)`) only while `on` or when asked with `Kick::Now`;
/// `Kick::On` ends a wait early, `Kick::Download` downloads (`act(true)`). Ends when `act` says so or the sender is gone.
fn watch(on: &AtomicBool, kick: &Receiver<Kick>, first: Duration, every: Duration, mut act: impl FnMut(bool) -> bool) {
    let mut next = Instant::now() + first;
    loop {
        let asked = match kick.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Err(RecvTimeoutError::Disconnected) => return,
            Ok(Kick::Download) => {
                if act(true) {
                    return;
                }
                continue;
            }
            Ok(Kick::Now) => true,
            Ok(Kick::On) | Err(RecvTimeoutError::Timeout) => false,
        };
        next = Instant::now() + every;
        if (asked || on.load(Ordering::SeqCst)) && act(false) {
            return;
        }
    }
}

fn look(um: &UpdateManager, report: &impl Fn(Status)) -> Option<UpdateInfo> {
    report(Status::Checking);
    match um.check_for_updates() {
        Ok(UpdateCheck::UpdateAvailable(info)) => return Some(*info),
        Ok(_) => report(Status::Latest),
        Err(e) => report(Status::Failed(e.to_string())),
    }
    None
}

/// Whether the download came to its end.
fn get(um: &UpdateManager, info: &UpdateInfo, report: &impl Fn(Status)) -> bool {
    let asset = info.TargetFullRelease.clone();
    let version = Version::of(&asset);
    report(Status::Downloading(version.clone()));
    match um.download_updates(info, None) {
        Ok(()) => {
            report(Status::Ready(Ready { version, asset }));
            true
        }
        Err(e) => {
            report(Status::NotDownloaded(e.to_string()));
            false
        }
    }
}

/// Has the update applied once this process has ended (the caller then quits as usual), and the program started again;
/// `asked`: at the person's word, so it opens its window (`BY_HAND`).
pub fn apply_after_exit(r: &Ready, asked: bool) -> Result<(), String> {
    let um = manager().ok_or_else(|| "no updates here".to_string())?;
    um.wait_exit_then_apply_updates(&r.asset, false, true, if asked { vec![BY_HAND] } else { vec![] }).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, mpsc};

    const MS: Duration = Duration::from_millis(1);

    /// `watch` on its own thread, ending at the first find when `answer`; the number of looks and of downloads so far.
    fn run(on: bool, answer: bool, first: Duration, every: Duration) -> (Arc<AtomicBool>, mpsc::Sender<Kick>, Arc<AtomicUsize>, Arc<AtomicUsize>) {
        let (flag, (kick, rx), looks, gets) = (Arc::new(AtomicBool::new(on)), mpsc::channel(), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (f, l, g) = (flag.clone(), looks.clone(), gets.clone());
        std::thread::spawn(move || {
            watch(&f, &rx, first, every, |download| {
                if download { &g } else { &l }.fetch_add(1, Ordering::SeqCst);
                answer
            })
        });
        (flag, kick, looks, gets)
    }

    fn reaches(n: &AtomicUsize, want: usize) -> bool {
        let t0 = Instant::now();
        while n.load(Ordering::SeqCst) < want && t0.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(5 * MS);
        }
        n.load(Ordering::SeqCst) == want
    }

    #[test]
    fn turned_off_never_looks() {
        let (_flag, _kick, looks, _) = run(false, true, 20 * MS, 20 * MS);
        std::thread::sleep(200 * MS);
        assert_eq!(looks.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn turned_on_looks_at_once_and_stops_when_done() {
        let day = Duration::from_secs(10);
        let (flag, kick, looks, _) = run(false, true, day, day);
        std::thread::sleep(50 * MS);
        flag.store(true, Ordering::SeqCst);
        kick.send(Kick::On).unwrap();
        assert!(reaches(&looks, 1), "looked when turned on, not after the wait");
        std::thread::sleep(50 * MS);
        assert!(kick.send(Kick::Now).is_err(), "the looking stops once a version is ready");
    }

    #[test]
    fn on_looks_soon_then_again_each_period() {
        let (_flag, _kick, looks, _) = run(true, false, 100 * MS, 100 * MS);
        std::thread::sleep(30 * MS);
        assert_eq!(looks.load(Ordering::SeqCst), 0, "not before the first wait");
        std::thread::sleep(500 * MS);
        let n = looks.load(Ordering::SeqCst);
        assert!((2..=6).contains(&n), "{n} looks in 530 ms: after 100 ms, then every 100 ms");
    }

    #[test]
    fn a_download_asked_for_looks_nowhere_and_keeps_the_next_look() {
        let (_flag, kick, looks, gets) = run(true, false, 300 * MS, Duration::from_secs(10));
        std::thread::sleep(100 * MS);
        kick.send(Kick::Download).unwrap();
        assert!(reaches(&gets, 1));
        assert_eq!(looks.load(Ordering::SeqCst), 0);
        assert!(reaches(&looks, 1), "the look still comes at its time");
    }

    #[test]
    fn ends_when_the_program_lets_go() {
        let (flag, (kick, rx)) = (AtomicBool::new(true), mpsc::channel::<Kick>());
        drop(kick);
        let done = std::thread::spawn(move || watch(&flag, &rx, Duration::from_secs(10), Duration::from_secs(10), |_| false));
        std::thread::sleep(200 * MS);
        assert!(done.is_finished(), "no 10 s wait once the sender is gone");
    }

    #[test]
    fn asking_looks_at_once_even_when_turned_off() {
        let day = Duration::from_secs(10);
        let (_flag, kick, looks, _) = run(false, false, day, day);
        kick.send(Kick::Now).unwrap();
        assert!(reaches(&looks, 1), "looked once when asked, the setting off");
        kick.send(Kick::On).unwrap();
        std::thread::sleep(100 * MS);
        assert_eq!(looks.load(Ordering::SeqCst), 1, "a turn-on kick while off does not look");
    }
}
