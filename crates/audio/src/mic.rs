//! When the microphone stream is open: all the time (keeps the moment before the press for the recording; Windows
//! shows the microphone as in use) or only while recording (the first ~50 ms after the press, ~230 ms after a long
//! pause, can be lost). `sync` opens or closes it as the mode and the recording state want; call it whenever either
//! changes. A stream is closed by dropping it.

pub struct Mic<S> {
    open: Box<dyn FnMut() -> Result<S, String> + Send>,
    pub only_recording: bool,
    stream: Option<S>,
}

impl<S> Mic<S> {
    pub fn new(open: Box<dyn FnMut() -> Result<S, String> + Send>, only_recording: bool) -> Mic<S> {
        Mic { open, only_recording, stream: None }
    }

    pub fn is_open(&self) -> bool {
        self.stream.is_some()
    }

    pub fn sync(&mut self, recording: bool) -> Result<(), String> {
        let want = recording || !self.only_recording;
        if want && self.stream.is_none() {
            self.stream = Some((self.open)()?);
        } else if !want {
            self.stream = None;
        }
        Ok(())
    }

    /// Close and open again (the device was lost or the default device changed).
    pub fn reopen(&mut self, recording: bool) -> Result<(), String> {
        self.stream = None;
        self.sync(recording)
    }

    pub fn close(&mut self) {
        self.stream = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    struct Fake(Arc<Mutex<Vec<&'static str>>>);

    impl Drop for Fake {
        fn drop(&mut self) {
            self.0.lock().unwrap().push("close");
        }
    }

    fn mic(only: bool) -> (Mic<Fake>, Arc<Mutex<Vec<&'static str>>>) {
        let log = Arc::new(Mutex::new(vec![]));
        let l = log.clone();
        (
            Mic::new(
                Box::new(move || {
                    l.lock().unwrap().push("open");
                    Ok(Fake(l.clone()))
                }),
                only,
            ),
            log,
        )
    }

    fn take(log: &Arc<Mutex<Vec<&'static str>>>) -> Vec<&'static str> {
        std::mem::take(&mut *log.lock().unwrap())
    }

    #[test]
    fn always_mode_keeps_one_stream_across_a_recording() {
        let (mut m, log) = mic(false);
        m.sync(false).unwrap();
        assert!(m.is_open());
        m.sync(true).unwrap();
        m.sync(false).unwrap();
        assert_eq!(take(&log), vec!["open"]);
    }

    #[test]
    fn switching_modes() {
        let (mut m, log) = mic(false);
        m.sync(false).unwrap();
        take(&log);
        m.only_recording = true;
        m.sync(false).unwrap();
        assert_eq!((m.is_open(), take(&log)), (false, vec!["close"]), "only-recording while idle: closed");
        m.sync(true).unwrap();
        assert_eq!((m.is_open(), take(&log)), (true, vec!["open"]), "opens for the recording");
        m.only_recording = false;
        m.sync(true).unwrap();
        assert_eq!((m.is_open(), take(&log)), (true, vec![]), "switch back during a recording: stays open");
        m.only_recording = true;
        m.sync(false).unwrap();
        assert_eq!((m.is_open(), take(&log)), (false, vec!["close"]), "closed after the recording");
        m.close();
        assert_eq!(take(&log), Vec::<&str>::new(), "close when already closed: nothing");
    }

    #[test]
    fn open_failure_is_reported_and_retried_next_time() {
        let mut fails = true;
        let mut m: Mic<()> = Mic::new(Box::new(move || if std::mem::replace(&mut fails, false) { Err("no microphone".into()) } else { Ok(()) }), false);
        assert_eq!(m.sync(true), Err("no microphone".into()));
        assert!(!m.is_open());
        assert_eq!(m.sync(true), Ok(()));
        assert!(m.is_open());
    }
}
