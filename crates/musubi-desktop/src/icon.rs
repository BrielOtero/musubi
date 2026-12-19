//! Musubi's mark: an onigiri, a rice ball with a small face. Drawn in code from signed
//! distances, so the menu bar, the app icon and the window share one drawing at any size
//! (DESIGN.md, Components, The mark).

/// Mark units: the drawing is laid out on a 120 by 120 square.
const UNITS: f64 = 120.0;
/// The box around the rice that a mark's size is measured by, in mark units.
pub(crate) const BOX: f64 = 92.0;
pub(crate) const BOX_START: f64 = (UNITS - BOX) / 2.0;
pub(crate) const MIDDLE: f64 = UNITS / 2.0;
pub(crate) const INK: u32 = 0x2b2522;
/// The rice: a triangle with corners rounded by `RICE_ROUND`, spanning about 17 to 103
/// across and 16 to 100 down.
const RICE: [(f64, f64); 3] = [(60.0, 30.0), (31.0, 86.0), (89.0, 86.0)];
const RICE_ROUND: f64 = 14.0;
/// Eye radius in mark units by the points the box shows across: a smaller mark gets bigger
/// eyes, or the face is lost (DESIGN.md, The mark).
const EYE_BY_SIZE: [(f64, f64); 6] = [
    (18.0, 8.0),
    (20.0, 7.0),
    (26.0, 6.0),
    (34.0, 5.0),
    (48.0, 4.0),
    (96.0, 3.5),
];
/// The eye radius the base smile (6 by 1.5, stroke 1.7) is drawn for; larger eyes grow the
/// smile and raise the eyes by how far they pass it (DESIGN.md, The mark).
const FIRST_EYE: f64 = 2.3;
/// Below this many points across the smile is a smudge, so the face is the eyes alone.
const SMILE_FROM: f64 = 19.0;
/// The base smile: two quadratic curves, each through three of these points, sharing the
/// middle one. Offsets from the middle of the smile's ends, before `Measures::scale`.
const SMILE: [(f64, f64); 5] = [(-3.0, 0.0), (-1.5, 1.5), (0.0, 1.5), (1.5, 1.5), (3.0, 0.0)];
const SMILE_SAMPLES: usize = 12;
const RIM: [f64; 3] = [60.0, 45.0, 40.0];

fn length(x: f64, y: f64) -> f64 {
    x.hypot(y)
}

fn channels(colour: u32) -> [f64; 3] {
    [16, 8, 0].map(|shift| f64::from((colour >> shift) & 0xff))
}

fn byte(value: f64) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

fn segment_distance((px, py): (f64, f64), (x0, y0): (f64, f64), (x1, y1): (f64, f64)) -> f64 {
    let (ex, ey) = (x1 - x0, y1 - y0);
    let (vx, vy) = (px - x0, py - y0);
    let t = ((vx * ex + vy * ey) / (ex * ex + ey * ey)).clamp(0.0, 1.0);
    length(vx - ex * t, vy - ey * t)
}

/// Signed distance to a triangle, negative inside.
fn triangle(px: f64, py: f64, [a, b, c]: [(f64, f64); 3]) -> f64 {
    let edges = [(a, b), (b, c), (c, a)];
    let winding = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    let mut nearest = f64::MAX;
    let mut inside = true;
    for (from, to) in edges {
        nearest = nearest.min(segment_distance((px, py), from, to));
        let (ex, ey) = (to.0 - from.0, to.1 - from.1);
        if (ex * (py - from.1) - ey * (px - from.0)) * winding.signum() < 0.0 {
            inside = false;
        }
    }
    if inside { -nearest } else { nearest }
}

/// Signed distance to the rice, negative inside, in mark units.
pub(crate) fn rice(px: f64, py: f64) -> f64 {
    triangle(px, py, RICE) - RICE_ROUND
}

fn eye_radius(points: f64) -> f64 {
    let mut below = EYE_BY_SIZE[0];
    for above in EYE_BY_SIZE {
        if points <= above.0 {
            let span = above.0 - below.0;
            let t = if span > 0.0 {
                (points - below.0) / span
            } else {
                0.0
            };
            return below.1 + (above.1 - below.1) * t;
        }
        below = above;
    }
    below.1
}

/// The face's measures at one size, in mark units, for the window to draw and animate the
/// face the same way (DESIGN.md, The mark).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measures {
    pub eye: f64,
    /// Each eye's distance from the middle, across.
    pub spread: f64,
    pub eyes_y: f64,
    /// The smile's size as a multiple of its 6 by 1.5 base.
    pub scale: f64,
    pub stroke: f64,
    /// Where the smile's two ends sit, down.
    pub smile_y: f64,
    pub smiles: bool,
}

