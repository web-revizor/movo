//! Sample rate conversion (microphone rate -> 16 kHz, or to 48 kHz for the noise filter), mono, fed in pieces of any size.

pub const RATE: u32 = 16_000;

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Indexing, Resampler as _};

/// push() returns the converted audio ready so far; finish() the rest. The resampler's own delay is cut off, so the
/// output lines up with the input and holds input length × to / from samples in total.
pub struct Resampler {
    fft: Option<Fft<f32>>,
    from: u32,
    to: u32,
    pending: Vec<f32>,
    buf: Vec<f32>,
    skip: usize, // output samples still to drop (the resampler's delay)
    taken: u64,  // input samples consumed
    given: u64,  // output samples returned
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Result<Resampler, String> {
        if from == 0 || to == 0 {
            return Err("sample rate 0".into());
        }
        let fft = if from == to {
            None
        } else {
            let chunk = (from / 50) as usize; // 20 ms, as the microphone delivers
            Some(Fft::<f32>::new(from as usize, to as usize, chunk, 1, FixedSync::Input).map_err(|e| format!("resampler {from} -> {to} Hz: {e}"))?)
        };
        let (skip, out) = fft.as_ref().map_or((0, 0), |f| (f.output_delay(), f.output_frames_max()));
        Ok(Resampler { fft, from, to, pending: vec![], buf: vec![0.0; out], skip, taken: 0, given: 0 })
    }

    pub fn push(&mut self, x: &[f32]) -> Vec<f32> {
        let Some(fft) = self.fft.as_mut() else { return x.to_vec() };
        self.pending.extend_from_slice(x);
        let mut out = vec![];
        loop {
            let need = fft.input_frames_next();
            if self.pending.len() < need {
                break;
            }
            let n = Self::step(fft, &self.pending[..need], None, &mut self.buf);
            self.pending.drain(..need);
            self.taken += need as u64;
            Self::keep(&self.buf[..n], &mut self.skip, &mut out);
        }
        self.given += out.len() as u64;
        out
    }

    pub fn finish(&mut self) -> Vec<f32> {
        let Some(fft) = self.fft.as_mut() else { return vec![] };
        self.taken += self.pending.len() as u64;
        let total = (self.taken as f64 * self.to as f64 / self.from as f64).round() as u64;
        let mut out = vec![];
        let mut input = std::mem::take(&mut self.pending);
        while self.given + (out.len() as u64) < total {
            let need = fft.input_frames_next();
            let real = input.len().min(need);
            let mut chunk = input.drain(..real).collect::<Vec<f32>>();
            chunk.resize(need, 0.0);
            let n = Self::step(fft, &chunk, Some(real), &mut self.buf);
            Self::keep(&self.buf[..n], &mut self.skip, &mut out);
        }
        out.truncate((total - self.given) as usize);
        self.given += out.len() as u64;
        out
    }

    fn step(fft: &mut Fft<f32>, chunk: &[f32], partial: Option<usize>, buf: &mut [f32]) -> usize {
        let cap = buf.len();
        let input = InterleavedSlice::new(chunk, 1, chunk.len()).expect("input adapter");
        let mut output = InterleavedSlice::new_mut(buf, 1, cap).expect("output adapter");
        let mut ix = Indexing::new();
        ix.partial_len = partial;
        // sizes come from the resampler itself, so it cannot reject them
        fft.process_into_buffer(&input, &mut output, Some(&ix)).expect("resample").1
    }

