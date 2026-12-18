//! One program's sound (its whole process tree), recorded through WASAPI process loopback (Windows build 20348+):
//! mixed to mono f32 at `RATE` into a `Feed` by a capture thread that the returned `ProcessStream` owns.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    AUDCLNT_STREAMFLAGS_LOOPBACK, AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
    IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient, IAudioClient, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX,
};
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0};
use windows::Win32::System::Com::{BLOB, COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::{
    CreateEventW, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{Interface, Ref, implement};

use crate::feed::Feed;

/// First Windows build with process loopback (Windows Server 2022 / Windows 11).
pub const MIN_BUILD: u32 = 20_348;
/// What the stream is initialised with; Windows converts the program's sound to it.
pub const RATE: u32 = 48_000;
const CHANNELS: u16 = 2;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const ACTIVATE_TIMEOUT: Duration = Duration::from_secs(5);

/// Whether this Windows can record one program's sound.
pub fn process_loopback_supported() -> bool {
    build_supported(os_build())
}

fn build_supported(build: Option<u32>) -> bool {
    build.is_some_and(|b| b >= MIN_BUILD)
}

/// The real OS build: RtlGetVersion is not subject to the manifest-based version lie of GetVersionEx.
fn os_build() -> Option<u32> {
    use windows::Wdk::System::SystemServices::RtlGetVersion;
    use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
    let mut v = OSVERSIONINFOW { dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    // SAFETY: v is a valid, size-initialised OSVERSIONINFOW that outlives the call.
    let st = unsafe { RtlGetVersion(&mut v) };
    st.is_ok().then_some(v.dwBuildNumber)
}

/// A running capture of one program; stopped (thread joined, COM objects released) when dropped.
pub struct ProcessStream {
    stop: Arc<Handle>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for ProcessStream {
    fn drop(&mut self) {
        // SAFETY: the event handle stays open while `self.stop` lives.
        let _ = unsafe { SetEvent(self.stop.0) };
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// What the program with `pid` and its child processes play, recorded; stops when dropped. (stream, rate)
/// The feed gets `reset(rate)` before any audio and `error(..)` when capture fails or the program exits.
/// While the program is silent, Windows may deliver no packets at all.
pub fn open_process_loopback(pid: u32, feed: Arc<Feed>) -> Result<(ProcessStream, u32), String> {
    open_on(os_build(), pid, feed)
}

fn open_on(build: Option<u32>, pid: u32, feed: Arc<Feed>) -> Result<(ProcessStream, u32), String> {
    if !build_supported(build) {
        return Err(format!("recording one program needs Windows build {MIN_BUILD} or newer (this is {})", build.map_or("unknown".into(), |b| b.to_string())));
    }
    let process = open_target(pid)?;
    let stop = Arc::new(Handle::event()?);
    let (tx, rx) = sync_channel::<Result<u32, String>>(1);
    let stop2 = stop.clone();
    let thread = std::thread::Builder::new()
        .name(format!("process-loopback-{pid}"))
        .spawn(move || capture_thread(process, &stop2, &feed, &tx))
        .map_err(|e| format!("capture thread: {e}"))?;
    let stream = ProcessStream { stop, thread: Some(thread) };
    match rx.recv() {
        Ok(Ok(rate)) => Ok((stream, rate)),
        Ok(Err(e)) => Err(e),
        Err(_) => Err("capture thread ended before starting".into()),
    }
}

/// A handle to wait on for the target's exit; Err if it does not exist or has already exited.
fn open_target(pid: u32) -> Result<Handle, String> {
    if pid == 0 {
        return Err("process 0 cannot be recorded".into());
    }
    // SAFETY: plain call; the returned handle is owned by `Handle`.
    let h = Handle(unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.map_err(|e| format!("process {pid}: {e}"))?);
    // SAFETY: h.0 is a valid process handle with SYNCHRONIZE access.
    if unsafe { WaitForSingleObject(h.0, 0) } == WAIT_OBJECT_0 {
        return Err(format!("process {pid} has exited"));
    }
    Ok(h)
}

/// An owned kernel handle, closed on drop.
struct Handle(HANDLE);

// SAFETY: kernel handles are process-wide values usable from any thread.
unsafe impl Send for Handle {}
// SAFETY: as above; SetEvent / waits on the same handle are thread-safe.
unsafe impl Sync for Handle {}

impl Handle {
    /// An auto-reset event, not signalled.
    fn event() -> Result<Handle, String> {
        // SAFETY: plain call; the returned handle is owned by `Handle`.
        unsafe { CreateEventW(None, false, false, None) }.map(Handle).map_err(|e| format!("event: {e}"))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is owned and closed only here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Uninitialises COM on this thread when dropped; must outlive every COM object of the thread.
struct Com;

impl Com {
    fn init() -> Result<Com, String> {
        // SAFETY: plain call; balanced by CoUninitialize in Drop.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok().map(|_| Com).map_err(|e| format!("COM: {e}"))
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: matches the successful CoInitializeEx of this thread.
        unsafe { CoUninitialize() };
    }
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Activated(SyncSender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(&self, _op: Ref<IActivateAudioInterfaceAsyncOperation>) -> windows::core::Result<()> {
        let _ = self.0.try_send(());
        Ok(())
    }
}

fn capture_thread(process: Handle, stop: &Handle, feed: &Feed, started: &SyncSender<Result<u32, String>>) {
    let _com = match Com::init() {
        Ok(c) => c,
        Err(e) => {
            let _ = started.send(Err(e));
            return;
        }
    };
    let ready = match Handle::event() {
        Ok(h) => h,
        Err(e) => {
            let _ = started.send(Err(e));
            return;
        }
    };
    let pid = process_id(&process);
    let (client, capture) = match start(pid, &ready) {
        Ok(x) => x,
        Err(e) => {
            let _ = started.send(Err(e));
            return;
        }
    };
    feed.reset(RATE);
    let _ = started.send(Ok(RATE));
    if let Err(e) = run(&capture, &[stop.0, ready.0, process.0], feed) {
        feed.error(e);
    }
    // SAFETY: client is a started IAudioClient of this thread.
    let _ = unsafe { client.Stop() };
}

fn process_id(h: &Handle) -> u32 {
    // SAFETY: h.0 is a valid process handle with PROCESS_QUERY_LIMITED_INFORMATION access.
    unsafe { windows::Win32::System::Threading::GetProcessId(h.0) }
}

/// Activates the process loopback client for `pid`, initialised and started, signalling `ready` per packet.
fn start(pid: u32, ready: &Handle) -> Result<(IAudioClient, IAudioCaptureClient), String> {
    let params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS { TargetProcessId: pid, ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE },
        },
    };
    // ManuallyDrop: PROPVARIANT's Drop calls PropVariantClear, which would CoTaskMemFree the borrowed blob.
    let prop = std::mem::ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: std::mem::ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: PROPVARIANT_0_0_0 { blob: BLOB { cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32, pBlobData: &params as *const _ as *mut u8 } },
            }),
        },
    });
    let (tx, rx): (SyncSender<()>, Receiver<()>) = sync_channel(1);
    let handler: IActivateAudioInterfaceCompletionHandler = Activated(tx).into();
    // SAFETY: prop and the params blob it points to live until the activation completes (we wait for it below);
    // the handler is a COM object kept alive by the call.
    let op = unsafe { ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID, Some(&*prop), &handler) }
        .map_err(|e| format!("process loopback activation: {e}"))?;
    rx.recv_timeout(ACTIVATE_TIMEOUT).map_err(|_| "process loopback activation timed out".to_string())?;
    let mut hr = windows::core::HRESULT(0);
    let mut unk = None;
    // SAFETY: the operation has completed; both out pointers are valid locals.
    unsafe { op.GetActivateResult(&mut hr, &mut unk) }.map_err(|e| format!("process loopback activation: {e}"))?;
    hr.ok().map_err(|e| format!("process loopback activation: {e}"))?;
    let client: IAudioClient = unk.ok_or("process loopback activation returned nothing")?.cast().map_err(|e| format!("process loopback client: {e}"))?;
    let fmt = format();
    // SAFETY: fmt is a valid WAVEFORMATEX that outlives the call; client was just activated on this thread.
    unsafe {
        client
            .Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, 0, 0, &fmt, None)
            .map_err(|e| format!("process loopback init: {e}"))?;
        client.SetEventHandle(ready.0).map_err(|e| format!("process loopback event: {e}"))?;
    }
    // SAFETY: client is initialised.
    let capture: IAudioCaptureClient = unsafe { client.GetService() }.map_err(|e| format!("process loopback capture: {e}"))?;
    // SAFETY: client is initialised with an event handle.
    unsafe { client.Start() }.map_err(|e| format!("process loopback start: {e}"))?;
    Ok((client, capture))
}

