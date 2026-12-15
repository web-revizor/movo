//! A downloadable model by hand, over the real network: `model <store folder> <get|status|ready|delete> [id]`
//! (id: parakeet-uk by default). `get` goes on from a download cut short; ending the program in the middle is such a cut.
//! `get --cancel-at <MB>` cancels there, as the window's button does.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use catalog::download::{Http, Job, download, free_space};
use catalog::store::Store;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cancel_at = args.iter().position(|a| a == "--cancel-at").and_then(|i| args.get(i + 1)?.parse::<u64>().ok());
    let id = args.get(2).filter(|a| !a.starts_with("--")).map_or("parakeet-uk", String::as_str);
    let (Some(dir), Some(what), Some(m)) = (args.first(), args.get(1), catalog::find(id)) else {
        eprintln!("usage: model <store folder> <get|status|ready|delete> [id] [--cancel-at MB]");
        std::process::exit(2);
    };
    let s = Store::new(dir.as_str());
    match what.as_str() {
        "get" => {
            let (cancel, t) = (AtomicBool::new(false), Instant::now());
            let (mut first, mut shown) = (None, 0);
            let r = download(
                m,
                Job {
                    store: &s,
                    fetch: &Http::default(),
                    cancel: &cancel,
                    free: &free_space,
                    progress: &mut |p| {
                        let mb = p.done / 1_000_000;
                        if first.is_none() {
                            first = Some(mb);
                            println!("from {mb} MB");
                        }
                        if mb >= shown + 100 {
                            shown = mb;
                            println!("{mb} MB, {:.0} s", t.elapsed().as_secs_f64());
                        }
                        if cancel_at.is_some_and(|c| mb >= c) {
                            cancel.store(true, Ordering::Relaxed);
                        }
                    },
                },
            );
            println!("{r:?}, {:.0} s", t.elapsed().as_secs_f64());
        }
        "ready" => println!("{:?}", s.ready(m)),
        "delete" => println!("{:?}", s.delete(m)),
        _ => {}
    }
    println!("{:?}, {} bytes used, {:?} free", s.status(m), s.used_bytes(catalog::all()), free_space(&s.dir));
}
