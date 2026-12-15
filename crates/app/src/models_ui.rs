//! Моделі in the settings window: what each catalog model is, its state on disk, and its download, cancel and delete,
//! run on their own threads. The window gets a fresh list (`settings_window::models`) after every change.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use catalog::download::{self, Error, Progress};
use catalog::store::{DeleteError, Status, Store};
use catalog::{Model, Role, Task};
use settings_window::{ModelInfo, ModelState};
use texts::{tr, trf};

/// The models folder of this copy (`init`).
static STORE: OnceLock<Store> = OnceLock::new();

/// Downloads running now: their cancel flag and how far they are.
struct Running {
    cancel: Arc<AtomicBool>,
    progress: Progress,
}

fn running() -> &'static Mutex<HashMap<String, Running>> {
    static R: OnceLock<Mutex<HashMap<String, Running>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

/// What went wrong with a model's last download or delete, in the user's words.
fn problems() -> &'static Mutex<HashMap<String, String>> {
    static P: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    P.get_or_init(Default::default)
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The models of the settings folder `dir`; once per run.
pub fn init(dir: &Path) {
    let _ = STORE.set(crate::settings::Settings::models_store(dir));
}

fn store() -> Option<&'static Store> {
    STORE.get()
}

/// «640 МБ», «1,2 ГБ» (binary units, as Windows shows file sizes).
pub fn size_label(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let mb = bytes as f64 / MB;
    if mb >= 1000.0 {
        trf("{} ГБ", &[&decimal(mb / 1024.0)])
    } else {
        trf("{} МБ", &[&(mb.round().max(1.0) as u64)])
    }
}

/// One decimal, the comma in Ukrainian: «1,2», «1.2».
fn decimal(x: f64) -> String {
    let s = format!("{:.1}", x);
    let s = s.strip_suffix(".0").map(str::to_string).unwrap_or(s);
    if texts::current() == texts::Lang::Uk { s.replace('.', ",") } else { s }
}

fn about(m: &Model) -> String {
    if m.does(Task::Dictation) && m.does(Task::Records) {
        tr("Диктування й записи розмов").into()
    } else if m.does(Task::Records) {
        tr("Текст записів розмов").into()
    } else {
        tr("Диктування").into()
    }
}

fn credits(m: &Model) -> Vec<String> {
    let mut out: Vec<String> = m
        .credits
        .iter()
        .map(|c| {
            let role = match c.role {
                Role::Author => tr("Автор"),
                Role::Base => tr("Базова модель"),
                Role::Language if m.languages == ["uk"] => tr("Українська версія"),
                Role::Language => tr("Мовна версія"),
                Role::Build => tr("Стиснена збірка"),
            };
            format!("{role}: {}", c.name)
        })
        .collect();
    if m.modified {
        out.push(tr("Модель змінено: її стиснено, щоб вона працювала на звичайному комп'ютері.").into());
    }
    if m.third_party_build {
        out.push(tr("Збірку зробив не автор моделі.").into());
    }
    out
}

/// A failed download in the user's words.
fn download_problem(e: &Error) -> Option<String> {
    Some(match e {
        Error::Cancelled | Error::Busy => return None,
        Error::Network(_) => tr("Завантаження перервалося. Перевірте з'єднання з інтернетом і спробуйте ще раз.").into(),
        Error::NoSpace { need } => trf("Бракує місця на диску. Звільніть ще {} і спробуйте знову.", &[&size_label(*need)]),
        Error::Corrupt(_) => tr("Файл моделі прийшов пошкодженим, його видалено. Спробуйте завантажити ще раз.").into(),
        Error::Io(_) => tr("Не вдалося записати модель на диск.").into(),
    })
}

/// What Моделі shows now, and the room all models take.
pub fn list() -> (Vec<ModelInfo>, String) {
    let models = catalog::all();
    let run = lock(running());
    let problems = lock(problems());
    let rows = models
        .iter()
        .map(|m| {
            let status = store().map_or(if m.built_in { Status::BuiltIn } else { Status::Missing { have: 0 } }, |s| s.status(m));
            let share = |done: u64| if m.disk_bytes == 0 { 0.0 } else { (done as f64 * 100.0 / m.disk_bytes as f64) as f32 };
            let (state, percent) = match (run.get(&m.id), status) {
                (Some(r), _) => (ModelState::Downloading, share(r.progress.done)),
                (None, Status::BuiltIn) => (ModelState::BuiltIn, 100.0),
                (None, Status::Missing { have }) => (ModelState::Missing, share(have)),
                (None, Status::Ready) => (ModelState::Ready, 100.0),
                (None, Status::Broken) => (ModelState::Broken, 0.0),
            };
            ModelInfo {
                id: m.id.clone(),
                name: m.name.clone(),
                about: about(m),
                languages: crate::settings_form::langs_label(&m.languages),
                size: size_label(m.disk_bytes),
                memory: if let Some(long) = m.memory_long_mb {
                    trf("{}–{} ГБ", &[&decimal(m.memory_mb as f64 / 1000.0), &decimal(long as f64 / 1000.0)])
                } else if let Some(records) = m.memory_records_mb {
                    trf("{} МБ, для записів від {} МБ", &[&m.memory_mb, &records])
                } else if m.memory_mb >= 1000 {
                    trf("до {} ГБ", &[&decimal(m.memory_mb as f64 / 1000.0)])
                } else {
                    trf("до {} МБ", &[&m.memory_mb])
                },
                license: m.license.name.clone(),
                license_url: m.license.url.clone(),
                credits: credits(m),
                state,
                percent,
                problem: problems.get(&m.id).cloned().unwrap_or_default(),
                in_use: catalog::store::in_use(&m.id),
                records: m.does(Task::Records),
            }
        })
        .collect();
    let built_in: u64 = models.iter().filter(|m| m.built_in).map(|m| m.disk_bytes).sum();
    let total = built_in + store().map_or(0, |s| s.used_bytes(models));
    (rows, size_label(total))
}

