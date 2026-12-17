//! A three-band equalizer for the microphone: bass, mid and treble, each up to 12 dB either
//! way. It runs on the cleaned-up voice (after noise suppression), so it shapes the voice and
//! not the noise, and only exists while a band is moved off 0 dB.
//!
//! The bands are the textbook biquads (Robert Bristow-Johnson's audio EQ cookbook): a low shelf
//! at 150 Hz, a peak at 2.5 kHz and a high shelf at 6 kHz.
use crate::Frame;

const RATE: f32 = 48_000.0;
/// Where the bands sit (Hz) and how wide the middle one is.
const BASS_HZ: f32 = 150.0;
const MID_HZ: f32 = 2_500.0;
const TREBLE_HZ: f32 = 6_000.0;
const MID_Q: f32 = 0.8;
/// How far a band can be moved (dB).
pub const MAX_DB: f32 = 12.0;
/// A band moved less than this is left alone.
const NOTICEABLE_DB: f32 = 0.05;

/// Whether any band is set far enough from 0 dB to matter.
pub(crate) fn needed(gains: [f32; 3]) -> bool {
    gains.iter().any(|g| g.abs() >= NOTICEABLE_DB)
}

#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

#[derive(Clone, Copy)]
enum Shape {
    LowShelf,
    Peak,
    HighShelf,
}

impl Biquad {
    /// The filter for `shape` at `hz`, `db` dB up or down.
    fn new(shape: Shape, hz: f32, db: f32) -> Self {
        let a = 10f32.powf(db / 40.0);
        let w = std::f32::consts::TAU * hz / RATE;
        let (sin, cos) = w.sin_cos();
        let root_a = a.sqrt();
        let (b0, b1, b2, a0, a1, a2) = match shape {
            Shape::Peak => {
                let alpha = sin / (2.0 * MID_Q);
                (1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a)
            }
            Shape::LowShelf => {
                // (Shelf slope 1: alpha = sin / 2 · √2.)
                let alpha = sin / 2.0 * std::f32::consts::SQRT_2;
                (
                    a * ((a + 1.0) - (a - 1.0) * cos + 2.0 * root_a * alpha),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
                    a * ((a + 1.0) - (a - 1.0) * cos - 2.0 * root_a * alpha),
                    (a + 1.0) + (a - 1.0) * cos + 2.0 * root_a * alpha,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cos),
                    (a + 1.0) + (a - 1.0) * cos - 2.0 * root_a * alpha,
                )
            }
            Shape::HighShelf => {
                let alpha = sin / 2.0 * std::f32::consts::SQRT_2;
                (
                    a * ((a + 1.0) + (a - 1.0) * cos + 2.0 * root_a * alpha),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
                    a * ((a + 1.0) + (a - 1.0) * cos - 2.0 * root_a * alpha),
                    (a + 1.0) - (a - 1.0) * cos + 2.0 * root_a * alpha,
                    2.0 * ((a - 1.0) - (a + 1.0) * cos),
                    (a + 1.0) - (a - 1.0) * cos - 2.0 * root_a * alpha,
                )
            }
        };
        Self { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0, z1: 0.0, z2: 0.0 }
    }

    /// The same filter with new settings, keeping what it has just heard so a change doesn't click.
    fn retuned(self, shape: Shape, hz: f32, db: f32) -> Self {
        Self { z1: self.z1, z2: self.z2, ..Self::new(shape, hz, db) }
    }

    fn process(&mut self, x: f32) -> f32 {
        // Transposed direct form II.
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

const BANDS: [(Shape, f32); 3] = [(Shape::LowShelf, BASS_HZ), (Shape::Peak, MID_HZ), (Shape::HighShelf, TREBLE_HZ)];

pub(crate) struct Equalizer {
    bands: [Biquad; 3],
    gains: [f32; 3],
}

impl Default for Equalizer {
    fn default() -> Self {
        // (Flat until the first frame sets the gains.)
        Self { bands: BANDS.map(|(shape, hz)| Biquad::new(shape, hz, 0.0)), gains: [0.0; 3] }
    }
}

impl Equalizer {
    /// Equalizes `frame` in place with `gains` (dB: bass, mid, treble).
    pub fn apply(&mut self, frame: &mut Frame, gains: [f32; 3]) {
        if gains != self.gains {
            for (i, (shape, hz)) in BANDS.into_iter().enumerate() {
                if gains[i] != self.gains[i] {
                    self.bands[i] = self.bands[i].retuned(shape, hz, gains[i]);
                }
            }
            self.gains = gains;
        }
        for sample in frame.iter_mut() {
            let mut x = *sample;
            for (band, gain) in self.bands.iter_mut().zip(gains) {
                if gain.abs() >= NOTICEABLE_DB {
                    x = band.process(x);
                }
            }
            // (A boost can push a loud voice over full scale.)
            *sample = if x.is_finite() { x.clamp(-1.0, 1.0) } else { 0.0 };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How much louder (dB) a sine of `hz` comes out, measured on the second half of a second.
    fn gain_at(hz: f32, gains: [f32; 3]) -> f32 {
        let mut eq = Equalizer::default();
        let (mut before, mut after) = (0.0f64, 0.0f64);
        for k in 0..50 {
            let mut frame: Frame = std::array::from_fn(|i| 0.1 * (std::f32::consts::TAU * hz * (k * 960 + i) as f32 / RATE).sin());
            let input = frame;
            eq.apply(&mut frame, gains);
            if k >= 25 {
                before += input.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>();
                after += frame.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>();
            }
        }
        10.0 * (after / before).log10() as f32
    }

    #[test]
    fn flat_changes_nothing_and_is_not_run() {
        assert!(!needed([0.0, 0.0, 0.0]) && !needed([0.04, -0.03, 0.0]));
        assert!(needed([0.0, 3.0, 0.0]));
        assert!(gain_at(1_000.0, [0.0; 3]).abs() < 0.01);
    }

    #[test]
    fn each_band_moves_its_own_part_of_the_voice() {
        // Bass: the low notes follow the control, the highs stay.
        let bass = [9.0, 0.0, 0.0];
        assert!((gain_at(60.0, bass) - 9.0).abs() < 1.5, "low notes follow the bass band");
        assert!(gain_at(4_000.0, bass).abs() < 0.8, "the highs are left alone");
        // Treble.
        let treble = [0.0, 0.0, -9.0];
        assert!((gain_at(15_000.0, treble) + 9.0).abs() < 1.5);
        assert!(gain_at(300.0, treble).abs() < 0.8);
        // Mid: peaks at its centre and fades away from it.
        let mid = [0.0, 6.0, 0.0];
        assert!((gain_at(2_500.0, mid) - 6.0).abs() < 0.5);
        assert!(gain_at(150.0, mid).abs() < 1.0 && gain_at(15_000.0, mid).abs() < 1.0);
    }

    #[test]
    fn it_stays_finite_and_in_range_at_the_limits() {
        for gains in [[12.0; 3], [-12.0; 3], [12.0, -12.0, 12.0]] {
            let mut eq = Equalizer::default();
            for k in 0..100 {
                // Loud, jumpy input, and the gains change in the middle.
                let g = if k > 50 { [-gains[0], gains[1], -gains[2]] } else { gains };
                let mut frame: Frame = std::array::from_fn(|i| if (i / 7) % 2 == 0 { 0.9 } else { -0.9 });
                eq.apply(&mut frame, g);
                assert!(frame.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
            }
        }
    }
}
