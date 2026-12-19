//! Check commands for conversation records (no window, nothing pasted):
//! - `movo --record <dir>`: the clean pass on a folder holding `me.wav` / `them.wav` (meta.json made when missing).
//! - `movo --record-feed <dir> --me a.wav --them b.wav [--realtime] [--no-pass]`: a recording fed from two WAV files
//!   in 20 ms blocks (as fast as it takes, the clock counting the audio fed; `--realtime`: at speaking pace), then the
//!   pass.
//! - `movo --record-live <dir> --seconds N [--app <exe>] [--no-pass]`: the microphone of the settings and the PC's
//!   sound (with `--app`: that running program's sound only, as a call recording does) for N s.
//! - `movo --record-import <file> [--into <root>]`: a record made from an audio or video file as Імпортувати does
//!   (under `<root>`, else the records folder), then its pass; prints the new folder.
//!
//! The pass prints how far it is and the time left, as the window shows them.
//!
//! Common options: `[--voices N] [--speakers on|off] [--drop-echo on|off] [--keep-audio] [--model f.tzf] [--records-model id]
//! [--seg f.onnx] [--emb f.onnx] [--threshold 0.75] [--lang uk] [--beam 4] [--threads 4]`; defaults from the settings
//! file (`--lang` sets the pass's languages too). `<dir>` is the record folder itself (made when missing).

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
    Import,
}

struct Args {
    mode: Mode,
    dir: PathBuf,
    me: PathBuf,
    them: PathBuf,
    realtime: bool,
    seconds: f64,
    app: Option<PathBuf>,
    pass: bool,
    /// the voices the pass splits the other side into; None: as the record says
    voices: Option<u32>,
    file: PathBuf,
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
        app: None,
        pass: true,
        voices: None,
        file: PathBuf::new(),
        paths: Paths { store: Some(Settings::models_store(dir)), ..Paths::beside(&s.model_path(dir, &exe_dir)) },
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
            "--record-import" => (a.mode, a.file) = (Mode::Import, PathBuf::from(val("--record-import")?)),
            "--into" => a.dir = PathBuf::from(val("--into")?),
            "--voices" => a.voices = Some(val("--voices")?.parse().map_err(|e| format!("--voices: {e}"))?),
            "--me" => a.me = PathBuf::from(val("--me")?),
            "--them" => a.them = PathBuf::from(val("--them")?),
            "--realtime" => a.realtime = true,
            "--app" => a.app = Some(PathBuf::from(val("--app")?)),
            "--seconds" => a.seconds = val("--seconds")?.parse().map_err(|e| format!("--seconds: {e}"))?,
            "--no-pass" => a.pass = false,
            "--speakers" => {
                a.s.records_speakers = match val("--speakers")?.as_str() {
                    "on" => true,
                    "off" => false,
                    o => return Err(format!("--speakers must be on or off, not {o}")),
                }
            }
            "--drop-echo" => {
                a.s.records_drop_echo = match val("--drop-echo")?.as_str() {
                    "on" => true,
                    "off" => false,
                    o => return Err(format!("--drop-echo must be on or off, not {o}")),
                }
            }
            "--keep-audio" => a.s.records_keep_audio = true,
            "--model" => a.paths = Paths { store: a.paths.store.take(), ..Paths::beside(Path::new(&val("--model")?)) },
            "--records-model" => a.s.records_model = val("--records-model")?,
            "--seg" => seg = Some(PathBuf::from(val("--seg")?)),
            "--emb" => emb = Some(PathBuf::from(val("--emb")?)),
            "--threshold" => a.paths.threshold = val("--threshold")?.parse().map_err(|e| format!("--threshold: {e}"))?,
            "--lang" => {
                a.s.lang = val("--lang")?;
                a.s.records_lang = a.s.lang.clone();
            }
            "--beam" => a.s.beam = val("--beam")?.parse().map_err(|e| format!("--beam: {e}"))?,
            "--threads" => a.s.threads = val("--threads")?.parse().map_err(|e| format!("--threads: {e}"))?,
            o => return Err(format!("unknown option {o}")),
        }
    }
    a.paths.seg = seg.unwrap_or(a.paths.seg);
    a.paths.emb = emb.unwrap_or(a.paths.emb);
    if a.mode == Mode::Import && a.dir.as_os_str().is_empty() {
        a.dir = records::root();
    }
    let bad = a.dir.as_os_str().is_empty()
        || (a.mode == Mode::Feed && (a.me.as_os_str().is_empty() || a.them.as_os_str().is_empty()))
        || (a.mode == Mode::Live && a.seconds <= 0.0);
    if bad {
        return Err("usage: movo --record <dir> | --record-feed <dir> --me a.wav --them b.wav [--realtime] [--no-pass] | --record-live <dir> --seconds N [--app <exe>] [--no-pass] | --record-import <file> [--into <root>]; options [--voices N] [--speakers on|off] [--drop-echo on|off] [--keep-audio] [--model f.tzf] [--records-model tinyasr|parakeet-uk] [--seg f.onnx] [--emb f.onnx] [--threshold 0.75] [--lang uk] [--beam 4] [--threads 4]".into());
    }
    Ok(a)
}

/// The record in `dir` (folder and meta.json made when missing).
fn open(dir: &Path) -> Result<records::Record, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    records::open(dir, std::time::SystemTime::now())
}