    fn keep(y: &[f32], skip: &mut usize, out: &mut Vec<f32>) {
        let s = (*skip).min(y.len());
        *skip -= s;
        out.extend_from_slice(&y[s..]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, secs: f32, hz: f32, amp: f32) -> Vec<f32> {
        let n = (rate as f32 * secs) as usize;
        (0..n).map(|i| amp * (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin()).collect()
    }

    fn run(rate: u32, x: &[f32], pieces: &[usize]) -> Vec<f32> {
        let mut r = Resampler::new(rate, RATE).unwrap();
        let mut out = vec![];
        let mut i = 0;
        let mut k = 0;
        while i < x.len() {
            let n = pieces[k % pieces.len()].min(x.len() - i);
            out.extend(r.push(&x[i..i + n]));
            i += n;
            k += 1;
        }
        out.extend(r.finish());
        out
    }

    /// Largest difference from an ideal 16 kHz tone, at the best shift within half a sample.
    fn error_at_best_shift(out: &[f32], hz: f32, amp: f32) -> f32 {
        let w = std::f32::consts::TAU * hz / 16_000.0;
        (-10..=10)
            .map(|k| {
                let lag = k as f32 / 20.0;
                (800..15_200).map(|i| (out[i] - amp * (w * (i as f32 - lag)).sin()).abs()).fold(0.0, f32::max)
            })
            .fold(f32::MAX, f32::min)
    }

    #[test]
    fn passthrough_at_16k() {
        let x = sine(16_000, 0.3, 440.0, 0.5);
        assert_eq!(run(16_000, &x, &[320, 17]), x);
    }

    #[test]
    fn length_matches_ratio() {
        for rate in [48_000, 44_100, 32_000, 22_050, 8_000] {
            let x = sine(rate, 1.0, 300.0, 0.5);
            let want = x.len() as f64 * RATE as f64 / rate as f64;
            let got = run(rate, &x, &[960, 441, 7, 1500]).len() as f64;
            assert!((got - want).abs() <= 1.0, "{rate}: {got} vs {want}");
        }
    }

    #[test]
    fn sine_keeps_phase_and_level() {
        // a 1 kHz tone at 48 kHz must come out as the same tone at 16 kHz: same level, shifted by under half a sample
        let out = run(48_000, &sine(48_000, 1.0, 1000.0, 0.5), &[960]);
        let rms = (out[800..15_200].iter().map(|v| v * v).sum::<f32>() / 14_400.0).sqrt();
        assert!((rms - 0.5 / 2f32.sqrt()).abs() < 0.005, "rms {rms}");
        let best = error_at_best_shift(&out, 1000.0, 0.5);
        assert!(best < 0.01, "max error at the best shift {best}");
    }

    #[test]
    fn removes_what_16k_cannot_hold() {
        // 12 kHz is above the 8 kHz limit of 16 kHz audio: it must not fold back as a loud alias
        let out = run(48_000, &sine(48_000, 1.0, 12_000.0, 0.5), &[960]);
        let rms = (out[800..15_200].iter().map(|v| v * v).sum::<f32>() / 14_400.0).sqrt();
        assert!(rms < 0.01, "alias rms {rms}");
    }

    #[test]
    fn piece_sizes_do_not_change_the_result() {
        let x = sine(44_100, 0.7, 500.0, 0.4);
        let a = run(44_100, &x, &[x.len()]);
        let b = run(44_100, &x, &[13, 882, 301]);
        assert_eq!(a.len(), b.len());
        let err = a.iter().zip(&b).map(|(p, q)| (p - q).abs()).fold(0.0, f32::max);
        assert!(err < 1e-5, "max difference {err}");
    }

    #[test]
    fn up_and_back_down_keeps_the_signal() {
        let x = sine(16_000, 1.0, 700.0, 0.5);
        let mut up = Resampler::new(16_000, 48_000).unwrap();
        let mut y = up.push(&x);
        y.extend(up.finish());
        assert_eq!(y.len(), 48_000);
        let mut down = Resampler::new(48_000, 16_000).unwrap();
        let mut z = down.push(&y);
        z.extend(down.finish());
        assert_eq!(z.len(), x.len());
        let err = error_at_best_shift(&z, 700.0, 0.5);
        assert!(err < 0.01, "max error at the best shift {err}");
    }
}
