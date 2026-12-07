//! With the UI running, the process must not be registered for raw keyboard input: Windows then skips our low-level
//! keyboard hook while one of our windows has the focus, so no key can be learned in the settings window. Runs on the
//! main thread (harness = false), as the UI needs.

use std::time::Duration;

use windows::Win32::UI::Input::{GetRegisteredRawInputDevices, RAWINPUTDEVICE};

/// (usage page, usage) of every raw input registration of this process.
fn registered() -> Vec<(u16, u16)> {
    let mut n = 0u32;
    let size = size_of::<RAWINPUTDEVICE>() as u32;
    // SAFETY: a null buffer asks for the count.
    unsafe { GetRegisteredRawInputDevices(None, &mut n, size) };
    let mut list = vec![RAWINPUTDEVICE::default(); n as usize];
    // SAFETY: the buffer holds n entries.
    let got = unsafe { GetRegisteredRawInputDevices(Some(list.as_mut_ptr()), &mut n, size) };
    list.truncate(if got == u32::MAX { 0 } else { got as usize });
    list.iter().map(|d| (d.usUsagePage, d.usUsage)).collect()
}

fn main() {
    // SAFETY: no window takes the focus: nothing is shown
    unsafe { std::env::set_var(pill::QUIET_WINDOWS, "1") };
    pill::select_backend().unwrap();
    let seen = std::rc::Rc::new(std::cell::RefCell::new(None));
    let s = seen.clone();
    slint::Timer::single_shot(Duration::from_millis(500), move || {
        *s.borrow_mut() = Some(registered());
        slint::quit_event_loop().unwrap();
    });
    pill::run(|| {}).unwrap();
    let got = seen.borrow().clone().expect("the UI ran");
    const KEYBOARD: (u16, u16) = (0x01, 0x06);
    assert!(!got.contains(&KEYBOARD), "raw keyboard input registered: {got:?}");
    println!("raw_input: ok, registered {got:?}");
}