fn drafts(a: &Args, wall_clock: bool) -> Result<(LiveDraft, LiveDraft), String> {
    let half = (a.s.cpu_threads() / 2).max(1);
    Ok((LiveDraft::start(&a.s, &a.paths.model, half, wall_clock)?, LiveDraft::start(&a.s, &a.paths.model, half, wall_clock)?))
}

/// A 16-bit PCM mono WAV read from disk block by block (a long check file never sits in memory whole).
struct Blocks {
    r: std::io::BufReader<std::fs::File>,
    left: u64,
    rate: u32,
}

impl Blocks {
    fn open(p: &Path) -> Result<Blocks, String> {
        use std::io::Read;
        let err = |e: std::io::Error| format!("{}: {e}", p.display());
        let mut r = std::io::BufReader::new(std::fs::File::open(p).map_err(err)?);
        let mut head = [0u8; 12];
        r.read_exact(&mut head).map_err(err)?;
        if &head[0..4] != b"RIFF" || &head[8..12] != b"WAVE" {
            return Err(format!("{}: not a WAV", p.display()));
        }
        let mut rate = 0;
        loop {
            let mut c = [0u8; 8];
            r.read_exact(&mut c).map_err(err)?;
            let size = u32::from_le_bytes([c[4], c[5], c[6], c[7]]);
            match &c[0..4] {
                b"fmt " => {
                    let mut f = vec![0u8; size as usize + (size as usize & 1)];
                    r.read_exact(&mut f).map_err(err)?;
                    let u16_at = |i: usize| u16::from_le_bytes([f[i], f[i + 1]]);
                    if f.len() < 16 || u16_at(0) != 1 || u16_at(2) != 1 || u16_at(14) != 16 {
                        return Err(format!("{}: only 16-bit PCM mono is read", p.display()));
                    }
                    rate = u32::from_le_bytes([f[4], f[5], f[6], f[7]]);
                }
                b"data" if rate > 0 => return Ok(Blocks { r, left: u64::from(size), rate }),
                _ => {
                    std::io::copy(&mut (&mut r).take(u64::from(size) + u64::from(size & 1)), &mut std::io::sink()).map_err(err)?;
                }
            }
        }
    }

    /// The next `n` samples or fewer; empty at the end.
    fn next(&mut self, n: usize) -> Vec<f32> {
        use std::io::Read;
        let want = (n as u64 * 2).min(self.left & !1) as usize;
        let mut b = vec![0u8; want];
        if self.r.read_exact(&mut b).is_err() {
            self.left = 0;
            return vec![];
        }
        self.left -= want as u64;
        b.as_chunks::<2>().0.iter().map(|x| f32::from(i16::from_le_bytes(*x)) / 32768.0).collect()
    }
}

/// Feeds two WAV files into a recording; returns the recorded seconds.
fn feed(a: &Args, rec: records::Record) -> Result<records::Record, String> {
    let (mut me, mut them) = (Blocks::open(&a.me)?, Blocks::open(&a.them)?);
    let (me_rate, them_rate) = (me.rate, them.rate);
    let (me_tx, me_rx) = std::sync::mpsc::sync_channel(50); // the feed waits for the recorder, as a device would
    let (them_tx, them_rx) = std::sync::mpsc::sync_channel(50);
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
    for i in 0.. {
        let (m, t) = (me.next(me_rate as usize / 50), them.next(them_rate as usize / 50));
        if m.is_empty() && t.is_empty() {
            break;
        }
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
    let app = a.app.as_ref().map(|exe| crate::calls::App { key: String::new(), name: crate::calls::name(&format!(r"NonPackaged\{}", exe.display())), exe: Some(exe.clone()) });
    let r = crate::recording::Active::begin(rec, &a.s, &a.paths.model, None, app.as_ref())?;
    std::thread::sleep(Duration::from_secs_f64(a.seconds));
    r.end()
}

pub fn run(args: &[String], s: &Settings, dir: &Path) -> Result<(), String> {
    let a = parse(args, s, dir)?;
    let mut rec = if a.mode == Mode::Import {
        audio::decode::probe(&a.file).map_err(|e| crate::records_pass::import_error(&a.file, &e))?;
        records::import(&a.dir, &a.file, std::time::SystemTime::now())?
    } else {
        open(&a.dir)?
    };
    if let Some(n) = a.voices {
        rec.update_meta(|m| m.voices = n.min(records::MAX_VOICES))?;
    }
    if a.mode == Mode::Feed || a.mode == Mode::Live {
        let t = Instant::now();
        rec = if a.mode == Mode::Feed { feed(&a, rec)? } else { live(&a, rec)? };
        println!("recorded {:.1} s in {:.2} s", rec.meta.duration_s, t.elapsed().as_secs_f64());
    }
    if a.pass {
        let t = Instant::now();
        crate::records_pass::run(&mut rec, &a.s, &a.paths, Default::default(), move |p| {
            let left = p.left_s.map_or("-".into(), |s| s.to_string());
            println!("progress: {:.1} s, {}%, left {left} s", t.elapsed().as_secs_f64(), p.percent);
        })?;
        println!("pass: {:.2} s for {:.1} s audio", t.elapsed().as_secs_f64(), rec.meta.duration_s);
    }
    println!("{}", rec.dir.display());
    Ok(())
}
