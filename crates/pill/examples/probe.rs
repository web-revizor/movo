//! Live check of the pill window, without the user's mouse or focus: runs it through recording (text, level),
//! processing, success, a failure and text left on the clipboard, and reports as PASS / FAIL lines: window styles, left out of capture, placed and
//! sized for the screen with the cursor, clicks through outside the buttons, posted clicks reach stop and cancel, the
//! focus never comes to the pill, hidden after each result. Places are checked against the screen the cursor was on
//! when the pill was shown, so the mouse may be in use meanwhile. The pill shows for about 10 s at its usual place.
//!
//! cargo run --release -p pill --example probe [--snapshots <folder>]
//!   --snapshots: draws without the glass (solid background) and saves the pill at each state as
//!   <state>-<theme>.rgba (8-byte header: width, height as u32 LE; then RGBA rows) for tools/rgba_to_png.py.
//!   --glass-shot <folder>: lets the pill into screen capture for a moment while recording and saves the screen there,
//!   glass included, as live-glass.rgba.
//!   --size <factor>: the pill at that size (1.0 = usual), checked to be drawn and sized so.
//!   --screen <folder>: for screenshots from the screen (tools/screen_shots.py), no checks: the pill, let into screen
//!   capture, at recording (with text), processing, success and failure, then the call prompt (offer) and a
//!   conversation being recorded; writes <folder>/<state>.ready at each and waits for <folder>/<state>.done (success
//!   and failure only for a moment, as they hide by themselves).
//!   --conversation <folder>: the conversation look instead (dark, then light, solid background) with checks: size and
//!   place, clicks through outside its stop button, a posted click reaches the conversation stop (not the dictation
//!   one), hidden after `conversation_end`, a dictation replacing it takes the dictation size; saves conv-dark.rgba
//!   and conv-light.rgba there.
//!   --offer <folder>: the call prompt, run with MOVO_QUIET_WINDOWS=1 (the card stays off every screen): shown, styles,
//!   size, button hit areas, posted clicks on Записати / Не зараз / the text give true / false / nothing, a prompt
//!   shown again restarts its 15 s and its timeout answers false once, `offer_end` answers nothing, a dictation
//!   starting meanwhile keeps both (the pill shows at its place for a moment, the card moves past it), the focus never
//!   comes to us; saves offer-dark.rgba, offer-light.rgba and offer-ring.rgba (a third of the time gone) there. About 30 s.
//!   --record <folder> [--lang en] [--parts offer,conversation]: for the promo videos, no checks: dark, solid, one
//!   snapshot per frame at 30 fps as <folder>/<part>/NNNN.rgba, then <folder>/done. Parts (`record_frames`): offer,
//!   conversation, dictation, word, clipboard, compact. The prompt stays off every screen (MOVO_QUIET_WINDOWS=1); the
//!   pill shows at its usual place for a few seconds a part, without the focus. tools/pill_record.py drives it.
#![windows_subsystem = "console"]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

struct Probe {
    fails: Vec<String>,
}

impl Probe {
    fn check(&mut self, ok: bool, what: &str) {
        println!("{} {what}", if ok { "PASS" } else { "FAIL" });
        if !ok {
            self.fails.push(what.into());
        }
    }
}

fn pill_hwnd() -> HWND {
    // SAFETY: plain query.
    unsafe { FindWindowW(None, w!("tinyasr-pill")) }.unwrap_or_default()
}

fn visible(h: HWND) -> bool {
    // SAFETY: plain query.
    unsafe { IsWindowVisible(h) }.as_bool()
}

/// CPU seconds this process has used.
fn process_cpu() -> f64 {
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let (mut c, mut e, mut k, mut u) = Default::default();
    // SAFETY: query on this process.
    let _ = unsafe { GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u) };
    let s = |f: windows::Win32::Foundation::FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e7;
    s(k) + s(u)
}

/// The screen rectangle `r` as RGBA (header as in the snapshots).
fn screen(r: RECT) -> Vec<u8> {
    use windows::Win32::Graphics::Gdi::*;
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let mut px = vec![0u8; (w * h * 4) as usize];
    // SAFETY: plain screen copy into our own bitmap.
    unsafe {
        let src = GetDC(None);
        let dc = CreateCompatibleDC(Some(src));
        let bm = CreateCompatibleBitmap(src, w, h);
        let old = SelectObject(dc, bm.into());
        let _ = BitBlt(dc, 0, 0, w, h, Some(src), r.left, r.top, SRCCOPY);
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        GetDIBits(dc, bm, 0, h as u32, Some(px.as_mut_ptr().cast()), &mut bi, DIB_RGB_COLORS);
        SelectObject(dc, old);
        let _ = DeleteObject(bm.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, src);
    }
    for p in px.chunks_mut(4) {
        p.swap(0, 2);
        p[3] = 255;
    }
    let mut b = (w as u32).to_le_bytes().to_vec();
    b.extend((h as u32).to_le_bytes());
    b.extend(px);
    b
}

/// A click posted to the pill at (`x`, 31) in logical client coordinates, as the mouse sends it.
fn click(h: HWND, scale: f32, x: f32) {
    let lp = LPARAM((((31.0 * scale) as isize) << 16) | ((x * scale) as isize & 0xffff));
    // SAFETY: messages to our own window.
    unsafe {
        let _ = PostMessageW(Some(h), WM_MOUSEMOVE, WPARAM(0), lp);
        let _ = PostMessageW(Some(h), WM_LBUTTONDOWN, WPARAM(1), lp);
        let _ = PostMessageW(Some(h), WM_LBUTTONUP, WPARAM(0), lp);
    }
}

