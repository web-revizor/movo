//! tinyasr push-to-talk dictation.
//!
//! movo              the app: tray icon, hold the trigger and speak, the text is pasted at the cursor
//! movo --wav <f>    offline check, prints the text (see wav_mode.rs)

#![windows_subsystem = "windows"]

mod autostart;
mod calls;
mod changelog;
mod control;
mod keep;
mod live;
mod mic_watch;
mod models_ui;
mod offers;
mod paste_log;
mod agents_ui;
mod people_ui;
mod procs;
mod recognizer;
mod record_mode;
mod record_playback;
mod recording;
mod records_pass;
mod records_search;
mod records_ui;
mod replacements;
mod settings;
mod settings_form;
mod text_edges;
mod tray;
mod updates;
mod voices_apart;
mod wav_mode;
mod whatsnew;
mod win;

use std::process::ExitCode;

fn main() -> ExitCode {
    // before the updater: started in the middle of a pass, it must not install a downloaded version
    if let Some(args) = voices_apart::asked(std::env::args().skip(1)) {
        return if voices_apart::run(&args).is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }
    // a version downloaded before updating was turned off is not installed at this start
    let auto_update = std::env::current_exe()
        .ok()
        .and_then(|e| settings::Settings::load(&live::settings_path(&e)).ok())
        .is_none_or(|(s, _)| s.installs_updates());
    // first: Setup.exe, updates and uninstalling start the exe with their own arguments and expect it to end
    velopack::VelopackApp::build()
        .set_auto_apply_on_startup(auto_update)
        .on_before_uninstall_fast_callback(|_| {
            // the start-with-Windows value of this copy goes with it
            if let Ok(exe) = std::env::current_exe() {
                let _ = autostart::RunValue::real().disable(&autostart::command_for(&exe));
                // no window may be shown here: the user chose in the settings beforehand
                let _ = recording::on_uninstall(&live::settings_path(&exe), &records::root());
            }
        })
        .run();
    texts::set(texts::windows());
    let args: Vec<String> = std::env::args().skip(1).collect();
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => {
            win::error_box(&e.to_string());
            return ExitCode::FAILURE;
        }
    };
    let path = live::settings_path(&exe);
    if let Err(e) = settings::take_over_old(exe.parent().unwrap_or(std::path::Path::new(".")), &path) {
        win::error_box(&texts::trf("Не вдалося перенести налаштування: {}", &[&e]));
        return ExitCode::FAILURE;
    }
    let r = match args.first().map(String::as_str) {
        Some("--wav") => {
            win::attach_parent_console();
            let dir = path.parent().map(|d| d.to_path_buf()).unwrap_or_default();
            return match settings::Settings::load(&path).and_then(|(s, _)| wav_mode::run(&args, &s, &dir)) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("error: {e}");
                    ExitCode::FAILURE
                }
            };
        }
        Some("--record" | "--record-feed" | "--record-live" | "--record-import") => {
            win::attach_parent_console();
            let dir = path.parent().map(|d| d.to_path_buf()).unwrap_or_default();
            return match settings::Settings::load(&path).and_then(|(s, _)| record_mode::run(&args, &s, &dir)) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("error: {e}");
                    ExitCode::FAILURE
                }
            };
        }
        None => live::run(&exe, &path, false),
        Some(updates::BY_HAND) => live::run(&exe, &path, true),
        Some(o) => Err(texts::trf("Невідомий параметр {}", &[&o])),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            win::error_box(&e);
            ExitCode::FAILURE
        }
    }
}
