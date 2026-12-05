//! Spike (throwaway): can a Slint window be the recording pill? Prints PASS-relevant numbers as one JSON line.
//!
//! pill-spike.exe [--seconds 20]     SLINT_BACKEND=winit-software | winit-femtovg picks the renderer
#![windows_subsystem = "windows"]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::time::{Duration, Instant};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::{WinitWindowAccessor, winit};
use slint::{ComponentHandle, Rgba8Pixel, SharedPixelBuffer};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::WindowsAndMessaging::*;
use winit::platform::windows::{CornerPreference, WindowAttributesExtWindows};

slint::include_modules!();

const BOTTOM_OFFSET: i32 = 90;
const GLASS_FPS: u64 = 8;
const BLUR: usize = 2; // 8 px at quarter size
const TINT: [f32; 3] = [27.0, 31.0, 39.0];
const TINT_SHARE: f32 = 0.35;

fn percentile(v: &mut [f64], p: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((v.len() - 1) as f64 * p).round() as usize]
}

/// Screen rect under the pill, quarter size, blurred and tinted (the pill itself is excluded from capture).
fn glass(r: RECT) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if w <= 0 || h <= 0 {
        return None;
    }
    let mut px = vec![0u8; (w * h * 4) as usize];
    // SAFETY: plain GDI calls; every handle is released below.
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(dc, bmp.into());
        let _ = BitBlt(dc, 0, 0, w, h, Some(screen), r.left, r.top, SRCCOPY);
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        GetDIBits(dc, bmp, 0, h as u32, Some(px.as_mut_ptr().cast()), &mut bi, DIB_RGB_COLORS);
        SelectObject(dc, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
    }
    let (qw, qh) = ((w / 4).max(1) as usize, (h / 4).max(1) as usize);
    let mut q = vec![[0f32; 3]; qw * qh];
    for y in 0..qh {
        for x in 0..qw {
            let mut s = [0f32; 3];
            for dy in 0..4 {
                for dx in 0..4 {
                    let i = (((y * 4 + dy) * w as usize) + x * 4 + dx) * 4;
                    s[0] += px[i + 2] as f32;
                    s[1] += px[i + 1] as f32;
                    s[2] += px[i] as f32;
                }
            }
            q[y * qw + x] = [s[0] / 16.0, s[1] / 16.0, s[2] / 16.0];
        }
    }
    for _ in 0..2 {
        let src = q.clone();
        for y in 0..qh {
            for x in 0..qw {
                let mut s = [0f32; 3];
                let mut n = 0.0;
                for yy in y.saturating_sub(BLUR)..(y + BLUR + 1).min(qh) {
                    for xx in x.saturating_sub(BLUR)..(x + BLUR + 1).min(qw) {
                        let p = src[yy * qw + xx];
                        s[0] += p[0];
                        s[1] += p[1];
                        s[2] += p[2];
                        n += 1.0;
                    }
                }
                q[y * qw + x] = [s[0] / n, s[1] / n, s[2] / n];
            }
        }
    }
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(qw as u32, qh as u32);
    for (d, p) in buf.make_mut_slice().iter_mut().zip(&q) {
        let c = |k: usize| (p[k] * (1.0 - TINT_SHARE) + TINT[k] * TINT_SHARE) as u8;
        *d = Rgba8Pixel { r: c(0), g: c(1), b: c(2), a: 255 };
    }
    Some(buf)
}

fn hwnd_of(ui: &Pill) -> Option<HWND> {
    ui.window().with_winit_window(|w: &winit::window::Window| match w.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut _)),
        _ => None,
    })?
}

