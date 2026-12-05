//! High-pass filter for 16 kHz audio: removes rumble, hum below speech and a DC offset.

const RATE: f32 = 16_000.0;

/// Second-order Butterworth high-pass (biquad), state kept across chunks.
pub struct HighPass {
    b: [f32; 3],
    a: [f32; 2],
    x: [f32; 2],
    y: [f32; 2],
}

impl HighPass {
    pub fn new(cutoff_hz: f32) -> HighPass {
        // bilinear transform of the analog Butterworth high-pass (RBJ cookbook, Q = 1/sqrt 2)
        let w = std::f32::consts::TAU * cutoff_hz / RATE;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / std::f32::consts::SQRT_2;
        let a0 = 1.0 + alpha;
        let b0 = (1.0 + cos) / 2.0 / a0;
        HighPass { b: [b0, -2.0 * b0, b0], a: [-2.0 * cos / a0, (1.0 - alpha) / a0], x: [0.0; 2], y: [0.0; 2] }
    }

    pub fn process(&mut self, x: &mut [f32]) {
        for v in x.iter_mut() {
            let y = self.b[0] * *v + self.b[1] * self.x[0] + self.b[2] * self.x[1] - self.a[0] * self.y[0] - self.a[1] * self.y[1];
            self.x = [*v, self.x[0]];
            self.y = [y, self.y[0]];
            *v = y;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, secs: f32) -> Vec<f32> {
        (0..(RATE * secs) as usize).map(|i| 0.5 * (std::f32::consts::TAU * hz * i as f32 / RATE).sin()).collect()
    }

    fn gain_db(hz: f32) -> f32 {
        let mut x = tone(hz, 1.0);
        let mut f = HighPass::new(80.0);
        for c in x.chunks_mut(320) {
            f.process(c);
        }
        let tail = &x[8000..];
        let rms = (tail.iter().map(|v| v * v).sum::<f32>() / tail.len() as f32).sqrt();
        20.0 * (rms / (0.5 / 2f32.sqrt())).log10()
    }

    #[test]
    fn speech_band_passes() {
        for hz in [300.0, 1000.0, 4000.0] {
            assert!(gain_db(hz).abs() < 0.1, "{hz} Hz: {} dB", gain_db(hz));
        }
    }

    #[test]
    fn cutoff_is_3_db_down() {
        assert!((gain_db(80.0) + 3.0).abs() < 0.3, "{} dB", gain_db(80.0));
    }

    #[test]
    fn rumble_is_cut() {
        assert!(gain_db(25.0) < -18.0, "{} dB", gain_db(25.0));
    }

    #[test]
    fn dc_offset_is_removed() {
        let mut x = vec![0.2f32; 16_000];
        HighPass::new(80.0).process(&mut x);
        assert!(x[8000..].iter().all(|v| v.abs() < 1e-4));
    }
}
