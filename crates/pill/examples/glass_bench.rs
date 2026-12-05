//! Times making the glass picture of a 480 × 137 rectangle at the screen's centre (nothing is saved).
//!
//! cargo run --release -p pill --example glass_bench
use std::time::Instant;

use windows::Win32::Foundation::RECT;

fn p95(mut v: Vec<f64>) -> (f64, f64) {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    (v[v.len() / 2], v[(v.len() - 1) * 95 / 100])
}

/// CPU seconds this thread has used.
fn cpu() -> f64 {
    use windows::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};
    let (mut c, mut e, mut k, mut u) = Default::default();
    // SAFETY: query on this thread.
    let _ = unsafe { GetThreadTimes(GetCurrentThread(), &mut c, &mut e, &mut k, &mut u) };
    let s = |f: windows::Win32::Foundation::FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e7;
    s(k) + s(u)
}

fn main() {
    let r = RECT { left: 720, top: 470, right: 1200, bottom: 607 };
    for (name, f) in [("glass picture", pill::glass::grab as fn(RECT, u32, f32) -> Option<pill::glass::Picture>)] {
        let mut t = vec![];
        let cpu0 = cpu();
        let w0 = Instant::now();
        for _ in 0..100 {
            let t0 = Instant::now();
            assert!(f(r, 0x1e1e22, 0.42).is_some());
            t.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        let (med, p) = p95(t);
        let busy = (cpu() - cpu0) / w0.elapsed().as_secs_f64() * 100.0;
        println!("{name}: median {med:.2} ms, p95 {p:.2} ms, CPU {busy:.1} % of one core while grabbing back to back");
    }
}
