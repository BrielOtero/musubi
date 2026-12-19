//! The rice: the grains that float over the desktop and fly into the mark, and the places in
//! the mark the pile fills, from the foot up, as they land.

use std::{
    f32::consts::{PI, TAU},
    sync::OnceLock,
};

use super::{
    stage::{View, on_stage},
    timing::{FILLS, FLIGHT, LIGHTS, appears, mix, span},
};
use crate::{icon, motion::EASE_IN_OUT, rice::Dice};

/// A landing grain's length, in mark units.
pub(super) const GRAIN: f32 = 3.9;
/// Grains landed behind the pile's front before it rises: it shows under them, not ahead.
const BEHIND: usize = 28;
/// How many grains float over the desktop.
const FLOATERS: usize = 199;
/// How far out they float, as shares of the screen's half, clear of its very edge.
const FLOAT: (f32, f32) = (0.94, 0.9);
/// How near the eye a floater is, 0 to 1, past which it is out of focus while far from the
/// mark.
const BLURRED: f32 = 0.86;

/// A place in the mark, filled as the pile rises.
pub(super) struct Rest {
    pub x: f32,
    pub y: f32,
    pub turn: f32,
    pub shade: usize,
    pub lands: f32,
}

/// Every place in the mark, in the order the pile fills them: a jittered grid kept clear of
/// the edge, the lowest first.
pub(super) fn rests() -> &'static [Rest] {
    static RESTS: OnceLock<Vec<Rest>> = OnceLock::new();
    RESTS.get_or_init(|| {
        let mut places = grid();
        places.sort_by(|a, b| b.3.total_cmp(&a.3));
        let last = (places.len().max(2) - 1) as f32;
        places
            .into_iter()
            .enumerate()
            .map(|(i, (x, y, roll, _))| Rest {
                x,
                y,
                turn: PI / 2.0 + (roll - 0.5) * 2.2,
                shade: i % 3,
                lands: mix(FILLS.0, FILLS.1, i as f32 / last),
            })
            .collect()
    })
}

/// Places on a grid 2.3 units apart, jittered, inside the rice: each with a roll and the
/// height it is sorted by, jittered too so rows fill unevenly.
fn grid() -> Vec<(f32, f32, f32, f32)> {
    let mut dice = Dice::new(7);
    let (step, row_step) = (2.3, 2.3 * 3.0_f32.sqrt() / 2.0);
    let mut found = Vec::new();
    let mut row = 0;
    let mut y = 14.0;
    while y <= 102.0 {
        let mut x = 15.0 + (row % 2) as f32 * step / 2.0;
        while x <= 105.0 {
            let gx = x + (dice.roll() - 0.5) * 0.9;
            let gy = y + (dice.roll() - 0.5) * 0.9;
            let roll = dice.roll();
            let key = gy + (dice.roll() - 0.5) * 3.0;
            if icon::rice(f64::from(gx), f64::from(gy)) < -1.3 {
                found.push((gx, gy, roll, key));
            }
            x += step;
        }
        y += row_step;
        row += 1;
    }
    found
}

/// How many places are filled by `t`.
fn filled(t: f32) -> usize {
    rests().partition_point(|rest| rest.lands <= t)
}

/// The top of the pile at `t`, in mark units down, once there is one.
pub(super) fn front(t: f32) -> Option<f32> {
    static TOPS: OnceLock<Vec<f32>> = OnceLock::new();
    let tops = TOPS.get_or_init(|| {
        let mut top = f32::MAX;
        rests()
            .iter()
            .map(|rest| {
                top = top.min(rest.y);
                top
            })
            .collect()
    });
    let behind = filled(t).checked_sub(1 + BEHIND)?;
    Some(tops[behind] + 1.2)
}

