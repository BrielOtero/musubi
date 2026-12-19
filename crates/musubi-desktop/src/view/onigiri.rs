//! The onigiri in the window: the rice drawn once as an image, and a face painted over it
//! that changes expression for a moment, then comes back to rest (DESIGN.md, The mark).

use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    PathBuilder, Pixels, Point, Styled as _, StyledImage as _, Window, canvas, div, img, point,
    prelude::FluentBuilder as _, px, rgb,
};

use super::{Marks, MusubiWindow, teleport::Seat};
use crate::{
    icon,
    motion::{self, Curve, EASE_OUT},
};

/// Narrower than this share of itself, the face's thinnest strokes would cover the rice.
const FACE_FROM: f32 = 0.5;
/// Below this a stroke drops out of a pixel and the face loses a feature.
const THINNEST_PX: f32 = 0.85;
const SAMPLES: u8 = 12;
/// Hovering makes the Cat face at most this often, so it does not wear thin (DESIGN.md, The mark).
pub(super) const CAT_EVERY: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Expression {
    Happy,
    Wink,
    Cat,
    Blink,
    /// Round eyes and a small round mouth.
    Wow,
}

#[derive(Clone, Copy, Debug)]
struct Phases {
    into: Duration,
    hold: Duration,
    back: Duration,
}

impl Phases {
    fn total(self) -> Duration {
        self.into + self.hold + self.back
    }
}

impl Expression {
    /// How far the face is towards the expression `t` after it started, from 0 to 1; `None`
    /// once it is back at rest. With reduced motion it changes at once, and does not blink.
    pub(super) fn amount(self, t: Duration) -> Option<f32> {
        let phases = self.timing();
        let Phases { into, hold, back } = phases;
        if t >= phases.total() {
            return None;
        }
        if motion::reduced() {
            return (self != Expression::Blink).then_some(1.0);
        }
        let share =
            |part: Duration, whole: Duration| EASE_OUT.at(part.as_secs_f32() / whole.as_secs_f32());
        Some(if t < into {
            share(t, into)
        } else if t < into + hold {
            1.0
        } else {
            1.0 - share(t - into - hold, back)
        })
    }

