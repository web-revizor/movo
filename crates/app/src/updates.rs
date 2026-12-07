//! Updates of a copy installed by Setup.exe or unpacked from its portable zip: looked for soon after the start and
//! once a day (or at once when asked), downloaded in the background, then offered; the next start applies a downloaded
//! one anyway. Copies made otherwise (dev builds, the plain portable folder) never look.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use velopack::sources::{FileSource, GithubSource, HttpSource};
use velopack::{UpdateCheck, UpdateManager, VelopackAsset};

/// Where releases are published (a GitHub repository URL; its releases must be public to be found).
pub const RELEASES_REPO: &str = "https://github.com/web-revizor/movo";
/// For checks: a folder or an http(s) address with releases, used instead of `RELEASES_REPO`, looked at at once.
pub const SOURCE_ENV: &str = "MOVO_UPDATES";

const FIRST_LOOK: Duration = Duration::from_secs(60);
const EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// How the looking goes, as it happens.
#[derive(Clone, Debug)]
pub enum Status {
    Checking,
    /// a newer version found, its download running
    Downloading(String),
    Latest,
    /// the look or the download failed (no connection, the server refused): why
    Failed(String),
    Ready(Ready),
}

/// A downloaded update, ready to apply.
#[derive(Clone, Debug)]
pub struct Ready {
    pub version: String,
    asset: VelopackAsset,
}

impl Ready {
    /// What the release says it changed (its notes as packed, Markdown; empty when it has none).
    pub fn notes(&self) -> &str {
        &self.asset.NotesMarkdown
    }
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

/// The looking for updates, turned on and off by the setting; dropped when the program ends.
pub struct Updates {
    on: Arc<AtomicBool>,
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
}

impl Updates {
    /// Turned on, it looks at once (not after the day's wait).
    pub fn set(&self, on: bool) {
        if on && !self.on.swap(true, Ordering::SeqCst) {
            let _ = self.kick.send(Kick::On);
        }
        self.on.store(on, Ordering::SeqCst);
    }

    /// Looks at once, also with the setting off; the answer comes as a `Status`.
    pub fn check_now(&self) {
        let _ = self.kick.send(Kick::Now);
    }

