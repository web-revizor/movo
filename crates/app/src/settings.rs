//! The settings file `movo.json`: read with a fallback per key (a bad value takes its default and is reported),
//! written back with every key the file held, unknown ones included, in their order.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::summary_server::ServerSettings;
use crate::text_edges::{TEXT_ENDS, TEXT_STARTS};

pub const FILE: &str = "movo.json";
pub const POSITIONS: [&str; 6] = ["bottom-center", "bottom-left", "bottom-right", "top-center", "top-left", "top-right"];
pub const THEMES: [&str; 3] = ["auto", "light", "dark"];
/// The program's language: as Windows, Ukrainian, English.
pub const UI_LANGUAGES: [&str; 3] = ["auto", "uk", "en"];
/// The look of the program's windows: the brand's, as Windows. A new user starts with the first, a file from before the
/// choice (or one that cannot say) means the second.
pub const LOOKS: [&str; 2] = ["brand", "windows"];
/// File formats of a saved conversation record.
pub const RECORD_FORMATS: [&str; 2] = ["md", "txt"];
/// The pill's size range, %.
pub const SIZE_MIN: usize = 70;
pub const SIZE_MAX: usize = 160;
/// The pill's farthest place from the screen edge, logical pixels.
pub const MARGIN_MAX: usize = 600;
/// The paragraph model (tinyasr's tinypar), in the recognizer model's folder.
pub const PARAGRAPH_MODEL: &str = "tinypar.tpar";

/// Renames `from` over `to`. Where Windows refuses a rename inside one folder with ERROR_NOT_SAME_DEVICE (seen in an
/// encrypted %LocalAppData%, where the installed copy keeps its settings), the file is moved by copying, written
/// through to the disk before the source is removed.
fn move_over(from: &Path, to: &Path) -> std::io::Result<()> {
    const ERROR_NOT_SAME_DEVICE: i32 = 17;
    match std::fs::rename(from, to) {
        Err(e) if e.raw_os_error() == Some(ERROR_NOT_SAME_DEVICE) => {
            use windows::Win32::Storage::FileSystem::{MOVEFILE_COPY_ALLOWED, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW};
            use windows::core::HSTRING;
            let flags = MOVEFILE_REPLACE_EXISTING | MOVEFILE_COPY_ALLOWED | MOVEFILE_WRITE_THROUGH;
            unsafe { MoveFileExW(&HSTRING::from(from), &HSTRING::from(to), flags) }.map_err(std::io::Error::from)
        }
        r => r,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Empty: none learned yet.
    pub trigger: String,
    /// Relative paths count from the settings file's folder.
    pub model: String,
    /// One language ("uk") or several ("uk,ru").
    pub lang: String,
    pub beam: usize,
    /// `AUTO_THREADS`: chosen from the PC's cores; read through `cpu_threads`.
    pub threads: usize,
    /// None: the Windows default microphone.
    pub input_device: Option<String>,
    pub min_seconds: f64,
    pub click_seconds: f64,
    pub trailing_space: bool,
    /// the text's first letter, spaces and end follow the text around the caret (`text_edges::fit`); off: the three
    /// settings around this one
    pub fit_text: bool,
    /// one of `TEXT_STARTS`: the dictated text's first letter
    pub text_start: String,
    /// one of `TEXT_ENDS`: how the dictated text ends
    pub text_end: String,
    /// a long text gets line and paragraph breaks
    pub paragraphs: bool,
    /// an emoji picked by meaning after a dictated text (`emoji`)
    pub emoji: bool,
    /// one of `emoji::PLACES`
    pub emoji_place: String,
    /// the last dictations can be copied from the tray menu (`last`)
    pub remember_dictations: bool,
    /// one of `music::MODES`: what other programs play during a dictation
    pub music: String,
    pub beep: bool,
    pub overlay: bool,
    pub overlay_position: String,
    pub auto_gain: bool,
    pub overlay_theme: String,
    /// The pill's size, % of its usual size.
    pub overlay_size: usize,
    /// From the screen edge (bottom or top) to the pill, logical pixels.
    pub overlay_margin: usize,
    /// From the left or right screen edge to a pill placed at that side, logical pixels.
    pub overlay_side_margin: usize,
    /// Of the pill's glass background, % (50 = usual).
    pub overlay_transparency: usize,
    /// one of `UI_LANGUAGES`
    pub ui_language: String,
    /// one of `LOOKS`
    pub look: String,
    pub mic_only_recording: bool,
    pub esc_cancels: bool,
    /// Conversation records: offer a recording when a program starts a call.
    pub records_offer: bool,
    /// Tell the other side's voices apart («Мовець 1, 2…»).
    pub records_speakers: bool,
    /// Drop «Я» lines that only repeat the other side (heard from the speakers).
    pub records_drop_echo: bool,
    /// Keep the audio after the text is written.
    pub records_keep_audio: bool,
    /// Recognize both sides while recording, for the pill's text and the draft (off: the text comes from the pass).
    pub records_live_text: bool,
    /// Where the pill sits while a conversation is recorded, as the user dragged it: the share (0..1) of the room the
    /// screen leaves, [x, y]; null: the top right corner.
    pub records_pill_at: Option<(f32, f32)>,
    /// one of `RECORD_FORMATS`
    pub records_format: String,
    /// Uninstalling Movo deletes the records too (else they stay, like the settings).
    pub records_delete_on_uninstall: bool,
    /// The model the pass writes a record's text with: a catalog id (`catalog::BUILT_IN`, tinyasr, by default). One
    /// that is not downloaded or is broken falls back to tinyasr, and the record says so.
    pub records_model: String,
    /// The pass's languages, as `lang`; empty: the dictation's (`records_langs`).
    pub records_lang: String,
    /// The model that writes summaries: a catalog id. Empty, or one that is not ready: the first that is.
    pub summary_model: String,
    /// The user's own model file (GGUF) for `gguf` of the catalog; empty: none.
    pub summary_file: String,
    /// The server that makes summaries. No key is here.
    pub summary_server: ServerSettings,
    /// The folder of records, models and kept dictations (`records::place`); empty: the usual places.
    pub data_dir: String,
    /// Data folders a finished move left behind: deleted at the next start, before anything is loaded from them.
    pub data_old: Vec<String>,
    /// Save each dictation's audio and text for diagnostics (`keep`).
    pub keep_dictations: bool,
    /// New versions are looked for once a day and offered (off: only when asked).
    pub check_updates: bool,
    /// ... and downloaded and installed by themselves (`installs_updates`).
    pub auto_update: bool,
    /// The version installed by itself last: never tried twice, so one that fails cannot restart Movo over and over.
    pub update_tried: String,
    /// The version whose changes were shown last («Що нового» after an update); empty: none yet.
    pub last_seen_version: String,
    /// The file as read (key order, unknown keys); rewritten with the fields above on save.
    doc: Map<String, Value>,
    /// The file could not be read as JSON: it is kept aside before the first save.
    broken: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            trigger: String::new(),
            model: "models/en-ru-uk.tzf".into(),
            lang: "uk".into(),
            beam: 6,
            threads: 4,
            input_device: None,
            min_seconds: 0.3,
            click_seconds: 0.3,
            trailing_space: true,
            fit_text: true,
            text_start: "as-heard".into(),
            text_end: "as-heard".into(),
            paragraphs: false,
            emoji: false,
            emoji_place: crate::emoji::PLACES[0].into(),
            remember_dictations: false,
            music: crate::music::MODES[0].into(),
            beep: false,
            overlay: true,
            overlay_position: "bottom-center".into(),
            auto_gain: true,
            overlay_theme: "auto".into(),
            overlay_size: 100,
            overlay_margin: 140,
            overlay_side_margin: 30,
            overlay_transparency: 50,
            ui_language: "auto".into(),
            look: LOOKS[0].into(),
            mic_only_recording: false,
            esc_cancels: true,
            records_offer: true,
            records_speakers: true,
            records_drop_echo: true,
            records_keep_audio: false,
            records_live_text: false,
            records_pill_at: None,
            records_format: "md".into(),
            records_delete_on_uninstall: false,
            records_model: catalog::BUILT_IN.into(),
            records_lang: String::new(),
            summary_model: String::new(),
            summary_file: String::new(),
            summary_server: ServerSettings::default(),
            data_dir: String::new(),
            data_old: Vec::new(),
            keep_dictations: false,
            check_updates: true,
            auto_update: true,
            update_tried: String::new(),
            last_seen_version: String::new(),
            doc: Map::new(),
            broken: false,
        }
    }
}