fn format() -> WAVEFORMATEX {
    let block = CHANNELS * 4;
    WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_IEEE_FLOAT,
        nChannels: CHANNELS,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * block as u32,
        nBlockAlign: block,
        wBitsPerSample: 32,
        cbSize: 0,
    }
}

/// Waits on [stop, packet ready, target process]; Ok on stop, Err when capture fails or the target exits.
fn run(capture: &IAudioCaptureClient, handles: &[HANDLE; 3], feed: &Feed) -> Result<(), String> {
    loop {
        // SAFETY: all three handles stay open for the whole loop (owned by the caller).
        let w = unsafe { WaitForMultipleObjects(handles, false, 200) };
        match w.0.wrapping_sub(WAIT_OBJECT_0.0) {
            0 => return Ok(()),
            1 => drain(capture, feed)?,
            2 => {
                drain(capture, feed)?;
                return Err("the recorded program has closed".into());
            }
            _ if w == WAIT_TIMEOUT => drain(capture, feed)?,
            _ if w == WAIT_FAILED => return Err(format!("capture wait: {}", windows::core::Error::from_thread())),
            _ => return Err(format!("capture wait: {:#x}", w.0)),
        }
    }
}

/// Reads every packet available now.
fn drain(capture: &IAudioCaptureClient, feed: &Feed) -> Result<(), String> {
    loop {
        // SAFETY: capture belongs to a started client of this thread.
        let n = unsafe { capture.GetNextPacketSize() }.map_err(|e| format!("capture: {e}"))?;
        if n == 0 {
            return Ok(());
        }
        let mut data = std::ptr::null_mut();
        let (mut frames, mut flags) = (0u32, 0u32);
        let mut captured = 0u64;
        // SAFETY: out pointers are valid locals; the buffer is released below before the next GetBuffer.
        unsafe { capture.GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut captured)) }.map_err(|e| format!("capture: {e}"))?;
        let block = if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
            vec![0.0; frames as usize]
        } else {
            // SAFETY: GetBuffer returned `frames` frames of the initialised format (CHANNELS interleaved f32), aligned
            // by WASAPI, valid until ReleaseBuffer.
            let x = unsafe { std::slice::from_raw_parts(data as *const f32, frames as usize * CHANNELS as usize) };
            downmix(x, CHANNELS as usize)
        };
        // SAFETY: releases exactly the frames this GetBuffer returned.
        unsafe { capture.ReleaseBuffer(frames) }.map_err(|e| format!("capture: {e}"))?;
        if !block.is_empty() {
            let at = if captured != 0 && flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 == 0 {
                packet_time(captured)
            } else {
                None
            };
            feed.audio_at(&block, at);
        }
    }
}

