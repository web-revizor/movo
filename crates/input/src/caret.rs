//! The text right before and after the caret in the focused field of any program, read through Windows UI Automation
//! (the way screen readers read it): reads only, never types, copies or moves the caret.
//!
//! Some fields give the caret itself (TextPattern2), others only their selection (TextPattern), which an empty
//! selection turns into the caret. Chromium-based apps give the whole page's text around it: what lies beyond the
//! field starts after a line break or an embedded object, so the text is cut there. The read runs on its own thread
//! and is given up after `WAIT`: a busy program must not hold the paste back.

use std::sync::mpsc;
use std::time::Duration;

use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Accessibility::*;
use windows::core::BOOL;

/// How long a field has to answer.
pub const WAIT: Duration = Duration::from_millis(250);
const AROUND: i32 = 40;
/// What Chromium puts between blocks of a page: a line break and the object replacement character.
const BREAKS: [char; 3] = ['\n', '\r', '\u{FFFC}'];

/// The field's text before the caret (to the start of its line) and after it (to the end of its line).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Around {
    pub before: String,
    pub after: String,
}

impl Around {
    /// Cuts what lies beyond the line the caret is on.
    pub fn cut(before: &str, after: &str) -> Around {
        let before = before.rfind(BREAKS).map_or(before, |i| &before[i + before[i..].chars().next().map_or(1, char::len_utf8)..]);
        let after = after.find(BREAKS).map_or(after, |i| &after[..i]);
        Around { before: before.to_string(), after: after.to_string() }
    }
}

/// The text around the caret in the focused field; None when nothing has the focus, the field gives no caret or it
/// does not answer within `WAIT`.
pub fn read() -> Option<Around> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("caret".into())
        .spawn(move || {
            let _ = tx.send(read_here());
        })
        .ok()?;
    rx.recv_timeout(WAIT).ok().flatten()
}

fn read_here() -> Option<Around> {
    // SAFETY: COM set up and torn down on this thread; every object is dropped before CoUninitialize.
    unsafe {
        let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let r = (|| {
            let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
            let el = uia.GetFocusedElement().ok()?;
            let caret = caret_range(&el)?;
            let (b, a) = around(&caret)?;
            Some(Around::cut(&b, &a))
        })();
        if com {
            CoUninitialize();
        }
        r
    }
}

/// The caret as an empty range.
unsafe fn caret_range(el: &IUIAutomationElement) -> Option<IUIAutomationTextRange> {
    // SAFETY: COM calls on objects owned here.
    unsafe {
        if let Ok(tp2) = el.GetCurrentPatternAs::<IUIAutomationTextPattern2>(UIA_TextPattern2Id) {
            let mut active = BOOL(0);
            if let Ok(r) = tp2.GetCaretRange(&mut active) {
                return Some(r);
            }
        }
        let tp = el.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId).ok()?;
        let sel = tp.GetSelection().ok()?;
        if sel.Length().ok()? < 1 {
            return None;
        }
        sel.GetElement(0).ok()
    }
}

/// Up to AROUND characters before the start and after the end of `r`.
unsafe fn around(r: &IUIAutomationTextRange) -> Option<(String, String)> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_beyond_the_line_is_cut() {
        let a = Around::cut("Режим чату\n\u{FFFC}Додати\nПерше речення. Дру", "ге\nНадіслати");
        assert_eq!(a, Around { before: "Перше речення. Дру".into(), after: "ге".into() });
        assert_eq!(Around::cut("одна лінія", ""), Around { before: "одна лінія".into(), after: "".into() });
        assert_eq!(Around::cut("кінець\r\n", "\u{FFFC}сторінка"), Around::default());
    }
}