/// A grain floating over the desktop, then flying to its place in the mark.
pub(super) struct Floater {
    /// Where it floats, as shares of the screen's half from its middle: the whole screen.
    pub x: f32,
    pub y: f32,
    /// How near the eye, 0 to 1.
    pub near: f32,
    pub appears: f32,
    /// When it lights up, once night has fallen.
    pub lights: f32,
    pub launches: f32,
    pub lands: f32,
    /// Its place in the mark, among `rests`.
    pub place: usize,
    pub turn: f32,
    pub spin: f32,
    /// Which way its flight bends.
    bend: f32,
    pub phase: f32,
}

pub(super) fn floaters() -> &'static [Floater] {
    static ALL: OnceLock<Vec<Floater>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut dice = Dice::new(11 + FLOATERS as u64);
        let places = rests().len();
        let last = (FLOATERS - 1).max(1) as f32;
        (0..FLOATERS)
            .map(|i| {
                let first = i < FIRST;
                let (x, y) = loose(&mut dice, first);
                let lands = mix(FILLS.0, FILLS.1, i as f32 / last);
                Floater {
                    x,
                    y,
                    near: nearness(dice.roll(), (x, y), first),
                    appears: appears(i, FLOATERS),
                    lights: mix(LIGHTS.0, LIGHTS.1, dice.roll()),
                    launches: lands - FLIGHT,
                    lands,
                    place: ((i as f32 + 0.5) / FLOATERS as f32 * places as f32) as usize,
                    turn: dice.roll() * TAU,
                    spin: (dice.roll() - 0.5) * 4.0,
                    bend: if dice.roll() < 0.5 { -1.0 } else { 1.0 },
                    phase: dice.roll() * TAU,
                }
            })
            .collect()
    })
}

/// The first grains, each seen alone: the eye rests on every one of them.
const FIRST: usize = 5;

/// A spot anywhere on the screen, as shares of its half, three times in four kept off where
/// the mark will be; always, for one of the `first`.
fn loose(dice: &mut Dice, first: bool) -> (f32, f32) {
    let (across, down) = FLOAT;
    loop {
        let x = (dice.roll() * 2.0 - 1.0) * across;
        let y = (dice.roll() * 2.0 - 1.0) * down;
        let over_mark = x.abs() < 0.26 && (y + 0.13).abs() < 0.45;
        if !over_mark || (!first && dice.roll() >= 0.75) {
            return (x, y);
        }
    }
}

/// How near the eye a grain at `(x, y)` floats, from a `roll` of 0 to 1: the big, blurred ones
/// only toward the edges, where they frame the scene instead of standing in its middle, and
/// the first ones at a middling distance.
fn nearness(roll: f32, (x, y): (f32, f32), first: bool) -> f32 {
    if first {
        return mix(0.3, 0.5, roll);
    }
    let out = (x / FLOAT.0).hypot(y / FLOAT.1);
    roll * mix(0.55, 1.0, span(out, 0.5, 0.85))
}

impl Floater {
    /// How far along its flight it is at `t`, eased, 0 before it sets off.
    pub fn flown(&self, t: f32) -> f32 {
        EASE_IN_OUT.at(span(t, self.launches, self.lands))
    }

    /// Where it floats, on the stage of `view`.
    fn home(&self, view: &View) -> (f32, f32) {
        let (reach_x, reach_y) = view.reach();
        (self.x * reach_x, self.y * reach_y)
    }

    /// Where it is `flown` of its flight in, on the stage of `view`: still where it appeared,
    /// then on a curve that bends to one side and up, into its place.
    pub fn at(&self, flown: f32, view: &View) -> (f32, f32) {
        let e = flown;
        let rest = &rests()[self.place];
        let (tx, ty) = on_stage(rest.x, rest.y);
        let (x, y) = self.home(view);
        if e <= 0.0 {
            return (x, y);
        }
        let (dx, dy) = (tx - x, ty - y);
        let control = (
            (x + tx) / 2.0 - dy * 0.22 * self.bend,
            (y + ty) / 2.0 + dx * 0.22 * self.bend - 50.0,
        );
        let k = 1.0 - e;
        (
            k * k * x + 2.0 * k * e * control.0 + e * e * tx,
            k * k * y + 2.0 * k * e * control.1 + e * e * ty,
        )
    }