    /// Into the expression, held, and back to rest (DESIGN.md, The mark).
    fn timing(self) -> Phases {
        let ms = Duration::from_millis;
        let (into, hold, back) = match self {
            Self::Happy => (ms(200), ms(900), ms(200)),
            Self::Wink | Self::Cat => (ms(180), ms(900), ms(200)),
            Self::Blink => (ms(90), Duration::ZERO, ms(140)),
            Self::Wow => (ms(90), ms(560), ms(180)),
        };
        Phases { into, hold, back }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Play {
    expression: Expression,
    started: Instant,
}

impl Play {
    pub(super) fn now(expression: Expression) -> Self {
        Self::at(expression, Instant::now())
    }

    /// Starting at `started`, which may be a moment ahead: until then the face rests.
    pub(super) fn at(expression: Expression, started: Instant) -> Self {
        Self {
            expression,
            started,
        }
    }

    fn amount(&self) -> Option<f32> {
        self.expression.amount(self.started.elapsed())
    }

    /// Happy squashes the rice a little and lets it spring back.
    fn squash(&self) -> f32 {
        if self.expression != Expression::Happy || motion::reduced() {
            return 1.0;
        }
        let ms = self.started.elapsed().as_secs_f32() * 1000.0;
        let pi = std::f32::consts::PI;
        if ms < 120.0 {
            1.0 - 0.04 * (pi * ms / 120.0).sin()
        } else if ms < 380.0 {
            1.0 + 0.03 * (pi * (ms - 120.0) / 260.0).sin()
        } else {
            1.0
        }
    }

    pub(super) fn started(&self) -> Instant {
        self.started
    }

    /// How long until the face is back at rest, counting a start still ahead.
    pub(super) fn ends_in(&self) -> Duration {
        (self.started + self.expression.timing().total()).saturating_duration_since(Instant::now())
    }

    pub(super) fn playing(play: Option<Self>) -> bool {
        play.is_some_and(|play| play.amount().is_some())
    }
}

type At = (f32, f32);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Stroke<const N: usize> {
    points: [At; N],
    width: f32,
}

impl<const N: usize> Stroke<N> {
    fn towards(&self, other: &Self, amount: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * amount;
        Self {
            points: std::array::from_fn(|i| {
                let (from, to) = (self.points[i], other.points[i]);
                (mix(from.0, to.0), mix(from.1, to.1))
            }),
            width: mix(self.width, other.width),
        }
    }
}

/// The face in one position, in mark units: each eye a curve through three points, the
/// mouth two curves through five.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    eyes: [Stroke<3>; 2],
    mouth: Option<Stroke<5>>,
}

impl Pose {
    /// The face at rest, or holding `expression`, at the size `m` measures.
    fn of(m: &icon::Measures, expression: Option<Expression>) -> Self {
        let r = m.eye as f32;
        let (y, k, stroke) = (m.eyes_y as f32, m.scale as f32, m.stroke as f32);
        let middle = icon::MIDDLE as f32;
        let eyes_x = [middle - m.spread as f32, middle + m.spread as f32];
        let dot = |x: f32, y: f32, radius: f32| Stroke {
            points: [(x - 0.01, y), (x, y), (x + 0.01, y)],
            width: 2.0 * radius,
        };
        // An arc over an eye, its points in eye radii from the eye's centre.
        let arc = |x: f32, a: At, b: At, c: At| {
            let at = |(dx, dy): At| (x + dx * r, y + dy * r);
            Stroke {
                points: [at(a), at(b), at(c)],
                width: 0.83 * r,
            }
        };
        let happy = |x| arc(x, (-1.52, 0.22), (0.0, -1.74), (1.52, 0.22));
        let wink = |x| arc(x, (-1.52, 0.43), (0.0, -1.52), (1.52, 0.43));
        let closed = |x| arc(x, (-1.3, 0.04), (0.0, 0.39), (1.3, 0.04));
        let mouth = |points: [(f64, f64); 5], width: f32| {
            m.smiles.then(|| Stroke {
                points: points.map(|(x, y)| (x as f32, y as f32)),
                width,
            })
        };
        let smile = icon::smile(m);
        const GRIN: [(f64, f64); 5] =
            [(-2.4, 0.2), (-1.2, 1.4), (0.0, 1.4), (1.2, 1.4), (2.4, 0.2)];
        // So short that its thick stroke makes a dot.
        const ROUND: [(f64, f64); 5] = [(0.0, 0.6), (0.0, 1.1), (0.0, 1.6), (0.0, 2.1), (0.0, 2.6)];
        const OMEGA: [(f64, f64); 5] = [
            (-5.0, -1.4),
            (-2.5, 2.4),
            (0.0, -1.4),
            (2.5, 2.4),
            (5.0, -1.4),
        ];
        let [left, right] = eyes_x;
        match expression {
            None => Self {
                eyes: [dot(left, y, r), dot(right, y, r)],
                mouth: mouth(smile, stroke),
            },
            Some(Expression::Happy) => Self {
                eyes: [happy(left), happy(right)],
                mouth: mouth(icon::mouth(m, GRIN), stroke),
            },
            Some(Expression::Wink) => Self {
                eyes: [dot(left, y, r), wink(right)],
                mouth: mouth(smile, stroke),
            },
            Some(Expression::Cat) => Self {
                eyes: [
                    dot(left + 0.5 * k, y - 1.5 * k, 0.91 * r),
                    dot(right - 0.5 * k, y - 1.5 * k, 0.91 * r),
                ],
                mouth: mouth(icon::mouth(m, OMEGA), stroke * 0.94),
            },
            Some(Expression::Wow) => Self {
                eyes: [dot(left, y, 1.25 * r), dot(right, y, 1.25 * r)],
                mouth: mouth(icon::mouth(m, ROUND), 2.6 * stroke),
            },
            Some(Expression::Blink) => Self {
                eyes: [closed(left), closed(right)],
                mouth: mouth(smile, stroke),
            },
        }
    }

    fn towards(&self, other: &Self, amount: f32) -> Self {
        Self {
            eyes: [0, 1].map(|eye| self.eyes[eye].towards(&other.eyes[eye], amount)),
            mouth: self
                .mouth
                .zip(other.mouth)
                .map(|(from, to)| from.towards(&to, amount)),
        }
    }
}

impl MusubiWindow {
    /// The onigiri at home, `points` across over `rice`, making `play`'s expression if any.
    pub(super) fn onigiri(&self, rice: &Marks, points: f32, play: Option<Play>) -> AnyElement {
        self.onigiri_at(Seat::Home, rice, points, play)
    }

    /// The onigiri in `seat`, `points` across over `rice`, making `play`'s expression if any.
    pub(super) fn onigiri_at(
        &self,
        seat: Seat,
        rice: &Marks,
        points: f32,
        play: Option<Play>,
    ) -> AnyElement {
        let face = play.and_then(|play| Some((play.expression, play.amount()?)));
        let squash = play.map_or(1.0, |play| play.squash());
        self.onigiri_in(seat, rice, points, face, Stretch::even(squash))
    }

