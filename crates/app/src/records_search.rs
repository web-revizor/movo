//! The search over all records, off the window's thread: each record's text is read once and kept until one of its
//! files changes, and only the newest search is answered.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::SystemTime;

use records::{Record, Searchable};

struct Ask {
    id: u64,
    root: PathBuf,
    query: String,
}

pub struct Search {
    tx: Sender<Ask>,
    /// the newest search asked for; an answer to an older one is dropped
    newest: Arc<AtomicU64>,
}

impl Search {
    /// `found(id, keys)`: the records the search `id` found, by `records_ui::key`, in the order of `records::list`.
    pub fn start(found: impl Fn(u64, Vec<String>) + Send + 'static) -> Search {
        let (tx, rx) = channel::<Ask>();
        let newest = Arc::new(AtomicU64::new(0));
        let now = newest.clone();
        let _ = std::thread::Builder::new().name("records-search".into()).spawn(move || {
            let mut kept = Kept::default();
            while let Ok(mut ask) = rx.recv() {
                // typed on meanwhile: only the last one matters
                while let Ok(a) = rx.try_recv() {
                    ask = a;
                }
                let stale = || now.load(Ordering::Acquire) != ask.id;
                if stale() {
                    continue;
                }
                if let Some(keys) = kept.look(&ask.root, &records::fold(ask.query.trim()), &stale) {
                    found(ask.id, keys);
                }
            }
        });
        Search { tx, newest }
    }

    /// Looks for `query` in the records under `root`; what an earlier search would answer is dropped.
    pub fn ask(&self, root: &Path, query: &str) {
        let id = self.newest.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = self.tx.send(Ask { id, root: root.to_path_buf(), query: query.to_string() });
    }

    /// No search now: an answer still on its way is dropped.
    pub fn forget(&self) {
        self.newest.fetch_add(1, Ordering::AcqRel);
    }

    /// Whether `id` is the search asked for last.
    pub fn newest(&self, id: u64) -> bool {
        self.newest.load(Ordering::Acquire) == id
    }
}

/// When a record's files were last written: its meta (names), its text and its draft.
type Stamp = [Option<SystemTime>; 3];

fn stamp(dir: &Path) -> Stamp {
    ["meta.json", "record.md", "draft.md"].map(|f| std::fs::metadata(dir.join(f)).and_then(|m| m.modified()).ok())
}

/// What was read of each record, by its folder.
#[derive(Default)]
struct Kept(HashMap<PathBuf, (Stamp, Searchable)>);

impl Kept {
    /// The keys of the records that have `query` (folded, not empty); None once `stale` says a newer search came.
    fn look(&mut self, root: &Path, query: &str, stale: &dyn Fn() -> bool) -> Option<Vec<String>> {
        let list = records::list(root);
        // records deleted since are let go
        self.0.retain(|dir, _| list.iter().any(|r| r.dir == *dir));
        let mut out = vec![];
        for r in &list {
            if stale() {
                return None;
            }
            if self.searchable(r).has(query) {
                out.push(crate::records_ui::key(r));
            }
        }
        Some(out)
    }

    fn searchable(&mut self, r: &Record) -> &Searchable {
        let now = stamp(&r.dir);
        let e = self.0.entry(r.dir.clone()).or_insert_with(|| (now, Searchable::of(r)));
        if e.0 != now {
            *e = (now, Searchable::of(r));
        }
        &e.1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("movo-search-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn record(root: &Path, at: u64, app: &str, text: &str) -> Record {
        let mut r = records::create(root, SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(at)).unwrap();
        r.update_meta(|m| {
            m.app = Some(app.into());
            m.state = records::State::Done;
        })
        .unwrap();
        std::fs::write(r.dir.join("record.md"), format!("# {app}\n\n`00:00:01` **Я:** {text}\n")).unwrap();
        r
    }

    #[test]
    fn finds_by_name_and_text_and_reads_a_record_again_once_it_changed() {
        let root = root("look");
        let a = record(&root, 1_800_000_000, "Zoom", "Звіт лежить у C:\\Звіти\\«нове»");
        let b = record(&root, 1_800_000_600, "Telegram", "Побачимось у п’ятницю, \"добре\"");
        let mut kept = Kept::default();
        let never = || false;
        let look = |kept: &mut Kept, q: &str| kept.look(&root, &records::fold(q), &never).unwrap();
        assert_eq!(look(&mut kept, "П'ЯТНИЦ"), vec![crate::records_ui::key(&b)]);
        assert_eq!(look(&mut kept, "zoom"), vec![crate::records_ui::key(&a)]);
        assert_eq!(look(&mut kept, "c:\\звіти\\«"), vec![crate::records_ui::key(&a)]);
        assert_eq!(look(&mut kept, "у"), vec![crate::records_ui::key(&b), crate::records_ui::key(&a)]);
        // a name given later is found: the meta was written again
        let mut a2 = a.clone();
        std::thread::sleep(std::time::Duration::from_millis(20));
        records::retitle(&mut a2, "План «Q1»").unwrap();
        assert_eq!(look(&mut kept, "«q1»"), vec![crate::records_ui::key(&a)]);
        records::delete(&root, &a2).unwrap();
        assert!(look(&mut kept, "«q1»").is_empty());
        assert_eq!(kept.0.len(), 1);
        // a newer search came: nothing is answered
        assert_eq!(kept.look(&root, "у", &|| true), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn only_the_newest_search_is_answered() {
        let root = root("newest");
        record(&root, 1_800_000_000, "Zoom", "текст");
        let (tx, rx) = channel();
        let s = Search::start(move |id, keys| {
            let _ = tx.send((id, keys));
        });
        s.ask(&root, "текст");
        let (id, keys) = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert!(s.newest(id));
        assert_eq!(keys.len(), 1);
        s.forget();
        assert!(!s.newest(id));
        let _ = std::fs::remove_dir_all(&root);
    }
}