    /// Its size against a landing grain's, `flown` of its flight in: near ones larger, all of
    /// them settling to one size as they fly in.
    pub fn size(&self, flown: f32) -> f32 {
        mix(mix(0.55, 2.6, self.near * self.near), 1.0, flown)
    }

    /// Whether it is out of focus, `flown` of its flight in: near ones, until halfway in.
    pub fn blurred(&self, flown: f32) -> bool {
        self.near > BLURRED && flown < 0.5
    }

    /// Which way it lies, `flown` of its flight in, turning to lie as its place does.
    pub fn turn(&self, flown: f32, settled: f32) -> f32 {
        mix(self.turn, rests()[self.place].turn, flown) + self.spin * (1.0 - settled) * 0.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_place_is_inside_the_mark_and_the_pile_fills_bottom_up() {
        let rests = rests();
        assert!(rests.len() > 600, "{} places", rests.len());
        assert!(
            rests
                .iter()
                .all(|rest| icon::rice(f64::from(rest.x), f64::from(rest.y)) < 0.0)
        );
        let mean = |part: &[Rest]| part.iter().map(|rest| rest.y).sum::<f32>() / part.len() as f32;
        let (first, last) = (&rests[..50], &rests[rests.len() - 50..]);
        assert!(mean(first) > mean(last) + 40.0, "the foot first");
    }

    #[test]
    fn the_pile_rises_to_the_top_of_the_mark_by_the_last_grain() {
        assert_eq!(front(FILLS.0 - 0.01), None);
        let halfway = mix(FILLS.0, FILLS.1, 0.4);
        let (early, late) = (
            front(halfway).expect("a pile"),
            front(FILLS.1).expect("a pile"),
        );
        assert!(late < early, "it rises");
        assert!(late < 30.0, "near the top at {late}");
    }

    #[test]
    fn every_floater_waits_where_it_appeared_then_lands_on_its_place() {
        let view = View::of(1920.0, 1080.0);
        for floater in floaters() {
            assert!(floater.appears <= crate::opening::timing::DUSK.0);
            assert_eq!(
                floater.at(floater.flown(floater.launches - 0.1), &view),
                floater.home(&view)
            );
            let rest = &rests()[floater.place];
            let place = on_stage(rest.x, rest.y);
            let down = floater.at(floater.flown(floater.lands), &view);
            assert!((down.0 - place.0).hypot(down.1 - place.1) < 0.01);
            assert_eq!(floater.size(floater.flown(floater.lands)), 1.0);
        }
    }

    #[test]
    fn no_big_grain_floats_in_the_middle_and_the_first_are_middling() {
        for (i, floater) in floaters().iter().enumerate() {
            let out = (floater.x / FLOAT.0).hypot(floater.y / FLOAT.1);
            let size = floater.size(0.0);
            if out < 0.5 {
                assert!(size < 1.3 && !floater.blurred(0.0), "{size} at {out}");
            }
            if i < FIRST {
                assert!((0.7..1.1).contains(&size), "first grain {i} is {size}");
            }
        }
    }

    #[test]
    fn floaters_use_the_whole_screen_not_just_its_middle() {
        let view = View::of(2560.0, 1440.0);
        let (reach_x, reach_y) = view.reach();
        for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let near_corner = floaters()
                .iter()
                .map(|floater| floater.home(&view))
                .filter(|(x, y)| x * sx > reach_x * 0.6 && y * sy > reach_y * 0.55)
                .count();
            assert!(near_corner >= 5, "only {near_corner} near ({sx}, {sy})");
        }
    }

    #[test]
    fn floaters_land_all_over_the_mark_not_in_one_corner() {
        let places: Vec<usize> = floaters().iter().map(|floater| floater.place).collect();
        assert!(places.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(places[places.len() - 1] > rests().len() * 9 / 10);
    }
}
