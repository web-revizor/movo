//! Noise filter (RNNoise via nnnoiseless): microphone rate -> 48 kHz -> RNNoise -> 16 kHz.

use nnnoiseless::DenoiseState;

use crate::resample::{RATE, Resampler};

const NN_RATE: u32 = 48_000;
const FRAME: usize = DenoiseState::FRAME_SIZE; // 10 ms at 48 kHz
const SCALE: f32 = 32_768.0; // RNNoise works on 16-bit sample values

pub struct Denoiser {
    up: Resampler,
    nn: Box<DenoiseState<'static>>,
    pending: Vec<f32>,
    down: Resampler,
}

impl Denoiser {
    pub fn new(rate: u32) -> Result<Denoiser, String> {
        Ok(Denoiser { up: Resampler::new(rate, NN_RATE)?, nn: DenoiseState::new(), pending: vec![], down: Resampler::new(NN_RATE, RATE)? })
    }

    /// 16 kHz audio ready so far.
    pub fn push(&mut self, x: &[f32]) -> Vec<f32> {
        let y = self.up.push(x);
        let z = self.frames(&y, false);
        self.down.push(&z)
    }

    pub fn finish(&mut self) -> Vec<f32> {
        let y = self.up.finish();
        let z = self.frames(&y, true);
        let mut out = self.down.push(&z);
        out.extend(self.down.finish());
        out
    }

    /// RNNoise over whole 10 ms frames; `last` pads the rest with silence and keeps only its real length.
    fn frames(&mut self, y: &[f32], last: bool) -> Vec<f32> {
        self.pending.extend(y.iter().map(|v| v * SCALE));
        let real = self.pending.len();
        if last && real % FRAME != 0 {
            self.pending.resize(real.next_multiple_of(FRAME), 0.0);
        }
        let mut out = vec![0.0; FRAME];
        let mut z = Vec::with_capacity(self.pending.len());
        let mut used = 0;
        for f in self.pending.chunks_exact(FRAME) {
            self.nn.process_frame(&mut out, f);
            z.extend(out.iter().map(|v| (v / SCALE).clamp(-1.0, 1.0)));
            used += FRAME;
        }
        self.pending.drain(..used);
        if last {
            z.truncate(real);
            self.pending.clear();
        }
        z
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(n: usize, amp: f32) -> Vec<f32> {
        let mut s = 12_345u32;
        (0..n)
            .map(|_| {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                amp * ((s >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0)
            })
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    fn run(rate: u32, x: &[f32]) -> Vec<f32> {
        let mut d = Denoiser::new(rate).unwrap();
        let mut out = vec![];
        for c in x.chunks((rate / 50) as usize) {
            out.extend(d.push(c));
        }
        out.extend(d.finish());
        out
    }

    #[test]
    fn steady_noise_is_turned_down() {
        // against the same noise only resampled to 16 kHz: at least 5 dB lower once RNNoise has learned it
        let x = noise(48_000 * 2, 0.05);
        let y = run(48_000, &x);
        let mut plain = Resampler::new(48_000, RATE).unwrap();
        let mut z = plain.push(&x);
        z.extend(plain.finish());
        let (a, b) = (rms(&y[16_000..]), rms(&z[16_000..]));
        assert!(a < b * 10f32.powf(-5.0 / 20.0), "{a} vs {b}");
    }

    #[test]
    fn length_matches_the_16k_ratio() {
        for rate in [16_000, 44_100, 48_000] {
            let x = noise(rate as usize, 0.01);
            assert_eq!(run(rate, &x).len(), 16_000, "{rate}");
        }
    }
}