    /// The onigiri in `seat`, `points` across, `amount` of the way to `face`'s expression and stretched
    /// about a point near its foot, where it stands.
    pub(super) fn onigiri_drawn(
        &self,
        seat: Seat,
        rice: &Marks,
        points: f32,
        face: Option<(Expression, f32)>,
        stretch: Stretch,
    ) -> AnyElement {
        let m = icon::measures(f64::from(points));
        let rest = Pose::of(&m, None);
        let pose = face.map_or(rest, |(expression, amount)| {
            rest.towards(&Pose::of(&m, Some(expression)), amount)
        });
        let (width, height) = (points * stretch.across, points * stretch.down);
        div()
            .relative()
            .size(px(points))
            .flex_none()
            .child(
                div()
                    .absolute()
                    .left(px((points - width) / 2.0))
                    .top(px((points - height) * STANDS_AT - stretch.lift))
                    .w(px(width))
                    .h(px(height))
                    .child(
                        img(rice.for_page(self.palette.dark))
                            .debug_selector(move || format!("onigiri-{seat:?}"))
                            .size_full()
                            // The image's own would keep it from being squashed.
                            .aspect_ratio(width / height)
                            .object_fit(ObjectFit::Fill),
                    )
                    .when(stretch.across >= FACE_FROM, |rice| {
                        rice.child(
                            canvas(
                                move |_, _, _| pose,
                                move |bounds, pose, window, _| paint_face(bounds, &pose, window),
                            )
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full(),
                        )
                    }),
            )
            .into_any_element()
    }
}

/// The point that stays put as the mark stretches, as a share of its height from the top: near
/// the foot of the rice.
const STANDS_AT: f32 = 0.9;

/// The mark's scale across and down, and how far it is lifted, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Stretch {
    pub across: f32,
    pub down: f32,
    pub lift: f32,
}

impl Stretch {
    pub(super) const NONE: Self = Self::even(1.0);

    pub(super) const fn even(scale: f32) -> Self {
        Self {
            across: scale,
            down: scale,
            lift: 0.0,
        }
    }

    /// Both at once.
    pub(super) fn with(self, other: Self) -> Self {
        Self {
            across: self.across * other.across,
            down: self.down * other.down,
            lift: self.lift + other.lift,
        }
    }

    /// `x` of the way from 0 to 1 along `keys`, each reached by `curve`.
    pub(super) fn along(keys: &[(f32, Stretch)], x: f32, curve: Curve) -> Self {
        let index = keys[..keys.len() - 1]
            .iter()
            .rposition(|(at, _)| *at <= x)
            .unwrap_or(0);
        let ((from_at, from), (to_at, to)) = (keys[index], keys[index + 1]);
        let eased = curve.at((x - from_at) / (to_at - from_at));
        let mix = |a: f32, b: f32| a + (b - a) * eased;
        Self {
            across: mix(from.across, to.across),
            down: mix(from.down, to.down),
            lift: mix(from.lift, to.lift),
        }
    }
}

/// The face alone, over rice `points` across drawn in `bounds`, `amount` of the way to an
/// expression if any.
pub(crate) fn paint_expression(
    bounds: Bounds<Pixels>,
    points: f32,
    face: Option<(Expression, f32)>,
    window: &mut Window,
) {
    let m = icon::measures(f64::from(points));
    let rest = Pose::of(&m, None);
    let pose = face.map_or(rest, |(expression, amount)| {
        rest.towards(&Pose::of(&m, Some(expression)), amount)
    });
    paint_face(bounds, &pose, window);
}

fn paint_face(bounds: Bounds<Pixels>, pose: &Pose, window: &mut Window) {
    let across = f32::from(bounds.size.width) / icon::BOX as f32;
    let down = f32::from(bounds.size.height) / icon::BOX as f32;
    let scale = across.min(down);
    let start = icon::BOX_START as f32;
    let place =
        |(x, y): At| bounds.origin + point(px((x - start) * across), px((y - start) * down));
    let ink = rgb(icon::INK);
    // Each half on its own: ω's two halves meet at a point an outline would cross.
    let mouth = pose.mouth.into_iter().flat_map(|mouth| {
        let [a, b, c, d, e] = mouth.points;
        [[a, b, c], [c, d, e]].map(|points| Stroke {
            points,
            width: mouth.width,
        })
    });
    for Stroke { points, width } in pose.eyes.into_iter().chain(mouth) {
        let half = (width * scale).max(THINNEST_PX) / 2.0;
        let outline: Vec<Point<Pixels>> = outline(points, half / scale)
            .into_iter()
            .map(place)
            .collect();
        let mut path = PathBuilder::fill();
        path.add_polygon(&outline, true);
        if let Ok(path) = path.build() {
            window.paint_path(path, ink);
        }
    }
}

