//! The voice step of a pass in a process of its own (`movo --voices-of …`, started by the pass, not by hand): the
//! speaker model works in one long call that cannot be interrupted, so stopping the pass ends that process instead.
//! The audio goes to its stdin as 32-bit floats and the answer comes as lines on its stdout; nothing is written to
//! disk.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

use diarize::{Config, Turn};

const MODE: &str = "--voices-of";

/// What the process says, a line each.
#[derive(Debug, PartialEq)]
enum Said {
    /// how far it is, 0..=1
    Done(f64),
    Turn(Turn),
    /// every turn was said
    End,
    Error(String),
}

impl Said {
    fn line(&self) -> String {
        match self {
            Said::Done(d) => format!("done {d}"),
            Said::Turn(t) => format!("turn {} {} {}", t.start, t.end, t.speaker),
            Said::End => "end".into(),
            Said::Error(e) => format!("error {}", e.replace(['\r', '\n'], " ")),
        }
    }

    fn parse(line: &str) -> Option<Said> {
        let (word, rest) = line.trim_end().split_once(' ').unwrap_or((line.trim_end(), ""));
        match word {
            "done" => rest.parse().ok().map(Said::Done),
            "turn" => {
                let mut n = rest.split(' ');
                Some(Said::Turn(Turn { start: n.next()?.parse().ok()?, end: n.next()?.parse().ok()?, speaker: n.next()?.parse().ok()? }))
            }
            "end" => Some(Said::End),
            "error" => Some(Said::Error(rest.into())),
            _ => None,
        }
    }
}

/// Ends the process however the pass leaves it.
struct Ended(Child);

impl Drop for Ended {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub struct Voices {
    pub config: Config,
    pub stop: Arc<AtomicBool>,
}

impl records::Speakers for Voices {
    fn turns(&self, audio: &[f32]) -> Result<Vec<Turn>, String> {
        self.turns_with(audio, &|_| {})
    }

    /// Stopped meanwhile: no turns, at once (the pass throws its lines away then).
    fn turns_with(&self, audio: &[f32], done: &(dyn Fn(f64) + Sync)) -> Result<Vec<Turn>, String> {
        let c = &self.config;
        let mut cmd = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
        cmd.arg(MODE).arg(&c.segmentation).arg(&c.embedding);
        cmd.args([c.threshold.to_string(), c.threads.to_string(), c.speakers.to_string(), c.min_on.to_string(), c.min_off.to_string()]);
        cmd.arg(audio.len().to_string());
        ask(cmd, audio, &self.stop, done)
    }
}

fn ask(mut cmd: Command, audio: &[f32], stop: &AtomicBool, done: &dyn Fn(f64)) -> Result<Vec<Turn>, String> {
    use std::os::windows::process::CommandExt;
    use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};
    const FAILED: &str = "speaker labelling failed";
    if stop.load(Ordering::SeqCst) {
        return Ok(vec![]);
    }
    let child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags((CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS).0)
        .spawn()
        .map_err(|e| format!("{FAILED}: {e}"))?;
    let mut child = Ended(child);
    let (mut to, from) = (child.0.stdin.take().ok_or(FAILED)?, child.0.stdout.take().ok_or(FAILED)?);
    let (tx, rx) = channel();
    std::thread::scope(|s| {
        // both end once the process does: their pipes break
        s.spawn(move || send_samples(&mut to, audio));
        s.spawn(move || {
            for line in BufReader::new(from).lines().map_while(Result::ok) {
                if let Some(said) = Said::parse(&line)
                    && tx.send(said).is_err()
                {
                    break;
                }
            }
        });
        let mut turns = vec![];
        let r = loop {
            if stop.load(Ordering::SeqCst) {
                break Ok(vec![]);
            }
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Said::Done(d)) => done(d),
                Ok(Said::Turn(t)) => turns.push(t),
                Ok(Said::End) => break Ok(turns),
                Ok(Said::Error(e)) => break Err(e),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break Err(FAILED.into()),
            }
        };
        drop(child); // before the scope waits for the two threads
        r
    })
}

/// The arguments after `MODE` when the program was started as that process.
pub fn asked(mut args: impl Iterator<Item = String>) -> Option<Vec<String>> {
    (args.next()? == MODE).then(|| args.collect())
}

/// The process itself: `args` after `MODE` as `turns_with` gives them.
pub fn run(args: &[String]) -> Result<(), String> {
    let r = label(args);
    if let Err(e) = &r {
        say(&Said::Error(e.clone()));
    }
    r
}

fn label(args: &[String]) -> Result<(), String> {
    let [segmentation, embedding, threshold, threads, speakers, min_on, min_off, samples] = args else {
        return Err(format!("{MODE}: for the program's own use"));
    };
    fn n<T: std::str::FromStr>(s: &str) -> Result<T, String> {
        s.parse().map_err(|_| format!("{MODE}: {s}"))
    }
    let d = diarize::Diarizer::new(&Config {
        segmentation: PathBuf::from(segmentation),
        embedding: PathBuf::from(embedding),
        threshold: n(threshold)?,
        threads: n(threads)?,
        speakers: n(speakers)?,
        min_on: n(min_on)?,
        min_off: n(min_off)?,
    })?;
    let audio = read_samples(&mut std::io::stdin().lock(), n(samples)?).map_err(|e| e.to_string())?;
    for t in d.turns_with(&audio, &|x| say(&Said::Done(x)))? {
        say(&Said::Turn(t));
    }
    say(&Said::End);
    Ok(())
}