pub fn measures(points: f64) -> Measures {
    let eye = eye_radius(points);
    let grown = eye - FIRST_EYE;
    let scale = 1.0 + 0.22 * grown;
    let eyes_y = 70.5 - grown / 4.0;
    Measures {
        eye,
        spread: 11.5 + eye / 2.0,
        eyes_y,
        scale,
        stroke: 1.7 * (1.0 + 0.3 * grown),
        smile_y: eyes_y + eye + 3.3 + 0.4 * (scale - 1.0),
        smiles: points >= SMILE_FROM,
    }
}

/// A mouth shaped as `SMILE` is given, in mark units at the size `m` measures.
pub(crate) fn mouth(m: &Measures, shape: [(f64, f64); 5]) -> [(f64, f64); 5] {
    shape.map(|(dx, dy)| (MIDDLE + dx * m.scale, m.smile_y + dy * m.scale))
}

/// The smile's points at the size `m` measures: the window and the raster drawing both
/// draw its two curves through them.
pub(crate) fn smile(m: &Measures) -> [(f64, f64); 5] {
    mouth(m, SMILE)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Face {
    eyes: [(f64, f64); 2],
    eye: f64,
    smile: Option<Smile>,
}

/// The smile as a line through points along its two curves, `stroke` wide.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Smile {
    line: [(f64, f64); 2 * SMILE_SAMPLES + 1],
    stroke: f64,
    /// The corners of a box around the stroke, to pass over most points at once.
    bounds: [(f64, f64); 2],
}

impl Face {
    /// The face of a mark whose box shows `points` across.
    fn sized(points: f64) -> Self {
        let m = measures(points);
        Self {
            eyes: [(MIDDLE - m.spread, m.eyes_y), (MIDDLE + m.spread, m.eyes_y)],
            eye: m.eye,
            smile: m.smiles.then(|| Smile::new(smile(&m), m.stroke)),
        }
    }
}

fn quadratic([from, control, to]: [(f64, f64); 3], t: f64) -> (f64, f64) {
    let u = 1.0 - t;
    (
        u * u * from.0 + 2.0 * u * t * control.0 + t * t * to.0,
        u * u * from.1 + 2.0 * u * t * control.1 + t * t * to.1,
    )
}

impl Smile {
    fn new([a, b, c, d, e]: [(f64, f64); 5], stroke: f64) -> Self {
        let line: [(f64, f64); 2 * SMILE_SAMPLES + 1] = std::array::from_fn(|index| {
            let (curve, step) = if index <= SMILE_SAMPLES {
                ([a, b, c], index)
            } else {
                ([c, d, e], index - SMILE_SAMPLES)
            };
            quadratic(curve, step as f64 / SMILE_SAMPLES as f64)
        });
        let half = stroke / 2.0;
        let (low, high) = line.iter().fold(
            ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN)),
            |(low, high), &(x, y)| ((low.0.min(x), low.1.min(y)), (high.0.max(x), high.1.max(y))),
        );
        Self {
            line,
            stroke,
            bounds: [(low.0 - half, low.1 - half), (high.0 + half, high.1 + half)],
        }
    }

    fn covers(&self, px: f64, py: f64) -> bool {
        let [low, high] = self.bounds;
        if px < low.0 || px > high.0 || py < low.1 || py > high.1 {
            return false;
        }
        self.line
            .iter()
            .zip(&self.line[1..])
            .any(|(from, to)| segment_distance((px, py), *from, *to) <= self.stroke / 2.0)
    }
}

/// The parts of the mark at a point, in mark units with y downward.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Outside,
    Rice,
    Ink,
}

fn part(px: f64, py: f64, face: Option<&Face>) -> Part {
    if rice(px, py) > 0.0 {
        return Part::Outside;
    }
    let inked = face.is_some_and(|face| {
        face.eyes
            .iter()
            .any(|(ex, ey)| length(px - ex, py - ey) <= face.eye)
            || face.smile.is_some_and(|smile| smile.covers(px, py))
    });
    if inked { Part::Ink } else { Part::Rice }
}

/// White at the top left shading to warm off-white, warmer at the foot (DESIGN.md, The mark).
fn rice_colour(px: f64, py: f64) -> [f64; 3] {
    let (u, v) = ((px - 14.0) / BOX, (py - 12.0) / BOX);
    let t = (length(u - 0.42, v - 0.30) / 0.85).clamp(0.0, 1.0);
    let foot = 0.2 * (1.0 - length(u - 0.52, v - 1.10) / 0.75).clamp(0.0, 1.0);
    let mut colour = [0.0; 3];
    for channel in 0..3 {
        let rice = 255.0 * (1.0 - t) + [237.0, 228.0, 216.0][channel] * t;
        colour[channel] = rice * (1.0 - foot) + [138.0, 106.0, 72.0][channel] * foot;
    }
    colour
}

