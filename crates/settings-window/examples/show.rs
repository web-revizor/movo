//! Shows the settings window with sample values.
//!
//! cargo run --release -p settings-window --example show                 the window to click through
//! cargo run --release -p settings-window --example show -- --check <folder>
//!   goes through every section, learning and Зберегти by itself, reports PASS / FAIL lines and saves each state as
//!   <name>.rgba (8-byte header: width, height as u32 LE; then RGBA rows) for tools/rgba_to_png.py.
//! --lang en   the window in English (pictures named <name>-en)
#![windows_subsystem = "console"]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use settings_window::{Form, Hooks};
use slint::{ComponentHandle, Model};
use slint::winit_030::WinitWindowAccessor;

fn sample() -> Form {
    let cap = |s: &str| s.chars().take(1).flat_map(char::to_uppercase).chain(s.chars().skip(1)).collect::<String>();
    let (uk, en) = (texts::tr("українська"), texts::tr("англійська"));
    Form {
        trigger: "mouse:x2".into(),
        trigger_label: texts::tr("Бокова кнопка миші X2 (Вперед)").into(),
        esc_cancels: true,
        langs: vec![cap(uk).into(), cap(en).into(), cap(&texts::trf("{} й {}", &[&uk, &en])).into()],
        lang: 0,
        trailing_space: true,
        paragraphs: false,
        auto_gain: true,
        devices: vec!["Як у Windows".into(), "Гарнітура (USB)".into()],
        device: 0,
        mic_only: true,
        beep: false,
        overlay: true,
        position: 4,
        theme: 0,
        size: 100,
        margin: 140,
        side_margin: 30,
        transparency: 50,
        autostart: true,
        screen_w: 1920.0,
        screen_h: 1040.0,
        ui_lang: 0,
    }
}

