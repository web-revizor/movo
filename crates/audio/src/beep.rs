//! Start / stop beeps ("Звук запису"), played on a thread of their own so the recording never waits for them.

pub const START_HZ: u32 = 880;
pub const STOP_HZ: u32 = 660;
const MS: u32 = 60;

pub fn beep(hz: u32) {
    std::thread::spawn(move || {
        // SAFETY: plain call; blocks this thread for MS.
        let _ = unsafe { windows::Win32::System::Diagnostics::Debug::Beep(hz, MS) };
    });
}