fn packet_time(captured: u64) -> Option<std::time::Instant> {
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
    static FREQUENCY: OnceLock<Option<i64>> = OnceLock::new();
    let freq = (*FREQUENCY.get_or_init(|| {
        let mut hz = 0;
        // SAFETY: the out pointer refers to an initialized local.
        unsafe { QueryPerformanceFrequency(&mut hz) }.ok().filter(|_| hz > 0).map(|()| hz)
    }))?;
    let mut counter = 0i64;
    // SAFETY: the out pointer refers to an initialized local.
    unsafe { QueryPerformanceCounter(&mut counter) }.ok()?;
    let now = u128::try_from(counter).ok()? * 10_000_000 / freq as u128;
    let elapsed = now.checked_sub(u128::from(captured))?;
    let nanos = u64::try_from(elapsed * 100).ok()?;
    Instant::now().checked_sub(Duration::from_nanos(nanos))
}

fn downmix(x: &[f32], ch: usize) -> Vec<f32> {
    if ch <= 1 {
        return x.to_vec();
    }
    x.chunks_exact(ch).map(|f| f.iter().sum::<f32>() / ch as f32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_is_averaged_to_mono() {
        assert_eq!(downmix(&[1.0, 0.0, 0.5, -0.5, 0.25, 0.25], 2), vec![0.5, 0.0, 0.25]);
        assert_eq!(downmix(&[0.1, 0.2], 1), vec![0.1, 0.2]);
        assert_eq!(downmix(&[1.0, 1.0, 1.0], 2), vec![1.0], "a cut frame is dropped");
    }

    #[test]
    fn format_is_48k_float_stereo() {
        let f = format();
        let (tag, ch, rate, bits, align, bytes) = (f.wFormatTag, f.nChannels, f.nSamplesPerSec, f.wBitsPerSample, f.nBlockAlign, f.nAvgBytesPerSec);
        assert_eq!((tag, ch, rate, bits, align, bytes), (3, 2, 48_000, 32, 8, 48_000 * 8));
    }

    #[test]
    fn build_check() {
        assert!(!build_supported(None));
        assert!(!build_supported(Some(19_045)));
        assert!(!build_supported(Some(20_347)));
        assert!(build_supported(Some(20_348)));
        assert!(build_supported(Some(26_200)));
        assert!(os_build().is_some_and(|b| b >= 10_240), "RtlGetVersion reads a Windows 10+ build");
    }

    #[test]
    fn old_windows_is_refused_before_anything_opens() {
        // our own pid exists, so only the build check can refuse it
        let r = open_on(Some(19_045), std::process::id(), Arc::new(Feed::default()));
        assert!(r.as_ref().is_err_and(|e| e.contains("20348")), "{:?}", r.err());
    }

    #[test]
    fn missing_process_is_refused() {
        // pids are multiples of 4; an odd one never exists
        for pid in [0, 0xFFFF_FFF1] {
            let r = open_on(Some(MIN_BUILD), pid, Arc::new(Feed::default()));
            assert!(r.is_err(), "pid {pid}");
        }
    }
}

/// A child copy of this test binary plays a 1 kHz tone at -60 dBFS into a session set to volume 1e-5 before it starts
/// (not remembered by Windows): -160 dBFS reaches the output, below the last bit of a 24-bit device, so nothing is
/// audible. Process loopback records after the session volume (a muted session records as zeros), so the parent
/// finds the tone at 1e-8 in its float capture of that child alone.
#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::Msg;
    use std::time::Instant;
    use windows::Win32::Media::Audio::{
        AUDCLNT_STREAMFLAGS_NOPERSIST, IAudioRenderClient, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, eConsole, eRender,
    };
    use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};

    const CHILD_ENV: &str = "AUDIO_PROCESS_LOOPBACK_TONE_CHILD";
    const TONE_HZ: f32 = 1000.0;
    const AMP: f32 = 1e-3;
    const SESSION_VOLUME: f32 = 1e-5;
    const HEARD: f32 = AMP * SESSION_VOLUME;
    const PLAY: Duration = Duration::from_secs(3);

    #[test]
    #[ignore = "plays an inaudible tone on the default output; run by captures_only_the_quiet_child"]
    fn silent_tone_child() {
        if std::env::var_os(CHILD_ENV).is_none() {
            return;
        }
        let _com = Com::init().unwrap();
        // SAFETY: COM is initialised on this thread; every object below is used and dropped on it.
        unsafe {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
            let dev = en.GetDefaultAudioEndpoint(eRender, eConsole).unwrap();
            let client: IAudioClient = dev.Activate(CLSCTX_ALL, None).unwrap();
            let fmt = format();
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_NOPERSIST, 2_000_000, 0, &fmt, None).unwrap();
            let vol: ISimpleAudioVolume = client.GetService().unwrap();
            vol.SetMasterVolume(SESSION_VOLUME, std::ptr::null()).unwrap();
            let v = vol.GetMasterVolume().unwrap();
            assert!(v <= SESSION_VOLUME * 1.01, "session volume {v}: not playing");
            let render: IAudioRenderClient = client.GetService().unwrap();
            let size = client.GetBufferSize().unwrap();
            let mut t = 0u64;
            let mut fill = |n: u32| {
                let p = render.GetBuffer(n).unwrap() as *mut f32;
                let x = std::slice::from_raw_parts_mut(p, n as usize * CHANNELS as usize);
                for fr in x.as_chunks_mut::<{ CHANNELS as usize }>().0 {
                    let v = AMP * (2.0 * std::f32::consts::PI * TONE_HZ * t as f32 / RATE as f32).sin();
                    fr.fill(v);
                    t += 1;
                }
                render.ReleaseBuffer(n, 0).unwrap();
            };
            fill(size);
            client.Start().unwrap();
            let end = Instant::now() + PLAY;
            while Instant::now() < end {
                std::thread::sleep(Duration::from_millis(10));
                let free = size - client.GetCurrentPadding().unwrap();
                if free > 0 {
                    fill(free);
                }
            }
            client.Stop().unwrap();
        }
    }

    /// Power share of the tone's frequency in `x` (Goertzel against the total).
    fn tone_share(x: &[f32]) -> f32 {
        let w = 2.0 * std::f32::consts::PI * TONE_HZ / RATE as f32;
        let (mut s1, mut s2) = (0.0f64, 0.0f64);
        let c = 2.0 * (w as f64).cos();
        for &v in x {
            let s = v as f64 + c * s1 - s2;
            s2 = s1;
            s1 = s;
        }
        let p = s1 * s1 + s2 * s2 - c * s1 * s2;
        let e: f64 = x.iter().map(|&v| (v as f64) * (v as f64)).sum();
        if e == 0.0 { 0.0 } else { (2.0 * p / (x.len() as f64 * e)) as f32 }
    }

    #[test]
    fn tone_share_finds_the_tone() {
        let tone: Vec<f32> = (0..4800).map(|i| (2.0 * std::f32::consts::PI * TONE_HZ * i as f32 / RATE as f32).sin()).collect();
        assert!(tone_share(&tone) > 0.9);
        let other: Vec<f32> = (0..4800).map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / RATE as f32).sin()).collect();
        assert!(tone_share(&other) < 0.01);
        assert_eq!(tone_share(&[0.0; 100]), 0.0);
    }

    #[test]
    #[ignore = "needs a real output device; plays nothing audible"]
    fn captures_only_the_quiet_child() {
        assert!(process_loopback_supported());
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "process::live_tests::silent_tone_child", "--test-threads=1"])
            .env(CHILD_ENV, "1")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let feed = Arc::new(Feed::default());
        let opened = open_process_loopback(child.id(), feed.clone());
        let (stream, rate) = match opened {
            Ok(x) => x,
            Err(e) => {
                let _ = child.kill();
                panic!("open: {e}");
            }
        };
        assert_eq!(rate, RATE);
        let (_r, rx) = feed.begin();
        let mut got = vec![];
        let mut lost = None;
        let deadline = Instant::now() + PLAY + Duration::from_secs(5);
        while lost.is_none() && Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Msg::Audio(a) | Msg::TimedAudio(a, _)) => got.extend(a),
                Ok(Msg::Lost(e)) => lost = Some(e),
                Err(_) => {}
            }
        }
        let status = child.wait().unwrap();
        feed.end();
        drop(stream);
        let peak = got.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let rms = (got.iter().map(|v| v * v).sum::<f32>() / got.len().max(1) as f32).sqrt();
        let share = tone_share(&got);
        eprintln!("child {status}; {} samples ({:.2} s), peak {peak:.2e}, rms {rms:.2e}, 1 kHz share {share:.3}, lost {lost:?}", got.len(), got.len() as f32 / RATE as f32);
        assert!(status.success(), "child failed (session volume not set?)");
        assert!(got.len() as f32 > RATE as f32 * 2.0, "too little audio");
        assert!(peak > HEARD * 0.5 && peak < HEARD * 2.0, "the child's tone at its own level times its session volume");
        assert!(share > 0.8, "mostly the 1 kHz tone: no other program's sound");
        assert_eq!(lost.as_deref(), Some("the recorded program has closed"));
    }
}