/// The window's list made again (from any thread).
pub fn refresh() {
    let (rows, total) = list();
    pill::on_ui(move || settings_window::models(&rows, &total));
}

/// Starts downloading model `id` (nothing when it is downloading already).
pub fn start(id: &str) {
    let (Some(store), Some(m)) = (store(), catalog::find(id).filter(|m| !m.built_in)) else { return };
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut run = lock(running());
        if run.contains_key(id) {
            return;
        }
        run.insert(id.to_string(), Running { cancel: cancel.clone(), progress: Progress { done: 0, total: m.disk_bytes } });
    }
    lock(problems()).remove(id);
    refresh();
    let id = id.to_string();
    let again = id.clone();
    let spawned = std::thread::Builder::new().name("model-download".into()).spawn(move || {
        let mut shown = Instant::now();
        let r = download::download(
            m,
            download::Job {
                store,
                fetch: &download::Http::default(),
                cancel: &cancel,
                free: &download::free_space,
                progress: &mut |p| {
                    if let Some(r) = lock(running()).get_mut(&m.id) {
                        r.progress = p;
                    }
                    // a few times a second is enough for the bar
                    if shown.elapsed() >= Duration::from_millis(250) {
                        shown = Instant::now();
                        refresh();
                    }
                },
            },
        );
        lock(running()).remove(&id);
        if let Err(e) = &r
            && let Some(p) = download_problem(e)
        {
            lock(problems()).insert(id.clone(), p);
        }
        refresh();
    });
    if spawned.is_err() {
        lock(running()).remove(&again);
        refresh();
    }
}

/// Cancels model `id`'s download: what came is deleted.
pub fn cancel(id: &str) {
    if let Some(r) = lock(running()).get(id) {
        r.cancel.store(true, Ordering::Relaxed);
    }
}

/// Deletes model `id`'s files (not while a record is processed with it or it downloads).
pub fn delete(id: &str) {
    let (Some(store), Some(m)) = (store(), catalog::find(id)) else { return };
    let problem = match store.delete(m) {
        Ok(()) | Err(DeleteError::BuiltIn) => None,
        Err(DeleteError::InUse) => Some(tr("Цією моделлю зараз обробляється запис. Видаліть її, коли обробка завершиться.").to_string()),
        Err(DeleteError::Downloading) => Some(tr("Спершу скасуйте завантаження.").to_string()),
        Err(DeleteError::Io(_)) => Some(tr("Не вдалося видалити всі файли моделі. Спробуйте ще раз.").to_string()),
    };
    match problem {
        Some(p) => lock(problems()).insert(id.to_string(), p),
        None => lock(problems()).remove(id),
    };
    refresh();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_as_windows_shows_them() {
        assert_eq!(size_label(671_130_513), "640 МБ");
        assert_eq!(size_label(38_257_705), "36 МБ");
        assert_eq!(size_label(1_288_490_189), "1,2 ГБ");
        assert_eq!(size_label(2 * 1024 * 1024 * 1024), "2 ГБ");
    }

    #[test]
    fn the_catalog_shows_with_its_credits() {
        let (rows, total) = list();
        let p = rows.iter().find(|r| r.id == "parakeet-uk").unwrap();
        assert!(p.records && !p.languages.is_empty());
        assert_eq!(p.memory, "1–2 ГБ", "a long recording takes more than a short one");
        assert!(p.credits.iter().any(|c| c.contains("NVIDIA")) && p.credits.iter().any(|c| c.contains("byte24")));
        assert!(p.credits.iter().any(|c| c.contains("ihnatov-yuri")));
        let t = rows.iter().find(|r| r.id == "tinyasr").unwrap();
        assert_eq!((t.state, t.memory.as_str()), (ModelState::BuiltIn, "100 МБ, для записів від 400 МБ"));
        assert!(!total.is_empty());
    }
}
