//! Check commands for conversation records (no window, nothing pasted):
//! - `movo --record <dir>`: the clean pass on a folder holding `me.wav` / `them.wav` (meta.json made when missing).
//! - `movo --record-feed <dir> --me a.wav --them b.wav [--realtime] [--no-pass]`: a recording fed from two WAV files
//!   in 20 ms blocks (as fast as it takes, the clock counting the audio fed; `--realtime`: at speaking pace), then the
//!   pass.
//! - `movo --record-live <dir> --seconds N [--no-pass]`: the microphone of the settings and the PC's sound for N s.
//!
//! Common options: `[--speakers on|off] [--keep-audio] [--model f.tzf] [--seg f.onnx] [--emb f.onnx]
//! [--threshold 0.6] [--lang uk] [--beam 4] [--threads 4]`; defaults from the settings file. `<dir>` is the record
//! folder itself (made when missing).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::records_pass::{LiveDraft, Paths};
use crate::settings::Settings;

#[derive(PartialEq)]
enum Mode {
    Pass,
    Feed,
    Live,
}

struct Args {
    mode: Mode,
    dir: PathBuf,
    me: PathBuf,
    them: PathBuf,
    realtime: bool,
    seconds: f64,
    pass: bool,
    paths: Paths,
    s: Settings,
}

fn parse(args: &[String], s: &Settings, dir: &Path) -> Result<Args, String> {
    let exe_dir = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)).unwrap_or_default();
    let mut a = Args {
        mode: Mode::Pass,
        dir: PathBuf::new(),
        me: PathBuf::new(),
        them: PathBuf::new(),
        realtime: false,
        seconds: 0.0,
        pass: true,
        paths: Paths::beside(&s.model_path(dir, &exe_dir)),
        s: s.clone(),
    };
    let (mut seg, mut emb) = (None, None);
    let mut it = args.iter();
    while let Some(x) = it.next() {
        let mut val = |name: &str| it.next().cloned().ok_or(format!("{name} needs a value"));
        match x.as_str() {
            "--record" => a.dir = PathBuf::from(val("--record")?),
            "--record-feed" => (a.mode, a.dir) = (Mode::Feed, PathBuf::from(val("--record-feed")?)),
            "--record-live" => (a.mode, a.dir) = (Mode::Live, PathBuf::from(val("--record-live")?)),
            "--me" => a.me = PathBuf::from(val("--me")?),
            "--them" => a.them = PathBuf::from(val("--them")?),
            "--realtime" => a.realtime = true,
            "--seconds" => a.seconds = val("--seconds")?.parse().map_err(|e| format!("--seconds: {e}"))?,
            "--no-pass" => a.pass = false,
            "--speakers" => {
                a.s.records_speakers = match val("--speakers")?.as_str() {
                    "on" => true,
                    "off" => false,
                    o => return Err(format!("--speakers must be on or off, not {o}")),
                }
            }
            "--keep-audio" => a.s.records_keep_audio = true,
            "--model" => a.paths = Paths::beside(Path::new(&val("--model")?)),
            "--seg" => seg = Some(PathBuf::from(val("--seg")?)),
            "--emb" => emb = Some(PathBuf::from(val("--emb")?)),
            "--threshold" => a.paths.threshold = val("--threshold")?.parse().map_err(|e| format!("--threshold: {e}"))?,
            "--lang" => a.s.lang = val("--lang")?,
            "--beam" => a.s.beam = val("--beam")?.parse().map_err(|e| format!("--beam: {e}"))?,
            "--threads" => a.s.threads = val("--threads")?.parse().map_err(|e| format!("--threads: {e}"))?,
            o => return Err(format!("unknown option {o}")),
        }
    }
    a.paths.seg = seg.unwrap_or(a.paths.seg);
    a.paths.emb = emb.unwrap_or(a.paths.emb);
    let bad = a.dir.as_os_str().is_empty()
        || (a.mode == Mode::Feed && (a.me.as_os_str().is_empty() || a.them.as_os_str().is_empty()))
        || (a.mode == Mode::Live && a.seconds <= 0.0);
    if bad {
        return Err("usage: movo --record <dir> | --record-feed <dir> --me a.wav --them b.wav [--realtime] [--no-pass] | --record-live <dir> --seconds N [--no-pass]; options [--speakers on|off] [--keep-audio] [--model f.tzf] [--seg f.onnx] [--emb f.onnx] [--threshold 0.6] [--lang uk] [--beam 4] [--threads 4]".into());
    }
    Ok(a)
}