const PACKET_BYTES: usize = 64 * 1024;

fn send_samples(out: &mut impl Write, audio: &[f32]) -> std::io::Result<()> {
    let mut bytes = [0; PACKET_BYTES];
    let blocks = bytes.as_chunks_mut::<4>().0;
    for samples in audio.chunks(blocks.len()) {
        for (slot, sample) in blocks.iter_mut().zip(samples) {
            *slot = sample.to_le_bytes();
        }
        out.write_all(blocks[..samples.len()].as_flattened())?;
    }
    Ok(())
}

fn read_samples(input: &mut impl Read, count: usize) -> std::io::Result<Vec<f32>> {
    let mut audio = Vec::new();
    audio.try_reserve_exact(count).map_err(std::io::Error::other)?;
    let mut bytes = [0; PACKET_BYTES];
    while audio.len() < count {
        let size = (count - audio.len()).min(PACKET_BYTES / 4) * 4;
        input.read_exact(&mut bytes[..size])?;
        audio.extend(bytes[..size].as_chunks::<4>().0.iter().map(|sample| f32::from_le_bytes(*sample)));
    }
    Ok(audio)
}

/// One line to the program that asked; with nobody left to read it (the program ended) the work ends too.
fn say(s: &Said) {
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{}", s.line()).and_then(|()| out.flush()).is_err() {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    const AS: &str = "MOVO_TEST_VOICES";

    /// This test program as the process asked, playing `part`.
    fn played(part: &str) -> Command {
        let mut c = Command::new(std::env::current_exe().unwrap());
        c.args(["--exact", "voices_apart::tests::the_process", "--nocapture", "--test-threads=1"]).env(AS, part);
        c
    }

    /// Does nothing unless `played` starts it.
    #[test]
    fn the_process() {
        let Ok(part) = std::env::var(AS) else { return };
        println!();
        if part == "hangs" {
            std::thread::sleep(Duration::from_secs(60));
        }
        if part == "dies" {
            std::process::exit(3);
        }
        let mut bytes = vec![];
        std::io::stdin().lock().read_to_end(&mut bytes).unwrap();
        say(&Said::Done(0.5));
        say(&Said::Turn(Turn { start: 0.1, end: bytes.len() as f32 / 4.0, speaker: 2 }));
        say(&if part == "fails" { Said::Error("no such model".into()) } else { Said::End });
    }

    #[test]
    fn every_line_reads_back() {
        let t = Turn { start: 0.1, end: 3178.4321, speaker: 3 };
        for s in [Said::Done(1.0 / 3.0), Said::Turn(t), Said::End, Said::Error("C:\\моделі\\x.onnx: немає".into())] {
            assert_eq!(Said::parse(&s.line()).as_ref(), Some(&s));
        }
        for other in ["", "running 1 test", "turn 1 2", "done x"] {
            assert_eq!(Said::parse(other), None, "{other}");
        }
    }

    #[test]
    fn the_whole_audio_goes_and_the_turns_come_back() {
        let told = std::sync::Mutex::new(vec![]);
        let audio = vec![0.25; 300_000]; // more than a pipe holds
        let r = ask(played("answers"), &audio, &AtomicBool::new(false), &|d| told.lock().unwrap().push(d));
        assert_eq!(r.unwrap(), [Turn { start: 0.1, end: 300_000.0, speaker: 2 }]);
        assert_eq!(*told.lock().unwrap(), [0.5]);
    }

    #[test]
    fn samples_cross_packet_boundaries_and_truncation_is_an_error() {
        let audio: Vec<f32> = (0..(PACKET_BYTES / 4 + 5)).map(|i| -(i as f32)).collect();
        let mut bytes = Vec::new();
        send_samples(&mut bytes, &audio).unwrap();
        assert_eq!(read_samples(&mut bytes.as_slice(), audio.len()).unwrap(), audio);
        assert_eq!(read_samples(&mut &bytes[..bytes.len() - 1], audio.len()).unwrap_err().kind(), std::io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn a_failure_is_told_and_a_dead_process_is_one() {
        let no = AtomicBool::new(false);
        assert_eq!(ask(played("fails"), &[0.0; 9], &no, &|_| {}), Err("no such model".into()));
        assert!(ask(played("dies"), &[0.0; 300_000], &no, &|_| {}).is_err());
    }

    #[test]
    fn stopping_does_not_wait_for_the_model() {
        let stop = AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(700));
                stop.store(true, Ordering::SeqCst);
            });
            let t = Instant::now();
            assert_eq!(ask(played("hangs"), &vec![0.0; 300_000], &stop, &|_| {}), Ok(vec![]));
            assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
        });
    }
}
