//! The settings window (one fixed size): sections in a sidebar, changes kept until Зберегти (it stays open), a new button learned inside it. Only the
//! window: the program fills a `Form`, gets it back on Зберегти and runs the learning itself. Every function runs on the
//! UI thread (Slint's).

use std::cell::RefCell;

use slint::winit_030::{WinitWindowAccessor, winit};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

slint::include_modules!();

/// What the window shows and gives back. Indices point into the lists; `position`: 0 top left, 1 top centre, 2 top
/// right, 3 bottom left, 4 bottom centre, 5 bottom right; `theme`: 0 as Windows, 1 light, 2 dark.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Form {
    /// the button as the settings file stores it, and as people read it
    pub trigger: String,
    pub trigger_label: String,
    pub esc_cancels: bool,
    pub langs: Vec<String>,
    pub lang: usize,
    pub trailing_space: bool,
    pub auto_gain: bool,
    pub devices: Vec<String>,
    pub device: usize,
    pub mic_only: bool,
    pub beep: bool,
    pub overlay: bool,
    pub position: usize,
    pub theme: usize,
    /// the pill's size, % (70..=160), and its distance from the screen edge, logical pixels (0..=600)
    pub size: usize,
    pub margin: usize,
    /// of the pill's glass background, % (50 = usual)
    pub transparency: usize,
    pub autostart: bool,
}

/// What the window asks of the program.
pub struct Hooks {
    /// Зберегти (the window stays open)
    pub save: Box<dyn Fn(Form)>,
    /// Змінити…: start listening for a new button; answer with `learn_text` and `learned`
    pub learn: Box<dyn Fn()>,
    /// stop listening (Скасувати, or the window closed while listening)
    pub learn_cancel: Box<dyn Fn()>,
}

struct Open {
    ui: SettingsWindow,
    form: Form,
    hooks: Hooks,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

/// Shows the window with `form`, or brings the open one to the front (`form` is then ignored). `learn_now`: start
/// learning a new button right away (the program has none yet, or "Змінити кнопку…" was chosen).
pub fn open(form: Form, hooks: Hooks, learn_now: bool) -> Result<(), String> {
    let shown = OPEN.with(|o| o.borrow().as_ref().map(|o| o.ui.as_weak()));
    if let Some(w) = shown {
        if let Some(ui) = w.upgrade() {
            ui.window().with_winit_window(|w: &winit::window::Window| w.focus_window());
            if learn_now && !ui.get_learning() {
                ui.invoke_learn();
            }
        }
        return Ok(());
    }
    let ui = SettingsWindow::new().map_err(|e| format!("Налаштування: {e}"))?;
    fill(&ui, &form);
    ui.on_learn(|| {
        with(|o| {
            o.ui.set_learning(true);
            o.ui.set_learn_text("Натисніть кнопку миші чи клавішу, якою хочете диктувати…".into());
            (o.hooks.learn)();
        });
    });
    ui.on_learn_cancel(|| {
        with(|o| {
            o.ui.set_learning(false);
            (o.hooks.learn_cancel)();
        });
    });
    ui.on_save(|| {
        with(|o| {
            let f = read(&o.ui, &o.form);
            (o.hooks.save)(f.clone());
            o.form = f;
            o.ui.set_changed(false);
            o.ui.set_saved(true);
        });
        // the window stays open; "Збережено" fades after a moment
        slint::Timer::single_shot(std::time::Duration::from_millis(1600), || {
            with(|o| o.ui.set_saved(false));
        });
    });
    ui.on_cancel(close);
    ui.window().on_close_requested(|| {
        close();
        slint::CloseRequestResponse::HideWindow
    });
    ui.show().map_err(|e| format!("Налаштування: {e}"))?;
    OPEN.with(|o| *o.borrow_mut() = Some(Open { ui, form, hooks }));
    if learn_now && let Some(w) = with(|o| o.ui.as_weak()) && let Some(ui) = w.upgrade() {
        ui.invoke_learn();
    }
    Ok(())
}

/// Whether the window is open.
pub fn is_open() -> bool {
    OPEN.with(|o| o.borrow().is_some())
}

/// What learning shows now (the last press, a hint).
pub fn learn_text(text: &str) {
    with(|o| o.ui.set_learn_text(text.into()));
}

/// Learning ended: `Some((trigger, label))` is the new button, kept until Зберегти; `None`: nothing chosen.
pub fn learned(button: Option<(String, String)>) {
    with(|o| {
        o.ui.set_learning(false);
        if let Some((t, label)) = button {
            o.form.trigger = t;
            o.ui.set_trigger_label(label.into());
            o.ui.set_changed(true);
        }
    });
}

/// Closes the window without saving; stops learning if it runs.
pub fn close() {
    let open = OPEN.with(|o| o.borrow_mut().take());
    if let Some(o) = open {
        if o.ui.get_learning() {
            (o.hooks.learn_cancel)();
        }
        let _ = o.ui.hide();
        // dropped after the event that closed it has finished
        slint::Timer::single_shot(std::time::Duration::ZERO, move || drop(o));
    }
}

fn with<R>(f: impl FnOnce(&mut Open) -> R) -> Option<R> {
    OPEN.with(|o| o.borrow_mut().as_mut().map(f))
}

fn strings(v: &[String]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(v.iter().map(SharedString::from).collect::<Vec<_>>()))
}

