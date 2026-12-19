//! Who captures from the active microphones now, and a signal as soon as that may have changed: Core Audio tells of
//! new capture sessions and of their state. Each device's sessions are read before its signals are trusted, as Windows
//! asks for.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::SyncSender;

use windows::Win32::Media::Audio::{
    AudioSessionDisconnectReason, AudioSessionState, AudioSessionStateActive, AudioSessionStateExpired, DEVICE_STATE_ACTIVE, IAudioSessionControl, IAudioSessionControl2,
    IAudioSessionEvents, IAudioSessionEvents_Impl, IAudioSessionManager2, IAudioSessionNotification, IAudioSessionNotification_Impl, IMMDeviceEnumerator, MMDeviceEnumerator, eCapture,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::core::{BOOL, GUID, Interface, PCWSTR, PWSTR, Ref, Result, implement};

/// A full channel means a signal is already waiting.
#[implement(IAudioSessionNotification, IAudioSessionEvents)]
struct Signal(SyncSender<()>);

impl IAudioSessionNotification_Impl for Signal_Impl {
    fn OnSessionCreated(&self, _: Ref<IAudioSessionControl>) -> Result<()> {
        let _ = self.0.try_send(());
        Ok(())
    }
}

impl IAudioSessionEvents_Impl for Signal_Impl {
    fn OnStateChanged(&self, _: AudioSessionState) -> Result<()> {
        let _ = self.0.try_send(());
        Ok(())
    }
    fn OnSessionDisconnected(&self, _: AudioSessionDisconnectReason) -> Result<()> {
        let _ = self.0.try_send(());
        Ok(())
    }
    fn OnDisplayNameChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnIconPathChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnSimpleVolumeChanged(&self, _: f32, _: BOOL, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnChannelVolumeChanged(&self, _: u32, _: *const f32, _: u32, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnGroupingParamChanged(&self, _: *const GUID, _: *const GUID) -> Result<()> {
        Ok(())
    }
}

struct Device {
    manager: IAudioSessionManager2,
    created: IAudioSessionNotification,
    sessions: BTreeMap<String, (IAudioSessionControl, IAudioSessionEvents)>,
}

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: what was registered in `Watch::read`, on the same thread
        unsafe {
            let _ = self.manager.UnregisterSessionNotification(&self.created);
            for (c, e) in self.sessions.values() {
                let _ = c.UnregisterAudioSessionNotification(e);
            }
        }
    }
}

/// The microphones being watched; made, read and dropped on one thread with COM (multithreaded) initialized.
pub struct Watch {
    signal: SyncSender<()>,
    devices: BTreeMap<String, Device>,
}

/// SAFETY: `w` is a string Windows allocated for the caller.
unsafe fn taken(w: PWSTR) -> String {
    unsafe {
        let s = w.to_string().unwrap_or_default();
        CoTaskMemFree(Some(w.0 as _));
        s
    }
}

impl Watch {
    /// `signal` gets a message when a read may give something new.
    pub fn new(signal: SyncSender<()>) -> Watch {
        Watch { signal, devices: BTreeMap::new() }
    }

    /// The processes capturing now. Devices and sessions met for the first time are watched from here on.
    pub fn read(&mut self) -> BTreeSet<u32> {
        let mut pids = BTreeSet::new();
        // SAFETY: COM calls on interfaces owned here; every result is checked
        unsafe {
            let Ok(en) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else { return pids };
            let Ok(devs) = en.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE) else { return pids };
            let mut there = BTreeSet::new();
            for i in 0..devs.GetCount().unwrap_or(0) {
                let Ok(d) = devs.Item(i) else { continue };
                let Ok(id) = d.GetId().map(|w| taken(w)) else { continue };
                if !self.devices.contains_key(&id) {
                    let Ok(manager) = d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
                    let created: IAudioSessionNotification = Signal(self.signal.clone()).into();
                    let _ = manager.RegisterSessionNotification(&created);
                    self.devices.insert(id.clone(), Device { manager, created, sessions: BTreeMap::new() });
                }
                there.insert(id);
            }
            self.devices.retain(|id, _| there.contains(id));
            for d in self.devices.values_mut() {
                let Ok(list) = d.manager.GetSessionEnumerator() else { continue };
                let mut live = BTreeSet::new();
                for j in 0..list.GetCount().unwrap_or(0) {
                    let Ok(c) = list.GetSession(j) else { continue };
                    let Ok(state) = c.GetState() else { continue };
                    if state == AudioSessionStateExpired {
                        continue;
                    }
                    let Ok(c2) = c.cast::<IAudioSessionControl2>() else { continue };
                    if let Ok(id) = c2.GetSessionInstanceIdentifier().map(|w| taken(w)) {
                        if !d.sessions.contains_key(&id) {
                            let events: IAudioSessionEvents = Signal(self.signal.clone()).into();
                            if c.RegisterAudioSessionNotification(&events).is_ok() {
                                d.sessions.insert(id.clone(), (c.clone(), events));
                            }
                        }
                        live.insert(id);
                    }
                    // read after the session is watched: a change in between is signalled
                    if c.GetState().is_ok_and(|s| s == AudioSessionStateActive)
                        && let Ok(pid) = c2.GetProcessId()
                        && pid != 0
                    {
                        pids.insert(pid);
                    }
                }
                d.sessions.retain(|id, (c, e)| {
                    let keep = live.contains(id);
                    if !keep {
                        let _ = c.UnregisterAudioSessionNotification(&*e);
                    }
                    keep
                });
            }
        }
        pids
    }
}