/// The work area and scale (1.0 = 96 dpi) of the screen with the cursor, physical pixels. Taken when the pill is
/// shown, as the pill takes it: the person at the PC may move the mouse to another screen afterwards.
fn cursor_screen() -> (RECT, f32) {
    let mut cur = POINT::default();
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let (mut dx, mut dy) = (96, 96);
    // SAFETY: plain queries on the screen.
    unsafe {
        let _ = GetCursorPos(&mut cur);
        let mon = MonitorFromPoint(cur, MONITOR_DEFAULTTONEAREST);
        let _ = GetMonitorInfoW(mon, &mut mi);
        let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
    }
    (mi.rcWork, dx as f32 / 96.0)
}

/// Whether the foreground window belongs to this process (the pill took the focus). Another program coming to the
/// front is the person at the PC working, not the pill.
fn focus_is_ours() -> bool {
    use windows::Win32::System::Threading::GetCurrentProcessId;
    let mut pid = 0u32;
    // SAFETY: plain queries.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid)) };
    pid == unsafe { GetCurrentProcessId() }
}

/// Whether the pill stands where `look` puts it on `screen`, at its size (±2 px).
fn placed_as(h: HWND, screen: (RECT, f32), look: &pill::Look) -> (bool, String) {
    let mut wr = RECT::default();
    // SAFETY: plain query on our own window.
    let _ = unsafe { GetWindowRect(h, &mut wr) };
    let (x, y, w, hh) = pill::place(screen.0, screen.1, look);
    let good = (wr.left, wr.top) == (x, y) && (wr.right - wr.left - w).abs() <= 2 && (wr.bottom - wr.top - hh).abs() <= 2;
    (good, format!("want {x},{y} {w}×{hh}, is {},{} {}×{}", wr.left, wr.top, wr.right - wr.left, wr.bottom - wr.top))
}

const SAMPLE: &str = "Нову версію вже встановлено, налаштування збережено, а зауваження з минулої зустрічі виправлено. Завтра покажу результат команді";
const SAMPLE_EN: &str = "The new version is already installed, the settings are saved and the notes from the last meeting are fixed. Tomorrow I will show the team";

/// The pill's states one by one for screenshots, let into screen capture.
fn screen_states(p: pill::PillHandle, level: Rc<Cell<f32>>, dir: std::path::PathBuf) {
    // (state, ticks of 100 ms before it is ready); success and failure hide by themselves soon after, so the tool
    // takes them at once; then the call prompt and a conversation being recorded
    const STATES: [(&str, u32); 6] =
        [("recording", 25), ("processing", 6), ("success", 1), ("failure", 2), ("offer", 8), ("conversation", 25)];
    let en = texts::current() == texts::Lang::En;
    let (sample, me, them) = if en { (SAMPLE_EN, ME_EN, THEM_EN) } else { (SAMPLE, ME, THEM) };
    let words: Vec<&str> = sample.split(' ').collect();
    let (me, them): (Vec<&str>, Vec<&str>) = (me.split(' ').collect(), them.split(' ').collect());
    let at = Rc::new(Cell::new((0usize, 0u32)));
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(100), move || {
        let (i, t) = at.get();
        for h in [pill_hwnd(), offer_hwnd()] {
            if !h.is_invalid() {
                // SAFETY: capture setting of our own windows.
                let _ = unsafe { SetWindowDisplayAffinity(h, WDA_NONE) };
            }
        }
        let Some(&(name, ticks)) = STATES.get(i) else {
            if t > 15 {
                let _ = slint::quit_event_loop();
            }
            at.set((i, t + 1));
            return;
        };
        if t == 0 {
            match name {
                "recording" => p.recording(),
                "processing" => p.processing(),
                "success" => p.success(),
                "failure" => p.failure(texts::tr("Нічого не почуто")),
                "offer" => p.offer("Telegram"),
                _ => p.offer_end(),
            }
        }
        if name == "recording" {
            level.set(0.02 + 0.05 * ((t as f32 * 0.7).sin().abs()));
            let n = (t as usize * words.len() / 20).min(words.len());
            p.text(&words[..n.saturating_sub(2)].join(" "), &words[n.saturating_sub(2)..n].join(" "));
        }
        if name == "conversation" {
            let (k, n) = (t as f32 * 0.6, t as usize);
            p.conversation(pill::Conversation {
                seconds: 754 + t as u64 / 10,
                me_level: 0.01 + 0.06 * k.sin().abs(),
                them_level: 0.004 + 0.02 * (k * 0.7).cos().abs(),
                me: me[..n.min(me.len())].join(" "),
                them: them[..n.min(them.len())].join(" "),
                text: true,
            });
        }
        let ready = dir.join(format!("{name}.ready"));
        if t == ticks {
            let _ = std::fs::write(&ready, b"");
        }
        if t >= ticks && dir.join(format!("{name}.done")).exists() {
            at.set((i + 1, 0));
        } else {
            at.set((i, t + 1));
        }
    });
    pill::run(|| {}).unwrap();
}

