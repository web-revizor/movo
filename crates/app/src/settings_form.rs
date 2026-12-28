//! Settings ↔ what the settings window shows: lists of choices people read, indices into them, and back.

use input::Trigger;
use settings_window::Form;
use texts::{tr, trf};

use crate::text_edges::{TEXT_ENDS, TEXT_STARTS};
use crate::settings::{AUTO_THREADS, LOOKS, MARGIN_MAX, POSITIONS, RECORD_FORMATS, SIZE_MAX, SIZE_MIN, Settings, THEMES, UI_LANGUAGES};

/// The pill's places in the window's order (top row left to right, then the bottom row).
const SCREEN_ORDER: [&str; 6] = ["top-left", "top-center", "top-right", "bottom-left", "bottom-center", "bottom-right"];
pub fn default_device() -> String {
    tr("Як у Windows").into()
}

fn lang_name(code: &str) -> String {
    match code {
        "uk" => tr("українська").into(),
        "en" => tr("англійська").into(),
        "ru" => tr("російська").into(),
        "pl" => tr("польська").into(),
        "de" => tr("німецька").into(),
        other => other.into(),
    }
}

/// "Українська", "Українська й англійська", "Українська, англійська й російська".
pub fn langs_label(codes: &[String]) -> String {
    let names: Vec<String> = codes.iter().map(|c| lang_name(c)).collect();
    let s = match names.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => trf("{} й {}", &[&rest.join(", "), last]),
    };
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// What the settings call the search width `beam`.
pub fn speed_label(beam: usize) -> String {
    let (_, names, at) = with_current(BEAMS.to_vec(), speeds(), beam);
    names.get(at).cloned().unwrap_or_default()
}

fn speeds() -> Vec<String> {
    vec![tr("Швидше").into(), tr("Звичайно").into(), tr("Точніше").into()]
}

/// Every choice of languages the model offers: one language each first, then the mixes.
pub fn lang_choices(model: &[String]) -> Vec<Vec<String>> {
    let n = model.len().min(8);
    let mut out: Vec<Vec<String>> = (1u32..1 << n).map(|m| (0..n).filter(|i| m >> i & 1 == 1).map(|i| model[i].clone()).collect()).collect();
    out.sort_by_key(|v: &Vec<String>| v.len());
    out
}

#[derive(Clone)]
pub struct Lists {
    /// language choices as codes, in the window's order
    pub langs: Vec<Vec<String>>,
    /// the records' language choices: None «Як для диктування», then the same as `langs`
    pub records_langs: Vec<Option<Vec<String>>>,
    /// microphone names, the first one being the Windows default
    pub devices: Vec<Option<String>>,
    /// `threads` values: AUTO_THREADS, then 1 to the PC's cores
    pub threads: Vec<usize>,
    /// `beam` values: faster, usual, more accurate
    pub beams: Vec<usize>,
    /// `click_seconds` values, ms
    pub clicks: Vec<usize>,
    /// `min_seconds` values, ms
    pub shortest: Vec<usize>,
}

const BEAMS: [usize; 3] = [4, 6, 8];
const CLICKS_MS: [usize; 4] = [200, 300, 500, 800];
const SHORTEST_MS: [usize; 4] = [100, 300, 500, 1000];

/// `ms` as seconds in the window's language: «0,3 с», «0.3 s».
fn secs(ms: usize) -> String {
    let n = if ms.is_multiple_of(100) { format!("{:.1}", ms as f64 / 1000.0) } else { format!("{:.2}", ms as f64 / 1000.0) };
    let n = if texts::current() == texts::Lang::Uk { n.replace('.', ",") } else { n };
    trf("{} с", &[&n])
}

/// `values` (ms) with `current` among them, labelled in seconds.
fn ms_choices(values: &[usize], current: f64) -> (Vec<usize>, Vec<String>, usize) {
    let (values, _, i) = with_current(values.to_vec(), vec![String::new(); values.len()], (current * 1000.0).round() as usize);
    let labels = values.iter().map(|v| secs(*v)).collect();
    (values, labels, i)
}

