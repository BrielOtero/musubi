//! The opening's music: a felt piano note for each grain as it appears, steady however fast
//! they come and heard alone until night falls; then strings and a cello under a harp in D
//! Dorian, celesta as the grains light up, a harp rising as they fly in, and a glissando and a
//! bell when the mark is whole. In time with `opening::timing`.

use super::synth::{Filter, Mix, RATE, room, sample, saw, seconds, triangle};
use crate::{
    motion::{mix, span},
    opening::timing::{CLOSES, DUSK, ENDS, FILLS, LIGHTS, WHOLE, WINKS},
};

/// D, as a MIDI note.
const ROOT: i32 = 62;
const DORIAN: [i32; 7] = [0, 2, 3, 5, 7, 9, 10];
const BEAT: f32 = 60.0 / 76.0;
/// The chords, as degrees of the scale from the root, and when each begins: two before the
/// night, the night, the lights, three as the grains fly in, the whole mark, the close.
const CHORDS: [&[i32]; 9] = [
    &[0, 2, 4, 8],
    &[3, 5, 7, 9],
    &[-3, -1, 1],
    &[2, 4, 6, 8],
    &[-1, 1, 3],
    &[3, 5, 7],
    &[4, 6, 8],
    &[0, 2, 4, 7],
    &[0, 4, 7, 8],
];
const CHANGES: [f32; 9] = [
    0.0,
    4.7,
    DUSK.0,
    LIGHTS.0,
    FILLS.0,
    FILLS.0 + 0.42 * (WHOLE - FILLS.0),
    FILLS.0 + 0.72 * (WHOLE - FILLS.0),
    WHOLE,
    CLOSES.0,
];
/// How loud and how open the strings are through each chord.
const SWELL: [f32; 9] = [0.45, 0.5, 0.75, 0.62, 0.75, 0.85, 0.95, 1.0, 0.7];
const OPEN: [f32; 9] = [
    900.0, 1000.0, 620.0, 1300.0, 1500.0, 1800.0, 2200.0, 2600.0, 1300.0,
];
const HARP: f32 = 0.085;
/// Seconds between felt notes at the least, easing from the first to the calm gap as more
/// come: any closer and they blur into a patter, so later grains appear without one.
const FIRST_GAP: f32 = 0.16;
const CALM_GAP: f32 = 1.0 / 3.5;
/// How much of the room is heard beside the dry sound.
const DRY: f32 = 0.85;
const WET: f32 = 0.55;
/// The loudest it gets, well short of clipping.
const PEAK: f32 = 0.5;

/// The music as left and right samples, `ENDS` seconds long, fading out as the opening ends.
pub(super) fn samples() -> Vec<[f32; 2]> {
    let mut mix = Mix::new(ENDS);
    let mut dice = Dice::new(ROOT as u32 * 31 + 76);
    strings(&mut mix);
    harps(&mut mix);
    lights(&mut mix, &mut dice);
    whole(&mut mix);
    felt_notes(&mut mix, &mut dice);
    let room = room(&mix.sent);
    let mut out: Vec<[f32; 2]> = mix
        .dry
        .iter()
        .zip(&room)
        .map(|(dry, wet)| [0, 1].map(|c| dry[c] * DRY + wet[c] * WET))
        .collect();
    let loudest = out
        .iter()
        .flatten()
        .fold(0.0_f32, |most, sample| most.max(sample.abs()));
    let gain = if loudest > 0.0 { PEAK / loudest } else { 0.0 };
    for (i, frame) in out.iter_mut().enumerate() {
        let t = seconds(i);
        // Fading through the close, and gone by the very end.
        let fade = (1.0 - (t - (ENDS - 0.9)) / 1.7).clamp(0.0, 1.0) * ((ENDS - t) / 0.3).min(1.0);
        *frame = frame.map(|sample| (sample * gain).tanh() * fade);
    }
    out
}

/// Fixed dice (mulberry32), so the notes are the ones tuned by ear on every computer.
struct Dice(u32);

impl Dice {
    fn new(seed: u32) -> Self {
        Self(seed)
    }

    fn roll(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x6D2B_79F5);
        let a = self.0;
        let mut t = (a ^ (a >> 15)).wrapping_mul(1 | a);
        t = t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t)) ^ t;
        ((t ^ (t >> 14)) as f64 / 4_294_967_296.0) as f32
    }
}

fn hz(midi: i32) -> f32 {
    440.0 * 2.0_f32.powf((midi - 69) as f32 / 12.0)
}

