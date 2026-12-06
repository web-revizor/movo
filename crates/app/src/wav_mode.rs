//! Offline check: `tinyasr-ptt --wav <f.wav> [--realtime] [--gain on|off] [--clock real|estimated] [--model <f.tzf>]
//! [--lang uk] [--beam 4] [--threads 4]` feeds a WAV in 20 ms blocks as from the microphone, prints the timing and the
//! text, pastes nothing. --realtime feeds at speaking pace (measures the wait after release). --clock estimated: the
//! same audio always gives the same text (re-decodes spaced by an estimate, not the real time they took). Model,
//! language, beam and threads default to the settings file's.

use std::path::Path;
use std::time::{Duration, Instant};

use engine::{AutoGain, Models, Options, Pipeline, wav};

use crate::settings::{PARAGRAPH_MODEL, Settings};

struct WavArgs {
    wav: String,
    realtime: bool,
    gain: bool,
    wall_clock: bool,
    model: String,
    lang: String,
    beam: usize,
    threads: usize,
    paragraphs: bool,
}

fn parse(args: &[String], s: &Settings, dir: &std::path::Path) -> Result<WavArgs, String> {
    let exe_dir = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)).unwrap_or_default();
    let model = s.model_path(dir, &exe_dir).to_string_lossy().into_owned();
    let mut a = WavArgs {
        wav: String::new(),
        realtime: false,
        gain: s.auto_gain,
        wall_clock: true,
        model,
        lang: s.lang.clone(),
        beam: s.beam,
        threads: s.threads,
        paragraphs: s.paragraphs,
    };
    let mut it = args.iter();
    while let Some(x) = it.next() {
        let mut val = |name: &str| it.next().cloned().ok_or(format!("{name} needs a value"));
        match x.as_str() {
            "--wav" => a.wav = val("--wav")?,
            "--realtime" => a.realtime = true,
            "--gain" => a.gain = on_off("--gain", &val("--gain")?)?,
            "--clock" => {
                a.wall_clock = match val("--clock")?.as_str() {
                    "real" => true,
                    "estimated" => false,
                    o => return Err(format!("--clock must be real or estimated, not {o}")),
                }
            }
            "--model" => a.model = val("--model")?,
            "--lang" => a.lang = val("--lang")?,
            "--beam" => a.beam = val("--beam")?.parse().map_err(|e| format!("--beam: {e}"))?,
            "--threads" => a.threads = val("--threads")?.parse().map_err(|e| format!("--threads: {e}"))?,
            "--paragraphs" => a.paragraphs = on_off("--paragraphs", &val("--paragraphs")?)?,
            o => return Err(format!("unknown option {o}")),
        }
    }
    if a.wav.is_empty() {
        return Err("usage: tinyasr-ptt --wav <f.wav> [--realtime] [--gain on|off] [--clock real|estimated] [--model f.tzf] [--lang uk] [--beam 4] [--threads 4] [--paragraphs on|off]".into());
    }
    Ok(a)
}

fn on_off(name: &str, v: &str) -> Result<bool, String> {
    match v {
        "on" => Ok(true),
        "off" => Ok(false),
        o => Err(format!("{name} must be on or off, not {o}")),
    }
}

fn run_wav(a: &WavArgs) -> Result<(), String> {
    let t0 = Instant::now();
    let model = std::path::PathBuf::from(&a.model);
    let bytes = std::fs::read(&model).map_err(|e| format!("{}: {e}", model.display()))?;
    let mut m = Models::load(&bytes, a.threads)?;
    drop(bytes);
    if a.paragraphs {
        let path = model.with_file_name(PARAGRAPH_MODEL);
        let para = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        m.set_paragraphs(Some(&para))?;
    }
    let name = model.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
    println!("tinyasr loaded in {:.2}s ({name}, lang {})", t0.elapsed().as_secs_f64(), a.lang);

    let (x, rate) = wav::read(&a.wav)?;
    let langs: Vec<&str> = a.lang.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
    let mut gain = a.gain.then(AutoGain::default);
    let mut p = Pipeline::new(&m, rate, &langs, Options { beam: a.beam, wall_clock: a.wall_clock })?;
    let step = (rate / 50) as usize; // 20 ms blocks, as from the microphone
    let t0 = Instant::now();
    for (i, block) in x.chunks(step).enumerate() {
        p.push(block, gain.as_mut());
        if a.realtime {
            let due = Duration::from_secs_f64(((i + 1) * step) as f64 / rate as f64);
            if let Some(wait) = due.checked_sub(t0.elapsed()) {
                std::thread::sleep(wait);
            }
        }
    }
    let fed = t0.elapsed().as_secs_f64();
    let t1 = Instant::now();
    let text = p.finish(gain.as_mut());
    println!("audio={:.1}s  fed in {fed:.2}s  finish+wait={:.2}s", x.len() as f64 / rate as f64, t1.elapsed().as_secs_f64());
    println!("{text}");
    Ok(())
}

pub fn run(args: &[String], s: &Settings, dir: &std::path::Path) -> Result<(), String> {
    run_wav(&parse(args, s, dir)?)
}