fn main() {
    let check: Option<std::path::PathBuf> = std::env::args().skip_while(|a| a != "--check").nth(1).map(Into::into);
    let quiet = check.is_some();
    let english = std::env::args().skip_while(|a| a != "--lang").nth(1).is_some_and(|l| l == "en");
    texts::set(if english { texts::Lang::En } else { texts::Lang::Uk });
    let title = |en: bool| if en { "Dictation settings" } else { "Налаштування диктування" };
    let suffix = if english { "-en" } else { "" };
    // the check never takes the focus from whoever uses the computer: off screen, not activated
    slint::BackendSelector::new()
        .renderer_name("software".into())
        .with_winit_window_attributes_hook(move |a| if quiet { a.with_active(false).with_position(slint::winit_030::winit::dpi::PhysicalPosition::new(-32000, -32000)) } else { a })
        .select()
        .unwrap();
    let saved: Rc<RefCell<Vec<Form>>> = Rc::default();
    let learns = Rc::new(RefCell::new((0, 0)));
    // what the pill preview was asked: Some(position) or None
    let previews: Rc<RefCell<Vec<Option<usize>>>> = Rc::default();
    let (s2, l2, l3, p2) = (saved.clone(), learns.clone(), learns.clone(), previews.clone());
    let interactive = check.is_none();
    settings_window::open(
        sample(),
        Hooks {
            save: Box::new(move |f| {
                println!("saved: {f:?}");
                s2.borrow_mut().push(f);
            }),
            learn: Box::new(move || {
                l2.borrow_mut().0 += 1;
                if interactive {
                    // a stand-in for the real listening: a button "pressed" after 2 s
                    slint::Timer::single_shot(Duration::from_millis(1200), || settings_window::learn_press("Миша X1", 1));
                    slint::Timer::single_shot(Duration::from_millis(2000), || settings_window::learn_press("Миша X1", 2));
                    slint::Timer::single_shot(Duration::from_millis(2400), || settings_window::learned(Some(("mouse:x1".into(), "Миша X1".into()))));
                }
            }),
            learn_cancel: Box::new(move || l3.borrow_mut().1 += 1),
            preview: Box::new(move |f| {
                if interactive {
                    println!("preview: {:?}", f.as_ref().map(|f| (f.position, f.margin, f.size, f.transparency, f.theme)));
                }
                p2.borrow_mut().push(f.map(|f| f.position));
            }),
        },
        false,
    )
    .unwrap();
    let Some(dir) = check else {
        slint::run_event_loop_until_quit().unwrap();
        return;
    };
    let shot = move |name: &str| {
        if let Some((w, h, px)) = settings_window::snapshot() {
            let mut b = w.to_le_bytes().to_vec();
            b.extend(h.to_le_bytes());
            b.extend(px);
            let _ = std::fs::write(dir.join(format!("{name}{suffix}.rgba")), b);
        }
    };
    let fails = Rc::new(RefCell::new(Vec::<String>::new()));
    let ok = {
        let fails = fails.clone();
        move |good: bool, what: &str| {
            println!("{} {what}", if good { "PASS" } else { "FAIL" });
            if !good {
                fails.borrow_mut().push(what.into());
            }
        }
    };
    let step = Rc::new(RefCell::new(0));
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(300), move || {
        let i = *step.borrow();
        *step.borrow_mut() += 1;
        use settings_window::with_window as w;
        if (0..=4).contains(&i) {
            w(|ui| ui.set_page(i));
        }
        match i {
            1..=5 => shot(["button", "text", "microphone", "pill", "system"][i as usize - 1]),
            6 => {
                ok(*previews.borrow() == [Some(4), None], "the Пігулка section shows the pill, leaving it hides it");
                w(|ui| ui.set_page(0));
                ok(w(|ui| !ui.get_changed()) == Some(true), "nothing changed yet: Зберегти is off");
                w(|ui| ui.invoke_learn());
                settings_window::learn_press("Миша X1", 1);
            }
            8 => {
                shot("button-learning");
                ok(learns.borrow().0 == 1, "Змінити… asks the program to listen");
                ok(w(|ui| ui.get_learn_key() == "Миша X1" && ui.get_presses() == 1) == Some(true), "the key shows the pressed button and one dot");
                settings_window::learned(Some(("mouse:x1".into(), "Миша X1".into())));
            }
            9 => {
                ok(w(|ui| ui.get_trigger_label() == "Миша X1" && ui.get_changed() && !ui.get_learning()) == Some(true), "the new button shows, Зберегти is on");
                w(|ui| {
                    ui.set_beep(true);
                    ui.set_page(3);
                    // the top left spot, then both distances
                    ui.invoke_pick(0);
                    ui.set_margin(60);
                    ui.set_side_margin(50);
                    ui.set_size(130);
                    ui.set_transparency(70);
                    ui.invoke_save();
                });
            }
            10 => {
                let s = saved.borrow();
                let f = s.first();
                ok(s.len() == 1, "Зберегти gives the values back once");
                ok(f.is_some_and(|f| f.trigger == "mouse:x1" && f.beep && f.position == 0 && f.size == 130 && f.margin == 60 && f.side_margin == 50 && f.transparency == 70 && f.esc_cancels && f.lang == 0), "with the new button and the changed values");
                ok(w(|ui| ui.get_saved() && !ui.get_changed()) == Some(true), "the window stays open: Збережено shows, Зберегти is off again");
                ok(previews.borrow().last() == Some(&Some(0)), "the pill preview follows the chosen spot");
                ok(w(|ui| ui.window().with_winit_window(|ww: &slint::winit_030::winit::window::Window| !ww.is_resizable())) == Some(Some(true)), "one fixed size: not resizable");
                ok(w(|ui| {
                    let s = ui.window().size();
                    let k = ui.window().scale_factor();
                    ((s.width as f32 / k).round(), (s.height as f32 / k).round())
                }) == Some((900.0, 540.0)), "900 × 540 at any screen scale");
                settings_window::close();
                ok(previews.borrow().last() == Some(&None), "closing the window hides the preview");
                settings_window::open(sample(), Hooks { save: Box::new(|_| {}), learn: Box::new(|| {}), learn_cancel: Box::new(|| {}), preview: Box::new(|_| {}) }, true).unwrap();
            }
            11 => {
                ok(w(|ui| ui.get_learning()) == Some(true), "opened for a new button: learning starts by itself");
                ok(w(|ui| ui.window().with_winit_window(|ww: &slint::winit_030::winit::window::Window| ww.title())) == Some(Some(title(english).into())), "the window's texts are in the chosen language");
                // the language changed while the window is open
                texts::set(if english { texts::Lang::Uk } else { texts::Lang::En });
                settings_window::language_changed(vec!["L".into()], vec!["D".into()]);
            }
            12 => {
                ok(w(|ui| ui.window().with_winit_window(|ww: &slint::winit_030::winit::window::Window| ww.title())) == Some(Some(title(!english).into())), "a new language shows at once in the open window");
                ok(w(|ui| ui.get_langs().row_count() == 1 && ui.get_devices().row_data(0).is_some_and(|d| d == "D")) == Some(true), "and its lists are made again");
                settings_window::close();
            }
            13 => {
                ok(!settings_window::is_open(), "closed");
                let f = fails.borrow();
                println!("{}", if f.is_empty() { "all passed".to_string() } else { format!("FAILED: {f:?}") });
                std::process::exit(if f.is_empty() { 0 } else { 1 });
            }
            _ => {}
        }
    });
    slint::run_event_loop_until_quit().unwrap();
}