/// From `a` to `b` by `k`, held at either end.
fn between(a: f32, b: f32, k: f32) -> f32 {
    mix(a, b, k.clamp(0.0, 1.0))
}

fn midi_of(degree: i32) -> i32 {
    ROOT + DORIAN[degree.rem_euclid(7) as usize] + 12 * degree.div_euclid(7)
}

fn chord_at(t: f32) -> usize {
    CHANGES.iter().rposition(|&change| t >= change).unwrap_or(0)
}

/// The notes of the chord sounding at `t`, from `low` to `high`, lowest first.
fn tones(t: f32, low: i32, high: i32) -> Vec<i32> {
    let mut notes: Vec<i32> = (-3..=4)
        .flat_map(|octave| {
            CHORDS[chord_at(t)]
                .iter()
                .map(move |d| midi_of(d + octave * 7))
        })
        .filter(|note| (low..=high).contains(note))
        .collect();
    notes.sort_unstable();
    notes.dedup();
    notes
}

/// A struck note's level `t` seconds in: up to 1 in `attack`, then dying away with time
/// constant `fall`.
fn struck(t: f32, attack: f32, fall: f32) -> f32 {
    if t < attack {
        t / attack
    } else {
        (-(t - attack) / fall).exp()
    }
}

/// Up and down a chord's notes, back and forth: which of `count` the `k`th stroke plays.
fn back_and_forth(k: usize, count: usize) -> usize {
    let cycle = (count * 2).saturating_sub(2).max(1);
    let j = k % cycle;
    if j < count { j } else { cycle - j }
}

/// A plucked harp string: a triangle and two overtones, its brightness closing fast.
fn harp(mix: &mut Mix, at: f32, f: f32, loud: f32, pan: f32) {
    let mut filter = Filter::default();
    let voice: Vec<f32> = (0..sample(3.2))
        .map(|i| {
            let t = seconds(i);
            if i % 32 == 0 {
                let open = f * 2.2 + ((f * 9.0).min(9000.0) - f * 2.2) * (-t / 0.25).exp();
                filter.low_pass(open, 0.75);
            }
            let tone = triangle((f * t).fract())
                + 0.35 * (std::f32::consts::TAU * 2.0 * f * t).sin()
                + 0.08 * (std::f32::consts::TAU * 3.01 * f * t).sin();
            filter.run(tone) * loud * struck(t, 0.004, 0.55)
        })
        .collect();
    mix.add(at, pan, 0.4, &voice);
}

/// Pure partials, each (ratio, loudness, fall), struck and ringing: a celesta or a bell.
fn chime(mix: &mut Mix, at: f32, f: f32, loud: f32, pan: f32, send: f32, partials: &[[f32; 3]]) {
    let attack = 0.0035;
    let longest = partials.iter().fold(0.0_f32, |most, p| most.max(p[2]));
    let voice: Vec<f32> = (0..sample(longest * 7.0))
        .map(|i| {
            let t = seconds(i);
            partials
                .iter()
                .map(|[ratio, share, fall]| {
                    (std::f32::consts::TAU * f * ratio * t).sin() * share * struck(t, attack, *fall)
                })
                .sum::<f32>()
                * loud
        })
        .collect();
    mix.add(at, pan, send, &voice);
}

fn celesta(mix: &mut Mix, at: f32, f: f32, loud: f32, pan: f32) {
    let partials = [[1.0, 1.0, 0.75], [2.003, 0.28, 0.3], [4.21, 0.09, 0.12]];
    chime(mix, at, f, loud, pan, 0.6, &partials);
}

fn bell(mix: &mut Mix, at: f32, f: f32, loud: f32) {
    let partials = [
        [1.0, 1.0, 2.2],
        [2.0, 0.45, 1.4],
        [2.76, 0.3, 0.9],
        [5.4, 0.12, 0.4],
    ];
    chime(mix, at, f, loud, 0.0, 0.7, &partials);
}

/// A string chord's note from `from` to `until`: two saws a little apart, swelling in over a
/// second, opening from `closed` to `open` Hz, dying away after.
fn string(
    mix: &mut Mix,
    from: f32,
    until: f32,
    f: f32,
    loud: f32,
    (closed, open): (f32, f32),
    pan: f32,
) {
    let length = until - from;
    let mut filter = Filter::default();
    let mut phases = [0.0_f32; 2];
    let steps = [-7.0_f32, 7.0].map(|cents| f * 2.0_f32.powf(cents / 1200.0) / RATE as f32);
    let voice: Vec<f32> = (0..sample(length + 3.0))
        .map(|i| {
            let t = seconds(i);
            if i % 32 == 0 {
                filter.low_pass(between(closed, open, t / length), 0.6);
            }
            let mut sum = 0.0;
            for (phase, step) in phases.iter_mut().zip(steps) {
                sum += 0.5 * saw(*phase, step);
                *phase = (*phase + step).fract();
            }
            let level = if t < length {
                (t / 1.1).min(1.0)
            } else {
                (-(t - length) / 0.5).exp()
            };
            filter.run(sum) * loud * level
        })
        .collect();
    mix.add(from, pan, 0.5, &voice);
}