/// The choices with `current` among them: added at the end, labelled by its number, when the file holds another value.
fn with_current(mut values: Vec<usize>, mut labels: Vec<String>, current: usize) -> (Vec<usize>, Vec<String>, usize) {
    let i = values.iter().position(|v| *v == current).unwrap_or_else(|| {
        values.push(current);
        labels.push(current.to_string());
        values.len() - 1
    });
    (values, labels, i)
}

/// The place of its look in `LOOKS`, as the windows take it (`settings_window::look::wear`).
pub fn look(s: &Settings) -> usize {
    LOOKS.iter().position(|l| *l == s.look).unwrap_or(settings_window::look::WINDOWS)
}

/// The form for `s`; `model`: the languages the model knows; `devices`: microphone names now; `autostart`: whether
/// this copy starts with Windows.
pub fn form(s: &Settings, model: &[String], devices: &[String], autostart: bool) -> (Form, Lists) {
    let mut langs = lang_choices(model);
    let mut current: Vec<String> = s.langs().iter().map(|l| l.to_string()).collect();
    current.sort_by_key(|c| model.iter().position(|m| m == c).unwrap_or(usize::MAX));
    let lang = langs.iter().position(|l| *l == current).unwrap_or_else(|| {
        langs.push(current.clone()); // kept as it is, even if the model does not list it
        langs.len() - 1
    });
    let mut records_langs: Vec<Option<Vec<String>>> = std::iter::once(None).chain(lang_choices(model).into_iter().map(Some)).collect();
    let records_lang = if s.records_lang.is_empty() {
        0
    } else {
        let mut now: Vec<String> = s.records_lang.split(',').map(|l| l.trim().to_string()).collect();
        now.sort_by_key(|c| model.iter().position(|m| m == c).unwrap_or(usize::MAX));
        records_langs.iter().position(|l| l.as_ref() == Some(&now)).unwrap_or_else(|| {
            records_langs.push(Some(now));
            records_langs.len() - 1
        })
    };
    let mut devs: Vec<Option<String>> = std::iter::once(None).chain(devices.iter().cloned().map(Some)).collect();
    let device = match &s.input_device {
        None => 0,
        Some(d) => devs.iter().position(|x| x.as_deref() == Some(d)).unwrap_or_else(|| {
            devs.push(Some(d.clone())); // not plugged in now: still the chosen one
            devs.len() - 1
        }),
    };
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let (threads, threads_list, thread) = with_current(
        std::iter::once(AUTO_THREADS).chain(1..=cores).collect(),
        std::iter::once(tr("Авто").to_string()).chain((1..=cores).map(|n| n.to_string())).collect(),
        s.threads,
    );
    let (beams, speeds, speed) = with_current(BEAMS.to_vec(), speeds(), s.beam);
    let (clicks, click_list, click) = ms_choices(&CLICKS_MS, s.click_seconds);
    let (shortest, shortest_list, shortest_i) = ms_choices(&SHORTEST_MS, s.min_seconds);
    let f = Form {
        click_list,
        click,
        shortest_list,
        shortest: shortest_i,
        threads_list,
        threads: thread,
        speeds,
        speed,
        trigger: s.trigger.clone(),
        trigger_label: Trigger::parse(&s.trigger).map(|t| t.describe()).unwrap_or_default(),
        esc_cancels: s.esc_cancels,
        keep_dictations: s.keep_dictations,
        langs: langs.iter().map(|l| langs_label(l)).collect(),
        lang,
        trailing_space: s.trailing_space,
        fit_text: s.fit_text,
        text_starts: vec![tr("Як розпізнано").into(), tr("Автоматично").into(), tr("Велика").into(), tr("Маленька").into()],
        text_start: TEXT_STARTS.iter().position(|v| *v == s.text_start).unwrap_or(0),
        text_ends: vec![tr("Як розпізнано").into(), tr("Автоматично").into(), tr("Крапка").into(), tr("Без крапки").into()],
        text_end: TEXT_ENDS.iter().position(|v| *v == s.text_end).unwrap_or(0),
        paragraphs: s.paragraphs,
        emoji: s.emoji,
        emoji_places: vec![tr("Після речень").into(), tr("У кінці").into()],
        emoji_place: crate::emoji::PLACES.iter().position(|v| *v == s.emoji_place).unwrap_or(0),
        remember: s.remember_dictations,
        music_list: vec![tr("Не чіпати").into(), tr("Робити тихішою").into(), tr("Ставити на паузу").into()],
        music: crate::music::MODES.iter().position(|v| *v == s.music).unwrap_or(0),
        auto_gain: s.auto_gain,
        devices: devs.iter().map(|d| d.clone().unwrap_or_else(default_device)).collect(),
        device,
        mic_only: s.mic_only_recording,
        beep: s.beep,
        overlay: s.overlay,
        position: SCREEN_ORDER.iter().position(|p| *p == s.overlay_position).unwrap_or(4),
        theme: THEMES.iter().position(|t| *t == s.overlay_theme).unwrap_or(0),
        size: s.overlay_size,
        margin: s.overlay_margin,
        side_margin: s.overlay_side_margin,
        transparency: s.overlay_transparency,
        ui_lang: UI_LANGUAGES.iter().position(|l| *l == s.ui_language).unwrap_or(0),
        look: look(s),
        autostart,
        // the caller fills in the screen the pill shows on
        screen_w: 0.0,
        screen_h: 0.0,
        records_offer: s.records_offer,
        records_speakers: s.records_speakers,
        records_drop_echo: s.records_drop_echo,
        records_keep_audio: s.records_keep_audio,
        records_live_text: s.records_live_text,
        record_formats: crate::records_ui::formats(),
        record_format: RECORD_FORMATS.iter().position(|f| *f == s.records_format).unwrap_or(0),
        records_delete_on_uninstall: s.records_delete_on_uninstall,
        records_model: s.records_model.clone(),
        records_langs: records_langs
            .iter()
            .map(|l| l.as_ref().map_or_else(|| tr("Як для диктування").to_string(), |l| langs_label(l)))
            .collect(),
        records_lang,
        check_updates: s.check_updates,
        auto_update: s.auto_update,
    };
    (f, Lists { langs, records_langs, devices: devs, threads, beams, clicks, shortest })
}