const ME: &str = "Добре, тоді інсталятор перевіряємо ще раз на чистій машині, а реліз переносимо на четвер";
const THEM: &str = "Так, ми вже перевірили його на двох машинах, лишилося оновити документацію і відповісти користувачам";

/// The conversation look, dark then light, with its checks.
fn conversation_states(p: pill::PillHandle, look: pill::Look, stops: Rc<Cell<i32>>, dir: std::path::PathBuf) {
    let conv_stops = Rc::new(Cell::new(0u32));
    let c2 = conv_stops.clone();
    pill::Pill::on_conversation_stop(move || c2.set(c2.get() + 1));
    p.solid(true);
    let me: Vec<&str> = ME.split(' ').collect();
    let them: Vec<&str> = THEM.split(' ').collect();
    let probe = Rc::new(RefCell::new(Probe { fails: vec![] }));
    let shown_on = Rc::new(Cell::new(cursor_screen()));
    let step = Rc::new(Cell::new(0usize));
    let timer = slint::Timer::default();
    let pr0 = probe.clone();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(100), move || {
        let i = step.get();
        step.set(i + 1);
        let mut pr = pr0.borrow_mut();
        let h = pill_hwnd();
        if focus_is_ours() && !pr.fails.iter().any(|f| f.starts_with("focus")) {
            pr.check(false, "focus never comes to the pill");
        }
        let send_text = |k: usize, n: usize, text: bool| {
            let t = k as f32 * 0.6;
            p.conversation(pill::Conversation {
                seconds: 754 + k as u64 / 10,
                me_level: 0.01 + 0.06 * t.sin().abs(),
                them_level: 0.004 + 0.02 * (t * 0.7).cos().abs(),
                me: me[..n.min(me.len())].join(" "),
                them: them[..n.min(them.len())].join(" "),
                text,
            });
        };
        let send = |k: usize, n: usize| send_text(k, n, true);
        let shot = |name: &str| {
            if let Some((w, h, px)) = pill::snapshot() {
                let mut b = w.to_le_bytes().to_vec();
                b.extend(h.to_le_bytes());
                b.extend(px);
                let _ = std::fs::write(dir.join(format!("{name}.rgba")), b);
            }
        };
        match i {
            2 => p.configure(pill::Look { theme: "dark".into(), ..look.clone() }),
            3 => {
                shown_on.set(cursor_screen());
                send(0, 0);
            }
            4..=26 => {
                send(i, i - 3);
                if i == 18 {
                    let (work, scale) = shown_on.get();
                    let mut wr = RECT::default();
                    // SAFETY: plain query on our own window.
                    let _ = unsafe { GetWindowRect(h, &mut wr) };
                    let size = pill::pill_size(true, false);
                    let (x, y, w, hh) = pill::conv_place(work, scale, &look, size);
                    pr.check(visible(h), "conversation shown");
                    pr.check(
                        (wr.left, wr.top) == (x, y) && (wr.right - wr.left - w).abs() <= 2 && (wr.bottom - wr.top - hh).abs() <= 2,
                        &format!("conversation placed and sized: want {x},{y} {w}×{hh}, is {},{} {}×{}", wr.left, wr.top, wr.right - wr.left, wr.bottom - wr.top),
                    );
                    click(h, scale * look.size, 452.0);
                }
                if i == 24 {
                    pr.check(conv_stops.get() == 1 && stops.get() == 0, &format!("conversation stop reached, not the dictation stop ({} / {})", conv_stops.get(), stops.get()));
                }
                if i == 26 {
                    shot("conv-dark");
                    p.conversation_end();
                }
            }
            33 => {
                pr.check(!visible(h), "hidden after conversation_end");
                p.configure(pill::Look { theme: "light".into(), ..look.clone() });
            }
            34..=50 => send(i + 40, me.len()),
            51 => {
                shot("conv-light");
                send_text(i, 0, false);
            }
            52..=118 => {
                send_text(i, 0, false);
                let (work, scale) = shown_on.get();
                let size = pill::pill_size(true, true);
                let (x, y, w, hh) = pill::conv_place(work, scale, &look, size);
                let mut wr = RECT::default();
                // SAFETY: plain query on our own window.
                let _ = unsafe { GetWindowRect(h, &mut wr) };
                let mut cur = POINT::default();
                // SAFETY: plain query.
                let _ = unsafe { GetCursorPos(&mut cur) };
                // the person at the PC may rest the cursor on it, which keeps it open
                let near = cur.x >= x - 60 && cur.x < x + w + 60 && cur.y >= y - 60 && cur.y < y + hh + 60;
                if i == 56 {
                    pr.check(
                        (wr.left, wr.top, wr.right - wr.left, wr.bottom - wr.top) == (x, y, w, hh),
                        &format!("without text: one row in the top right corner, want {x},{y} {w}×{hh}, is {},{} {}×{}", wr.left, wr.top, wr.right - wr.left, wr.bottom - wr.top),
                    );
                    shot("conv-compact-light");
                }
                if i == 112 {
                    let d = (36.0 * scale * look.size).round() as i32;
                    if near {
                        println!("SKIP folding into a dot: the cursor rests on the pill");
                    } else {
                        pr.check(
                            (wr.right - wr.left - d).abs() <= 1 && (wr.bottom - wr.top - d).abs() <= 1 && wr.right == x + w && wr.top == y,
                            &format!("folded into a {d} px dot in its corner after 5 s, is {},{} {}×{}", wr.left, wr.top, wr.right - wr.left, wr.bottom - wr.top),
                        );
                        shot("conv-folded-light");
                    }
                }
                if i == 118 {
                    p.conversation_end();
                    shown_on.set(cursor_screen());
                    p.recording();
                }
            }
            122 => {
                let (good, how) = placed_as(h, shown_on.get(), &pill::Look { theme: "light".into(), ..look.clone() });
                pr.check(visible(h) && good, &format!("a dictation replacing it takes the dictation size ({how})"));
                p.cancelled();
            }
            132 => {
                pr.check(!visible(h), "hidden after the dictation");
                if !pr.fails.iter().any(|f| f.starts_with("focus")) {
                    println!("PASS focus never comes to the pill");
                }
                println!("{}", if pr.fails.is_empty() { "all passed".to_string() } else { format!("FAILED: {:?}", pr.fails) });
                std::process::exit(if pr.fails.is_empty() { 0 } else { 1 });
            }
            _ => {}
        }
    });
    pill::run(|| {}).unwrap();
}