/// Where a mark `mark` pixels across sits in a `width` by `height` canvas, centred: its
/// offset in pixels and its pixels per mark unit.
fn placement(width: u32, height: u32, mark: f64) -> ((f64, f64), f64) {
    let offset = (
        (f64::from(width) - mark) / 2.0,
        (f64::from(height) - mark) / 2.0,
    );
    (offset, mark / UNITS)
}

#[derive(Clone, Copy, Debug)]
struct Cover {
    rice: f64,
    ink: f64,
}

/// The share of each pixel the rice and the ink cover; `mark` as in `placement`.
fn cover(width: u32, height: u32, mark: f64, face: Option<&Face>) -> Vec<Cover> {
    const SAMPLES: u32 = 4;
    let ((ox, oy), scale) = placement(width, height, mark);
    let mut out = Vec::with_capacity((width * height) as usize);
    for py in 0..height {
        for px in 0..width {
            let (mut rice, mut ink) = (0u32, 0u32);
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let x =
                        (f64::from(px) + (f64::from(sx) + 0.5) / f64::from(SAMPLES) - ox) / scale;
                    let y =
                        (f64::from(py) + (f64::from(sy) + 0.5) / f64::from(SAMPLES) - oy) / scale;
                    match part(x, y, face) {
                        Part::Rice => rice += 1,
                        Part::Ink => ink += 1,
                        Part::Outside => {}
                    }
                }
            }
            let total = f64::from(SAMPLES * SAMPLES);
            out.push(Cover {
                rice: f64::from(rice) / total,
                ink: f64::from(ink) / total,
            });
        }
    }
    out
}

/// One pixel of a square image: its centre in pixels, the same point in mark units, and
/// what covers it.
struct Pixel {
    centre: (f64, f64),
    at: (f64, f64),
    cover: Cover,
}

/// A `pixels`-square RGBA image of a mark `mark` pixels across, centred, each pixel
/// coloured by `colour`.
fn paint(
    pixels: u32,
    mark: f64,
    face: Option<&Face>,
    colour: impl Fn(Pixel) -> [u8; 4],
) -> Vec<u8> {
    let ((ox, oy), scale) = placement(pixels, pixels, mark);
    let row = pixels as usize;
    cover(pixels, pixels, mark, face)
        .into_iter()
        .enumerate()
        .flat_map(|(index, cover)| {
            let centre = ((index % row) as f64 + 0.5, (index / row) as f64 + 0.5);
            colour(Pixel {
                centre,
                at: ((centre.0 - ox) / scale, (centre.1 - oy) / scale),
                cover,
            })
        })
        .collect()
}

/// The menu-bar icon as RGBA: the rice in black with the eyes cut out, for macOS to tint
/// as a template image. 36 pixels, twice the menu bar's 18 points, for Retina screens.
pub fn menu_bar() -> (Vec<u8>, u32, u32) {
    const SIZE: u32 = 36;
    const MARK: f64 = 38.0;
    let face = Face::sized(BOX / UNITS * MARK / 2.0);
    let rgba = cover(SIZE, SIZE, MARK, Some(&face))
        .into_iter()
        .flat_map(|cover| [0, 0, 0, byte(cover.rice * 255.0)])
        .collect();
    (rgba, SIZE, SIZE)
}

/// The mark in colour, rimmed so the white rice holds on a light panel: 64 pixels for the
/// tray to scale down, the face sized for 22 points.
pub fn tray() -> (Vec<u8>, u32, u32) {
    const SIZE: u32 = 64;
    (mark(SIZE, true, Some(&Face::sized(22.0))), SIZE, SIZE)
}

/// The app icon as RGBA: the rice ball on a sumi tile inside the margin macOS icons leave
/// (824 of 1024). `points`, the size it shows at, sizes the face.
fn app_icon(pixels: u32, points: f64) -> Vec<u8> {
    let s = f64::from(pixels);
    let shape = s * 824.0 / 1024.0;
    let mark = shape * 0.78;
    let face = Face::sized(BOX / UNITS * mark * points / s);
    let ink = channels(INK);
    paint(pixels, mark, Some(&face), |pixel| {
        let ((x, y), (mx, my), cover) = (pixel.centre, pixel.at, pixel.cover);
        let tile = squircle(x - s / 2.0, y - s / 2.0, shape / 2.0);
        let shadow = 0.3 * (1.0 - (rice(mx, my - 3.0) / 8.0).clamp(0.0, 1.0));
        let ground = sumi(x / s, y / s).map(|c| c * (1.0 - shadow));
        let rice_colour = rice_colour(mx, my);
        let [r, g, b] = [0, 1, 2].map(|channel| {
            byte(
                ground[channel] * (1.0 - cover.rice - cover.ink)
                    + rice_colour[channel] * cover.rice
                    + ink[channel] * cover.ink,
            )
        });
        [r, g, b, byte(tile * 255.0)]
    })
}