/// `s` changed to what the form holds (the start-with-Windows choice is not a setting: the caller applies it).
pub fn apply(f: &Form, lists: &Lists, s: &mut Settings) {
    if !f.trigger.is_empty() {
        s.trigger = f.trigger.clone();
    }
    s.esc_cancels = f.esc_cancels;
    s.keep_dictations = f.keep_dictations;
    if let Some(l) = lists.langs.get(f.lang) {
        // the same languages keep the order the file gives them
        let mut now: Vec<&str> = s.langs();
        let mut chosen: Vec<&str> = l.iter().map(String::as_str).collect();
        now.sort_unstable();
        chosen.sort_unstable();
        if now != chosen {
            s.lang = l.join(",");
        }
    }
    s.trailing_space = f.trailing_space;
    s.fit_text = f.fit_text;
    if let Some(v) = TEXT_STARTS.get(f.text_start) {
        s.text_start = v.to_string();
    }
    if let Some(v) = TEXT_ENDS.get(f.text_end) {
        s.text_end = v.to_string();
    }
    s.paragraphs = f.paragraphs;
    s.emoji = f.emoji;
    if let Some(v) = crate::emoji::PLACES.get(f.emoji_place) {
        s.emoji_place = v.to_string();
    }
    s.remember_dictations = f.remember;
    if let Some(v) = crate::music::MODES.get(f.music) {
        s.music = v.to_string();
    }
    s.auto_gain = f.auto_gain;
    if let Some(d) = lists.devices.get(f.device) {
        s.input_device = d.clone();
    }
    s.mic_only_recording = f.mic_only;
    s.beep = f.beep;
    s.overlay = f.overlay;
    if let Some(p) = SCREEN_ORDER.get(f.position).filter(|p| POSITIONS.contains(p)) {
        s.overlay_position = p.to_string();
    }
    if let Some(t) = THEMES.get(f.theme) {
        s.overlay_theme = t.to_string();
    }
    s.overlay_size = f.size.clamp(SIZE_MIN, SIZE_MAX);
    s.overlay_margin = f.margin.min(MARGIN_MAX);
    s.overlay_side_margin = f.side_margin.min(MARGIN_MAX);
    s.overlay_transparency = f.transparency.min(100);
    if let Some(l) = UI_LANGUAGES.get(f.ui_lang) {
        s.ui_language = l.to_string();
    }
    if let Some(l) = LOOKS.get(f.look) {
        s.look = l.to_string();
    }
    s.records_offer = f.records_offer;
    s.records_speakers = f.records_speakers;
    s.records_drop_echo = f.records_drop_echo;
    s.records_keep_audio = f.records_keep_audio;
    s.records_live_text = f.records_live_text;
    // records_format is the last one a record was saved in: set by saving one, never by this form
    s.records_delete_on_uninstall = f.records_delete_on_uninstall;
    if !f.records_model.is_empty() {
        s.records_model = f.records_model.clone();
    }
    if let Some(l) = lists.records_langs.get(f.records_lang) {
        s.records_lang = l.as_ref().map(|l| l.join(",")).unwrap_or_default();
    }
    s.check_updates = f.check_updates;
    s.auto_update = f.auto_update;
    if let Some(t) = lists.threads.get(f.threads) {
        s.threads = *t;
    }
    if let Some(b) = lists.beams.get(f.speed) {
        s.beam = *b;
    }
    if let Some(c) = lists.clicks.get(f.click) {
        s.click_seconds = *c as f64 / 1000.0;
    }
    if let Some(m) = lists.shortest.get(f.shortest) {
        s.min_seconds = *m as f64 / 1000.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(change: impl FnOnce(&mut Settings)) -> Settings {
        let mut s = Settings::default();
        change(&mut s);
        s
    }

    fn model() -> Vec<String> {
        vec!["en".into(), "ru".into(), "uk".into()]
    }

    #[test]
    fn unchanged_form_gives_the_same_settings() {
        let s = settings(|s| {
            s.trigger = "mouse:x2".into();
            s.lang = "uk,en".into();
            s.input_device = Some("USB".into());
            s.overlay_position = "top-right".into();
            s.overlay_theme = "dark".into();
            s.beep = true;
        });
        let (f, lists) = form(&s, &model(), &["USB".into(), "Laptop".into()], false);
        let mut back = s.clone();
        apply(&f, &lists, &mut back);
        assert_eq!(back, s);
        assert_eq!(f.trigger_label, Trigger::parse("mouse:x2").unwrap().describe());
        assert_eq!((f.position, f.theme, f.device), (2, 2, 1));
        assert_eq!(f.langs[f.lang], "Англійська й українська");
    }

    #[test]
    fn choices_read_as_words() {
        let ch = lang_choices(&model());
        assert_eq!(ch.len(), 7);
        assert_eq!(ch[0], vec!["en".to_string()]);
        assert_eq!(langs_label(&ch[6]), "Англійська, російська й українська");
        let (f, _) = form(&settings(|s| s.lang = "uk".into()), &model(), &[], false);
        assert_eq!(f.langs[f.lang], "Українська");
        assert_eq!(f.devices, vec![default_device()]);
    }

    #[test]
    fn missing_choices_are_kept() {
        // a microphone that is unplugged now and a language the model does not list stay chosen
        let s = settings(|s| {
            s.lang = "xx".into();
            s.input_device = Some("Gone".into());
        });
        let (f, lists) = form(&s, &model(), &["USB".into()], false);
        assert_eq!(f.devices[f.device], "Gone");
        assert_eq!(f.langs[f.lang], "Xx");
        let mut back = s.clone();
        apply(&f, &lists, &mut back);
        assert_eq!((back.lang.as_str(), back.input_device.as_deref()), ("xx", Some("Gone")));
    }

    #[test]
    fn changes_reach_the_settings() {
        let s = settings(|s| {
            s.trigger = "mouse:x2".into();
            s.lang = "uk".into();
        });
        let (mut f, lists) = form(&s, &model(), &["USB".into()], false);
        f.trigger = "key:124".into();
        f.lang = lists.langs.iter().position(|l| *l == ["en".to_string(), "uk".to_string()]).unwrap();
        f.device = 1;
        f.position = 0;
        f.theme = 1;
        f.beep = !s.beep;
        let mut back = s.clone();
        apply(&f, &lists, &mut back);
        assert_eq!(back.trigger, "key:124");
        assert_eq!(back.lang, "en,uk");
        assert_eq!(back.input_device.as_deref(), Some("USB"));
        assert_eq!((back.overlay_position.as_str(), back.overlay_theme.as_str()), ("top-left", "light"));
        assert_eq!(back.beep, !s.beep);
    }

    #[test]
    fn pill_size_and_margin_reach_the_settings_within_range() {
        let s = settings(|_| {});
        let (mut f, lists) = form(&s, &model(), &[], false);
        assert_eq!((f.size, f.margin, f.side_margin), (100, 140, 30));
        f.size = 130;
        f.margin = 200;
        f.side_margin = 80;
        let mut back = s.clone();
        apply(&f, &lists, &mut back);
        assert_eq!((back.overlay_size, back.overlay_margin, back.overlay_side_margin), (130, 200, 80));
        f.transparency = 70;
        f.ui_lang = 2;
        f.size = 500;
        f.margin = 5000;
        f.side_margin = 5000;
        apply(&f, &lists, &mut back);
        assert_eq!((back.overlay_size, back.overlay_margin, back.overlay_side_margin, back.overlay_transparency), (SIZE_MAX, MARGIN_MAX, MARGIN_MAX, 70));
        assert_eq!(back.ui_language, "en");
    }

    #[test]
    fn the_look_goes_to_the_window_and_back() {
        assert_eq!((LOOKS[settings_window::look::BRAND], LOOKS[settings_window::look::WINDOWS]), ("brand", "windows"));
        for (i, l) in LOOKS.iter().enumerate() {
            let s = settings(|s| s.look = l.to_string());
            let (mut f, lists) = form(&s, &model(), &[], false);
            assert_eq!(f.look, i);
            let mut back = s.clone();
            apply(&f, &lists, &mut back);
            assert_eq!(back.look, *l, "another setting saved keeps it");
            f.look = 1 - i;
            apply(&f, &lists, &mut back);
            assert_eq!(back.look, LOOKS[1 - i]);
        }
    }

    #[test]
    fn speed_settings_reach_the_settings() {
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        let s = settings(|_| {});
        let (mut f, lists) = form(&s, &model(), &[], false);
        assert_eq!(f.threads_list.len(), cores + 1, "Авто, then 1 to the PC's cores");
        assert_eq!(f.threads_list[0], tr("Авто"));
        assert_eq!((lists.threads[f.threads], lists.beams[f.speed]), (4, 6), "4 threads, the usual speed");
        assert_eq!(f.speeds, vec![tr("Швидше").to_string(), tr("Звичайно").into(), tr("Точніше").into()]);
        (f.threads, f.speed) = (0, 0);
        let mut back = s.clone();
        apply(&f, &lists, &mut back);
        assert_eq!((back.threads, back.beam), (crate::settings::AUTO_THREADS, 4));
        f.speed = 2;
        apply(&f, &lists, &mut back);
        assert_eq!(back.beam, 8);

        // values written by hand outside the lists stay until changed in the window
        let odd = settings(|s| (s.threads, s.beam) = (cores + 8, 12));
        let (f, lists) = form(&odd, &model(), &[], false);
        assert_eq!((f.threads_list[f.threads].as_str(), f.speeds[f.speed].as_str()), (format!("{}", cores + 8).as_str(), "12"));
        let mut back = odd.clone();
        apply(&f, &lists, &mut back);
        assert_eq!((back.threads, back.beam), (cores + 8, 12));
    }

    #[test]
    fn press_timings_reach_the_settings_and_odd_values_stay() {
        texts::set(texts::Lang::Uk);
        let s = settings(|_| {});
        let (mut f, lists) = form(&s, &model(), &[], false);
        assert_eq!((f.click_list[f.click].as_str(), f.shortest_list[f.shortest].as_str()), ("0,3 с", "0,3 с"), "the defaults");
        (f.click, f.shortest) = (2, 3);
        let mut back = s.clone();
        apply(&f, &lists, &mut back);
        assert_eq!((back.click_seconds, back.min_seconds), (0.5, 1.0));
        // a value set in the file is offered as it is and kept on save
        let odd = settings(|s| s.click_seconds = 0.35);
        let (f, lists) = form(&odd, &model(), &[], false);
        assert_eq!(f.click_list[f.click], "0,35 с", "its own label, not the same as 0,3 с");
        let mut back = odd.clone();
        apply(&f, &lists, &mut back);
        assert_eq!(back.click_seconds, 0.35);
    }

    #[test]
    fn text_start_and_end_reach_the_settings() {
        let s = settings(|_| {});
        let (mut f, lists) = form(&s, &model(), &[], false);
        assert_eq!((f.text_start, f.text_end), (0, 0), "as recognized by default");
        assert_eq!((f.text_starts.len(), f.text_ends.len()), (TEXT_STARTS.len(), TEXT_ENDS.len()));
        for (start, end, want) in [(3, 2, ("small", "period")), (1, 1, ("auto", "auto")), (0, 3, ("as-heard", "none"))] {
            (f.text_start, f.text_end) = (start, end);
            let mut back = s.clone();
            apply(&f, &lists, &mut back);
            assert_eq!((back.text_start.as_str(), back.text_end.as_str()), want);
        }
    }

    #[test]
    fn update_switch_reaches_the_settings() {
        let s = settings(|_| {});
        let (mut f, lists) = form(&s, &model(), &[], false);
        assert!(f.check_updates && f.auto_update);
        f.auto_update = false;
        let mut back = s.clone();
        apply(&f, &lists, &mut back);
        assert!(back.check_updates && !back.auto_update);
        f.check_updates = false;
        apply(&f, &lists, &mut back);
        assert!(!back.check_updates);
    }

    #[test]
    fn records_settings_reach_the_settings() {
        let s = settings(|_| {});
        let (mut f, lists) = form(&s, &model(), &[], false);
        assert_eq!((f.records_offer, f.records_speakers, f.records_keep_audio, f.records_live_text), (true, true, false, false));
        (f.records_offer, f.records_speakers, f.records_keep_audio, f.records_live_text) = (false, false, true, true);
        let mut back = s.clone();
        apply(&f, &lists, &mut back);
        assert_eq!((back.records_offer, back.records_speakers, back.records_keep_audio, back.records_live_text), (false, false, true, true));
        assert!(f.records_drop_echo && back.records_drop_echo);
        f.records_drop_echo = false;
        assert!(!f.records_delete_on_uninstall);
        f.records_delete_on_uninstall = true;
        apply(&f, &lists, &mut back);
        assert!(!back.records_drop_echo);
        assert!(back.records_delete_on_uninstall);
    }

    #[test]
    fn the_save_format_is_shown_but_only_saving_a_record_changes_it() {
        let s = settings(|s| s.records_format = "txt".into());
        let (mut f, lists) = form(&s, &model(), &[], false);
        assert_eq!(f.record_formats, crate::records_ui::formats());
        assert_eq!(f.record_formats[f.record_format].0, "txt");
        // the window was open while a record was saved as .md: Зберегти keeps that
        f.record_format = 0;
        let mut back = settings(|s| s.records_format = "md".into());
        apply(&f, &lists, &mut back);
        assert_eq!(back.records_format, "md");
        f.record_format = 1;
        apply(&f, &lists, &mut back);
        assert_eq!(back.records_format, "md");
    }

    #[test]
    fn every_place_is_a_known_position() {
        for p in SCREEN_ORDER {
            assert!(POSITIONS.contains(&p), "{p}");
        }
    }
}