pub use records::place::settings_dir as dir_for;
use records::place::install_root;

/// Settings an installed copy kept above `current` before they moved to the user's folder: copied to `to` once,
/// while `to` does not exist yet, so the first start after the update keeps them. The old file stays (the next Setup
/// run removes it with the install folder). Returns whether a file was copied.
pub fn take_over_old(exe_dir: &Path, to: &Path) -> Result<bool, String> {
    let Some(root) = install_root(exe_dir) else { return Ok(false) };
    let old = root.join(FILE);
    if to.exists() || !old.is_file() || to == old {
        return Ok(false);
    }
    let err = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir).map_err(|e| err(dir, e))?;
    }
    // a whole copy or none: a copy cut short would read as a broken file
    let tmp = to.with_extension(format!("json.{}.tmp", std::process::id()));
    std::fs::copy(&old, &tmp).map_err(|e| err(&old, e))?;
    move_over(&tmp, to).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        err(to, e)
    })?;
    Ok(true)
}

/// `threads` meaning "as many as suit this PC" (`"auto"` in the file).
pub const AUTO_THREADS: usize = 0;

impl Settings {
    /// The threads recognition runs on: the chosen number, or for `AUTO_THREADS` half the PC's cores, 2 to 8 (leaves
    /// room for the programs the user works in).
    pub fn cpu_threads(&self) -> usize {
        if self.threads != AUTO_THREADS {
            return self.threads;
        }
        (std::thread::available_parallelism().map_or(1, |n| n.get()) / 2).clamp(2, 8)
    }

    /// The languages the pass of a record uses: its own, or the dictation's when none is chosen.
    pub fn records_langs(&self) -> &str {
        if self.records_lang.is_empty() { &self.lang } else { &self.records_lang }
    }

    /// The data folder chosen (None: the usual places).
    pub fn data(&self) -> Option<PathBuf> {
        (!self.data_dir.is_empty()).then(|| PathBuf::from(&self.data_dir))
    }

    /// Where downloaded models are kept (`records::place::models`; never the program folder an update replaces).
    pub fn models_store(dir: &Path) -> catalog::store::Store {
        catalog::store::Store::new(records::place::models(dir))
    }

