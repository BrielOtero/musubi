//! Rice for the opening and the first steps: grains drawn once and reused by the thousand, the
//! onigiri with its own grains showing, and the word they gather into.

use std::{
    f32::consts::{PI, TAU},
    sync::{Arc, OnceLock},
};

use gpui::{Bounds, Corners, Pixels, RenderImage, Window, point, px, size};
use image::{Frame, RgbaImage};

use crate::icon;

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
            ball: picture(&ball(&packed)),
            packed,
        }
    })
}

impl Rice {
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

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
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

/// Paints `colour` over what is there, both with their own transparency.
fn over(under: &mut image::Rgba<u8>, colour: Colour, alpha: f32) {
    let below = f32::from(under.0[3]) / 255.0;
    let whole = alpha + below * (1.0 - alpha);
    if whole <= 0.0 {
        return;
    }
    let was: Colour = std::array::from_fn(|i| f32::from(under.0[i]));
    let mixed =
        std::array::from_fn(|i| (colour[i] * alpha + was[i] * below * (1.0 - alpha)) / whole);
    *under = pixel(mixed, whole);
}

fn ball(packed: &[Packed]) -> RgbaImage {
    let scale = BALL_SIDE as f32 / icon::BOX as f32;
    let start = icon::BOX_START as f32;
    let mut image = RgbaImage::from_fn(BALL_SIDE, BALL_SIDE, |x, y| {
        let (ux, uy) = (
            (x as f32 + 0.5) / scale + start,
            (y as f32 + 0.5) / scale + start,
        );
        let inside = -icon::rice(f64::from(ux), f64::from(uy)) as f32 - 1.0;
        let down = ((uy - 16.0) / 84.0).clamp(0.0, 1.0);
        let colour = if down < 0.6 {
            blend([255.0, 253.0, 248.0], [241.0, 232.0, 217.0], down / 0.6)
        } else {
            blend(
                [241.0, 232.0, 217.0],
                [211.0, 195.0, 170.0],
                (down - 0.6) / 0.4,
            )
        };
        pixel(colour, (inside * scale + 0.5).clamp(0.0, 1.0))
    });
    let half = 3.04 * scale;
    for grain in packed {
        let (sin, cos) = grain.turn.sin_cos();
        let (cx, cy) = ((grain.x - start) * scale, (grain.y - start) * scale);
        let strength = if grain.out > -8.0 { 0.95 } else { 0.5 };
        let reach = |centre: f32| {
            let low = (centre - half - 1.0).max(0.0) as u32;
            low..((centre + half + 2.0).max(0.0) as u32).min(BALL_SIDE)
        };
        for y in reach(cy) {
            for x in reach(cx) {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                let (u, v) = (dx * cos + dy * sin, dy * cos - dx * sin);
                let (colour, cover) = lit(u, v, half, SHADES[grain.shade]);
                if cover > 0.0 {
                    over(image.get_pixel_mut(x, y), colour, cover * strength);
                }
            }
        }
    }
    // One light over the whole: bright at its upper left, warm and dark at its foot.
    for (x, y, under) in image.enumerate_pixels_mut() {
        let (ux, uy) = (x as f32 / scale + start, y as f32 / scale + start);
        let t = (ux - 54.0).hypot(uy - 50.0) / 60.0;
        let was: Colour = std::array::from_fn(|i| f32::from(under.0[i]));
        let colour = if t < 0.5 {
            blend(was, WHITE, mix(0.6, 0.0, t * 2.0))
        } else {
            let dark = [160.0, 130.0, 96.0];
            blend(was, dark, mix(0.0, 0.24, (t * 2.0 - 1.0).min(1.0)))
        };
        *under = pixel(colour, f32::from(under.0[3]) / 255.0);
    }
    image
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

/// "musubi" in strokes: each letter's lines, in units of a hundredth of its height, from the
/// left end of the word.
fn strokes() -> (Vec<[(f32, f32); 2]>, f32) {
    let mut lines = Vec::new();
    let mut add = |at: f32, points: &[(f32, f32)]| {
        for pair in points.windows(2) {
            lines.push([(at + pair[0].0, pair[0].1), (at + pair[1].0, pair[1].1)]);
        }
    };
    let arc = |(x, y): (f32, f32), r: f32, from: f32, to: f32| -> Vec<(f32, f32)> {
        (0..=16)
            .map(|i| {
                let a = mix(from, to, i as f32 / 16.0) * PI;
                (x + r * a.cos(), y + r * a.sin())
            })
            .collect()
    };
    let mut at = 0.0;
    // m: three stems and two arches.
    add(at, &[(0.0, 0.0), (0.0, 100.0)]);
    for x in [0.0, 56.0] {
        add(at + x, &arc((28.0, 28.0), 28.0, 1.0, 2.0));
        add(at + x, &[(56.0, 28.0), (56.0, 100.0)]);
    }
    at += 112.0 + 56.0;
    let bowl = arc((32.0, 68.0), 32.0, 1.0, 0.0);
    add(at, &[(0.0, 0.0), (0.0, 68.0)]);
    add(at, &bowl);
    add(at, &[(64.0, 0.0), (64.0, 100.0)]);
    at += 64.0 + 54.0;
    add(
        at,
        &[
            (54.0, 15.0),
            (41.0, 2.0),
            (20.0, 1.0),
            (4.0, 12.0),
            (5.0, 32.0),
            (20.0, 44.0),
            (37.0, 52.0),
            (53.0, 64.0),
            (54.0, 85.0),
            (39.0, 98.0),
            (17.0, 99.0),
            (0.0, 85.0),
        ],
    );
    at += 54.0 + 54.0;
    add(at, &[(0.0, 0.0), (0.0, 68.0)]);
    add(at, &bowl);
    add(at, &[(64.0, 0.0), (64.0, 100.0)]);
    at += 64.0 + 54.0;
    add(at, &[(0.0, -56.0), (0.0, 100.0)]);
    add(at, &arc((34.0, 66.0), 34.0, 0.0, 2.0));
    at += 68.0 + 54.0;
    add(at, &[(0.0, 0.0), (0.0, 100.0)]);
    add(at, &[(-1.5, -40.0), (1.5, -40.0)]);
    (lines, at)
}

/// Half the letters' thickness, in the same units.
const STROKE: f32 = 17.0;

/// `count` points spread over the word, its width 1 and its middle at (0, 0).
pub fn word(count: usize) -> Vec<(f32, f32)> {
    let (lines, width) = strokes();
    let width = width + 2.0 * STROKE;
    let mut dice = Dice::new(23);
    let mut points = Vec::with_capacity(count);
    while points.len() < count {
        let (x, y) = (
            dice.roll() * width - STROKE,
            dice.roll() * (156.0 + 2.0 * STROKE) - 56.0 - STROKE,
        );
        let near = lines.iter().any(|[a, b]| {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let t = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            (x - a.0 - dx * t).hypot(y - a.1 - dy * t) < STROKE - 2.0
        });
        if near {
            points.push(((x + STROKE) / width - 0.5, (y - 22.0) / width));
        }
    }
    points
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

    #[test]
    fn the_word_is_spread_about_its_middle_and_reaches_both_ends() {
        let points = word(4000);
        let ends = points
            .iter()
            .fold((0.0_f32, 0.0_f32), |(low, high), (x, _)| {
                (low.min(*x), high.max(*x))
            });
        assert!(ends.0 < -0.48 && ends.1 > 0.48, "{ends:?}");
        assert!(points.iter().all(|(_, y)| y.abs() < 0.2));
    }
}
