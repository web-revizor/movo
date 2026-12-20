//! A program in a call, as Windows sees one: it holds the default microphone (what it hears is thrown away) and plays
//! an audio file as the other side, then lets both go and stays open, as a messenger does. For checks of how Movo
//! notices calls; copy the exe under another name to be another program.
//! fake_call <file> [--quiet S] [--talk S] [--stay S]
//! MOVO_PLAY_TO=<part of a name> plays on that output device.
//!   --quiet: on the microphone before the sound starts; --talk: the sound's length; --stay: open after the call

use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn say(what: &str) {
    println!("{:.2} {what}", SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64());
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let file = args.first().ok_or("usage: fake_call <file> [--quiet S] [--talk S] [--stay S]")?;
    let secs = |name: &str, default: f64| {
        let v = args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok());
        Duration::from_secs_f64(v.unwrap_or(default))
    };
    let mic = audio::device::open(None, std::sync::Arc::new(audio::Feed::default()))?;
    say("mic");
    std::thread::sleep(secs("--quiet", 1.0));
    let sound = audio::playback::Playback::start(vec![file.into()], 0.0, 1.0)?;
    say("sound");
    std::thread::sleep(secs("--talk", 30.0));
    if let Some(e) = sound.position().error {
        return Err(e);
    }
    drop((mic, sound));
    say("over");
    std::thread::sleep(secs("--stay", 15.0));
    Ok(())
}