fn offer_hwnd() -> HWND {
    // SAFETY: plain query.
    unsafe { FindWindowW(None, w!("movo-offer")) }.unwrap_or_default()
}

fn window_rect(h: HWND) -> RECT {
    let mut r = RECT::default();
    // SAFETY: plain query on our own window.
    let _ = unsafe { GetWindowRect(h, &mut r) };
    r
}

/// A click posted to the card at (`x`, `y`) in logical client coordinates.
fn click_at(h: HWND, scale: f32, x: f32, y: f32) {
    let lp = LPARAM((((y * scale) as isize) << 16) | ((x * scale) as isize & 0xffff));
    // SAFETY: messages to our own window.
    unsafe {
        let _ = PostMessageW(Some(h), WM_MOUSEMOVE, WPARAM(0), lp);
        let _ = PostMessageW(Some(h), WM_LBUTTONDOWN, WPARAM(1), lp);
        let _ = PostMessageW(Some(h), WM_LBUTTONUP, WPARAM(0), lp);
    }
}

/// The call prompt with its checks.
fn offer_states(p: pill::PillHandle, look: pill::Look, dir: std::path::PathBuf) {
    use pill::offer;
    let answers = Rc::new(RefCell::new(Vec::<bool>::new()));
    let a2 = answers.clone();
    pill::Pill::on_offer(move |yes| a2.borrow_mut().push(yes));
    p.solid(true);
    let probe = Rc::new(RefCell::new(Probe { fails: vec![] }));
    let shown_on = Rc::new(Cell::new(cursor_screen()));
    let step = Rc::new(Cell::new(0usize));
    let timer = slint::Timer::default();
    let pr0 = probe.clone();
    // the timeout case: the prompt is shown at T0 and again at T1; it must answer false 15 s after T1, once
    const T0: usize = 50;
    const T1: usize = 80;
    const END: usize = T1 + 150;
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(100), move || {
        let i = step.get();
        step.set(i + 1);
        let mut pr = pr0.borrow_mut();
        let h = offer_hwnd();
        if focus_is_ours() && !pr.fails.iter().any(|f| f.starts_with("focus")) {
            pr.check(false, "focus never comes to the prompt");
        }
        let scale = (window_rect(h).right - window_rect(h).left) as f32 / offer::W;
        let center = |r: offer::Rect| (r.x + r.w / 2.0, r.y + r.h / 2.0);
        let got = |pr: &mut Probe, want: &[bool], what: &str| {
            let a = answers.borrow().clone();
            pr.check(a == want, &format!("{what} (answers {a:?}, want {want:?})"));
        };
        let shot = |name: &str| {
            if let Some((w, h, px)) = offer::snapshot() {
                let mut b = w.to_le_bytes().to_vec();
                b.extend(h.to_le_bytes());
                b.extend(px);
                let _ = std::fs::write(dir.join(format!("{name}.rgba")), b);
            }
        };
        match i {
            2 => p.configure(pill::Look { theme: "dark".into(), ..look.clone() }),
            3 => {
                pr.check(!visible(h), "hidden before any call");
                shown_on.set(cursor_screen());
                p.offer("Telegram");
            }
            8 => {
                let mut a = 0u32;
                // SAFETY: plain queries on our own window.
                let ex = unsafe {
                    let _ = GetWindowDisplayAffinity(h, &mut a);
                    GetWindowLongPtrW(h, GWL_EXSTYLE) as u32
                };
                pr.check(visible(h), "shown without the pill");
                pr.check(!visible(pill_hwnd()), "the pill stays hidden");
                pr.check(a == 0x11, &format!("left out of screen capture (affinity {a})"));
                let want = WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0 | WS_EX_LAYERED.0 | WS_EX_TOPMOST.0;
                pr.check(ex & want == want, &format!("no-activate, tool, layered, topmost styles ({ex:#x})"));
                pr.check(ex & WS_EX_TRANSPARENT.0 != 0, "clicks pass through while the cursor is away from the buttons");
                let (work, dpi) = shown_on.get();
                let (x, y, w, hh) = offer::place(work, dpi, &look, None);
                let r = window_rect(h);
                pr.check(
                    (r.left, r.top) == (x + offer::QUIET_SHIFT, y) && (r.right - r.left - w).abs() <= 2 && (r.bottom - r.top - hh).abs() <= 2,
                    &format!("placed at the pill's place (off screen for the check) and sized: want {},{y} {w}×{hh}, is {},{} {}×{}", x + offer::QUIET_SHIFT, r.left, r.top, r.right - r.left, r.bottom - r.top),
                );
                let b = offer::laid_buttons();
                let inside = |r: offer::Rect| r.x >= 0.0 && r.y >= 0.0 && r.x + r.w <= offer::W && r.y + r.h <= offer::H && r.w >= offer::BUTTON_MIN;
                pr.check(inside(b.not_now) && inside(b.record) && b.not_now.x + b.not_now.w < b.record.x, &format!("button areas inside the card, Не зараз left of Записати ({b:?})"));
                let (rx, ry) = center(b.record);
                let (nx, ny) = center(b.not_now);
                pr.check(offer::hit(&b, rx, ry) == Some(true) && offer::hit(&b, nx, ny) == Some(false) && offer::hit(&b, 60.0, 20.0).is_none(), "hit areas: Записати, Не зараз, not the text");
                // clicks on the text and between the buttons answer nothing
                click_at(h, scale, 60.0, 20.0);
                click_at(h, scale, b.record.x - offer::BUTTON_GAP / 2.0, ry);
            }
            10 => {
                got(&mut pr, &[], "clicks off the buttons answer nothing");
                shot("offer-dark");
                let (rx, ry) = center(offer::laid_buttons().record);
                click_at(h, scale, rx, ry);
                click_at(h, scale, rx, ry);
            }
            13 => got(&mut pr, &[true], "Записати answers true, once for two clicks"),
            16 => {
                pr.check(!visible(h), "hidden after Записати");
                p.configure(pill::Look { theme: "light".into(), ..look.clone() });
                p.offer("Microsoft Teams");
            }
            22 => {
                shot("offer-light");
                let (nx, ny) = center(offer::laid_buttons().not_now);
                click_at(h, scale, nx, ny);
            }
            25 => got(&mut pr, &[true, false], "Не зараз answers false"),
            28 => {
                pr.check(!visible(h), "hidden after Не зараз");
                p.offer("Telegram");
            }
            32 => {
                pr.check(visible(h), "shown again for the next call");
                p.offer_end();
            }
            36 => {
                pr.check(!visible(h), "hidden after offer_end");
                p.ask_over(13);
            }
            42 => {
                let b = offer::laid_buttons();
                pr.check(visible(h) && b.not_now.x > offer::PAD_X && b.not_now.x + b.not_now.w < b.record.x, &format!("the question about the end: both buttons fit ({b:?})"));
                shot("offer-over");
                p.offer_end();
            }
            T0 => {
                got(&mut pr, &[true, false], "offer_end answers nothing");
                p.offer("Zoom");
            }
            // a dictation meanwhile: both on screen, the card past the pill
            60 => {
                shown_on.set(cursor_screen());
                p.configure(look.clone());
                p.recording();
            }
            66 => {
                let (good, how) = placed_as(pill_hwnd(), shown_on.get(), &look);
                pr.check(visible(pill_hwnd()) && good, &format!("dictation pill unchanged next to the prompt ({how})"));
                let (o, q) = (window_rect(h), window_rect(pill_hwnd()));
                let clear = if look.position.starts_with("top") { o.top >= q.bottom } else { o.bottom <= q.top };
                pr.check(visible(h) && clear, &format!("the prompt stays and moves past the pill (prompt y {}..{}, pill y {}..{})", o.top, o.bottom, q.top, q.bottom));
                p.cancelled();
            }
            T1 => {
                got(&mut pr, &[true, false], "no answer while the prompt waits");
                p.offer("Zoom");
            }
            n if n == T1 + 50 => shot("offer-ring"),
            n if n == END - 5 => got(&mut pr, &[true, false], "shown again: its 15 s start over"),
            n if n == END + 5 => got(&mut pr, &[true, false, false], "the timeout answers false"),
            n if n == END + 12 => {
                got(&mut pr, &[true, false, false], "the timeout answers once");
                pr.check(!visible(h), "hidden after the timeout");
                if !pr.fails.iter().any(|f| f.starts_with("focus")) {
                    println!("PASS focus never comes to the prompt");
                }
                println!("{}", if pr.fails.is_empty() { "all passed".to_string() } else { format!("FAILED: {:?}", pr.fails) });
                std::process::exit(if pr.fails.is_empty() { 0 } else { 1 });
            }
            _ => {}
        }
    });
    pill::run(|| {}).unwrap();
}