    /// Reads `path`; a missing file gives the defaults. Returns the problems found, one line each, in the user's words.
    /// A file that is there but cannot be read (another program holds it) is waited for a few seconds; after that it
    /// is an error, never the defaults, which a save would then write over the user's settings.
    pub fn load(path: &Path) -> Result<(Settings, Vec<String>), String> {
        const TRIES: u32 = 30;
        let mut tries = 0;
        loop {
            match std::fs::read(path) {
                // not UTF-8: not JSON either, so a broken file
                Ok(bytes) => return Ok(Settings::parse(&String::from_utf8(bytes).unwrap_or_default())),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Settings::default(), vec![])),
                Err(_) if tries < TRIES => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                Err(e) => return Err(texts::trf("Не вдалося прочитати налаштування {}: {}", &[&path.display(), &e])),
            }
        }
    }

    pub fn parse(text: &str) -> (Settings, Vec<String>) {
        let doc = match serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) {
            Ok(Value::Object(m)) => m,
            _ => {
                let s = Settings { broken: true, look: LOOKS[1].into(), ..Settings::default() };
                return (s, vec![texts::tr("Файл налаштувань пошкоджений; взято типові, а старий файл збережено поруч.").into()]);
            }
        };
        let mut bad = vec![];
        let d = Settings::default();
        let mut r = Reader { doc: &doc, bad: &mut bad };
        let s = Settings {
            trigger: r.get("trigger", d.trigger, |v| match v.as_str() {
                Some("") => Some(String::new()),
                Some(t) => input::Trigger::parse(t).ok().map(|t| t.to_string()),
                None => None,
            }),
            model: r.get("model", d.model, |v| v.as_str().filter(|s| !s.trim().is_empty()).map(str::to_string)),
            lang: r.get("lang", d.lang, |v| {
                let s = v.as_str()?;
                langs_ok(s).then(|| s.split(',').map(str::trim).collect::<Vec<_>>().join(","))
            }),
            beam: r.get("beam", d.beam, |v| int_in(v, 1, 16)),
            threads: r.get("threads", d.threads, |v| if v.as_str() == Some("auto") { Some(AUTO_THREADS) } else { int_in(v, 1, 64) }),
            input_device: r.get("input_device", d.input_device, |v| match v {
                Value::Null => Some(None),
                Value::String(s) if s.is_empty() => Some(None),
                Value::String(s) => Some(Some(s.clone())),
                _ => None,
            }),
            min_seconds: r.get("min_seconds", d.min_seconds, |v| num_in(v, 0.0, 10.0)),
            click_seconds: r.get("click_seconds", d.click_seconds, |v| num_in(v, 0.0, 2.0)),
            trailing_space: r.get("trailing_space", d.trailing_space, Value::as_bool),
            fit_text: r.get("fit_text", d.fit_text, Value::as_bool),
            text_start: r.get("text_start", d.text_start, |v| one_of(v, &TEXT_STARTS)),
            text_end: r.get("text_end", d.text_end, |v| one_of(v, &TEXT_ENDS)),
            paragraphs: r.get("paragraphs", d.paragraphs, Value::as_bool),
            emoji: r.get("emoji", d.emoji, Value::as_bool),
            emoji_place: r.get("emoji_place", d.emoji_place, |v| one_of(v, &crate::emoji::PLACES)),
            remember_dictations: r.get("remember_dictations", d.remember_dictations, Value::as_bool),
            music: r.get("music", d.music, |v| one_of(v, &crate::music::MODES)),
            beep: r.get("beep", d.beep, Value::as_bool),
            overlay: r.get("overlay", d.overlay, Value::as_bool),
            overlay_position: r.get("overlay_position", d.overlay_position, |v| one_of(v, &POSITIONS)),
            auto_gain: r.get("auto_gain", d.auto_gain, Value::as_bool),
            overlay_theme: r.get("overlay_theme", d.overlay_theme, |v| one_of(v, &THEMES)),
            overlay_size: r.get("overlay_size", d.overlay_size, |v| int_in(v, SIZE_MIN as u64, SIZE_MAX as u64)),
            overlay_margin: r.get("overlay_margin", d.overlay_margin, |v| int_in(v, 0, MARGIN_MAX as u64)),
            overlay_side_margin: r.get("overlay_side_margin", d.overlay_side_margin, |v| int_in(v, 0, MARGIN_MAX as u64)),
            overlay_transparency: r.get("overlay_transparency", d.overlay_transparency, |v| int_in(v, 0, 100)),
            ui_language: r.get("ui_language", d.ui_language, |v| one_of(v, &UI_LANGUAGES)),
            // not the default: that one is for a new user, who has no file
            look: r.get("look", LOOKS[1].into(), |v| one_of(v, &LOOKS)),
            mic_only_recording: r.get("mic_only_recording", d.mic_only_recording, Value::as_bool),
            esc_cancels: r.get("esc_cancels", d.esc_cancels, Value::as_bool),
            records_offer: r.get("records_offer", d.records_offer, Value::as_bool),
            records_speakers: r.get("records_speakers", d.records_speakers, Value::as_bool),
            records_drop_echo: r.get("records_drop_echo", d.records_drop_echo, Value::as_bool),
            records_keep_audio: r.get("records_keep_audio", d.records_keep_audio, Value::as_bool),
            records_live_text: r.get("records_live_text", d.records_live_text, Value::as_bool),
            records_pill_at: r.get("records_pill_at", d.records_pill_at, |v| match v {
                Value::Null => Some(None),
                Value::Array(a) if a.len() == 2 => {
                    let share = |v: &Value| v.as_f64().filter(|x| (0.0..=1.0).contains(x)).map(|x| x as f32);
                    Some(Some((share(&a[0])?, share(&a[1])?)))
                }
                _ => None,
            }),
            records_format: r.get("records_format", d.records_format, |v| one_of(v, &RECORD_FORMATS)),
            records_delete_on_uninstall: r.get("records_delete_on_uninstall", d.records_delete_on_uninstall, Value::as_bool),
            records_model: r.get("records_model", d.records_model, |v| {
                let s = v.as_str()?;
                (!s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).then(|| s.to_string())
            }),
            summary_model: r.get("summary_model", d.summary_model, |v| {
                let s = v.as_str()?;
                s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')).then(|| s.to_string())
            }),
            summary_file: r.get("summary_file", d.summary_file, |v| v.as_str().map(str::to_string)),
            summary_server: r.get("summary_server", d.summary_server, ServerSettings::parse),
            data_dir: r.get("data_dir", d.data_dir, |v| v.as_str().map(|s| s.trim().to_string())),
            data_old: r.get("data_old", d.data_old, |v| v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())),
            records_lang: r.get("records_lang", d.records_lang, |v| {
                let s = v.as_str()?;
                if s.trim().is_empty() {
                    return Some(String::new());
                }
                langs_ok(s).then(|| s.split(',').map(str::trim).collect::<Vec<_>>().join(","))
            }),
            keep_dictations: r.get("keep_dictations", d.keep_dictations, Value::as_bool),
            // up to 1.3.0 one switch, `auto_update`, meant both
            check_updates: r.get("check_updates", doc.get("auto_update").and_then(Value::as_bool).unwrap_or(d.check_updates), Value::as_bool),
            auto_update: r.get("auto_update", d.auto_update, Value::as_bool),
            update_tried: r.get("update_tried", d.update_tried, |v| v.as_str().map(str::to_string)),
            last_seen_version: r.get("last_seen_version", d.last_seen_version, |v| v.as_str().map(str::to_string)),
            doc: Map::new(),
            broken: false,
        };
        // 1.0.0 had no speed setting and wrote its default 4; every later save writes last_seen_version
        let from_1_0 = !doc.contains_key("last_seen_version");
        let beam = if from_1_0 && s.beam == 4 { d.beam } else { s.beam };
        // a file from before fit_text keeps how it pasted, unless it already let the field choose
        let fit_text = if doc.contains_key("fit_text") { s.fit_text } else { s.text_start == "auto" || s.text_end == "auto" };
        (Settings { doc, beam, fit_text, ..s }, bad)
    }

    /// The file's text: what it held, with the known keys set to the fields' values (new keys appended).
    pub fn to_json(&self) -> String {
        let mut m = self.doc.clone();
        let known = [
            ("trigger", json!(self.trigger)),
            ("model", json!(self.model)),
            ("lang", json!(self.lang)),
            ("beam", json!(self.beam)),
            ("threads", if self.threads == AUTO_THREADS { json!("auto") } else { json!(self.threads) }),
            ("input_device", json!(self.input_device)),
            ("min_seconds", json!(self.min_seconds)),
            ("click_seconds", json!(self.click_seconds)),
            ("trailing_space", json!(self.trailing_space)),
            ("fit_text", json!(self.fit_text)),
            ("text_start", json!(self.text_start)),
            ("text_end", json!(self.text_end)),
            ("paragraphs", json!(self.paragraphs)),
            ("emoji", json!(self.emoji)),
            ("emoji_place", json!(self.emoji_place)),
            ("remember_dictations", json!(self.remember_dictations)),
            ("music", json!(self.music)),
            ("beep", json!(self.beep)),
            ("overlay", json!(self.overlay)),
            ("overlay_position", json!(self.overlay_position)),
            ("auto_gain", json!(self.auto_gain)),
            ("overlay_theme", json!(self.overlay_theme)),
            ("overlay_size", json!(self.overlay_size)),
            ("overlay_margin", json!(self.overlay_margin)),
            ("overlay_side_margin", json!(self.overlay_side_margin)),
            ("overlay_transparency", json!(self.overlay_transparency)),
            ("ui_language", json!(self.ui_language)),
            ("look", json!(self.look)),
            ("mic_only_recording", json!(self.mic_only_recording)),
            ("esc_cancels", json!(self.esc_cancels)),
            ("records_offer", json!(self.records_offer)),
            ("records_speakers", json!(self.records_speakers)),
            ("records_drop_echo", json!(self.records_drop_echo)),
            ("records_keep_audio", json!(self.records_keep_audio)),
            ("records_live_text", json!(self.records_live_text)),
            ("records_pill_at", json!(self.records_pill_at.map(|(x, y)| [x, y]))),
            ("records_format", json!(self.records_format)),
            ("records_delete_on_uninstall", json!(self.records_delete_on_uninstall)),
            ("records_model", json!(self.records_model)),
            ("records_lang", json!(self.records_lang)),
            ("summary_model", json!(self.summary_model)),
            ("summary_file", json!(self.summary_file)),
            ("data_dir", json!(self.data_dir)),
            ("data_old", json!(self.data_old)),
            ("keep_dictations", json!(self.keep_dictations)),
            ("check_updates", json!(self.check_updates)),
            ("auto_update", json!(self.auto_update)),
            ("update_tried", json!(self.update_tried)),
            ("last_seen_version", json!(self.last_seen_version)),
        ];
        for (k, v) in known {
            m.insert(k.into(), v);
        }
        if !self.summary_server.untouched() || m.contains_key("summary_server") {
            m.insert("summary_server".into(), self.summary_server.to_json());
        }
        serde_json::to_string_pretty(&Value::Object(m)).expect("a JSON map always serializes") + "\n"
    }

    /// Writes the file through a temporary one (a crash never leaves half a file); a broken old file is kept aside
    /// first as `<name>.broken`, or `<name>.broken-2`, `-3`… when that is taken (an earlier one is never replaced).
    pub fn save(&mut self, path: &Path) -> Result<(), String> {
        if self.broken && path.exists() {
            let aside = (1..)
                .map(|n| path.with_extension(if n == 1 { "json.broken".to_string() } else { format!("json.broken-{n}") }))
                .find(|p| !p.exists())
                .expect("an unbounded range always has a free name");
            move_over(path, &aside).map_err(|e| format!("{}: {e}", aside.display()))?;
        }
        self.broken = false;
        let text = self.to_json();
        // own temporary name: two copies of the program saving at once never share one
        let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
        // the first save of an installed copy makes its settings folder
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::write(&tmp, &text).map_err(|e| format!("{}: {e}", tmp.display()))?;
        // another process (a second copy, a scanner, a sync client) may hold the target for a moment
        let mut last = None;
        for _ in 0..10 {
            match move_over(&tmp, path) {
                Ok(()) => {
                    last = None;
                    break;
                }
                Err(e) => {
                    last = Some(e);
                    std::thread::sleep(std::time::Duration::from_millis(60));
                }
            }
        }
        if let Some(e) = last {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("{}: {e}", path.display()));
        }
        self.doc = match serde_json::from_str(&text) {
            Ok(Value::Object(m)) => m,
            _ => return Err("the written settings do not read back".into()),
        };
        Ok(())
    }

    /// The model file: relative paths count from `dir` (the settings file's folder), or, when nothing is there, from
    /// `exe_dir` (an installed copy keeps its settings above the program's folder).
    pub fn model_path(&self, dir: &Path, exe_dir: &Path) -> PathBuf {
        let p = PathBuf::from(&self.model);
        if p.is_absolute() {
            return p;
        }
        let beside = dir.join(&p);
        if beside.exists() || !exe_dir.join(&p).exists() { beside } else { exe_dir.join(p) }
    }

    /// `langs()` with the program's own language first: the recognizer starts in the first one, so a person who
    /// dictates in two languages starts in the one the program speaks.
    pub fn langs_for_job(&self) -> Vec<String> {
        let own = match texts::from_setting(&self.ui_language) {
            texts::Lang::Uk => "uk",
            texts::Lang::En => "en",
        };
        let mut v: Vec<String> = self.langs().iter().map(|l| l.to_string()).collect();
        if let Some(i) = v.iter().position(|l| l == own) {
            v[..=i].rotate_right(1);
        }
        v
    }

    /// New versions install by themselves.
    pub fn installs_updates(&self) -> bool {
        self.check_updates && self.auto_update
    }

    pub fn langs(&self) -> Vec<&str> {
        self.lang.split(',').map(str::trim).filter(|s| !s.is_empty()).collect()
    }
}