/// The record in `dir` (folder and meta.json made when missing).
fn open(dir: &Path) -> Result<records::Record, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    records::open(dir, std::time::SystemTime::now())
}

fn drafts(a: &Args, wall_clock: bool) -> Result<(LiveDraft, LiveDraft), String> {
    let half = (a.s.threads / 2).max(1);
    Ok((LiveDraft::start(&a.s, &a.paths.model, half, wall_clock)?, LiveDraft::start(&a.s, &a.paths.model, half, wall_clock)?))
}

/// Feeds two WAV files into a recording; returns the recorded seconds.
fn feed(a: &Args, rec: records::Record) -> Result<records::Record, String> {
    let read = |p: &Path| engine::wav::read(&p.to_string_lossy());
    let ((me, me_rate), (them, them_rate)) = (read(&a.me)?, read(&a.them)?);
    let (me_tx, me_rx) = std::sync::mpsc::channel();
    let (them_tx, them_rx) = std::sync::mpsc::channel();
    let fed = Arc::new(AtomicU64::new(0)); // milliseconds of audio fed
    let t0 = Instant::now();
    let clock: records::Clock = if a.realtime {
        Arc::new(move || t0.elapsed().as_secs_f64())
    } else {
        let f = fed.clone();
        Arc::new(move || f.load(Ordering::SeqCst) as f64 / 1000.0)
    };
    let (d1, d2) = drafts(a, a.realtime)?;
    let r = records::Recorder::start(
        rec,
        records::Stream { rate: me_rate, rx: me_rx, draft: Box::new(d1) },
        records::Stream { rate: them_rate, rx: them_rx, draft: Box::new(d2) },
        clock,
    )?;
    let blocks = me.len().max(them.len()).div_ceil(me_rate as usize / 50);
    for i in 0..blocks {
        let cut = |x: &[f32], rate: u32| {
            let n = rate as usize / 50;
            x.get(i * n..((i + 1) * n).min(x.len())).map(<[f32]>::to_vec).unwrap_or_default()
        };
        let (m, t) = (cut(&me, me_rate), cut(&them, them_rate));
        if !m.is_empty() {
            let _ = me_tx.send(audio::Msg::Audio(m));
        }
        if !t.is_empty() {
            let _ = them_tx.send(audio::Msg::Audio(t));
        }
        fed.store((i as u64 + 1) * 20, Ordering::SeqCst);
        if a.realtime {
            let due = Duration::from_millis((i as u64 + 1) * 20);
            if let Some(w) = due.checked_sub(t0.elapsed()) {
                std::thread::sleep(w);
            }
        }
    }
    drop((me_tx, them_tx));
    r.stop()
}

/// Records the microphone and the PC's sound for `a.seconds`.
fn live(a: &Args, rec: records::Record) -> Result<records::Record, String> {
    let (mic_feed, out_feed) = (Arc::new(audio::Feed::default()), Arc::new(audio::Feed::default()));
    let (_mic, _) = audio::device::open(a.s.input_device.as_deref(), mic_feed.clone())?;
    let (_out, _) = audio::device::open_loopback(out_feed.clone())?;
    let (d1, d2) = drafts(a, true)?;
    mic_feed.clear_preroll();
    let (me_rate, me_rx) = mic_feed.begin();
    let (them_rate, them_rx) = out_feed.begin();
    let t0 = Instant::now();
    let r = records::Recorder::start(
        rec,
        records::Stream { rate: me_rate, rx: me_rx, draft: Box::new(d1) },
        records::Stream { rate: them_rate, rx: them_rx, draft: Box::new(d2) },
        Arc::new(move || t0.elapsed().as_secs_f64()),
    )?;
    std::thread::sleep(Duration::from_secs_f64(a.seconds));
    mic_feed.end();
    out_feed.end();
    r.stop()
}

pub fn run(args: &[String], s: &Settings, dir: &Path) -> Result<(), String> {
    let a = parse(args, s, dir)?;
    let mut rec = open(&a.dir)?;
    if a.mode != Mode::Pass {
        let t = Instant::now();
        rec = if a.mode == Mode::Feed { feed(&a, rec)? } else { live(&a, rec)? };
        println!("recorded {:.1} s in {:.2} s", rec.meta.duration_s, t.elapsed().as_secs_f64());
    }
    if a.pass {
        let t = Instant::now();
        crate::records_pass::run(&mut rec, &a.s, &a.paths)?;
        println!("pass: {:.2} s for {:.1} s audio", t.elapsed().as_secs_f64(), rec.meta.duration_s);
    }
    println!("{}", a.dir.display());
    Ok(())
}
