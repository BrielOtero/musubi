//! What the opening's music is made of, sample by sample: voices, filters and a room.

use std::f32::consts::{FRAC_PI_4, TAU};

pub(super) const RATE: u32 = 32_000;

pub(super) fn seconds(i: usize) -> f32 {
    i as f32 / RATE as f32
}

pub(super) fn sample(t: f32) -> usize {
    (t.max(0.0) * RATE as f32) as usize
}

/// Left and right shares for a sound at `pan`, -1 left to 1 right, its power kept.
pub(super) fn panned(pan: f32) -> [f32; 2] {
    let angle = (pan.clamp(-1.0, 1.0) + 1.0) * FRAC_PI_4;
    [angle.cos(), angle.sin()]
}

/// A saw a step through its cycle, its corner smoothed so it does not alias (PolyBLEP).
pub(super) fn saw(phase: f32, step: f32) -> f32 {
    let smooth = if phase < step {
        let x = phase / step;
        x + x - x * x - 1.0
    } else if phase > 1.0 - step {
        let x = (phase - 1.0) / step;
        x * x + x + x + 1.0
    } else {
        0.0
    };
    2.0 * phase - 1.0 - smooth
}

pub(super) fn triangle(phase: f32) -> f32 {
    1.0 - 4.0 * (phase - 0.5).abs()
}

/// A two-pole low-pass filter (Audio EQ Cookbook), its corner movable from sample to sample.
#[derive(Default)]
pub(super) struct Filter {
    b: [f32; 3],
    a: [f32; 2],
    x: [f32; 2],
    y: [f32; 2],
}

impl Filter {
    pub fn low_pass(&mut self, corner: f32, q: f32) {
        let w = TAU * corner.min(RATE as f32 * 0.45) / RATE as f32;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * q);
        let a0 = 1.0 + alpha;
        self.b = [
            (1.0 - cos) / 2.0 / a0,
            (1.0 - cos) / a0,
            (1.0 - cos) / 2.0 / a0,
        ];
        self.a = [-2.0 * cos / a0, (1.0 - alpha) / a0];
    }

    pub fn run(&mut self, input: f32) -> f32 {
        let output = self.b[0] * input + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [input, self.x[0]];
        self.y = [output, self.y[0]];
        output
    }
}

/// Where each voice is heard: straight, and a share of it sent to the room.
pub(super) struct Mix {
    pub dry: Vec<[f32; 2]>,
    pub sent: Vec<[f32; 2]>,
}

impl Mix {
    pub fn new(seconds: f32) -> Self {
        let count = sample(seconds);
        Self {
            dry: vec![[0.0; 2]; count],
            sent: vec![[0.0; 2]; count],
        }
    }

    /// Adds `voice`'s samples from `at`, panned to `pan`, `send` of it to the room.
    pub fn add(&mut self, at: f32, pan: f32, send: f32, voice: &[f32]) {
        let [l, r] = panned(pan);
        let from = sample(at);
        for (k, &v) in voice.iter().enumerate() {
            let Some(dry) = self.dry.get_mut(from + k) else {
                break;
            };
            dry[0] += v * l;
            dry[1] += v * r;
            let sent = &mut self.sent[from + k];
            sent[0] += v * l * send;
            sent[1] += v * r * send;
        }
    }
}

/// The room around what was sent to it: combs and all-passes whose lengths share no beat
/// (Schroeder), the right a little longer than the left, ringing some two seconds.
pub(super) fn room(sent: &[[f32; 2]]) -> Vec<[f32; 2]> {
    // Freeverb's lengths, in samples at 44.1 kHz.
    const COMBS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
    const PASSES: [usize; 4] = [556, 441, 341, 225];
    const SPREAD: usize = 23;
    let scale = |length: usize| length * RATE as usize / 44_100;
    let side = |extra: usize, channel: usize| {
        let mut wet = vec![0.0_f32; sent.len()];
        for length in COMBS.map(|length| scale(length + extra)) {
            let (mut line, mut damped) = (vec![0.0_f32; length], 0.0_f32);
            for (i, frame) in sent.iter().enumerate() {
                let heard = line[i % length];
                damped = heard * 0.75 + damped * 0.25;
                line[i % length] = frame[channel] + damped * 0.88;
                wet[i] += heard / COMBS.len() as f32;
            }
        }
        for length in PASSES.map(|length| scale(length + extra)) {
            let mut line = vec![0.0_f32; length];
            for (i, sample) in wet.iter_mut().enumerate() {
                let held = line[i % length];
                let out = held - *sample;
                line[i % length] = *sample + held * 0.5;
                *sample = out;
            }
        }
        wet
    };
    let (left, right) = (side(0, 0), side(SPREAD, 1));
    left.into_iter().zip(right).map(|(l, r)| [l, r]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saw_is_smooth_at_its_corner() {
        let step = 440.0 / RATE as f32;
        let jumps = (0..2000).map(|i| {
            let (a, b) = ((i as f32 * step).fract(), ((i + 1) as f32 * step).fract());
            (saw(b, step) - saw(a, step)).abs()
        });
        assert!(jumps.fold(0.0_f32, f32::max) < 1.5);
    }

    #[test]
    fn panning_keeps_the_sound_as_loud() {
        for pan in [-1.0, -0.4, 0.0, 0.5, 1.0] {
            let [l, r] = panned(pan);
            assert!((l * l + r * r - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn the_room_rings_on_and_dies_away() {
        let mut sent = vec![[0.0_f32; 2]; sample(4.0)];
        sent[0] = [1.0, 1.0];
        let wet = room(&sent);
        let around = |t: f32| {
            wet[sample(t)..sample(t + 0.1)]
                .iter()
                .flatten()
                .fold(0.0_f32, |most, s| most.max(s.abs()))
        };
        assert!(around(0.5) > 1e-3, "still ringing");
        assert!(around(3.8) < around(0.5) / 30.0, "dying away");
    }
}