const ME_EN: &str = "Okay, then we test the installer once more on a clean machine and move the release to Thursday";
const THEM_EN: &str = "Yes, we have already tested it on two machines, what is left is the docs and replying to users";

/// Dictated in the promo's dictation parts: a sentence into an empty field, and one word dropped into a sentence.
const DICTATION: &str = "Привіт! Надсилаю звіт за тиждень.";
const DICTATION_EN: &str = "Hi! Sending the weekly report.";
const WORD: &str = "П’ятницю";
const WORD_EN: &str = "Tomorrow";

/// One part of the promo frames: its folder name and length in frames.
fn part_length(name: &str, en: bool) -> u32 {
    let words = |s: &str| s.split(' ').count() as u32;
    match name {
        "offer" => 60,
        "conversation" => 150,
        "dictation" => DICT_FROM + words(if en { DICTATION_EN } else { DICTATION }) * DICT_STEP + DICT_TAIL,
        "word" => DICT_FROM + words(if en { WORD_EN } else { WORD }) * DICT_STEP + DICT_TAIL,
        "clipboard" => 100,
        "compact" => COMPACT_UNFOLD + 90,
        _ => panic!("unknown part {name}: offer, conversation, dictation, word, clipboard, compact"),
    }
}

/// Dictation parts: words appear from this frame, one every DICT_STEP; after the last, DICT_TAIL frames of
/// processing (12) and success.
const DICT_FROM: u32 = 8;
const DICT_STEP: u32 = 7;
const DICT_TAIL: u32 = 12 + 30;
/// The compact conversation pill: the cursor stands in on it from this frame (it folded into a dot after 5 s).
const COMPACT_UNFOLD: u32 = 185;
/// Frames between parts, for the pill to slide away.
const PART_GAP: u32 = 24;