/// The strings through every chord, and a cello two octaves under its root.
fn strings(mix: &mut Mix) {
    // Nothing under the first grains: their notes are the only sound until night falls.
    for (i, chord) in CHORDS
        .iter()
        .enumerate()
        .skip_while(|(i, _)| CHANGES[*i] < DUSK.0)
    {
        let from = CHANGES[i];
        let until = CHANGES.get(i + 1).copied().unwrap_or(ENDS - 0.4);
        let filter = (OPEN[i] * 0.8, OPEN[i]);
        for (j, degree) in chord.iter().enumerate() {
            let f = hz(midi_of(*degree));
            string(
                mix,
                from,
                until,
                f,
                0.022 * SWELL[i],
                filter,
                (j as f32 - 1.0) * 0.3,
            );
        }
        let low = midi_of(chord[0]) - 24 + if chord[0] < 0 { 12 } else { 0 };
        string(
            mix,
            from,
            until,
            hz(low),
            0.03 * SWELL[i],
            (380.0, 450.0),
            0.0,
        );
    }
}

/// The harp: a low note now and then in the night, arpeggios quickening as
/// the grains fly in, and one slow arpeggio as the night closes into the window.
fn harps(mix: &mut Mix) {
    let mut x = DUSK.0 + 0.3;
    while x < LIGHTS.0 - 0.2 {
        harp(
            mix,
            x,
            hz(tones(x, ROOT - 12, ROOT + 4)[0]),
            HARP * 0.5,
            -0.2,
        );
        x += BEAT * 2.0;
    }
    let (mut x, mut k) = (FILLS.0, 0);
    while x < FILLS.1 {
        let notes = tones(x, ROOT - 5, ROOT + 24);
        let i = back_and_forth(k, notes.len());
        let rising = span(x, FILLS.0, FILLS.1);
        let pan = i as f32 / notes.len() as f32 - 0.5;
        harp(mix, x, hz(notes[i]), HARP * between(0.5, 1.0, rising), pan);
        x += BEAT / between(2.0, 4.0, rising);
        k += 1;
    }
    let notes = tones(CLOSES.0, ROOT - 12, ROOT + 19);
    for (j, note) in notes.iter().take(7).enumerate() {
        let k = j as f32 / 6.0;
        harp(
            mix,
            CLOSES.0 + 0.2 + j as f32 * 0.2,
            hz(*note),
            HARP * between(0.7, 0.4, k),
            k - 0.5,
        );
    }
}

/// Celesta sparkles rising as the grains light up.
fn lights(mix: &mut Mix, dice: &mut Dice) {
    let mut x = LIGHTS.0;
    while x < LIGHTS.1 {
        let notes = tones(x, ROOT + 12, ROOT + 36);
        let up = span(x, LIGHTS.0, LIGHTS.1) * notes.len() as f32 * 0.9;
        let i = ((up + dice.roll() * 2.0) as usize).min(notes.len() - 1);
        let pan = dice.roll() * 1.4 - 0.7;
        celesta(mix, x, hz(notes[i]), 0.05, pan);
        x += 0.09 + dice.roll() * 0.08;
    }
}

/// A glissando into the whole mark with a bell on it, and a small celesta answer to the wink.
fn whole(mix: &mut Mix) {
    let notes = tones(WHOLE, ROOT - 12, ROOT + 31);
    let count = notes.len() as f32;
    for (j, note) in notes.iter().enumerate() {
        let at = WHOLE - count * 0.032 + j as f32 * 0.032;
        harp(
            mix,
            at,
            hz(*note),
            HARP * 0.9,
            (j as f32 / count - 0.5) * 1.4,
        );
    }
    bell(mix, WHOLE, hz(midi_of(7) + 12), 0.035);
    for (j, note) in tones(WINKS, ROOT + 19, ROOT + 36)
        .iter()
        .take(4)
        .enumerate()
    {
        let at = WINKS + 0.35 + j as f32 * 0.07;
        celesta(mix, at, hz(*note), 0.04, 0.3 + j as f32 * 0.1);
    }
}

