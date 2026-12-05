//! Automatic gain for a quiet microphone: brings speech up to a steady level before recognition.
//!
//! `AutoGain::process` on 16 kHz chunks, in order. The speech level is the loudest recent chunk (rises at once, falls
//! slowly), so pauses between words do not pump the gain up; the gain never cuts below 1x and is capped, so silence is
//! not raised to loud noise. Peaks above LIMIT are squeezed softly instead of clipping. One instance can live across
//! recordings: it keeps what it learned about the microphone.

const TARGET: f32 = 0.08; // RMS of a loud 20 ms chunk after gain (about -22 dBFS)
const MAX_GAIN: f32 = 32.0; // +30 dB
const FLOOR: f32 = 0.0005; // chunks quieter than this are noise and do not teach the level
const RELEASE_S: f32 = 2.0; // the level estimate falls by e over this time without loud chunks
const SMOOTH_S: f32 = 0.15; // gain changes are spread over this time
const LIMIT: f32 = 0.8;
const RATE: f32 = 16_000.0;

pub struct AutoGain {
    level: f32,
    gain: f32,
}

impl Default for AutoGain {
    fn default() -> Self {
        AutoGain { level: 0.0, gain: 1.0 }
    }
}

impl AutoGain {
    pub fn process(&mut self, x: &mut [f32]) {
        if x.is_empty() {
            return;
        }
        let dt = x.len() as f32 / RATE;
        let rms = (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
        self.level *= (-dt / RELEASE_S).exp();
        if rms > FLOOR {
            self.level = self.level.max(rms);
        }
        let want = if self.level > 0.0 { (TARGET / self.level).clamp(1.0, MAX_GAIN) } else { self.gain };
        let k = 1.0 - (-dt / SMOOTH_S).exp();
        let g0 = self.gain;
        self.gain += (want - self.gain) * k;
        let n = x.len();
        for (i, v) in x.iter_mut().enumerate() {
            // ramp from the old gain to the new one: no step at chunk edges
            let g = if n > 1 { g0 + (self.gain - g0) * i as f32 / (n - 1) as f32 } else { self.gain };
            let y = *v * g;
            *v = if y.abs() > LIMIT { y.signum() * (LIMIT + (1.0 - LIMIT) * ((y.abs() - LIMIT) / (1.0 - LIMIT)).tanh()) } else { y };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(amp: f32, secs: f32) -> Vec<f32> {
        (0..(RATE * secs) as usize).map(|i| amp * (std::f32::consts::TAU * 300.0 * i as f32 / RATE).sin()).collect()
    }

    fn run(g: &mut AutoGain, x: &[f32]) -> Vec<f32> {
        let mut y = x.to_vec();
        for c in y.chunks_mut(320) {
            g.process(c);
        }
        y
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn quiet_speech_reaches_the_target() {
        // a tone 26 dB under the target level comes up to it within a second
        let amp = TARGET * 2f32.sqrt() * 10f32.powf(-26.0 / 20.0);
        let y = run(&mut AutoGain::default(), &tone(amp, 2.0));
        let r = rms(&y[16_000..]);
        assert!((r - TARGET).abs() < 0.1 * TARGET, "rms {r}");
    }

    #[test]
    fn gain_is_capped_at_30_db() {
        let amp = 0.001;
        let y = run(&mut AutoGain::default(), &tone(amp, 3.0));
        let g = rms(&y[32_000..]) / rms(&tone(amp, 1.0));
        assert!(g <= MAX_GAIN * 1.01 && g > MAX_GAIN * 0.9, "gain {g}");
    }

    #[test]
    fn loud_input_is_not_cut() {
        let x = tone(0.5, 1.0);
        let y = run(&mut AutoGain::default(), &x);
        assert!(rms(&y) >= rms(&x) * 0.97, "{} < {}", rms(&y), rms(&x));
    }

    #[test]
    fn peaks_never_pass_full_scale() {
        let mut x = tone(0.02, 1.0);
        x.extend(tone(0.9, 0.5)); // a shout after quiet speech, while the gain is still high
        let y = run(&mut AutoGain::default(), &x);
        let peak = y.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak <= 1.0, "peak {peak}");
        assert!(peak > LIMIT, "peak {peak}");
    }

    #[test]
    fn silence_does_not_teach_the_level() {
        let mut g = AutoGain::default();
        run(&mut g, &vec![0.0001; 32_000]);
        assert_eq!(g.level, 0.0);
    }

    #[test]
    fn no_step_at_chunk_edges() {
        // the gain ramps inside a chunk, so a steady tone has no jump where chunks meet
        let amp = 0.01;
        let y = run(&mut AutoGain::default(), &tone(amp, 1.0));
        let w = std::f32::consts::TAU * 300.0 / RATE;
        let jump = y.windows(2).map(|p| (p[1] - p[0]).abs()).fold(0.0, f32::max);
        assert!(jump < MAX_GAIN * amp * w * 1.2, "jump {jump}");
    }
}