pub fn app_icon_png(pixels: u32, points: f64) -> Result<Vec<u8>, png::EncodingError> {
    png(&app_icon(pixels, points), pixels)
}

/// The mark on a clear canvas, its box filling `pixels`. `rim` outlines the rice, which white
/// rice needs on a light page; without `face` the window paints a face that moves.
fn mark(pixels: u32, rim: bool, face: Option<&Face>) -> Vec<u8> {
    let mark = f64::from(pixels) * UNITS / BOX;
    let scale = mark / UNITS;
    let ink = channels(INK);
    paint(pixels, mark, face, |pixel| {
        let ((mx, my), cover) = (pixel.at, pixel.cover);
        let covered = cover.rice + cover.ink;
        if covered == 0.0 {
            return [0; 4];
        }
        let rice_colour = rice_colour(mx, my);
        // Over the last pixel inside the outline, the rim shades the rice towards `RIM`.
        let edge = if rim {
            0.3 * (1.0 + rice(mx, my) * scale).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let [r, g, b] = [0, 1, 2].map(|channel| {
            let rice = rice_colour[channel] * (1.0 - edge) + RIM[channel] * edge;
            byte((rice * cover.rice + ink[channel] * cover.ink) / covered)
        });
        [r, g, b, byte(covered * 255.0)]
    })
}

/// The mark without a face, as RGBA, its box filling `pixels`: the opening draws the face.
pub(crate) fn bare_mark(pixels: u32) -> Vec<u8> {
    mark(pixels, false, None)
}

pub fn mark_png(pixels: u32, rim: bool) -> Result<Vec<u8>, png::EncodingError> {
    png(&mark(pixels, rim, None), pixels)
}

fn png(rgba: &[u8], size: u32) -> Result<Vec<u8>, png::EncodingError> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, size, size);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(rgba)?;
    writer.finish()?;
    Ok(bytes)
}

/// The tile: sumi ink, a little lighter at the top left, where the light comes from.
fn sumi(x: f64, y: f64) -> [f64; 3] {
    let t = ((x + y) / 2.0).clamp(0.0, 1.0);
    let (light, dark) = ([58.0, 57.0, 55.0], [28.0, 27.0, 26.0]);
    [0, 1, 2].map(|channel| light[channel] * (1.0 - t) + dark[channel] * t)
}

