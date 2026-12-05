//! One recording: microphone-rate audio -> 16 kHz -> automatic gain (optional) -> recognizer.

use crate::gain::AutoGain;
use crate::resample::Resampler;
use crate::session::{Models, Session, Update};

pub struct Pipeline<'m> {
    rs: Resampler,
    s: Session<'m>,
}

impl<'m> Pipeline<'m> {
    pub fn new(m: &'m Models, rate: u32, langs: &[&str], beam: usize) -> Result<Pipeline<'m>, String> {
        Ok(Pipeline { rs: Resampler::new(rate)?, s: Session::new(m, langs, beam) })
    }

    /// The new text, or None when this piece gave the recognizer nothing yet.
    /// `gain` lives across recordings (it learns the microphone); None = no automatic gain.
    pub fn push(&mut self, x: &[f32], gain: Option<&mut AutoGain>) -> Option<Update> {
        let mut y = self.rs.push(x);
        Self::feed(&mut self.s, &mut y, gain)
    }

    pub fn finish(mut self, gain: Option<&mut AutoGain>) -> String {
        let mut y = self.rs.finish();
        Self::feed(&mut self.s, &mut y, gain);
        self.s.finish()
    }

    fn feed(s: &mut Session<'m>, y: &mut [f32], gain: Option<&mut AutoGain>) -> Option<Update> {
        if y.is_empty() {
            return None;
        }
        if let Some(g) = gain {
            g.process(y);
        }
        Some(s.push(y))
    }
}