/// The promo frames, one snapshot per frame at 30 fps into <dir>/<part>/NNNN.rgba, then <dir>/done. `parts`: offer
/// (the call prompt for Telegram, off every screen), conversation (a conversation with its text growing), dictation
/// (a sentence dictated: recording, processing, success), word (one word so), clipboard (the text left on the
/// clipboard), compact (a conversation without text: folds into a dot, then the cursor stands in on it and it
/// unfolds). The pill parts show at their usual place on the screen, never active.
fn record_frames(p: pill::PillHandle, look: pill::Look, level: Rc<Cell<f32>>, dir: std::path::PathBuf, parts: Vec<String>) {
    let en = texts::current() == texts::Lang::En;
    let (me, them) = if en { (ME_EN, THEM_EN) } else { (ME, THEM) };
    let (me, them): (Vec<&str>, Vec<&str>) = (me.split(' ').collect(), them.split(' ').collect());
    // (name, first frame, end frame)
    let mut plan = vec![];
    let mut at = 2u32;
    for name in &parts {
        let n = part_length(name, en);
        std::fs::create_dir_all(dir.join(name)).unwrap();
        plan.push((name.clone(), at, at + n));
        at += n + PART_GAP;
    }
    let total = at;
    let save = |path: std::path::PathBuf, shot: Option<(u32, u32, Vec<u8>)>| {
        if let Some((w, h, px)) = shot {
            let mut b = w.to_le_bytes().to_vec();
            b.extend(h.to_le_bytes());
            b.extend(px);
            let _ = std::fs::write(path, b);
        }
    };
    let frame = Rc::new(Cell::new(0u32));
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(1000 / 30), move || {
        let f = frame.get();
        frame.set(f + 1);
        if f == 0 {
            p.solid(true);
            p.configure(pill::Look { theme: "dark".into(), ..look.clone() });
            return;
        }
        if f == total {
            let list: Vec<String> = plan.iter().map(|(n, a, b)| format!("{n} {}", b - a)).collect();
            let _ = std::fs::write(dir.join("done"), list.join(", ") + "\n");
            let _ = slint::quit_event_loop();
            return;
        }
        // the call prompt is asked for a frame early, so its first saved frame is already drawn
        if plan.iter().any(|(n, a, _)| n == "offer" && *a == f + 1) {
            p.offer("Telegram");
        }
        let Some((name, start, end)) = plan.iter().find(|(_, a, b)| (*a..=*b).contains(&f)) else {
            return;
        };
        let k = f - start;
        if f == *end {
            match name.as_str() {
                "offer" => p.offer_end(),
                "conversation" | "compact" => {
                    pill::demo_hover(None);
                    p.conversation_end();
                }
                _ => {}
            }
            return;
        }
        let file = dir.join(name).join(format!("{k:04}.rgba"));
        match name.as_str() {
            "offer" => save(file, pill::offer::snapshot()),
            "conversation" | "compact" => {
                let text = name == "conversation";
                let t = k as f32 * 0.2;
                // the compact one talks in turns all along
                let turn = if text { k } else { k % 140 };
                let words = |list: &[&str], from: u32| if text { list[..((k.saturating_sub(from) / 6) as usize).min(list.len())].join(" ") } else { String::new() };
                if !text {
                    pill::demo_hover(Some(k >= COMPACT_UNFOLD));
                }
                p.conversation(pill::Conversation {
                    seconds: 754 + (k / 30) as u64,
                    me_level: if turn < 70 { 0.01 + 0.06 * t.sin().abs() } else { 0.004 },
                    them_level: if turn >= 70 { 0.004 + 0.03 * (t * 0.7).cos().abs() } else { 0.003 },
                    me: words(&me, 4),
                    them: words(&them, 70),
                    text,
                });
                save(file, pill::snapshot());
            }
            "dictation" | "word" => {
                let said = match (name.as_str(), en) {
                    ("dictation", false) => DICTATION,
                    ("dictation", true) => DICTATION_EN,
                    (_, false) => WORD,
                    _ => WORD_EN,
                };
                let words: Vec<&str> = said.split(' ').collect();
                let spoken = DICT_FROM + words.len() as u32 * DICT_STEP;
                if k == 0 {
                    p.recording();
                }
                if k < spoken {
                    level.set(if k >= DICT_FROM - 4 { 0.02 + 0.05 * ((k as f32 * 0.7).sin().abs()) } else { 0.003 });
                    if k >= DICT_FROM && (k - DICT_FROM).is_multiple_of(DICT_STEP) {
                        let n = ((k - DICT_FROM) / DICT_STEP + 1) as usize;
                        p.text(&words[..n].join(" "), "");
                    }
                } else if k == spoken {
                    level.set(0.0);
                    p.processing();
                } else if k == spoken + 12 {
                    p.success();
                }
                save(file, pill::snapshot());
            }
            "clipboard" => {
                if k == 0 {
                    p.on_clipboard(texts::tr("Не вдалося вставити. Ctrl+V вставить"));
                }
                save(file, pill::snapshot());
            }
            _ => {}
        }
    });
    pill::run(|| {}).unwrap();
}

