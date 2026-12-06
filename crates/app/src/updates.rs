//! Updates of a copy installed by Setup.exe or unpacked from its portable zip: looked for soon after the start and
//! once a day, downloaded in the background, then offered in the tray menu; the next start applies a downloaded one
//! anyway. Copies made otherwise (dev builds, the plain portable folder) never look.

use std::time::Duration;

use velopack::sources::{FileSource, GithubSource, HttpSource};
use velopack::{UpdateCheck, UpdateManager, VelopackAsset};

/// Where releases are published (a GitHub repository URL; its releases must be public to be found).
pub const RELEASES_REPO: &str = "https://github.com/web-revizor/movo";
/// For checks: a folder or an http(s) address with releases, used instead of `RELEASES_REPO`, looked at at once.
pub const SOURCE_ENV: &str = "MOVO_UPDATES";

const FIRST_LOOK: Duration = Duration::from_secs(60);
const EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// A downloaded update, ready to apply.
#[derive(Clone, Debug)]
pub struct Ready {
    pub version: String,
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

/// Looks for updates in the background; `found` gets one once it is downloaded (then the looking stops).
pub fn start(found: impl FnOnce(Ready) + Send + 'static) {
    let Some(um) = manager() else { return };
    let soon = if std::env::var(SOURCE_ENV).is_ok() { Duration::ZERO } else { FIRST_LOOK };
    let _ = std::thread::Builder::new().name("updates".into()).spawn(move || {
        // downloaded before and not applied yet
        if let Some(asset) = um.get_update_pending_restart() {
            found(Ready { version: asset.Version.clone(), asset });
            return;
        }
        std::thread::sleep(soon);
        loop {
            if let Some(r) = look(&um) {
                found(r);
                return;
            }
            std::thread::sleep(EVERY);
        }
    });
}

fn look(um: &UpdateManager) -> Option<Ready> {
    let UpdateCheck::UpdateAvailable(info) = um.check_for_updates().ok()? else { return None };
    um.download_updates(&info, None).ok()?;
    let asset = info.TargetFullRelease.clone();
    Some(Ready { version: asset.Version.clone(), asset })
}

/// Has the update applied once this process has ended (the caller then quits as usual), and the program started again.
pub fn apply_after_exit(r: &Ready) -> Result<(), String> {
    let um = manager().ok_or_else(|| "no updates here".to_string())?;
    um.wait_exit_then_apply_updates(&r.asset, false, true, Vec::<String>::new()).map_err(|e| e.to_string())
}
