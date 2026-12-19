//! When each thing happens, in seconds from the first frame, and the curves between. `sound`
//! keeps time with them.

use std::f32::consts::PI;

use crate::motion::{Curve, EASE_OUT};

/// Every moment below is stretched by this: any quicker and the grains come too fast to follow.
const SLOW: f32 = 1.0 / 0.75;
/// The first grains appear alone, at these seconds; the rest faster and faster until night.
const ALONE: [f32; 5] = [0.5 * SLOW, 1.4 * SLOW, 2.1 * SLOW, 2.6 * SLOW, 3.0 * SLOW];
/// Night falls over the desktop: it blurs and dims.
pub(crate) const DUSK: (f32, f32) = (7.0 * SLOW, 8.9 * SLOW);
/// Musubi's window opens once night covers the desktop and before any grain flies or lights:
/// its first frame takes a fifth of a second (measured on an M3 Pro), which would show as a
/// hitch while anything moved, and night hides the window itself until it closes into it.
pub(super) const OPENS_WINDOW: f32 = DUSK.1 + 0.05;
/// The grains light up after the window has opened, each at its moment within this.
pub(crate) const LIGHTS: (f32, f32) = (OPENS_WINDOW + 0.3, OPENS_WINDOW + 0.3 + 0.9 * SLOW);
/// The first grain lands in the mark, and the last.
pub(crate) const FILLS: (f32, f32) = (LIGHTS.0 + 0.1 + SLOW, LIGHTS.0 + 0.1 + 3.7 * SLOW);
/// How long a grain takes to fly from where it floated to its place.
pub(super) const FLIGHT: f32 = SLOW;
/// The mark is whole, its grains gone into it.
pub(crate) const WHOLE: f32 = FILLS.1 + 0.25 * SLOW;
pub(crate) const WAKES: f32 = WHOLE + 0.5 * SLOW;
pub(crate) const WINKS: f32 = WAKES + 0.75;
pub(super) const WORD: f32 = WAKES + 0.4 * SLOW;
/// The night closes into Musubi's window, the mark gliding to its place in it.
pub(crate) const CLOSES: (f32, f32) = (WAKES + 1.7 * SLOW, WAKES + 3.2 * SLOW);
pub(super) const GLIDES: f32 = CLOSES.0 + 0.1 * SLOW;
/// What is left over the window clears, showing the window itself.
pub(super) const CLEARS: (f32, f32) = (CLOSES.1 - 0.45, CLOSES.1 + 0.55);
pub(crate) const ENDS: f32 = CLEARS.1 + 0.05;
pub(super) const GLIDE: Curve = Curve::new(0.45, 0.0, 0.2, 1.0);
/// A grain pops into sight, a little past its size and back.
pub(super) const POP: Curve = Curve::new(0.34, 1.56, 0.64, 1.0);

pub(super) use crate::motion::{mix, smooth, span};

/// Into a state over `into`, held, and back over `back`, as the window's faces time it.
pub(super) fn expression(t: f32, at: f32, into: f32, hold: f32, back: f32) -> f32 {
    let x = t - at;
    if x < 0.0 || x >= into + hold + back {
        0.0
    } else if x < into {
        EASE_OUT.at(x / into)
    } else if x < into + hold {
        1.0
    } else {
        1.0 - EASE_OUT.at((x - into - hold) / back)
    }
}

/// The little squash of waking, about the mark's foot.
pub(super) fn squash(t: f32, at: f32) -> f32 {
    let ms = (t - at) * 1000.0;
    if !(0.0..380.0).contains(&ms) {
        1.0
    } else if ms < 120.0 {
        1.0 - 0.04 * (PI * ms / 120.0).sin()
    } else {
        1.0 + 0.03 * (PI * (ms - 120.0) / 260.0).sin()
    }
}

/// When the `index`th of `count` grains appears: the first few alone, then faster and faster
/// until night falls.
pub(crate) fn appears(index: usize, count: usize) -> f32 {
    if let Some(alone) = ALONE.get(index) {
        return *alone;
    }
    let after = ALONE[ALONE.len() - 1] + 0.45 * SLOW;
    let share = (index - ALONE.len() + 1) as f32 / (count - ALONE.len()).max(1) as f32;
    mix(after, DUSK.0, share.powf(0.7))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_moments_come_in_order() {
        let moments = [
            ALONE[0],
            DUSK.0,
            DUSK.1,
            OPENS_WINDOW,
            FILLS.0,
            FILLS.1,
            WHOLE,
            WAKES,
            // The word comes just before the wink.
            WORD,
            WINKS,
            CLOSES.0,
            GLIDES,
            CLEARS.0,
            CLOSES.1,
            ENDS,
        ];
        assert!(
            moments.windows(2).all(|pair| pair[0] <= pair[1]),
            "{moments:?}"
        );
    }

    #[test]
    fn the_first_grains_come_alone_then_faster_and_faster() {
        let times: Vec<f32> = (0..199).map(|i| appears(i, 199)).collect();
        assert!(times.windows(2).all(|pair| pair[0] <= pair[1]));
        assert_eq!(times[0], ALONE[0]);
        let gap = |i: usize| times[i + 1] - times[i];
        assert!(gap(10) > gap(100) && gap(100) > gap(190), "they quicken");
        assert!(times[198] <= DUSK.0, "all out before night");
    }

    #[test]
    fn an_expression_comes_holds_and_goes() {
        assert_eq!(expression(WINKS - 0.01, WINKS, 0.18, 0.9, 0.2), 0.0);
        assert_eq!(expression(WINKS + 0.5, WINKS, 0.18, 0.9, 0.2), 1.0);
        assert_eq!(expression(WINKS + 1.3, WINKS, 0.18, 0.9, 0.2), 0.0);
    }
}