fn main() {
    if std::env::args().skip_while(|a| a != "--lang").nth(1).is_some_and(|l| l == "en") {
        texts::set(texts::Lang::En);
    }
    pill::select_backend().unwrap();
    let stops = Rc::new(Cell::new(0));
    let cancels = Rc::new(Cell::new(0));
    let (s2, c2) = (stops.clone(), cancels.clone());
    let level = Rc::new(Cell::new(0.0f32));
    let l2 = level.clone();
    let size: f32 = std::env::args().skip_while(|a| a != "--size").nth(1).and_then(|v| v.parse().ok()).unwrap_or(1.0);
    let look = pill::Look { size, ..pill::Look::default() };
    let p = pill::Pill::start(Box::new(move || l2.get()), look.clone(), move || s2.set(s2.get() + 1), move || c2.set(c2.get() + 1)).unwrap();
    if let Some(dir) = std::env::args().skip_while(|a| a != "--record").nth(1) {
        let parts = std::env::args().skip_while(|a| a != "--parts").nth(1).unwrap_or_else(|| "offer,conversation".into());
        return record_frames(p, look, level, dir.into(), parts.split(',').map(String::from).collect());
    }
    if let Some(dir) = std::env::args().skip_while(|a| a != "--offer").nth(1) {
        return offer_states(p, look, dir.into());
    }
    if let Some(dir) = std::env::args().skip_while(|a| a != "--conversation").nth(1) {
        return conversation_states(p, look, stops, dir.into());
    }
    if let Some(dir) = std::env::args().skip_while(|a| a != "--screen").nth(1) {
        return screen_states(p, level, dir.into());
    }
    let shots: Option<std::path::PathBuf> = std::env::args().skip_while(|a| a != "--snapshots").nth(1).map(Into::into);
    let glass_shot: Option<std::path::PathBuf> = std::env::args().skip_while(|a| a != "--glass-shot").nth(1).map(Into::into);
    if shots.is_some() {
        p.solid(true);
    }
    let shot = move |name: &str| {
        if let (Some(dir), Some((w, h, px))) = (&shots, pill::snapshot()) {
            let mut b = w.to_le_bytes().to_vec();
            b.extend(h.to_le_bytes());
            b.extend(px);
            let _ = std::fs::write(dir.join(format!("{name}.rgba")), b);
        }
    };
    let shown_on = Rc::new(Cell::new(cursor_screen()));
    let probe = Rc::new(RefCell::new(Probe { fails: vec![] }));
    let words = SAMPLE.split(' ').collect::<Vec<_>>();
    let step = Rc::new(Cell::new(0usize));
    let cpu_mark = Rc::new(Cell::new(0.0f64));
    let timer = slint::Timer::default();
    let (pr, st, lv, cpu_mark) = (probe.clone(), step.clone(), level.clone(), cpu_mark.clone());
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(100), move || {
        let i = st.get();
        st.set(i + 1);
        let t = i as f64 / 10.0;
        let mut pr = pr.borrow_mut();
        let h = pill_hwnd();
        if focus_is_ours() && !pr.fails.iter().any(|f| f.starts_with("focus")) {
            pr.check(false, "focus never comes to the pill");
        }
        match i {
            3 => {
                shown_on.set(cursor_screen());
                p.recording();
            }
            4..=30 => {
                lv.set(0.02 + 0.05 * ((t * 7.0).sin().abs() as f32));
                let n = ((i - 4) * words.len() / 26).min(words.len());
                p.text(&words[..n.saturating_sub(2)].join(" "), &words[n.saturating_sub(2)..n].join(" "));
                if i == 8 {
                    cpu_mark.set(process_cpu());
                }
                if i == 22 {
                    pr.check(stops.get() == 1 && cancels.get() == 0, &format!("stop (left) reached, not cancel ({} / {})", stops.get(), cancels.get()));
                    let mut wr = RECT::default();
                    // SAFETY: plain query on our own window.
                    let _ = unsafe { GetWindowRect(h, &mut wr) };
                    let scale = (wr.right - wr.left) as f32 / 480.0;
                    click(h, scale, 452.0); // cancel, in the corner
                }
                if let Some(dir) = &glass_shot {
                    // SAFETY: capture setting of our own window, put back right after.
                    unsafe {
                        if i == 22 {
                            let _ = SetWindowDisplayAffinity(h, WDA_NONE);
                        }
                        if i == 24 {
                            let mut wr = RECT::default();
                            let _ = GetWindowRect(h, &mut wr);
                            let _ = std::fs::write(dir.join("live-glass.rgba"), screen(wr));
                            let _ = SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE);
                        }
                    }
                }
                if i == 28 {
                    let busy = (process_cpu() - cpu_mark.get()) / 2.0 * 100.0;
                    println!("     CPU while recording: {busy:.1} % of one core (drawing, text)");
                    pr.check(busy < 25.0, "pill costs under a quarter of one core while recording");
                }
                if i == 20 {
                    let mut wr = RECT::default();
                    let mut a = 0u32;
                    // SAFETY: plain queries on our own window.
                    let ex = unsafe {
                        let _ = GetWindowRect(h, &mut wr);
                        let _ = GetWindowDisplayAffinity(h, &mut a);
                        GetWindowLongPtrW(h, GWL_EXSTYLE) as u32
                    };
                    let (work, scale) = shown_on.get();
                    pr.check(visible(h), "shown while recording");
                    pr.check(a == 0x11, &format!("left out of screen capture (affinity {a})"));
                    let want = WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0 | WS_EX_LAYERED.0 | WS_EX_TOPMOST.0;
                    pr.check(ex & want == want, &format!("no-activate, tool, layered, topmost styles ({ex:#x})"));
                    let (px, py, ..) = pill::place(work, scale, &look);
                    pr.check((wr.left, wr.top) == (px, py), &format!("placed at {px},{py} on the cursor's screen (is {},{})", wr.left, wr.top));
                    let (w, hh) = (wr.right - wr.left, wr.bottom - wr.top);
                    pr.check((w - (480.0 * scale * size) as i32).abs() <= 2 && (hh - (137.0 * scale * size) as i32).abs() <= 2, &format!("sized 480×137 logical × {size} at {scale} ({w}×{hh})"));
                    // the middle of the text area: clicks go to the window below
                    let mid = POINT { x: wr.left + w / 2, y: wr.top + (100.0 * scale * size) as i32 };
                    // SAFETY: plain query.
                    pr.check(unsafe { WindowFromPoint(mid) } != h, "clicks pass through the text area");
                    // a posted click on the stop button (client coordinates of its centre); cancel follows at i == 22
                    click(h, scale * size, 420.0);
                }
            }
            31 => {
                shot("recording");
                p.processing();
            }
            38 => shot("processing"),
            48 => shot("success"),
            57 => shot("failure"),
            45 => p.success(),
            47 => pr.check(visible(h), "success shown"),
            53 => pr.check(!visible(h), "hidden after success (0.4 s + slide)"),
            55 => p.failure("Нічого не почуто"),
            60 => pr.check(visible(h), "failure shown without a recording"),
            68 => pr.check(!visible(h), "hidden after failure (0.8 s + slide)"),
            // the settings window's preview: no recording, sample text, clicks go through everywhere
            69 => {
                shown_on.set(cursor_screen());
                p.preview(Some(pill::Look { position: "top-right".into(), size: 1.3, margin: 60.0, ..look.clone() }));
            }
            75 => {
                pr.check(visible(h), "preview shows the pill without a recording");
                let (good, how) = placed_as(h, shown_on.get(), &pill::Look { position: "top-right".into(), size: 1.3, margin: 60.0, ..look.clone() });
                pr.check(good, &format!("preview at its look's place and size ({how})"));
                // SAFETY: plain query on our own window.
                let ex = unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } as u32;
                pr.check(ex & WS_EX_TRANSPARENT.0 != 0, "clicks pass through the whole preview");
                // saved meanwhile: comes back when the preview ends
                p.configure(pill::Look { margin: 200.0, ..look.clone() });
                shown_on.set(cursor_screen());
                p.preview(Some(pill::Look { position: "bottom-left".into(), size: 0.8, margin: 300.0, ..look.clone() }));
            }
            78 => {
                let (good, how) = placed_as(h, shown_on.get(), &pill::Look { position: "bottom-left".into(), size: 0.8, margin: 300.0, ..look.clone() });
                pr.check(good, &format!("preview moves and resizes at once ({how})"));
                p.preview(None);
            }
            86 => {
                pr.check(!visible(h), "hidden when the preview ends");
                shown_on.set(cursor_screen());
                p.recording();
            }
            90 => {
                let (good, how) = placed_as(h, shown_on.get(), &pill::Look { margin: 200.0, ..look.clone() });
                pr.check(visible(h) && good, &format!("the next recording shows at the saved place ({how})"));
                p.cancelled();
            }
            // text left on the clipboard: its own look, held 2.5 s, then gone
            96 => {
                p.recording();
                p.text(&words[..8].join(" "), "");
            }
            98 => p.on_clipboard("Не вдалося вставити. Ctrl+V вставить"),
            101 => {
                shot("on-clipboard");
                pr.check(visible(h), "on-clipboard notice shown");
            }
            118 => pr.check(visible(h), "on-clipboard notice still shown after 2 s"),
            130 => pr.check(!visible(h), "hidden after the on-clipboard notice (2.5 s + slide)"),
            131 => {
                drop(pr);
                let mut pr = probe.borrow_mut();
                pr.check(stops.get() == 1, &format!("stop button click reached ({})", stops.get()));
                pr.check(cancels.get() == 1, &format!("cancel button click reached ({})", cancels.get()));
                if !pr.fails.iter().any(|f| f.starts_with("focus")) {
                    println!("PASS focus never comes to the pill");
                }
                println!("{}", if pr.fails.is_empty() { "all passed".to_string() } else { format!("FAILED: {:?}", pr.fails) });
                std::process::exit(if pr.fails.is_empty() { 0 } else { 1 });
            }
            _ => {}
        }
    });
    pill::run(|| {}).unwrap();
}
