//! The soft lights: a lit grain's glow and the halo, and the night's paler middle. GPUI paints
//! a picture whole, so each is drawn at every strength it is shown at.

use std::sync::{Arc, OnceLock};

use gpui::{Bounds, RenderImage, Window, point, px, size};

use super::timing::mix;
use crate::rice;

/// Steps of a light's strength.
const LEVELS: usize = 24;
const WARM: [u8; 3] = [255, 217, 160];
/// The night's middle, a little paler than its edges.
const PALE: [u8; 3] = [37, 37, 42];
/// A glow seen through air: a bright middle fading out softly, by distance from it.
const FALLOFF: [(f32, f32); 5] = [
    (0.0, 1.0),
    (0.22, 0.62),
    (0.5, 0.2),
    (0.78, 0.05),
    (1.0, 0.0),
];

/// A round light, drawn at each strength.
pub(super) struct Light(Vec<Arc<RenderImage>>);

impl Light {
    fn new(colour: [u8; 3]) -> Self {
        const SIDE: u32 = 96;
        let middle = SIDE as f32 / 2.0;
        let strengths = (1..=LEVELS).map(|level| {
            let strength = level as f32 / LEVELS as f32;
            rice::picture(&image::RgbaImage::from_fn(SIDE, SIDE, |x, y| {
                let d = (x as f32 + 0.5 - middle).hypot(y as f32 + 0.5 - middle) / middle;
                let [r, g, b] = colour;
                image::Rgba([r, g, b, (glow(d) * strength * 255.0).round() as u8])
            }))
        });
        Self(strengths.collect())
    }

    /// Paints it centred at `at`, `radius` points out, `strength` from 0 to 1.
    pub fn paint(&self, (x, y): (f32, f32), radius: f32, strength: f32, window: &mut Window) {
        let level = (strength.min(1.0) * LEVELS as f32).round() as usize;
        if level == 0 || radius <= 0.0 {
            return;
        }
        let bounds = Bounds::centered_at(
            point(px(x), px(y)),
            size(px(2.0 * radius), px(2.0 * radius)),
        );
        rice::paint_picture(&self.0[level - 1], bounds, window);
    }
}

fn glow(d: f32) -> f32 {
    FALLOFF
        .windows(2)
        .find(|pair| d >= pair[0].0 && d <= pair[1].0)
        .map_or(0.0, |pair| {
            mix(
                pair[0].1,
                pair[1].1,
                (d - pair[0].0) / (pair[1].0 - pair[0].0),
            )
        })
}

pub(super) struct Lights {
    pub warm: Light,
    pub pale: Light,
}

impl Lights {
    pub fn pictures(&self) -> impl Iterator<Item = &Arc<RenderImage>> {
        self.warm.0.iter().chain(&self.pale.0)
    }
}

/// Drawn at first use: ask for them off the thread that draws.
pub(super) fn lights() -> &'static Lights {
    static ALL: OnceLock<Lights> = OnceLock::new();
    ALL.get_or_init(|| Lights {
        warm: Light::new(WARM),
        pale: Light::new(PALE),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_light_is_brightest_in_its_middle_and_gone_at_its_edge() {
        assert_eq!(glow(0.0), 1.0);
        assert!(glow(0.3) < glow(0.1));
        assert_eq!(glow(1.0), 0.0);
        assert_eq!(glow(1.4), 0.0);
    }

    #[test]
    fn a_light_has_a_picture_for_every_strength() {
        assert_eq!(Light::new(WARM).0.len(), LEVELS);
    }
}