/// The outline of a round-capped stroke `half` wide each side along a quadratic curve: a
/// curve whose points meet is a dot.
fn outline([from, control, to]: [At; 3], half: f32) -> Vec<At> {
    let along = |t: f32| {
        let u = 1.0 - t;
        let position = (
            u * u * from.0 + 2.0 * u * t * control.0 + t * t * to.0,
            u * u * from.1 + 2.0 * u * t * control.1 + t * t * to.1,
        );
        let slope = (
            2.0 * u * (control.0 - from.0) + 2.0 * t * (to.0 - control.0),
            2.0 * u * (control.1 - from.1) + 2.0 * t * (to.1 - control.1),
        );
        let length = slope.0.hypot(slope.1);
        let tangent = if length > 1e-6 {
            (slope.0 / length, slope.1 / length)
        } else {
            (1.0, 0.0)
        };
        (position, tangent)
    };
    let samples: Vec<(At, At)> = (0..=SAMPLES)
        .map(|step| along(f32::from(step) / f32::from(SAMPLES)))
        .collect();
    let side =
        |((x, y), (tx, ty)): (At, At), sign: f32| (x - ty * half * sign, y + tx * half * sign);
    let cap = |((x, y), (tx, ty)): (At, At), forward: f32| {
        let start = (-ty * forward).atan2(-tx * forward) - std::f32::consts::FRAC_PI_2;
        (1u8..8).map(move |step| {
            let angle = start - f32::from(step) / 8.0 * std::f32::consts::PI;
            (x + half * angle.cos(), y + half * angle.sin())
        })
    };
    let mut points: Vec<At> = samples.iter().map(|sample| side(*sample, 1.0)).collect();
    if let Some(last) = samples.last() {
        points.extend(cap(*last, 1.0));
    }
    points.extend(samples.iter().rev().map(|sample| side(*sample, -1.0)));
    if let Some(first) = samples.first() {
        points.extend(cap(*first, -1.0));
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;

    fn width_of(points: &[At]) -> (f32, f32) {
        let xs = points.iter().map(|(x, _)| *x);
        let ys = points.iter().map(|(_, y)| *y);
        let span = |values: &mut dyn Iterator<Item = f32>| {
            let (low, high) = values.fold((f32::MAX, f32::MIN), |(low, high), v| {
                (low.min(v), high.max(v))
            });
            high - low
        };
        (span(&mut xs.clone()), span(&mut ys.clone()))
    }

    #[test]
    fn a_curve_whose_points_meet_is_a_round_dot() {
        let dot = outline([(9.99, 5.0), (10.0, 5.0), (10.01, 5.0)], 2.0);
        let (across, down) = width_of(&dot);
        assert!((across - 4.0).abs() < 0.1, "across {across}");
        assert!((down - 4.0).abs() < 0.1, "down {down}");
    }

    #[test]
    fn the_rest_pose_is_the_icon_face_and_expressions_move_from_it() {
        let m = icon::measures(34.0);
        let rest = Pose::of(&m, None);
        let [Stroke { points, width }, _] = rest.eyes;
        assert!((points[1].0 - (icon::MIDDLE as f32 - m.spread as f32)).abs() < 1e-4);
        assert!(
            (width - 2.0 * m.eye as f32).abs() < 1e-4,
            "a dot as wide as the eye"
        );
        let happy = Pose::of(&m, Some(Expression::Happy));
        assert_eq!(rest.towards(&happy, 0.0), rest);
        assert_eq!(rest.towards(&happy, 1.0), happy);
        let wink = Pose::of(&m, Some(Expression::Wink));
        assert_eq!(wink.eyes[0], rest.eyes[0], "a wink keeps one eye open");
        assert!(
            Pose::of(&icon::measures(18.0), None).mouth.is_none(),
            "eyes only, small"
        );
    }

    #[test]
    fn an_expression_plays_in_holds_and_returns() {
        let play = Play {
            expression: Expression::Wink,
            started: Instant::now() - Duration::from_millis(500),
        };
        assert_eq!(play.amount(), Some(1.0), "held");
        let over = Play {
            expression: Expression::Wink,
            started: Instant::now() - Duration::from_secs(2),
        };
        assert_eq!(over.amount(), None, "back at rest");
        assert!(!Play::playing(Some(over)));
    }
}
