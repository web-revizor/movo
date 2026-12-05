//! One recording: microphone-rate audio -> [noise filter] -> 16 kHz -> [high-pass] -> [automatic gain] -> recognizer.

use crate::denoise::Denoiser;
use crate::filter::HighPass;
use crate::gain::AutoGain;
use crate::resample::{RATE, Resampler};
use crate::session::{Models, Session, Update};

const HIGHPASS_HZ: f32 = 80.0;

/// Optional clean-up before recognition; both off by default.
#[derive(Clone, Copy, Debug, Default)]
pub struct Filters {
    pub highpass: bool,
    pub denoise: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub beam: usize,
    pub filters: Filters,
    /// see `Session::new`
    pub wall_clock: bool,
}

enum Front {
    Plain(Resampler),
    Denoise(Box<Denoiser>),
}

pub struct Pipeline<'m> {
    front: Front,
    hp: Option<HighPass>,
    s: Session<'m>,
}

impl<'m> Pipeline<'m> {
    pub fn new(m: &'m Models, rate: u32, langs: &[&str], o: Options) -> Result<Pipeline<'m>, String> {
        let f = o.filters;
        let front = if f.denoise { Front::Denoise(Box::new(Denoiser::new(rate)?)) } else { Front::Plain(Resampler::new(rate, RATE)?) };
        Ok(Pipeline { front, hp: f.highpass.then(|| HighPass::new(HIGHPASS_HZ)), s: Session::new(m, langs, o.beam, o.wall_clock) })
    }

    /// The new text, or None when this piece gave the recognizer nothing yet.
    /// `gain` lives across recordings (it learns the microphone); None = no automatic gain.
    pub fn push(&mut self, x: &[f32], gain: Option<&mut AutoGain>) -> Option<Update> {
        let mut y = match &mut self.front {
            Front::Plain(r) => r.push(x),
            Front::Denoise(d) => d.push(x),
        };
        Self::feed(&mut self.s, self.hp.as_mut(), &mut y, gain)
    }

    pub fn finish(mut self, gain: Option<&mut AutoGain>) -> String {
        let mut y = match &mut self.front {
            Front::Plain(r) => r.finish(),
            Front::Denoise(d) => d.finish(),
        };
        Self::feed(&mut self.s, self.hp.as_mut(), &mut y, gain);
        self.s.finish()
    }

    fn feed(s: &mut Session<'m>, hp: Option<&mut HighPass>, y: &mut [f32], gain: Option<&mut AutoGain>) -> Option<Update> {
        if y.is_empty() {
            return None;
        }
        if let Some(h) = hp {
            h.process(y);
        }
        if let Some(g) = gain {
            g.process(y);
        }
        Some(s.push(y))
    }
}