fn fill(ui: &SettingsWindow, f: &Form) {
    ui.set_trigger_label(f.trigger_label.as_str().into());
    ui.set_esc_cancels(f.esc_cancels);
    ui.set_langs(strings(&f.langs));
    ui.set_lang(f.lang as i32);
    ui.set_trailing_space(f.trailing_space);
    ui.set_auto_gain(f.auto_gain);
    ui.set_devices(strings(&f.devices));
    ui.set_device(f.device as i32);
    ui.set_mic_only(f.mic_only);
    ui.set_beep(f.beep);
    ui.set_overlay(f.overlay);
    ui.set_position(f.position as i32);
    ui.set_theme(f.theme as i32);
    ui.set_size(f.size as i32);
    ui.set_margin(f.margin as i32);
    ui.set_transparency(f.transparency as i32);
    ui.set_autostart(f.autostart);
    ui.set_changed(false);
}

fn read(ui: &SettingsWindow, f: &Form) -> Form {
    Form {
        trigger: f.trigger.clone(),
        trigger_label: ui.get_trigger_label().into(),
        esc_cancels: ui.get_esc_cancels(),
        langs: f.langs.clone(),
        lang: ui.get_lang().max(0) as usize,
        trailing_space: ui.get_trailing_space(),
        auto_gain: ui.get_auto_gain(),
        devices: f.devices.clone(),
        device: ui.get_device().max(0) as usize,
        mic_only: ui.get_mic_only(),
        beep: ui.get_beep(),
        overlay: ui.get_overlay(),
        position: ui.get_position().max(0) as usize,
        theme: ui.get_theme().max(0) as usize,
        size: ui.get_size().max(0) as usize,
        margin: ui.get_margin().max(0) as usize,
        transparency: ui.get_transparency().max(0) as usize,
        autostart: ui.get_autostart(),
    }
}

/// The window as drawn now (RGBA, physical pixels), for checks.
pub fn snapshot() -> Option<(u32, u32, Vec<u8>)> {
    OPEN.with(|o| {
        let o = o.borrow();
        let buf = o.as_ref()?.ui.window().take_snapshot().ok()?;
        Some((buf.width(), buf.height(), buf.as_bytes().to_vec()))
    })
}

/// For checks: the window's own handle to drive it like a person would.
pub fn with_window<R>(f: impl FnOnce(&SettingsWindow) -> R) -> Option<R> {
    // not borrowed while `f` runs: it may set off the window's own callbacks
    let ui = OPEN.with(|o| o.borrow().as_ref().map(|o| o.ui.as_weak()))?.upgrade()?;
    Some(f(&ui))
}