struct Reader<'a> {
    doc: &'a Map<String, Value>,
    bad: &'a mut Vec<String>,
}

impl Reader<'_> {
    /// The value of `key` checked by `ok`; missing → `default` silently, rejected → `default` and a line in `bad`.
    fn get<T>(&mut self, key: &str, default: T, ok: impl FnOnce(&Value) -> Option<T>) -> T {
        let Some(v) = self.doc.get(key) else { return default };
        ok(v).unwrap_or_else(|| {
            self.bad.push(texts::trf("Налаштування «{}»: значення {} не підходить, взято типове.", &[&key, &v]));
            default
        })
    }
}

fn int_in(v: &Value, lo: u64, hi: u64) -> Option<usize> {
    v.as_u64().filter(|n| (lo..=hi).contains(n)).map(|n| n as usize)
}

fn num_in(v: &Value, lo: f64, hi: f64) -> Option<f64> {
    v.as_f64().filter(|n| (lo..=hi).contains(n))
}

/// One language code or several, comma-separated ("uk", "uk,ru").
fn langs_ok(s: &str) -> bool {
    !s.trim().is_empty() && s.split(',').all(|l| !l.trim().is_empty() && l.trim().chars().all(|c| c.is_ascii_alphabetic()))
}

fn one_of(v: &Value, allowed: &[&str]) -> Option<String> {
    v.as_str().filter(|s| allowed.contains(s)).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file as written by hand or by an earlier build.
    const OLD: &str = r#"{
  "trigger": "mouse:x2",
  "model": "F:/Models/stt/tinyasr/en-ru-uk.tzf",
  "lang": "uk",
  "beam": 4,
  "threads": 4,
  "input_device": null,
  "min_seconds": 0.3,
  "click_seconds": 0.3,
  "trailing_space": true,
  "paragraphs": false,
  "beep": false,
  "overlay": true,
  "overlay_position": "bottom-center",
  "auto_gain": true
}
"#;

    #[test]
    fn file_is_read_and_written_back() {
        let (s, bad) = Settings::parse(OLD);
        assert!(bad.is_empty(), "{bad:?}");
        assert_eq!(s.trigger, "mouse:x2");
        assert_eq!(s.model, "F:/Models/stt/tinyasr/en-ru-uk.tzf");
        assert_eq!(s.input_device, None);
        assert!(s.esc_cancels, "a key the old file lacks takes its default");
        assert!(!s.fit_text, "an older file keeps pasting the text as recognized");
        let out = s.to_json();
        assert!(out.find("\"trigger\"").unwrap() < out.find("\"model\"").unwrap(), "order kept");
        assert!(out.contains("\"min_seconds\": 0.3"), "{out}");
    }

    #[test]
    fn records_settings_default_and_round_trip() {
        let (s, bad) = Settings::parse(OLD);
        assert!(bad.is_empty());
        assert!(s.records_offer && s.records_speakers && s.records_drop_echo && !s.records_keep_audio);
        assert_eq!(s.records_format, "md");
        let (mut s, bad) = Settings::parse(r#"{"records_keep_audio": true, "records_live_text": true, "records_format": "txt", "records_speakers": false, "records_drop_echo": false}"#);
        assert!(bad.is_empty(), "{bad:?}");
        assert!(s.records_keep_audio && !s.records_speakers && !s.records_drop_echo);
        assert_eq!(s.records_format, "txt");
        s.records_offer = false;
        let (back, _) = Settings::parse(&s.to_json());
        assert!(!back.records_offer && back.records_keep_audio && !back.records_speakers && !back.records_drop_echo && back.records_live_text);
        assert!(!Settings::default().records_live_text, "off unless turned on");
        let d = Settings::default();
        assert_eq!((d.records_model.as_str(), d.records_langs()), ("tinyasr", "uk"), "the pass as before");
        let (s, bad) = Settings::parse(r#"{"lang": "uk", "records_model": "parakeet-uk", "records_lang": "uk, ru"}"#);
        assert!(bad.is_empty(), "{bad:?}");
        assert_eq!((s.records_model.as_str(), s.records_langs()), ("parakeet-uk", "uk,ru"));
        let again = Settings::parse(&s.to_json()).0;
        assert_eq!((again.records_model, again.records_lang), (s.records_model.clone(), s.records_lang.clone()));
        let (s, bad) = Settings::parse(r#"{"records_model": "../x", "records_lang": "u k"}"#);
        assert_eq!(bad.len(), 2);
        assert_eq!((s.records_model.as_str(), s.records_lang.as_str()), ("tinyasr", ""));
        let (at, bad) = Settings::parse(r#"{"records_pill_at": [0.25, 1]}"#);
        assert!(bad.is_empty() && at.records_pill_at == Some((0.25, 1.0)));
        assert_eq!(Settings::parse(&at.to_json()).0.records_pill_at, Some((0.25, 1.0)));
        let (off, bad) = Settings::parse(r#"{"records_pill_at": [2, 0]}"#);
        assert!(off.records_pill_at.is_none() && bad.len() == 1, "off screen: the corner again");
        assert_eq!(back.records_format, "txt");
        let (s, bad) = Settings::parse(r#"{"records_format": "docx"}"#);
        assert_eq!((s.records_format.as_str(), bad.len()), ("md", 1));
    }

    #[test]
    fn updates_on_unless_turned_off() {
        let (s, _) = Settings::parse(OLD);
        assert!(s.check_updates && s.installs_updates());
        let (mut s, bad) = Settings::parse(r#"{"auto_update": false}"#);
        assert!(bad.is_empty() && !s.auto_update && !s.check_updates, "the one switch up to 1.3.0 meant both");
        s.check_updates = true;
        let s2 = Settings::parse(&s.to_json()).0;
        assert!(s2.check_updates && !s2.installs_updates(), "only looked for");
        let (s3, _) = Settings::parse(r#"{"check_updates": false, "auto_update": true}"#);
        assert!(s3.auto_update && !s3.installs_updates(), "never installed without looking");
        s.auto_update = true;
        assert!(Settings::parse(&s.to_json()).0.auto_update);
        assert_eq!(s.last_seen_version, "", "no version seen yet");
        s.last_seen_version = "1.1.0".into();
        assert_eq!(Settings::parse(&s.to_json()).0.last_seen_version, "1.1.0");
        assert!(!Settings::parse(r#"{"last_seen_version": 3}"#).1.is_empty(), "not a text: reported");
    }

    #[test]
    fn a_file_from_1_0_gets_the_new_default_beam_once() {
        // 1.0.0 had no speed setting: its 4 was the default of the time, not the user's choice
        let (s, bad) = Settings::parse(OLD);
        assert!(bad.is_empty(), "{bad:?}");
        assert_eq!(s.beam, 6);
        // a later file (it always has last_seen_version) keeps the speed picked in the settings
        let mut fast = s;
        fast.beam = 4;
        assert_eq!(Settings::parse(&fast.to_json()).0.beam, 4);
        assert_eq!(Settings::parse(r#"{"beam": 8}"#).0.beam, 8, "only the old default moves");
    }

    #[test]
    fn threads_four_by_default_or_auto() {
        let (s, _) = Settings::parse(OLD);
        assert_eq!((s.threads, s.cpu_threads()), (4, 4));
        let (mut s, bad) = Settings::parse(r#"{"threads": "auto"}"#);
        assert!(bad.is_empty(), "{bad:?}");
        assert_eq!(s.threads, AUTO_THREADS);
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        assert_eq!(s.cpu_threads(), (cores / 2).clamp(2, 8), "half the PC's cores, 2 to 8");
        assert_eq!(serde_json::from_str::<Value>(&s.to_json()).unwrap()["threads"], json!("auto"));
        s.threads = 6;
        assert_eq!(serde_json::from_str::<Value>(&s.to_json()).unwrap()["threads"], json!(6));
        let (s, bad) = Settings::parse(r#"{"threads": "fast"}"#);
        assert_eq!((s.threads, bad.len()), (4, 1));
    }

    #[test]
    fn records_stay_after_uninstall_unless_asked() {
        let (s, _) = Settings::parse(OLD);
        assert!(!s.records_delete_on_uninstall, "kept unless the user turned it on");
        let (mut s, bad) = Settings::parse(r#"{"records_delete_on_uninstall": true}"#);
        assert!(bad.is_empty() && s.records_delete_on_uninstall);
        s.records_delete_on_uninstall = false;
        assert!(!Settings::parse(&s.to_json()).0.records_delete_on_uninstall);
    }

    #[test]
    fn bad_value_falls_back() {
        let (s, bad) = Settings::parse(r#"{"beam": 99, "overlay_position": "middle", "beep": "yes", "lang": "", "threads": 2, "trigger": "mouse:x9"}"#);
        assert_eq!(s.beam, 6);
        assert_eq!(s.overlay_position, "bottom-center");
        assert!(!s.beep);
        assert_eq!(s.lang, "uk");
        assert_eq!(s.trigger, "");
        assert_eq!(s.threads, 2, "good values next to bad ones are kept");
        assert_eq!(bad.len(), 5, "{bad:?}");
        assert!(bad.iter().any(|b| b.contains("«beam»") && b.contains("99")), "{bad:?}");
    }

    #[test]
    fn unknown_key_kept() {
        let (mut s, bad) = Settings::parse(r#"{"my_note": {"a": 1}, "beam": 4}"#);
        assert!(bad.is_empty());
        s.beam = 6;
        let out = s.to_json();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["my_note"], json!({"a": 1}));
        assert_eq!(v["beam"], json!(6));
        assert!(out.starts_with("{\n  \"my_note\""), "unknown key stays where it was: {out}");
    }

    #[test]
    fn the_server_is_kept_with_what_a_later_version_adds() {
        let text = r#"{"summary_server": {"v": 2, "service": "claude", "models": {"claude": {"id": "м \"1\" \\"}}, "later": [1]}, "beam": 5}"#;
        let (s, bad) = Settings::parse(text);
        assert!(bad.is_empty() && s.summary_server.target().is_some_and(|t| t.model == "м \"1\" \\"), "{bad:?}");
        let out: Value = serde_json::from_str(&s.to_json()).unwrap();
        assert_eq!((&out["summary_server"]["later"], &out["summary_server"]["service"], &out["beam"]), (&json!([1]), &json!("claude"), &json!(5)));
        assert!(!Settings::parse("{}").0.to_json().contains("summary_server"), "nothing connected, nothing written");
        let (s, bad) = Settings::parse(r#"{"summary_server": "x", "beam": 5}"#);
        assert_eq!((s.summary_server.untouched(), bad.len(), s.beam), (true, 1, 5));
    }

    #[test]
    fn broken_file_gives_defaults_and_is_kept_aside_on_save() {
        let dir = std::env::temp_dir().join(format!("tinyasr-settings-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        std::fs::write(&path, "{ not json").unwrap();
        let (mut s, bad) = Settings::load(&path).unwrap();
        assert_eq!(bad.len(), 1);
        assert_eq!(s.beam, 6);
        s.beep = true;
        s.save(&path).unwrap();
        assert_eq!(std::fs::read_to_string(path.with_extension("json.broken")).unwrap(), "{ not json");
        let (again, bad) = Settings::load(&path).unwrap();
        assert!(bad.is_empty() && again.beep);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn every_broken_file_is_kept() {
        let dir = std::env::temp_dir().join(format!("movo-test-broken-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        for text in ["{ first", "{ second", "{ third"] {
            std::fs::write(&path, text).unwrap();
            let (mut s, _) = Settings::load(&path).unwrap();
            s.save(&path).unwrap();
        }
        let kept: Vec<_> = ["json.broken", "json.broken-2", "json.broken-3"]
            .iter()
            .map(|e| std::fs::read_to_string(path.with_extension(e)).unwrap_or_default())
            .collect();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(kept, ["{ first", "{ second", "{ third"]);
    }

    /// Another program holding the file without sharing (a sync client, a scan at logon).
    fn hold(path: &Path) -> std::fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().read(true).share_mode(0).open(path).unwrap()
    }

    #[test]
    fn a_file_held_for_a_moment_is_waited_for() {
        let dir = std::env::temp_dir().join(format!("movo-test-held-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        std::fs::write(&path, r#"{"lang": "en,uk", "beep": true}"#).unwrap();
        let lock = hold(&path);
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(500));
            drop(lock);
        });
        let r = Settings::load(&path);
        release.join().unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let (s, bad) = r.unwrap();
        assert!(bad.is_empty() && s.beep && s.lang == "en,uk", "the user's settings, not the defaults");
    }

    #[test]
    fn a_file_held_for_long_is_an_error_not_the_defaults() {
        let dir = std::env::temp_dir().join(format!("movo-test-held-long-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        let text = r#"{"lang": "en,uk"}"#;
        std::fs::write(&path, text).unwrap();
        let lock = hold(&path);
        let r = Settings::load(&path);
        drop(lock);
        let after = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(r.is_err(), "{r:?}");
        assert_eq!(after, text, "the file is left as it was");
    }

    /// Where the installed copy keeps its settings: %LocalAppData% may be encrypted, and there a plain rename fails.
    #[test]
    fn saves_twice_in_local_app_data() {
        let Some(base) = std::env::var_os("LOCALAPPDATA") else { return };
        let dir = PathBuf::from(base).join(format!("movo-test-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        let mut s = Settings::default();
        let first = s.save(&path);
        s.beep = !s.beep;
        let second = s.save(&path);
        let (again, _) = Settings::load(&path).unwrap();
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        std::fs::remove_dir_all(&dir).unwrap();
        first.unwrap();
        second.unwrap();
        assert_eq!(again.beep, s.beep);
        assert_eq!(left, [FILE], "no temporary file left");
    }

    /// Every file a start may find × what follows it. The old one has the keys 1.6.0 writes.
    #[test]
    fn a_new_user_gets_the_brand_look_and_an_old_file_keeps_windows() {
        let old = |look: Option<Value>| {
            let Ok(Value::Object(mut m)) = serde_json::from_str(&Settings { trigger: "mouse:x2".into(), beep: true, ..Settings::default() }.to_json()) else { panic!() };
            assert!(m.remove("look").is_some());
            m.insert("a_later_key".into(), json!("C:\\Дім \"«»'"));
            if let Some(v) = look {
                m.insert("look".into(), v);
            }
            Value::Object(m).to_string()
        };
        // (the file, the look, problems told)
        let files = [
            (None, "brand", 0),
            (Some(old(None)), "windows", 0),
            (Some(OLD.to_string()), "windows", 0),
            (Some("{}".into()), "windows", 0),
            (Some("{ not json".into()), "windows", 1),
            (Some(String::new()), "windows", 1),
            (Some(old(Some(json!("brand")))), "brand", 0),
            (Some(old(Some(json!("windows")))), "windows", 0),
            (Some(old(Some(json!("glass")))), "windows", 1),
            (Some(old(Some(json!("Brand")))), "windows", 1),
            (Some(old(Some(json!("")))), "windows", 1),
            (Some(old(Some(json!(0)))), "windows", 1),
            (Some(old(Some(json!(true)))), "windows", 1),
            (Some(old(Some(Value::Null))), "windows", 1),
            (Some(old(Some(json!(["brand"])))), "windows", 1),
            (Some(old(Some(json!({"look": "brand"})))), "windows", 1),
        ];
        let dir = std::env::temp_dir().join(format!("movo-test-look-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        for (file, look, told) in files {
            let what = file.clone().unwrap_or_else(|| "no file".into());
            let _ = std::fs::remove_file(&path);
            if let Some(f) = &file {
                std::fs::write(&path, f).unwrap();
            }
            let had: Map<String, Value> = file.and_then(|f| serde_json::from_str(&f).ok()).unwrap_or_default();
            // the first start: read, and written as it is
            let (mut s, bad) = Settings::load(&path).unwrap();
            assert_eq!((s.look.as_str(), bad.len()), (look, told), "{what}");
            s.save(&path).unwrap();
            // the second start, and another setting changed there
            let (mut s, bad) = Settings::load(&path).unwrap();
            assert_eq!((s.look.as_str(), bad.len()), (look, 0), "the second start: {what}");
            s.beep = !s.beep;
            s.save(&path).unwrap();
            assert_eq!(Settings::load(&path).unwrap().0.look, look, "another setting changed: {what}");
            let now: Map<String, Value> = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            for (k, v) in had.iter().filter(|(k, _)| !["look", "beep", "beam"].contains(&k.as_str())) {
                assert_eq!(now.get(k), Some(v), "{k} stays: {what}");
            }
            // the other one is chosen
            for l in LOOKS {
                s.look = l.into();
                s.save(&path).unwrap();
                let (read, bad) = Settings::load(&path).unwrap();
                assert_eq!((read.look.as_str(), bad.len()), (l, 0), "{l} chosen: {what}");
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn missing_file_gives_defaults() {
        let (s, bad) = Settings::load(Path::new("Z:/surely/not/here/movo.json")).unwrap();
        assert!(bad.is_empty());
        assert_eq!(s, Settings::default());
    }

    #[test]
    fn installed_copies_keep_settings_outside_the_install_folder() {
        let base = std::env::temp_dir().join(format!("movo-test-installed-{}", std::process::id()));
        let (root, user) = (base.join("movo"), base.join("AppData/Movo"));
        let current = root.join("current");
        std::fs::create_dir_all(current.join("models")).unwrap();
        // a folder named current without Update.exe beside it is an ordinary folder
        assert_eq!(records::place::settings_dir_with(&current, Some(user.clone())), current);
        std::fs::write(root.join("Update.exe"), b"").unwrap();
        assert_eq!(records::place::settings_dir_with(&current, Some(user.clone())), user, "a new Setup run and an uninstall remove the install folder");
        assert_eq!(records::place::settings_dir_with(&current, None), root, "no user folder known: above the program, which updates keep");
        // the model shipped with the program is found from the settings elsewhere
        std::fs::write(current.join("models/m.tzf"), b"").unwrap();
        let s = Settings { model: "models/m.tzf".into(), ..Settings::default() };
        assert_eq!(s.model_path(&user, &current), current.join("models/m.tzf"));
        // one beside the settings comes first
        std::fs::create_dir_all(user.join("models")).unwrap();
        std::fs::write(user.join("models/m.tzf"), b"").unwrap();
        assert_eq!(s.model_path(&user, &current), user.join("models/m.tzf"));
        // the portable zip keeps them with itself
        std::fs::write(root.join(".portable"), b"").unwrap();
        assert_eq!(records::place::settings_dir_with(&current, Some(user.clone())), root);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn the_first_save_makes_the_settings_folder() {
        let base = std::env::temp_dir().join(format!("movo-test-first-save-{}", std::process::id()));
        let path = base.join("AppData/Movo").join(FILE);
        let r = Settings::default().save(&path);
        let made = path.is_file();
        let _ = std::fs::remove_dir_all(&base);
        assert_eq!(r, Ok(()));
        assert!(made);
    }

    #[test]
    fn settings_kept_above_the_program_are_taken_over_once() {
        let base = std::env::temp_dir().join(format!("movo-test-take-over-{}", std::process::id()));
        let (root, user) = (base.join("movo"), base.join("AppData/Movo"));
        let current = root.join("current");
        std::fs::create_dir_all(&current).unwrap();
        std::fs::write(root.join("Update.exe"), b"").unwrap();
        let (old, new) = (root.join(FILE), user.join(FILE));
        let text = r#"{"trigger": "mouse:x2", "lang": "en,uk", "my_note": 1}"#;
        std::fs::write(&old, text).unwrap();
        let first = take_over_old(&current, &new);
        let copied = std::fs::read_to_string(&new).ok();
        std::fs::write(&new, r#"{"trigger": "key:135"}"#).unwrap();
        let second = take_over_old(&current, &new);
        let kept = std::fs::read_to_string(&new).unwrap();
        let left: Vec<_> = std::fs::read_dir(&user).unwrap().map(|e| e.unwrap().file_name()).collect();
        let _ = std::fs::remove_dir_all(&base);
        assert_eq!(first, Ok(true));
        assert_eq!(copied.as_deref(), Some(text), "the whole file, unknown keys included");
        assert_eq!(second, Ok(false));
        assert_eq!(kept, r#"{"trigger": "key:135"}"#, "settings made in the new place are never replaced");
        assert_eq!(left, [FILE], "no temporary file left");
    }

    #[test]
    fn pill_size_and_margin() {
        let (s, bad) = Settings::parse(r#"{"overlay_size": 120, "overlay_margin": 0}"#);
        assert!(bad.is_empty(), "{bad:?}");
        assert_eq!((s.overlay_size, s.overlay_margin), (120, 0));
        let (s, bad) = Settings::parse(r#"{"overlay_size": 20, "overlay_margin": -5}"#);
        assert_eq!((s.overlay_size, s.overlay_margin), (100, 140), "out of range: defaults");
        assert_eq!(Settings::parse(r#"{"overlay_transparency": 80}"#).0.overlay_transparency, 80);
        assert_eq!(Settings::parse(r#"{"overlay_transparency": 101}"#).0.overlay_transparency, 50);
        assert_eq!(Settings::parse(r#"{"ui_language": "en"}"#).0.ui_language, "en");
        assert_eq!(Settings::parse(r#"{"ui_language": "fr"}"#).0.ui_language, "auto");
        assert_eq!(bad.len(), 2, "{bad:?}");
        let out = Settings::default().to_json();
        assert!(out.contains("\"overlay_size\": 100") && out.contains("\"overlay_margin\": 140"), "{out}");
    }

    #[test]
    fn job_langs_start_with_the_program_language() {
        let (s, _) = Settings::parse(r#"{"lang": "en,uk", "ui_language": "uk"}"#);
        assert_eq!(s.langs_for_job(), ["uk", "en"]);
        let (s, _) = Settings::parse(r#"{"lang": "en,uk", "ui_language": "en"}"#);
        assert_eq!(s.langs_for_job(), ["en", "uk"]);
        let (s, _) = Settings::parse(r#"{"lang": "ru,uk,en", "ui_language": "uk"}"#);
        assert_eq!(s.langs_for_job(), ["uk", "ru", "en"]);
    }

    #[test]
    fn langs_split() {
        let (s, _) = Settings::parse(r#"{"lang": "uk, ru"}"#);
        assert_eq!(s.lang, "uk,ru");
        assert_eq!(s.langs(), ["uk", "ru"]);
    }
}