/// Coverage of a superellipse of half-size `half` at the point, softened over a pixel.
/// Exponent 5 is close to the continuous corners of macOS icons.
fn squircle(x: f64, y: f64, half: f64) -> f64 {
    let r = ((x.abs() / half).powi(5) + (y.abs() / half).powi(5)).powf(0.2);
    ((1.0 - r) * half + 0.5).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_is_rice_with_a_face_and_no_band() {
        let face = Face::sized(96.0);
        let at = |x, y| part(x, y, Some(&face));
        let [(left, eyes_y), _] = face.eyes;
        assert_eq!(at(left, eyes_y), Part::Ink, "an eye");
        assert_eq!(at(MIDDLE, eyes_y), Part::Rice, "between the eyes");
        assert!(face.smile.is_some(), "a smile at 96 points");
        let (_, lowest) = smile(&measures(96.0))[2];
        assert_eq!(at(MIDDLE, lowest), Part::Ink, "the smile at its lowest");
        assert_eq!(part(MIDDLE, lowest, None), Part::Rice, "no face");
        assert_eq!(at(MIDDLE, 45.0), Part::Rice, "above the eyes");
        assert_eq!(at(MIDDLE, 95.0), Part::Rice, "where the band was");
        assert_eq!(at(MIDDLE, 8.0), Part::Outside, "above the rice");
        assert_eq!(at(20.0, 99.0), Part::Outside, "past a rounded corner");
    }

    #[test]
    fn the_raster_smile_follows_the_windows_curves() {
        let m = measures(96.0);
        let points = smile(&m);
        let raster = Smile::new(points, m.stroke);
        let [first, .., last] = raster.line;
        assert_eq!((first, last), (points[0], points[4]));
        assert_eq!(raster.line[SMILE_SAMPLES], points[2], "the curves meet");
        assert!(!raster.covers(MIDDLE, m.smile_y), "open above the middle");
    }

    #[test]
    fn a_smaller_mark_has_bigger_eyes_and_drops_the_smile_last() {
        assert_eq!(Face::sized(200.0).eye, 3.5);
        assert_eq!(Face::sized(34.0).eye, 5.0);
        assert!(
            (Face::sized(30.0).eye - 5.5).abs() < 1e-9,
            "between 26 and 34"
        );
        assert!(Face::sized(20.0).smile.is_some());
        let tiny = Face::sized(12.0);
        assert_eq!((tiny.eye, tiny.smile), (8.0, None));
        let (big, small) = (Face::sized(96.0), Face::sized(20.0));
        assert!(
            small.eyes[0].0 < big.eyes[0].0,
            "bigger eyes sit further apart"
        );
    }

    #[test]
    fn the_menu_bar_icon_is_ink_with_the_eyes_cut_out() {
        let (rgba, width, height) = menu_bar();
        assert_eq!(rgba.len(), (width * height * 4) as usize);
        assert!(rgba.chunks(4).all(|pixel| pixel[..3] == [0, 0, 0]));
        let alpha = |x: u32, y: u32| rgba[((y * width + x) * 4 + 3) as usize];
        assert_eq!(alpha(18, 10), 255, "rice near the top");
        assert_eq!(alpha(13, 20), 0, "the left eye is cut out");
        assert_eq!(alpha(18, 28), 255, "no band at the foot");
        assert_eq!(alpha(0, 0), 0, "the corner is clear");
    }

    #[test]
    fn the_tray_icon_is_the_rice_in_colour_on_a_clear_ground() {
        let (rgba, width, height) = tray();
        assert_eq!(rgba.len(), (width * height * 4) as usize);
        let at = |x: u32, y: u32| &rgba[((y * width + x) * 4) as usize..][..4];
        assert_eq!(at(0, 0)[3], 0, "the corner is clear");
        let top = at(width / 2, height / 3);
        assert_eq!(top[3], 255, "rice near the top");
        assert!(top[0] > 200, "white rice, not a black template: {top:?}");
    }

    #[test]
    fn the_window_mark_is_the_rice_alone_with_a_rim_for_light_pages() {
        let size = 64;
        let face = Face::sized(32.0);
        let plain = mark(size, false, Some(&face));
        let rimmed = mark(size, true, Some(&face));
        let at = |rgba: &[u8], x: u32, y: u32| {
            rgba[((y * size + x) * 4) as usize..((y * size + x) * 4 + 4) as usize].to_vec()
        };
        assert_eq!(at(&plain, 0, 0)[3], 0, "clear around the rice");
        assert_eq!(at(&plain, 32, 22)[3], 255, "the rice near the top");
        let edge = (0..size)
            .map(|x| (x, at(&plain, x, 40)))
            .find(|(_, pixel)| pixel[3] == 255)
            .map(|(x, _)| x)
            .expect("the rice crosses the middle");
        assert!(
            at(&rimmed, edge, 40)[0] < at(&plain, edge, 40)[0],
            "the rim darkens the outline"
        );
        assert!(!mark_png(40, true).expect("it encodes").is_empty());
        let blank = mark(size, false, None);
        let measures = measures(32.0);
        let eye = (
            ((MIDDLE - measures.spread - BOX_START) * f64::from(size) / BOX) as u32,
            ((measures.eyes_y - BOX_START) * f64::from(size) / BOX) as u32,
        );
        assert!(at(&plain, eye.0, eye.1)[0] < 100, "an eye on the face");
        assert!(at(&blank, eye.0, eye.1)[0] > 200, "rice where the eye was");
    }

    #[test]
    fn the_app_icon_is_white_rice_on_a_sumi_tile() {
        let size = 128;
        let rgba = app_icon(size, 128.0);
        let pixel = |x: u32, y: u32| {
            &rgba[((y * size + x) * 4) as usize..((y * size + x) * 4 + 4) as usize]
        };
        assert_eq!(pixel(0, 0)[3], 0, "outside the tile's corner");
        assert!(
            pixel(64, 40)[..3].iter().all(|c| *c > 240),
            "the rice, near white at the top: {:?}",
            pixel(64, 40)
        );
        assert!(
            pixel(20, 64)[..3].iter().all(|c| *c < 70),
            "the tile beside the rice is dark: {:?}",
            pixel(20, 64)
        );
        assert_eq!(pixel(64, 64)[3], 255);
        assert!(!app_icon_png(32, 16.0).expect("it encodes").is_empty());
    }
}
