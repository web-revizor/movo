//! tinyasr push-to-talk dictation.
//!
//! tinyasr-ptt              the app: tray icon, hold the trigger and speak, the text is pasted at the cursor
//! tinyasr-ptt --learn      choose the trigger (console window; the app starts it itself)
//! tinyasr-ptt --wav <f>    offline check, prints the text (see wav_mode.rs)

#![windows_subsystem = "windows"]

mod autostart;
mod control;
mod learn;
mod live;
mod recognizer;
mod settings;
mod tray;
mod wav_mode;
mod win;

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => {
            win::error_box(&e.to_string());
            return ExitCode::FAILURE;
        }
    };
    let path = live::settings_path(&exe);
    let r = match args.first().map(String::as_str) {
        Some("--wav") => {
            win::attach_parent_console();
            let (s, _) = settings::Settings::load(&path);
            let dir = path.parent().map(|d| d.to_path_buf()).unwrap_or_default();
            return match wav_mode::run(&args, &s, &dir) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("error: {e}");
                    ExitCode::FAILURE
                }
            };
        }
        Some("--learn") => learn::run(&path),
        None => live::run(&exe, &path),
        Some(o) => Err(format!("Невідомий параметр {o}")),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            win::error_box(&e);
            ExitCode::FAILURE
        }
    }
}
