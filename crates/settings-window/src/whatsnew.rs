//! The «Що нового» window: one at a time; opened again it shows the new content. Every function runs on the UI thread.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::winit_030::{WinitWindowAccessor, winit};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::{WhatsNewVersion, WhatsNewWindow};

/// A version's changes as shown: `date` already in the program's language.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notes {
    pub name: String,
    pub date: String,
    pub new: Vec<String>,
    pub fixed: Vec<String>,
}

/// What the window shows. `before`: a downloaded update not applied yet; `from`: the version counted from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WhatsNew {
    pub before: bool,
    pub version: String,
    pub from: String,
    /// newest first
    pub notes: Vec<Notes>,
}

/// How updating stands, while the window is open before an update.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stand {
    /// updating must wait: a record runs
    pub busy: bool,
    pub downloading: bool,
    /// asked for, installed once the running work ends
    pub waiting: bool,
    /// the last download failed
    pub failed: bool,
    /// put off, the update installs by itself later
    pub by_itself: bool,
}

/// What the window asks of the program.
pub struct Hooks {
    /// asked every half second while open before an update
    pub stand: Box<dyn Fn() -> Stand>,
    /// Оновити й перезапустити
    pub update: Box<dyn Fn()>,
}

struct Open {
    ui: WhatsNewWindow,
    hooks: Rc<Hooks>,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
    static BUSY_TIMER: slint::Timer = slint::Timer::default();
    static MADE_TIMER: slint::Timer = slint::Timer::default();
}

fn strings(v: &[String]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(v.iter().map(|s| SharedString::from(s.as_str())).collect::<Vec<_>>()))
}

fn fill(ui: &WhatsNewWindow, w: &WhatsNew) {
    ui.set_before(w.before);
    ui.set_version(w.version.as_str().into());
    ui.set_from(w.from.as_str().into());
    let rows: Vec<WhatsNewVersion> = w
        .notes
        .iter()
        .map(|n| WhatsNewVersion { name: n.name.as_str().into(), date: n.date.as_str().into(), new: strings(&n.new), fixed: strings(&n.fixed) })
        .collect();
    ui.set_versions(ModelRc::new(VecModel::from(rows)));
}

fn show(ui: &WhatsNewWindow, s: Stand) {
    ui.set_busy(s.busy);
    ui.set_downloading(s.downloading);
    ui.set_waiting(s.waiting);
    ui.set_failed(s.failed);
    ui.set_by_itself(s.by_itself);
}

/// Shows the window (or the open one with this content). `focus`: brought to the front and given the focus (opened
/// by a click; not at a start).
pub fn open(w: WhatsNew, hooks: Hooks, focus: bool) -> Result<(), String> {
    let shown = OPEN.with(|o| o.borrow().as_ref().map(|o| o.ui.as_weak()));
    let ui = match shown.and_then(|w| w.upgrade()) {
        Some(ui) => ui,
        None => {
            let ui = WhatsNewWindow::new().map_err(|e| texts::trf("Що нового: {}", &[&e]))?;
            crate::look::whats_new(&ui);
            ui.on_dismiss(close);
            ui.on_update(|| {
                // not borrowed while the program answers: it may close the window
                if let Some(h) = with(|o| o.hooks.clone()) {
                    (h.update)();
                }
            });
            ui.window().on_close_requested(|| {
                close();
                slint::CloseRequestResponse::HideWindow
            });
            ui
        }
    };
    let _ = slint::select_bundled_translation(texts::slint_code(texts::current()));
    fill(&ui, &w);
    show(&ui, if w.before { (hooks.stand)() } else { Stand::default() });
    let fresh = !ui.window().is_visible();
    if fresh {
        ui.show().map_err(|e| texts::trf("Що нового: {}", &[&e]))?;
    }
    when_made(&ui, focus && std::env::var_os(crate::QUIET_WINDOWS).is_none());
    OPEN.with(|o| *o.borrow_mut() = Some(Open { ui, hooks: Rc::new(hooks) }));
    BUSY_TIMER.with(|t| {
        t.start(slint::TimerMode::Repeated, Duration::from_millis(500), || {
            if let Some((ui, h)) = with(|o| (o.ui.as_weak(), o.hooks.clone()))
                && let Some(ui) = ui.upgrade()
                && ui.get_before()
            {
                show(&ui, (h.stand)());
            }
        })
    });
    Ok(())
}

/// Once the native window exists: the exe's icon on the taskbar, and the focus when asked (see `crate::when_made`).
fn when_made(ui: &WhatsNewWindow, focus: bool) {
    use winit::platform::windows::{IconExtWindows, WindowExtWindows};
    let icon = winit::window::Icon::from_resource(1, None).ok();
    let (w, tries) = (ui.as_weak(), std::cell::Cell::new(0));
    MADE_TIMER.with(|timer| {
        timer.start(slint::TimerMode::Repeated, Duration::from_millis(20), move || {
            tries.set(tries.get() + 1);
            let made = w.upgrade().and_then(|ui| {
                ui.window().with_winit_window(|w: &winit::window::Window| {
                    crate::accent::follow(w);
                    crate::look::frame(w, ui.global::<crate::Wear>().get_dark());
                    if let Some(i) = &icon {
                        w.set_taskbar_icon(Some(i.clone()));
                    }
                    if focus {
                        w.focus_window();
                    }
                })
            });
            if made.is_some() || tries.get() >= 100 {
                MADE_TIMER.with(slint::Timer::stop);
            }
        });
    });
}

/// For the look: the window, when it is open.
pub(crate) fn on_open(f: impl FnOnce(&WhatsNewWindow)) {
    if let Some(ui) = with(|o| o.ui.as_weak()).and_then(|w| w.upgrade()) {
        f(&ui);
    }
}

/// Closes the window (Пізніше, Гаразд, the close button, or the program ending).
pub fn close() {
    BUSY_TIMER.with(slint::Timer::stop);
    let open = OPEN.with(|o| o.borrow_mut().take());
    if let Some(o) = open {
        let _ = o.ui.hide();
        // dropped after the event that closed it has finished
        slint::Timer::single_shot(Duration::ZERO, move || drop(o));
    }
}

pub fn is_open() -> bool {
    OPEN.with(|o| o.borrow().is_some())
}

fn with<R>(f: impl FnOnce(&mut Open) -> R) -> Option<R> {
    OPEN.with(|o| o.borrow_mut().as_mut().map(f))
}

/// For checks: the window as drawn now (width, height, RGBA rows).
pub fn snapshot() -> Option<(u32, u32, Vec<u8>)> {
    let ui = with_window(|ui| ui.as_weak())?.upgrade()?;
    let buf = ui.window().take_snapshot().ok()?;
    Some((buf.width(), buf.height(), buf.as_bytes().to_vec()))
}

/// For checks: the window's own handle to drive it like a person would.
pub fn with_window<R>(f: impl FnOnce(&WhatsNewWindow) -> R) -> Option<R> {
    // not borrowed while `f` runs: it may set off the window's own callbacks
    let ui = OPEN.with(|o| o.borrow().as_ref().map(|o| o.ui.as_weak()))?.upgrade()?;
    Some(f(&ui))
}
