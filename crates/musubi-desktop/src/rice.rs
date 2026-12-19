//! Rice for the opening and the first steps: grains drawn once and reused by the thousand, and
//! the onigiri, drawn as the mark is.

use std::{
    f32::consts::{PI, TAU},
    sync::{Arc, OnceLock},
};

use gpui::{Bounds, Corners, Pixels, RenderImage, Window, point, px, size};
use image::{Frame, RgbaImage};

use crate::{icon, motion::mix};

/// Turns each grain is drawn at: half a circle of them, since a grain looks the same end for end.
const TURNS: usize = 16;
/// A drawn grain's half length, and the side of the picture it is in, in pixels.
const HALF: f32 = 20.0;
const SIDE: u32 = 44;
const SOFT_SIDE: u32 = 72;
/// The picture of the whole onigiri.
const BALL_SIDE: u32 = 640;
const BALL_GRAINS: usize = 1500;

type Colour = [f32; 3];

const SHADES: [Colour; 3] = [
    [251.0, 247.0, 238.0],
    [241.0, 233.0, 218.0],
    [232.0, 222.0, 204.0],
];
/// Over a light window the rice itself would vanish.
const TOASTED: [Colour; 3] = [
    [239.0, 227.0, 204.0],
    [226.0, 210.0, 180.0],
    [210.0, 191.0, 156.0],
];
const EDGE: Colour = [206.0, 193.0, 170.0];
const WHITE: Colour = [255.0, 255.0, 255.0];

/// Numbers that look random and are the same on every computer, so what one window draws
/// another can carry on.
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    /// From 0 up to 1 (xorshift).
    pub fn roll(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// How a grain is coloured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Toasted,
    /// Out of focus, close to the eye.
    Soft,
}

/// One grain of the onigiri, in the mark's units (`icon::BOX`).
#[derive(Clone, Copy, Debug)]
pub struct Packed {
    pub x: f32,
    pub y: f32,
    pub turn: f32,
    pub shade: usize,
    /// How far out it sits: positive at the edge, negative inside.
    out: f32,
}

pub struct Rice {
    plain: Vec<Arc<RenderImage>>,
    toasted: Vec<Arc<RenderImage>>,
    soft: Vec<Arc<RenderImage>>,
    /// The onigiri without a face.
    pub ball: Arc<RenderImage>,
    /// Its grains, the outermost first.
    pub packed: Vec<Packed>,
}

/// Drawn at first use, in some tens of milliseconds: ask for it off the thread that draws.
pub fn rice() -> &'static Rice {
    static RICE: OnceLock<Rice> = OnceLock::new();
    RICE.get_or_init(|| {
        let drawn = |shades: &[Colour; 3]| {
            let turns = shades.iter().flat_map(|shade| {
                (0..TURNS).map(|turn| picture(&sprite(SIDE, *shade, angle_of(turn), false)))
            });
            turns.collect()
        };
        let packed = pack();
        Rice {
            plain: drawn(&SHADES),
            toasted: drawn(&TOASTED),
            soft: (0..TURNS)
                .map(|turn| picture(&sprite(SOFT_SIDE, SHADES[0], angle_of(turn), true)))
                .collect(),
            ball: picture(&smooth_ball()),
            packed,
        }
    })
}

impl Rice {
    pub fn pictures(&self) -> impl Iterator<Item = &Arc<RenderImage>> {
        let grains = self.plain.iter().chain(&self.toasted).chain(&self.soft);
        grains.chain(std::iter::once(&self.ball))
    }

    /// Paints a grain centred at (`x`, `y`), `half` points from its middle to either end.
    pub fn paint(
        &self,
        (x, y): (f32, f32),
        turn: f32,
        half: f32,
        tone: Tone,
        shade: usize,
        window: &mut Window,
    ) {
        let turn = ((turn.rem_euclid(PI) / PI * TURNS as f32) as usize).min(TURNS - 1);
        let (picture, side) = match tone {
            Tone::Plain => (&self.plain[shade * TURNS + turn], SIDE),
            Tone::Toasted => (&self.toasted[shade * TURNS + turn], SIDE),
            Tone::Soft => (&self.soft[turn], SOFT_SIDE),
        };
        let side = side as f32 * half / HALF;
        let bounds = Bounds::centered_at(point(px(x), px(y)), size(px(side), px(side)));
        paint_picture(picture, bounds, window);
    }
}

pub fn paint_picture(picture: &Arc<RenderImage>, bounds: Bounds<Pixels>, window: &mut Window) {
    // Fails only where the picture cannot reach the screen: the frame goes without it.
    let _ = window.paint_image(
        bounds,
        bounds,
        Corners::default(),
        picture.clone(),
        0,
        false,
    );
}

fn angle_of(turn: usize) -> f32 {
    turn as f32 / TURNS as f32 * PI
}

/// For GPUI, which takes blue, green, red.
pub fn picture(image: &RgbaImage) -> Arc<RenderImage> {
    let mut image = image.clone();
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![Frame::new(image)]))
}

fn blend(a: Colour, b: Colour, t: f32) -> Colour {
    std::array::from_fn(|i| mix(a[i], b[i], t))
}

fn pixel(colour: Colour, alpha: f32) -> image::Rgba<u8> {
    let byte = |value: f32| value.round().clamp(0.0, 255.0) as u8;
    let [r, g, b] = colour.map(byte);
    image::Rgba([r, g, b, byte(alpha * 255.0)])
}

