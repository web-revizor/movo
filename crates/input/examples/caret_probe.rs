//! What Windows UI Automation tells about the text around the caret in the focused field of any program (the way a
//! screen reader reads it), to learn where dictation could pick the first letter and the end by itself.
//! caret_probe [--log <file>] [--seconds N]
//! Once a second: the focused program and field, and the text just before and after the caret when the field gives it
//! (TextPattern2 caret, else TextPattern selection), else whether it gives its whole value (ValuePattern) or nothing.
//! Then what dictation itself reads there (`input::caret::read`: the caret's line only) and how long that took.
//! Prints a line when that changes; reads only, never types, copies or moves the caret. Ends after N s (default 600).

use std::io::Write;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::Win32::UI::Accessibility::*;
use windows::core::{BOOL, PWSTR};

const AROUND: i32 = 40;

fn process_name(pid: i32) -> String {
    // SAFETY: a query handle closed right after use; the buffer outlives the call.
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid as u32) else { return format!("pid {pid}") };
        let mut buf = [0u16; 512];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(h);
        if !ok {
            return format!("pid {pid}");
        }
        let path = String::from_utf16_lossy(&buf[..n as usize]);
        path.rsplit('\\').next().unwrap_or(&path).to_string()
    }
}

/// The text up to AROUND characters before and after the caret range `r`.
fn around(r: &IUIAutomationTextRange) -> Option<(String, String)> {
    // SAFETY: COM calls on ranges owned here.
    unsafe {
        let before = r.Clone().ok()?;
        before.MoveEndpointByRange(TextPatternRangeEndpoint_End, r, TextPatternRangeEndpoint_Start).ok()?;
        before.MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -AROUND).ok()?;
        let after = r.Clone().ok()?;
        after.MoveEndpointByRange(TextPatternRangeEndpoint_Start, r, TextPatternRangeEndpoint_End).ok()?;
        after.MoveEndpointByUnit(TextPatternRangeEndpoint_End, TextUnit_Character, AROUND).ok()?;
        Some((before.GetText(AROUND * 2).ok()?.to_string(), after.GetText(AROUND * 2).ok()?.to_string()))
    }
}

fn look(uia: &IUIAutomation) -> String {
    // SAFETY: COM calls on objects owned here.
    unsafe {
        let Ok(el) = uia.GetFocusedElement() else { return "no focused element".into() };
        let app = el.CurrentProcessId().map(process_name).unwrap_or_default();
        let class = el.CurrentClassName().map(|b| b.to_string()).unwrap_or_default();
        let kind = el.CurrentLocalizedControlType().map(|b| b.to_string()).unwrap_or_default();
        let head = format!("{app} · {kind} · {class}");
        if let Ok(tp2) = el.GetCurrentPatternAs::<IUIAutomationTextPattern2>(UIA_TextPattern2Id) {
            let mut active = BOOL(0);
            if let Ok(r) = tp2.GetCaretRange(&mut active)
                && let Some((b, a)) = around(&r)
            {
                return format!("{head}\n  CARET (TextPattern2): before «{}» | after «{}»", b.replace('\n', "⏎"), a.replace('\n', "⏎"));
            }
        }
        if let Ok(tp) = el.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
            && let Ok(sel) = tp.GetSelection()
            && sel.Length().unwrap_or(0) > 0
            && let Ok(r) = sel.GetElement(0)
            && let Some((b, a)) = around(&r)
        {
            return format!("{head}\n  CARET (TextPattern selection): before «{}» | after «{}»", b.replace('\n', "⏎"), a.replace('\n', "⏎"));
        }
        if let Ok(v) = el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) {
            let text = v.CurrentValue().map(|b| b.to_string()).unwrap_or_default();
            let tail: String = text.chars().rev().take(AROUND as usize).collect::<Vec<_>>().into_iter().rev().collect();
            return format!("{head}\n  VALUE only (no caret): ends «{}»", tail.replace('\n', "⏎"));
        }
        format!("{head}\n  NOTHING: the field gives no text")
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |name: &str| args.iter().skip_while(|a| *a != name).nth(1).cloned();
    let mut log = arg("--log").map(|p| std::fs::File::create(p).expect("--log file"));
    let seconds: u64 = arg("--seconds").and_then(|v| v.parse().ok()).unwrap_or(600);
    // SAFETY: COM set up once for this thread; the automation object lives to the end.
    let uia: IUIAutomation = unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).expect("UI Automation")
    };
    println!("Put the caret into fields of different programs; Ctrl+C or {seconds} s to end.");
    let (start, mut last) = (Instant::now(), String::new());
    while start.elapsed() < Duration::from_secs(seconds) {
        let t0 = Instant::now();
        let read = input::caret::read();
        let ms = t0.elapsed().as_millis();
        let now = match read {
            Some(a) => format!("{}
  dictation reads: before {} chars «{}» | after {} chars «{}»", look(&uia), a.before.chars().count(),
                a.before, a.after.chars().count(), a.after),
            None => format!("{}
  dictation reads nothing", look(&uia)),
        };
        if ms > 50 {
            println!("  (read took {ms} ms)");
        }
        if now != last {
            let line = format!("[{:>4.0} s] {now}", start.elapsed().as_secs_f64());
            println!("{line}");
            if let Some(f) = log.as_mut() {
                let _ = writeln!(f, "{line}");
            }
            last = now;
        }
        std::thread::sleep(Duration::from_millis(1000));
    }
}