fn main() {
    let seconds: f64 = std::env::args()
        .skip_while(|a| a != "--seconds")
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(20.0);
    slint::BackendSelector::new()
        .with_winit_window_attributes_hook(|a| {
            a.with_active(false)
                .with_window_level(winit::window::WindowLevel::AlwaysOnTop)
                .with_content_protected(std::env::var_os("PILL_CAPTURABLE").is_none())
                .with_skip_taskbar(true)
                .with_corner_preference(CornerPreference::Round)
        })
        .select()
        .expect("backend");

    let ui = Pill::new().expect("pill");
    // bottom-center of the work area of the monitor under the cursor
    let scale = ui.window().scale_factor();
    let (pw, ph) = ((480.0 * scale) as i32, (120.0 * scale) as i32);
    let mut cur = POINT::default();
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: plain user32 queries with valid out pointers.
    unsafe {
        let _ = GetCursorPos(&mut cur);
        let _ = GetMonitorInfoW(MonitorFromPoint(cur, MONITOR_DEFAULTTONEAREST), &mut mi);
    }
    let wa = mi.rcWork;
    let (px, py) = ((wa.left + wa.right - pw) / 2, wa.bottom - BOTTOM_OFFSET - ph);
    ui.window().set_position(slint::PhysicalPosition::new(px, py));

    let stops = Rc::new(Cell::new(0u32));
    let s2 = stops.clone();
    ui.on_stop_clicked(move || {
        s2.set(s2.get() + 1);
        println!("STOP");
    });

    let frames: Rc<RefCell<Vec<f64>>> = Rc::default();
    let render_start: Rc<Cell<Option<Instant>>> = Rc::default();
    let (f2, r2) = (frames.clone(), render_start.clone());
    let notifier = ui
        .window()
        .set_rendering_notifier(move |state, _| match state {
            slint::RenderingState::BeforeRendering => r2.set(Some(Instant::now())),
            slint::RenderingState::AfterRendering => {
                if let Some(t) = r2.take() {
                    f2.borrow_mut().push(t.elapsed().as_secs_f64() * 1000.0);
                }
            }
            _ => {}
        })
        .is_ok();

    ui.show().expect("show");
    // winit creates the window once the event loop runs: styles are applied on the first tick that finds it
    let hwnd_cell: Rc<Cell<HWND>> = Rc::new(Cell::new(HWND(std::ptr::null_mut())));
    let affinity = Rc::new(Cell::new(0u32));
    let setup = {
        let (hwnd_cell, affinity) = (hwnd_cell.clone(), affinity.clone());
        move |ui: &Pill| -> Option<HWND> {
            if !hwnd_cell.get().0.is_null() {
                return Some(hwnd_cell.get());
            }
            let hwnd = hwnd_of(ui)?;
            let mut a = 0u32;
            // SAFETY: style changes and a query on our own window.
            unsafe {
                let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                SetWindowLongPtrW(
                    hwnd,
                    GWL_EXSTYLE,
                    ex | (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0 | WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) as isize,
                );
                let _ = SetLayeredWindowAttributes(hwnd, Default::default(), 255, LWA_ALPHA);
                let _ = GetWindowDisplayAffinity(hwnd, &mut a);
            }
            affinity.set(a);
            hwnd_cell.set(hwnd);
            Some(hwnd)
        }
    };

    // glass thread
    let rect = Arc::new([AtomicI32::new(0), AtomicI32::new(0), AtomicI32::new(0), AtomicI32::new(0)]);
    let stop_glass = Arc::new(AtomicBool::new(false));
    let grabs: Arc<std::sync::Mutex<Vec<f64>>> = Arc::default();
    {
        let (rect, stop_glass, grabs, weak) = (rect.clone(), stop_glass.clone(), grabs.clone(), ui.as_weak());
        std::thread::spawn(move || {
            while !stop_glass.load(Ordering::Relaxed) {
                let r = RECT {
                    left: rect[0].load(Ordering::Relaxed),
                    top: rect[1].load(Ordering::Relaxed),
                    right: rect[2].load(Ordering::Relaxed),
                    bottom: rect[3].load(Ordering::Relaxed),
                };
                let t = Instant::now();
                if let Some(buf) = glass(r) {
                    grabs.lock().unwrap().push(t.elapsed().as_secs_f64() * 1000.0);
                    let w = weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = w.upgrade() {
                            ui.set_glass(slint::Image::from_rgba8(buf));
                        }
                    });
                }
                std::thread::sleep(Duration::from_millis(1000 / GLASS_FPS));
            }
        });
    }

    // 40 fps driver: time, level bars, words, click-through outside the stop button
    let t0 = Instant::now();
    let ticks: Rc<RefCell<Vec<f64>>> = Rc::default();
    let last = Rc::new(Cell::new(Instant::now()));
    let over_button = Rc::new(Cell::new(false));
    let words = "Спочатку вони додали просто перемикач в колодкоді в програмці в самій щоб можна було ліміт токенів обрати".split(' ').collect::<Vec<_>>();
    let timer = slint::Timer::default();
    {
        let (weak, ticks, last, over_button, rect) = (ui.as_weak(), ticks.clone(), last.clone(), over_button.clone(), rect.clone());
        let setup = setup.clone();
        timer.start(slint::TimerMode::Repeated, Duration::from_millis(25), move || {
            let Some(ui) = weak.upgrade() else { return };
            let Some(hwnd) = setup(&ui) else { return };
            let now = Instant::now();
            if t0.elapsed().as_secs_f64() > 1.5 { ticks.borrow_mut().push(now.duration_since(last.get()).as_secs_f64() * 1000.0); }
            last.set(now);
            let t = t0.elapsed().as_secs_f64();
            ui.set_t(t as f32);
            let bars: Vec<f32> = (0..16).map(|i| (0.5 + 0.5 * ((t * 6.0 + i as f64 * 0.7).sin())) as f32).collect();
            ui.set_bars(std::rc::Rc::new(slint::VecModel::from(bars)).into());
            let n = ((t / 0.3) as usize).min(words.len());
            ui.set_sure(words[..n.saturating_sub(3)].join(" ").into());
            ui.set_draft(words[n.saturating_sub(3)..n].join(" ").into());

            let mut wr = RECT::default();
            let mut c = POINT::default();
            // SAFETY: queries on our own window and the cursor.
            unsafe {
                let _ = GetWindowRect(hwnd, &mut wr);
                let _ = GetCursorPos(&mut c);
            }
            for (a, v) in rect.iter().zip([wr.left, wr.top, wr.right, wr.bottom]) {
                a.store(v, Ordering::Relaxed);
            }
            let sc = ui.window().scale_factor();
            let bx = wr.left + (ui.get_stop_x() * sc) as i32;
            let by = wr.top + (ui.get_stop_y() * sc) as i32;
            let size = (24.0 * sc) as i32;
            let inside = c.x >= bx && c.x < bx + size && c.y >= by && c.y < by + size;
            if inside != over_button.get() {
                over_button.set(inside);
                // SAFETY: style change on our own window.
                unsafe {
                    let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                    let ex = if inside { ex & !(WS_EX_TRANSPARENT.0 as isize) } else { ex | WS_EX_TRANSPARENT.0 as isize };
                    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex);
                }
            }
        });
    }

    // probe (no real cursor or focus use): hit-testing at the stop button with the button "hovered" and not, a posted
    // click reaching the stop handler, and the foreground window unchanged by showing the pill.
    let probe = slint::Timer::default();
    let probe_out: Rc<RefCell<String>> = Rc::default();
    // SAFETY: query only.
    let fg_before = unsafe { GetForegroundWindow() };
    {
        let (weak, over_button, probe_out, stops, hwnd_cell) =
            (ui.as_weak(), over_button.clone(), probe_out.clone(), stops.clone(), hwnd_cell.clone());
        probe.start(slint::TimerMode::SingleShot, Duration::from_secs(2), move || {
            let Some(ui) = weak.upgrade() else { return };
            let hwnd = hwnd_cell.get();
            let sc = ui.window().scale_factor();
            let mut wr = RECT::default();
            // SAFETY: queries and messages on our own window.
            unsafe {
                let _ = GetWindowRect(hwnd, &mut wr);
                let (lx, ly) = (ui.get_stop_x() * sc + 12.0 * sc, ui.get_stop_y() * sc + 12.0 * sc);
                let pt = POINT { x: wr.left + lx as i32, y: wr.top + ly as i32 };
                let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                let through = WindowFromPoint(pt) != hwnd;
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex & !(WS_EX_TRANSPARENT.0 as isize));
                over_button.set(true);
                let hit = WindowFromPoint(pt) == hwnd;
                let before = stops.get();
                let lp = windows::Win32::Foundation::LPARAM(((ly as i32) << 16 | (lx as i32 & 0xffff)) as isize);
                let _ = PostMessageW(Some(hwnd), WM_MOUSEMOVE, windows::Win32::Foundation::WPARAM(0), lp);
                let _ = PostMessageW(Some(hwnd), WM_LBUTTONDOWN, windows::Win32::Foundation::WPARAM(1), lp);
                let _ = PostMessageW(Some(hwnd), WM_LBUTTONUP, windows::Win32::Foundation::WPARAM(0), lp);
                let fg = GetForegroundWindow();
                *probe_out.borrow_mut() = format!(
                    "\"click_through_outside_hover\":{through},\"hit_when_hovered\":{hit},\"stops_before_click\":{before},\"foreground_unchanged\":{},\"pill_is_foreground\":{}",
                    fg == fg_before,
                    fg == hwnd
                );
            }
        });
    }

    let end = slint::Timer::default();
    {
        let (frames, ticks, grabs, stops, stop_glass, probe_out) =
            (frames.clone(), ticks.clone(), grabs.clone(), stops.clone(), stop_glass.clone(), probe_out.clone());
        let affinity = affinity.clone();
        end.start(slint::TimerMode::SingleShot, Duration::from_secs_f64(seconds), move || {
            stop_glass.store(true, Ordering::Relaxed);
            let mut pmc = PROCESS_MEMORY_COUNTERS { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
            // SAFETY: query on our own process.
            unsafe {
                let _ = GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, pmc.cb);
            }
            let (mut c, mut e, mut k, mut u) = Default::default();
            // SAFETY: query on our own process.
            unsafe {
                let _ = windows::Win32::System::Threading::GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u);
            }
            let ft = |f: windows::Win32::Foundation::FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e7;
            let cpu_pct = (ft(k) + ft(u)) / t0.elapsed().as_secs_f64() * 100.0;
            let mut f = frames.borrow().clone();
            let mut tk = ticks.borrow().clone();
            let mut g = grabs.lock().unwrap().clone();
            println!(
                "{{\"renderer_notifier\":{notifier},\"frames\":{},\"frame_p95_ms\":{:.2},\"frame_max_ms\":{:.2},\"tick_p95_ms\":{:.2},\"tick_max_ms\":{:.2},\"glass_grabs\":{},\"glass_p95_ms\":{:.2},\"mem_mb\":{:.1},\"peak_mem_mb\":{:.1},\"affinity\":{},\"stops\":{},\"cpu_pct_one_core\":{cpu_pct:.1},{}}}",
                f.len(),
                percentile(&mut f, 0.95),
                f.iter().cloned().fold(0.0, f64::max),
                percentile(&mut tk, 0.95),
                tk.iter().cloned().fold(0.0, f64::max),
                g.len(),
                percentile(&mut g, 0.95),
                pmc.WorkingSetSize as f64 / 1048576.0,
                pmc.PeakWorkingSetSize as f64 / 1048576.0,
                affinity.get(),
                stops.get(),
                probe_out.borrow(),
            );
            let _ = slint::quit_event_loop();
        });
    }
    slint::run_event_loop().expect("run");
}