/// A grain's colour and how much of it covers (`u`, `v`), measured from its middle with `v`
/// along it: lit from its upper left, darker to its rim.
fn lit(u: f32, v: f32, half: f32, shade: Colour) -> (Colour, f32) {
    let across = half * 17.0 / 31.0;
    let d = (u / across).hypot(v / half);
    let cover = ((1.0 - d) * across + 0.5).clamp(0.0, 1.0);
    let from_light = (u + 0.26 * half).hypot(v + 0.45 * half) / (1.16 * half);
    let colour = if from_light < 0.55 {
        blend(WHITE, shade, from_light / 0.55)
    } else {
        blend(shade, EDGE, ((from_light - 0.55) / 0.45).min(1.0))
    };
    (colour, cover)
}

fn sprite(side: u32, shade: Colour, turn: f32, soft: bool) -> RgbaImage {
    let (sin, cos) = turn.sin_cos();
    let middle = side as f32 / 2.0;
    RgbaImage::from_fn(side, side, |x, y| {
        let (dx, dy) = (x as f32 + 0.5 - middle, y as f32 + 0.5 - middle);
        let (u, v) = (dx * cos + dy * sin, dy * cos - dx * sin);
        if soft {
            let d = (u / (HALF * 0.62)).hypot(v / HALF);
            return pixel(
                shade,
                (-d * d * 1.5).exp() * (1.0 - d / 1.8).clamp(0.0, 1.0),
            );
        }
        let (colour, cover) = lit(u, v, HALF, shade);
        pixel(colour, cover)
    })
}

fn pack() -> Vec<Packed> {
    let mut dice = Dice::new(7);
    let mut packed = Vec::with_capacity(BALL_GRAINS);
    while packed.len() < BALL_GRAINS {
        let (x, y) = (15.0 + dice.roll() * 90.0, 15.0 + dice.roll() * 90.0);
        let out = icon::rice(f64::from(x), f64::from(y)) as f32;
        if out > -1.6 {
            continue;
        }
        let pick = dice.roll();
        let shade = match y {
            y if y > 84.0 => 2,
            y if y > 62.0 => 1 + usize::from(pick >= 0.5),
            _ => usize::from(pick >= 0.75),
        };
        packed.push(Packed {
            x,
            y,
            turn: dice.roll() * TAU,
            shade,
            out,
        });
    }
    packed.sort_by(|a, b| b.out.total_cmp(&a.out));
    packed
}

/// The onigiri as the mark draws it, without a face: the first steps draw the face over it.
fn smooth_ball() -> RgbaImage {
    RgbaImage::from_raw(BALL_SIDE, BALL_SIDE, icon::bare_mark(BALL_SIDE))
        .unwrap_or_else(|| RgbaImage::new(BALL_SIDE, BALL_SIDE))
}

/// Where the opening and the first steps are laid out, whatever size the window is: a stage
/// `STAGE` units across and down, its left and top, and points to a unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stage {
    pub left: f32,
    pub top: f32,
    pub unit: f32,
}

pub const STAGE: (f32, f32) = (1000.0, 633.0);

impl Stage {
    /// In the middle of a window `width` by `height` points.
    pub fn within(width: f32, height: f32) -> Self {
        let unit = (width / STAGE.0).min(height / STAGE.1).min(1.3);
        Self {
            left: (width - STAGE.0 * unit) / 2.0,
            top: (height - STAGE.1 * unit) / 2.0,
            unit,
        }
    }

    pub fn at(&self, x: f32, y: f32) -> (f32, f32) {
        (self.left + x * self.unit, self.top + y * self.unit)
    }
}

/// A grain of the heap the opening leaves and the first step begins with, on the stage.
#[derive(Clone, Copy, Debug)]
pub struct Loose {
    pub x: f32,
    pub y: f32,
    pub turn: f32,
    pub half: f32,
    pub shade: usize,
}

pub const HEAP: usize = 1100;

/// The same heap every time: the opening ends on it in one window, the first step draws it in
/// another.
pub fn heap() -> &'static [Loose] {
    static HEAPED: OnceLock<Vec<Loose>> = OnceLock::new();
    HEAPED.get_or_init(|| {
        let mut dice = Dice::new(91);
        (0..HEAP)
            .map(|i| {
                let across = dice.roll() * 2.0 - 1.0;
                let tall = 92.0 * (1.0 - across.abs()).powf(1.25);
                Loose {
                    x: 700.0
                        + across.signum() * across.abs().powf(1.15) * 205.0
                        + (dice.roll() - 0.5) * 14.0,
                    y: 549.0 + across.abs() * 9.0 - tall * dice.roll().powf(1.3),
                    turn: dice.roll() * PI,
                    half: 5.4 + dice.roll() * 2.2,
                    shade: i % 3,
                }
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_dice_roll_the_same_everywhere() {
        let mut dice = Dice::new(7);
        let rolls: Vec<f32> = (0..1000).map(|_| dice.roll()).collect();
        assert!(rolls.iter().all(|roll| (0.0..1.0).contains(roll)));
        let mean = rolls.iter().sum::<f32>() / 1000.0;
        assert!((mean - 0.5).abs() < 0.05, "{mean}");
        let mut again = Dice::new(7);
        assert!(rolls.iter().all(|roll| *roll == again.roll()));
    }

    #[test]
    fn a_grain_is_solid_in_its_middle_and_clear_at_its_corners() {
        for turn in [0.0, 1.0, 2.5] {
            let grain = sprite(SIDE, SHADES[0], turn, false);
            assert_eq!(grain.get_pixel(SIDE / 2, SIDE / 2).0[3], 255);
            assert_eq!(grain.get_pixel(0, 0).0[3], 0);
        }
    }

    #[test]
    fn the_onigiri_is_packed_from_its_edge_in() {
        let packed = pack();
        assert_eq!(packed.len(), BALL_GRAINS);
        assert!(packed.windows(2).all(|pair| pair[0].out >= pair[1].out));
        assert!(packed.iter().all(|grain| grain.out <= -1.6), "none outside");
    }
}
