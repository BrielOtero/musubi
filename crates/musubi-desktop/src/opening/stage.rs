//! Where things are: a stage of 1000 by 625 units in the middle of the screen, a wider or
//! taller screen showing more around it, and the mark on it.

use gpui::{Bounds, Pixels, point, px, size};

use crate::icon;

const STAGE: (f32, f32) = (1000.0, 625.0);
/// Stage units per mark unit (`icon::BOX` across).
pub(super) const MARK: f32 = 240.0 / icon::BOX as f32;
/// Where the mark's middle sits on the stage, in stage units down.
pub(super) const MARK_Y: f32 = -40.0;
pub(super) const WORD_Y: f32 = 128.0;
/// Where the mark stands, in mark units down.
const FOOT: f32 = icon::BOX_START as f32 + 0.9 * icon::BOX as f32;

/// How the stage sits on a screen this size, in points.
#[derive(Clone, Copy, Debug)]
pub(super) struct View {
    width: f32,
    height: f32,
    /// Points per stage unit.
    pub unit: f32,
}

impl View {
    pub fn of(width: f32, height: f32) -> Self {
        Self {
            width,
            height,
            unit: (width / STAGE.0).min(height / STAGE.1),
        }
    }

    pub fn at(&self, (x, y): (f32, f32)) -> (f32, f32) {
        (
            self.width / 2.0 + x * self.unit,
            self.height / 2.0 + y * self.unit,
        )
    }

    /// Half the screen across and down, in stage units.
    pub fn reach(&self) -> (f32, f32) {
        (self.width / 2.0 / self.unit, self.height / 2.0 / self.unit)
    }

    /// The mark's box (`icon::BOX` square), stretched `across` and `down` about its foot.
    pub fn mark(&self, across: f32, down: f32) -> Bounds<Pixels> {
        let side = self.mark_points();
        let start = icon::BOX_START as f32;
        let (left, top) = self.at(on_stage(start, start));
        let (foot_x, foot_y) = self.at(on_stage(icon::MIDDLE as f32, FOOT));
        let left = foot_x + (left - foot_x) * across;
        let top = foot_y + (top - foot_y) * down;
        Bounds::new(
            point(px(left), px(top)),
            size(px(side * across), px(side * down)),
        )
    }

    /// The mark's box across, in points.
    pub fn mark_points(&self) -> f32 {
        icon::BOX as f32 * MARK * self.unit
    }
}

/// A point in mark units, on the stage.
pub(super) fn on_stage(x: f32, y: f32) -> (f32, f32) {
    let middle = icon::MIDDLE as f32;
    ((x - middle) * MARK, MARK_Y + (y - 58.0) * MARK)
}

/// The mark's box in pixels on a screen this size, drawn sharp on a Retina one.
pub(super) fn mark_pixels(width: f32, height: f32) -> u32 {
    ((View::of(width, height).mark_points() * 2.0).round() as u32).clamp(64, 1400)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_keeps_its_foot_where_it_is_while_it_stretches() {
        let view = View::of(1440.0, 900.0);
        let (still, tall) = (view.mark(1.0, 1.0), view.mark(0.5, 2.0));
        let foot = |bounds: Bounds<Pixels>| {
            let share = (FOOT - icon::BOX_START as f32) / icon::BOX as f32;
            (
                bounds.center().x.as_f32(),
                bounds.origin.y.as_f32() + bounds.size.height.as_f32() * share,
            )
        };
        let (a, b) = (foot(still), foot(tall));
        assert!((a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01);
    }

    #[test]
    fn a_wider_screen_shows_more_around_the_same_stage() {
        let (narrow, wide) = (View::of(1000.0, 625.0), View::of(2000.0, 625.0));
        assert_eq!(narrow.unit, wide.unit);
        assert_eq!(wide.at((0.0, 0.0)).0, narrow.at((0.0, 0.0)).0 + 500.0);
    }
}