    /// Whether this copy can update itself at all.
    pub fn available(&self) -> bool {
        self.available
    }
}

/// Looks for updates in the background while `on` (or when asked with `check_now`); `report` gets each step, the
/// looking stops at `Status::Ready`.
pub fn start(on: bool, report: impl Fn(Status) + Send + 'static) -> Updates {
    let (kick, rx) = std::sync::mpsc::channel();
    let Some(um) = manager() else { return Updates { on: Arc::new(AtomicBool::new(on)), kick, available: false } };
    let u = Updates { on: Arc::new(AtomicBool::new(on)), kick, available: true };
    let flag = u.on.clone();
    let soon = if std::env::var(SOURCE_ENV).is_ok() { Duration::ZERO } else { FIRST_LOOK };
    let _ = std::thread::Builder::new().name("updates".into()).spawn(move || {
        // downloaded before and not applied yet: offered at once
        let pending = |um: &UpdateManager| um.get_update_pending_restart().map(|asset| Ready { version: asset.Version.clone(), asset });
        if flag.load(Ordering::SeqCst)
            && let Some(r) = pending(&um)
        {
            report(Status::Ready(r));
            return;
        }
        watch(&flag, &rx, soon, EVERY, || pending(&um).or_else(|| look(&um, &report)), |r| report(Status::Ready(r)));
    });
    u
}

/// Waits `first`, then `every` between looks, looking only while `on` or when asked with `Kick::Now`; `Kick::On` ends
/// a wait early, the sender gone ends the watch.
fn watch<R>(on: &AtomicBool, kick: &Receiver<Kick>, first: Duration, every: Duration, mut look: impl FnMut() -> Option<R>, found: impl FnOnce(R)) {
    let mut wait = first;
    loop {
        let asked = match kick.recv_timeout(wait) {
            Err(RecvTimeoutError::Disconnected) => return,
            Ok(Kick::Now) => true,
            Ok(Kick::On) | Err(RecvTimeoutError::Timeout) => false,
        };
        wait = every;
        if (asked || on.load(Ordering::SeqCst))
            && let Some(r) = look()
        {
            found(r);
            return;
        }
    }
}

fn look(um: &UpdateManager, report: &impl Fn(Status)) -> Option<Ready> {
    report(Status::Checking);
    let info = match um.check_for_updates() {
        Ok(UpdateCheck::UpdateAvailable(info)) => info,
        Ok(_) => {
            report(Status::Latest);
            return None;
        }
        Err(e) => {
            report(Status::Failed(e.to_string()));
            return None;
        }
    };
    let asset = info.TargetFullRelease.clone();
    report(Status::Downloading(asset.Version.clone()));
    if let Err(e) = um.download_updates(&info, None) {
        report(Status::Failed(e.to_string()));
        return None;
    }
    Some(Ready { version: asset.Version.clone(), asset })
}

/// Has the update applied once this process has ended (the caller then quits as usual), and the program started again.
pub fn apply_after_exit(r: &Ready) -> Result<(), String> {
    let um = manager().ok_or_else(|| "no updates here".to_string())?;
    um.wait_exit_then_apply_updates(&r.asset, false, true, Vec::<String>::new()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, mpsc};

    const MS: Duration = Duration::from_millis(1);

    /// `watch` on its own thread; the number of looks so far and what `found` got.
    fn run(on: bool, answer: Option<u32>, first: Duration, every: Duration) -> (Arc<AtomicBool>, mpsc::Sender<Kick>, Arc<AtomicUsize>, mpsc::Receiver<u32>) {
        let (flag, (kick, rx), looks, (tx, got)) = (Arc::new(AtomicBool::new(on)), mpsc::channel(), Arc::new(AtomicUsize::new(0)), mpsc::channel());
        let (f, l) = (flag.clone(), looks.clone());
        std::thread::spawn(move || {
            watch(&f, &rx, first, every, || {
                l.fetch_add(1, Ordering::SeqCst);
                answer
            }, |r| {
                let _ = tx.send(r);
            })
        });
        (flag, kick, looks, got)
    }

    #[test]
    fn turned_off_never_looks() {
        let (_flag, _kick, looks, got) = run(false, Some(7), 20 * MS, 20 * MS);
        std::thread::sleep(200 * MS);
        assert_eq!(looks.load(Ordering::SeqCst), 0);
        assert!(got.try_recv().is_err());
    }

    #[test]
    fn turned_on_looks_at_once_and_stops_at_a_find() {
        let day = Duration::from_secs(10);
        let (flag, kick, looks, got) = run(false, Some(7), day, day);
        std::thread::sleep(50 * MS);
        flag.store(true, Ordering::SeqCst);
        kick.send(Kick::On).unwrap();
        assert_eq!(got.recv_timeout(Duration::from_secs(2)), Ok(7), "looked when turned on, not after the wait");
        std::thread::sleep(150 * MS);
        assert_eq!(looks.load(Ordering::SeqCst), 1, "the looking stops once one is found");
    }

    #[test]
    fn on_looks_soon_then_again_each_period() {
        let (_flag, _kick, looks, _got) = run(true, None, 100 * MS, 100 * MS);
        std::thread::sleep(30 * MS);
        assert_eq!(looks.load(Ordering::SeqCst), 0, "not before the first wait");
        std::thread::sleep(500 * MS);
        let n = looks.load(Ordering::SeqCst);
        assert!((2..=6).contains(&n), "{n} looks in 530 ms: after 100 ms, then every 100 ms");
    }

    #[test]
    fn ends_when_the_program_lets_go() {
        let (flag, (kick, rx)) = (AtomicBool::new(true), mpsc::channel::<Kick>());
        drop(kick);
        let done = std::thread::spawn(move || watch(&flag, &rx, Duration::from_secs(10), Duration::from_secs(10), || None::<u32>, |_| {}));
        std::thread::sleep(200 * MS);
        assert!(done.is_finished(), "no 10 s wait once the sender is gone");
    }

    #[test]
    fn asking_looks_at_once_even_when_turned_off() {
        let day = Duration::from_secs(10);
        let (_flag, kick, looks, got) = run(false, None, day, day);
        kick.send(Kick::Now).unwrap();
        let t0 = std::time::Instant::now();
        while looks.load(Ordering::SeqCst) == 0 && t0.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(5 * MS);
        }
        assert_eq!(looks.load(Ordering::SeqCst), 1, "looked once when asked, the setting off");
        kick.send(Kick::On).unwrap();
        std::thread::sleep(100 * MS);
        assert_eq!(looks.load(Ordering::SeqCst), 1, "a turn-on kick while off does not look");
        assert!(got.try_recv().is_err());
    }
}