/// When each felt note sounds and how loud: every grain at first, then as they come faster
/// only as many as the gap allows, each a little softer.
fn felt_schedule() -> Vec<(f32, f32)> {
    let mut last = f32::MIN;
    let mut schedule = Vec::new();
    for at in crate::opening::appearances() {
        let sounded = schedule.len() as f32;
        let gap = between(FIRST_GAP, CALM_GAP, (sounded / 10.0).min(1.0));
        if at - last >= gap {
            last = at;
            schedule.push((at, 0.55 * (1.0 - 0.45 * (sounded / 24.0).min(1.0)) * 0.9));
        }
    }
    schedule
}

/// A felt piano note for a grain, walking the chord's notes: a soft triangle and its octave,
/// the felt's thud filtered away as the note rings.
fn felt_notes(mix: &mut Mix, dice: &mut Dice) {
    const STEPS: [isize; 6] = [-2, -1, 1, 2, 1, -1];
    let mut i: Option<isize> = None;
    for (at, loud) in felt_schedule() {
        let notes = tones(at, ROOT + 7, ROOT + 29);
        let last = notes.len() as isize - 1;
        let step = STEPS[((dice.roll() * 6.0) as usize).min(5)];
        let next = (i.unwrap_or(notes.len() as isize / 2) + step).clamp(0, last);
        i = Some(next);
        let pan = (dice.roll() * 2.0 - 1.0) * 0.6;
        let f = hz(notes[next as usize]);
        let mut filter = Filter::default();
        let voice: Vec<f32> = (0..sample(2.5))
            .map(|k| {
                let t = seconds(k);
                if k % 32 == 0 {
                    filter.low_pass(500.0 + 1000.0 * (-t / 0.25).exp(), 0.75);
                }
                let body = triangle((f * t).fract()) * 0.11 * struck(t, 0.006, 0.7);
                let octave =
                    (std::f32::consts::TAU * f * 2.005 * t).sin() * 0.025 * struck(t, 0.006, 0.3);
                filter.run((body + octave) * loud)
            })
            .collect();
        mix.add(at, pan, 0.4, &voice);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loudest(samples: &[[f32; 2]], from: f32, to: f32) -> f32 {
        samples[sample(from)..sample(to).min(samples.len())]
            .iter()
            .flatten()
            .fold(0.0_f32, |most, sample| most.max(sample.abs()))
    }

    #[test]
    fn the_first_grains_are_heard_alone_and_it_never_clips_and_dies_away() {
        let samples = samples();
        assert_eq!(samples.len(), sample(ENDS));
        let first = crate::opening::appearances()[0];
        assert!(
            loudest(&samples, 0.0, first - 0.01) < 1e-4,
            "silent before the first grain"
        );
        assert!(
            loudest(&samples, first, first + 0.2) > 0.01,
            "a note as it appears"
        );
        assert!(loudest(&samples, 0.0, ENDS) <= PEAK + 1e-3, "never clips");
        assert!(
            loudest(&samples, ENDS - 0.02, ENDS) < 0.01,
            "gone by the end"
        );
    }

    #[test]
    fn the_chords_change_in_order() {
        assert!(CHANGES.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn every_note_is_in_d_dorian() {
        for t in CHANGES {
            for note in tones(t + 0.01, ROOT - 24, ROOT + 36) {
                assert!(
                    DORIAN.contains(&(note - ROOT).rem_euclid(12)),
                    "{note} at {t}"
                );
            }
        }
    }

    #[test]
    fn the_felt_notes_never_crowd_and_keep_coming_as_the_grains_quicken() {
        let notes = felt_schedule();
        let appeared = crate::opening::appearances();
        assert!(notes.len() < appeared.len() / 3, "fewer notes than grains");
        assert!(
            notes
                .windows(2)
                .all(|pair| pair[1].0 - pair[0].0 >= FIRST_GAP - 1e-4)
        );
        let last_grain = appeared[appeared.len() - 1];
        assert!(notes[notes.len() - 1].0 > last_grain - 1.0, "to the end");
        assert!(
            notes[notes.len() - 1].1 < notes[0].1,
            "softer as they come thicker"
        );
    }

    #[test]
    fn the_dice_roll_the_notes_that_were_tuned() {
        // The first rolls of mulberry32 seeded 1998.
        let mut dice = Dice::new(1998);
        for expected in [0.141_010, 0.438_913, 0.332_163] {
            assert!((dice.roll() - expected).abs() < 1e-5);
        }
    }
}
