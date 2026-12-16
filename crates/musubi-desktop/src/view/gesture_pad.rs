//! The gesture pad: a control's gesture drawn as the ground it covers. Rings lie a step
//! apart, so sensitivity shows as their spacing; the chosen direction's quarter is tinted,
//! as the engine reads a move by its larger axis. Held, the pad traces the pointer and names
//! each action as the engine fires it; a direction picked plays once through that engine.

use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use gpui::{
    AnyElement, BorderStyle, Bounds, ClickEvent, Context, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, PathBuilder, Rgba, StatefulInteractiveElement as _,
    Styled as _, canvas, div, fill, point, prelude::FluentBuilder as _, px, quad, size,
};
use musubi_core::{Action, Binding, Direction, Engine, Gesture, Latch, Point, Step};

use super::{MusubiWindow, Slot};
use crate::{
    assets::{Icon, icon},
    i18n::msg,
    motion::{self, EASE_IN_OUT, EASE_OUT, Tween},
};

/// Pointer travel, in points, from the centre to the pad's edge: the longest step offered.
const REACH: f64 = 300.0;
const HEIGHT: f32 = 248.0;
/// The tap's circle in the middle, in pixels.
const NODE: f32 = 20.0;
const PULSE: Duration = Duration::from_millis(260);
/// How long a fired action's name floats off its mark.
const NAMED: Duration = Duration::from_millis(900);
const TRAIL: Duration = Duration::from_millis(400);
const MORPH: Duration = Duration::from_millis(220);
/// The demo's legs: out to the reach, a pause there, back to the middle when that does
/// something, then the dot fades.
const OUT: Duration = Duration::from_millis(900);
const PAUSE: Duration = Duration::from_millis(250);
const BACK: Duration = Duration::from_millis(600);
const FADE: Duration = Duration::from_millis(200);
/// The control's bit in the pad's own engine.
const BIT: u16 = 1;

/// Where a step fired: on an arm, by its mark counted from the centre, or at the centre for a
/// tap or a coming back.
type Spot = Option<(Direction, usize)>;

#[derive(Default)]
pub(super) struct Pad {
    gesture: Option<Gesture>,
    engine: Engine,
    /// Where the pointer was when the control went down, while it is held.
    start: Option<Point>,
    /// Recent positions from the centre, in points, newest last.
    trail: Vec<(Point, Instant)>,
    demo: Option<Demo>,
    /// Steps fired, where and when, with what they did, to light the mark and name it.
    pulses: Vec<(Spot, Instant, Option<Action>)>,
    /// Marks fired since the control went down or the demo began.
    lit: Vec<(Direction, usize)>,
    /// Each direction's step as drawn, by `Direction`, moving to a new one when it is set.
    steps: Option<[Tween; 4]>,
    /// The hand as of the frame that last moved the pad: the pie and the Customize… sheet
    /// both read it, and the pad must move once per frame.
    frame: Option<(Instant, Hand)>,
}

/// The hand on the pad, for the pie's ball to follow.
#[derive(Clone, Copy)]
pub(super) struct Hand {
    /// Points from where the control went down, while it is held or the demo moves, and how
    /// visible its dot is.
    pub at: Option<(Point, f32)>,
    pub fired: Option<Slot>,
}

#[derive(Clone, Copy)]
struct Demo {
    towards: Direction,
    started: Instant,
    reach: f64,
    comes_back: bool,
    pressed: bool,
}

impl Demo {
    /// The ghost's distance from the centre, in points, and how visible it is; `None` once
    /// it is over.
    fn at(&self, now: Instant) -> Option<(f64, f32)> {
        let mut t = now.saturating_duration_since(self.started);
        let eased = |t: Duration, of: Duration| {
            f64::from(EASE_IN_OUT.at(t.as_secs_f32() / of.as_secs_f32()))
        };
        if t < OUT {
            return Some((self.reach * eased(t, OUT), 1.0));
        }
        t -= OUT;
        if t < PAUSE {
            return Some((self.reach, 1.0));
        }
        t -= PAUSE;
        let rest = if self.comes_back {
            if t < BACK {
                return Some((self.reach * (1.0 - eased(t, BACK)), 1.0));
            }
            t -= BACK;
            0.0
        } else {
            self.reach
        };
        (t < FADE).then(|| {
            (
                rest,
                1.0 - EASE_OUT.at(t.as_secs_f32() / FADE.as_secs_f32()),
            )
        })
    }
}

fn offset(towards: Direction, distance: f64) -> Point {
    match towards {
        Direction::Up => (0.0, -distance),
        Direction::Down => (0.0, distance),
        Direction::Left => (-distance, 0.0),
        Direction::Right => (distance, 0.0),
    }
}

pub(super) fn unit(towards: Direction) -> (f32, f32) {
    let (x, y) = offset(towards, 1.0);
    (x as f32, y as f32)
}

impl Pad {
    /// Fires each direction at its step, as the pad marks it, even where the system would
    /// let the view follow the movement.
    fn engine_for(gesture: Gesture) -> Engine {
        Engine::new(BTreeMap::from([(
            BIT,
            // A gesture that stays on reaches the pad as held already, so no latch of its own.
            Binding::Gesture(gesture.with_follow(false).with_latch(Latch::Held)),
        )]))
    }

    /// Plays `towards` once, as far as it takes to fire: a few steps when it repeats.
    pub(super) fn play(&mut self, gesture: Gesture, towards: Direction, now: Instant) {
        let Some(swipe) = gesture.swipe(towards) else {
            return;
        };
        if self.start.is_some() {
            return;
        }
        let step = f64::from(gesture.step_of(towards));
        let reach = if swipe.repeating() {
            step * 3.4
        } else {
            step * 1.3
        }
        .min(REACH);
        if motion::reduced() {
            // No travelling dot: the marks it would light fade in where they are.
            let fires = if swipe.repeating() {
                (reach / step) as usize
            } else {
                1
            };
            self.pulses.extend((0..fires).map(|index| {
                (
                    Some((towards, index)),
                    now + Duration::from_millis(120 * index as u64),
                    Some(swipe.action),
                )
            }));
            return;
        }
        self.engine = Self::engine_for(gesture);
        self.lit.clear();
        self.demo = Some(Demo {
            towards,
            started: now,
            reach,
            comes_back: swipe.coming_back().is_some(),
            pressed: false,
        });
    }

    /// Follows the control and the demo up to `now`; true while anything still moves.
    fn advance(
        &mut self,
        gesture: Gesture,
        held: bool,
        pointer: Option<Point>,
        now: Instant,
    ) -> bool {
        if self.gesture != Some(gesture) {
            let wanted = Direction::ALL.map(|towards| f32::from(gesture.step_of(towards)));
            match &mut self.steps {
                Some(steps) => {
                    for (tween, step) in steps.iter_mut().zip(wanted) {
                        tween.retarget(step, now, MORPH, EASE_IN_OUT);
                    }
                }
                None => self.steps = Some(wanted.map(|step| Tween::settled(step, now))),
            }
            self.gesture = Some(gesture);
            self.engine = Self::engine_for(gesture);
            self.start = None;
        }
        match (held, self.start, pointer) {
            (true, None, Some(at)) => {
                self.demo = None;
                self.engine = Self::engine_for(gesture);
                self.lit.clear();
                self.start = Some(at);
                self.engine.buttons(BIT, now, Some(at));
            }
            (true, Some(start), Some(at)) => {
                let from_centre = (at.0 - start.0, at.1 - start.1);
                if self
                    .trail
                    .last()
                    .is_none_or(|(last, _)| *last != from_centre)
                {
                    self.trail.push((from_centre, now));
                }
                let steps = self.engine.moved(at, now);
                self.fired(&steps, from_centre, gesture, now);
            }
            (false, Some(_), _) => {
                let steps = self.engine.buttons(0, now, None);
                self.fired(&steps, (0.0, 0.0), gesture, now);
                self.start = None;
            }
            _ => {}
        }
        if let (Some(mut demo), None) = (self.demo, self.start) {
            match demo.at(now) {
                Some((distance, _)) => {
                    let at = offset(demo.towards, distance);
                    if !demo.pressed {
                        self.engine.buttons(BIT, now, Some((0.0, 0.0)));
                        demo.pressed = true;
                        self.demo = Some(demo);
                    }
                    self.trail.push((at, now));
                    let steps = self.engine.moved(at, now);
                    self.fired(&steps, at, gesture, now);
                }
                None => {
                    self.engine.buttons(0, now, None);
                    self.demo = None;
                }
            }
        }
        self.pulses
            .retain(|(_, at, _)| now.saturating_duration_since(*at) < NAMED || *at > now);
        self.trail
            .retain(|(_, at)| now.saturating_duration_since(*at) < TRAIL);
        self.start.is_some()
            || self.demo.is_some()
            || !self.pulses.is_empty()
            || !self.trail.is_empty()
            || self
                .steps
                .is_some_and(|steps| steps.iter().any(|tween| tween.is_running(now)))
    }

    fn hand_at(&self, pointer: Option<Point>, now: Instant) -> Option<(Point, f32)> {
        match (self.start.zip(pointer), self.demo) {
            (Some((start, at)), _) => Some(((at.0 - start.0, at.1 - start.1), 1.0)),
            (None, Some(demo)) => demo
                .at(now)
                .map(|(distance, alpha)| (offset(demo.towards, distance), alpha)),
            _ => None,
        }
    }

    fn fired(&mut self, steps: &[Step], at: Point, gesture: Gesture, now: Instant) {
        for step in steps {
            if let Step::Press(action) = step {
                // On a diagonal each action's own direction, not the nearer one twice.
                let spot = Direction::ALL
                    .into_iter()
                    .filter(|_| gesture.diagonals)
                    .find(|towards| {
                        let (x, y) = offset(*towards, 1.0);
                        at.0 * x + at.1 * y > 0.0
                            && gesture
                                .swipe(*towards)
                                .is_some_and(|swipe| swipe.action == *action)
                    })
                    .map_or_else(|| snap(at, gesture), |towards| Some((towards, 0)));
                self.pulses.push((spot, now, Some(*action)));
                if let Some(mark) = spot {
                    self.lit.push(mark);
                }
            }
        }
    }
}

/// The direction a move from the centre heads, by its larger axis as the engine reads it,
/// and how far it has gone along that axis.
pub(super) fn heading((dx, dy): Point) -> (Direction, f64) {
    let towards = match (dy.abs() >= dx.abs(), dx < 0.0, dy < 0.0) {
        (true, _, true) => Direction::Up,
        (true, _, false) => Direction::Down,
        (false, true, _) => Direction::Left,
        (false, false, _) => Direction::Right,
    };
    (towards, dx.abs().max(dy.abs()))
}

/// The mark nearest where a step fired: within half a step of the centre is the centre.
fn snap(at: Point, gesture: Gesture) -> Spot {
    let (towards, along) = heading(at);
    let step = f64::from(gesture.step_of(towards));
    if gesture.steers() {
        // A stick acts once past its edge, half a step out.
        return (along >= step / 2.0 - 1.0).then_some((towards, 0));
    }
    if along < step / 2.0 {
        return None;
    }
    Some((towards, ((along / step).round() as usize).max(1) - 1))
}

fn faded(color: Rgba, alpha: f32) -> Rgba {
    Rgba {
        a: color.a * alpha.clamp(0.0, 1.0),
        ..color
    }
}

/// What the pad paints, in pixels from its corner.
enum Shape {
    /// A disc, a ring, or both.
    Circle {
        at: (f32, f32),
        radius: f32,
        fill: Option<Rgba>,
        ring: Option<(f32, Rgba, BorderStyle)>,
    },
    /// A straight line along one axis.
    Bar {
        from: (f32, f32),
        to: (f32, f32),
        width: f32,
        color: Rgba,
    },
    /// A slice of the pad, from the centre out: the angle its middle faces and how wide it
    /// is, in radians.
    Wedge {
        facing: f32,
        spread: f32,
        radius: f32,
        color: Rgba,
    },
}

/// The pad's layout for a width: its centre, its radius, and pixels per point of travel.
#[derive(Clone, Copy)]
struct Geometry {
    centre: (f32, f32),
    radius: f32,
    scale: f32,
}

impl Geometry {
    fn new(width: f32) -> Self {
        let radius = width.min(HEIGHT) / 2.0 - 8.0;
        Self {
            centre: (width / 2.0, HEIGHT / 2.0),
            radius,
            scale: (radius - NODE) / REACH as f32,
        }
    }

    /// How far from the centre, in pixels, a distance of travel in points is drawn.
    fn out(&self, distance: f64) -> f32 {
        NODE + distance.min(REACH * 1.04) as f32 * self.scale
    }

    /// A point this many points of travel from the centre, drawn out from the tap's circle.
    fn place(&self, (dx, dy): Point) -> (f32, f32) {
        let length = (dx * dx + dy * dy).sqrt();
        if length < 1e-3 {
            return self.centre;
        }
        let reach = self.out(length);
        (
            self.centre.0 + (dx / length) as f32 * reach,
            self.centre.1 + (dy / length) as f32 * reach,
        )
    }

    fn along(&self, towards: Direction, distance: f64) -> (f32, f32) {
        self.place(offset(towards, distance))
    }
}

fn paint(
    shapes: Vec<Shape>,
    centre: (f32, f32),
    bounds: Bounds<gpui::Pixels>,
    window: &mut gpui::Window,
) {
    let at = |(x, y): (f32, f32)| bounds.origin + point(px(x), px(y));
    for shape in shapes {
        match shape {
            Shape::Circle {
                at: (x, y),
                radius,
                fill: inside,
                ring,
            } => {
                let rect = Bounds::new(
                    bounds.origin + point(px(x - radius), px(y - radius)),
                    size(px(radius * 2.0), px(radius * 2.0)),
                );
                let (width, color, style) =
                    ring.unwrap_or((0.0, Rgba::default(), BorderStyle::Solid));
                window.paint_quad(quad(
                    rect,
                    px(radius),
                    inside.unwrap_or_default(),
                    px(width),
                    color,
                    style,
                ));
            }
            Shape::Bar {
                from,
                to,
                width,
                color,
            } => {
                let (x0, y0) = (from.0.min(to.0), from.1.min(to.1));
                let (x1, y1) = (from.0.max(to.0), from.1.max(to.1));
                let rect = Bounds::new(
                    bounds.origin + point(px(x0 - width / 2.0), px(y0 - width / 2.0)),
                    size(px(x1 - x0 + width), px(y1 - y0 + width)),
                );
                window.paint_quad(fill(rect, color).corner_radii(px(width / 2.0)));
            }
            Shape::Wedge {
                facing,
                spread,
                radius,
                color,
            } => {
                let mut path = PathBuilder::fill();
                path.move_to(at(centre));
                for index in 0..=24 {
                    let angle = facing - spread / 2.0 + spread * index as f32 / 24.0;
                    path.line_to(at((
                        centre.0 + radius * angle.cos(),
                        centre.1 + radius * angle.sin(),
                    )));
                }
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            }
        }
    }
}

impl MusubiWindow {
    pub(super) fn play_slot(&self, gesture: Gesture) {
        if let Slot::Swipe(towards) | Slot::Back(towards) = self.slot {
            self.pad.borrow_mut().play(gesture, towards, Instant::now());
        }
    }

    fn pick_slot(&mut self, slot: Slot, cx: &mut Context<Self>) {
        self.slot = slot;
        self.recording = false;
        self.composer = None;
        if let Some(Binding::Gesture(gesture)) = self.selected_binding(cx) {
            self.play_slot(gesture);
        }
        cx.notify();
    }

    pub(super) fn hand(&self, gesture: Gesture, held: bool) -> Hand {
        let now = self.motions.borrow().now();
        let mut pad = self.pad.borrow_mut();
        if let Some((at, hand)) = pad.frame
            && at == now
        {
            return hand;
        }
        let pointer = held.then(musubi_platform::pointer).flatten();
        if pad.advance(gesture, held, pointer, now) {
            self.motions.borrow_mut().keep_busy();
        }
        let hand = Hand {
            at: pad.hand_at(pointer, now),
            fired: pad
                .pulses
                .iter()
                .rev()
                .find(|(_, at, _)| now.saturating_duration_since(*at) < PULSE)
                .map(|(spot, _, _)| match spot {
                    Some((direction, _)) => Slot::Swipe(*direction),
                    None => Slot::Tap,
                }),
        };
        pad.frame = Some((now, hand));
        hand
    }

    /// The pad to try the gesture on.
    pub(super) fn gesture_pad(
        &self,
        gesture: Gesture,
        held: bool,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let ghost = self.hand(gesture, held).at;
        let now = self.motions.borrow().now();
        let reduced = motion::reduced();
        let pad = self.pad.borrow();
        let g = Geometry::new(HEIGHT);
        let step_of = |towards: Direction| {
            f64::from(
                pad.steps
                    .map_or(f32::from(gesture.step_of(towards)), |steps| {
                        steps[towards as usize].value(now)
                    }),
            )
        };
        let chosen = match self.slot {
            Slot::Swipe(towards) | Slot::Back(towards) => Some(towards),
            Slot::Tap => None,
        };
        // Apart, no ring is every direction's: each one's marks say its step.
        let apart = gesture.has_own_steps();
        let stick = gesture.steers();
        // Where a stick's edge is, for the rings and marks of one.
        let mark_of = |towards| step_of(towards) / if stick { 2.0 } else { 1.0 };
        let step = mark_of(chosen.unwrap_or(Direction::Up));
        let moving_quarter = ghost
            .map(|(at, _)| heading(at))
            .filter(|(_, along)| *along >= 0.5)
            .map(|(towards, _)| towards);
        // A stick with diagonals has eight ways and no lines to keep to.
        let free = gesture.diagonals;
        let facing = |towards| {
            let (x, y) = unit(towards);
            y.atan2(x)
        };
        let lit = match (ghost, moving_quarter, chosen) {
            (Some((at, _)), Some(_), _) if free => {
                let eighth = std::f32::consts::FRAC_PI_4;
                let angle = at.1.atan2(at.0) as f32;
                Some(((angle / eighth).round() * eighth, eighth))
            }
            (_, Some(towards), _) | (_, None, Some(towards)) => {
                Some((facing(towards), std::f32::consts::FRAC_PI_2))
            }
            _ => None,
        };

        // A disc a shade lighter towards the middle, where the hand starts.
        let mut shapes = vec![
            Shape::Circle {
                at: g.centre,
                radius: g.radius,
                fill: Some(faded(p.text, 0.03)),
                ring: Some((1.0, p.border, BorderStyle::Solid)),
            },
            Shape::Circle {
                at: g.centre,
                radius: g.radius * 0.62,
                fill: Some(faded(p.text, 0.018)),
                ring: None,
            },
            Shape::Circle {
                at: g.centre,
                radius: g.radius * 0.3,
                fill: Some(faded(p.text, 0.022)),
                ring: None,
            },
        ];
        if let Some((facing, spread)) = lit {
            shapes.push(Shape::Wedge {
                facing,
                spread,
                radius: g.radius,
                color: faded(p.accent, if moving_quarter.is_some() { 0.16 } else { 0.09 }),
            });
        }
        let mut ring = 1;
        while !apart && (!stick || ring == 1) && g.out(step * f64::from(ring)) < g.radius - 1.0 {
            shapes.push(Shape::Circle {
                at: g.centre,
                radius: g.out(step * f64::from(ring)),
                fill: None,
                ring: Some((
                    1.0,
                    faded(p.border, if ring == 1 { 0.9 } else { 0.45 }),
                    BorderStyle::Solid,
                )),
            });
            ring += 1;
        }
        let returns = chosen
            .and_then(|towards| gesture.swipe(towards))
            .is_some_and(|swipe| swipe.coming_back().is_some());
        if returns {
            shapes.push(Shape::Circle {
                at: g.centre,
                radius: g.out(step / 2.0),
                fill: Some(faded(p.accent, 0.06)),
                ring: Some((1.0, faded(p.accent, 0.8), BorderStyle::Dashed)),
            });
        }
        for towards in Direction::ALL {
            let swipe = gesture.swipe(towards);
            let picked = chosen == Some(towards);
            let (width, color) = match (swipe.is_some(), picked) {
                (_, true) => (2.0, p.accent),
                (true, false) => (1.5, faded(p.text, 0.28)),
                (false, false) => (1.0, faded(p.border, 0.7)),
            };
            if !free {
                shapes.push(Shape::Bar {
                    from: g.along(towards, 0.0),
                    to: g.along(towards, REACH),
                    width,
                    color,
                });
            }
            let Some(swipe) = swipe else {
                continue;
            };
            let step = mark_of(towards);
            let marks = if swipe.repeating() && !stick {
                ((REACH / step).floor() as usize).max(1)
            } else {
                1
            };
            for index in 0..marks {
                let lit = pad.lit.contains(&(towards, index));
                let one_shot = stick || !swipe.repeating();
                shapes.push(Shape::Circle {
                    at: g.along(towards, step * (index + 1) as f64),
                    radius: match (lit, one_shot) {
                        (true, _) => 5.0,
                        (false, true) => 4.5,
                        (false, false) => 3.0,
                    },
                    fill: Some(if lit { p.accent } else { p.card }),
                    ring: (!lit).then(|| {
                        (
                            1.5,
                            if picked {
                                p.accent
                            } else {
                                faded(p.text, 0.45)
                            },
                            BorderStyle::Solid,
                        )
                    }),
                });
            }
        }
        for (when, alpha) in pad.trail.iter().map(|(at, when)| {
            (
                *at,
                1.0 - now.saturating_duration_since(*when).as_secs_f32() / TRAIL.as_secs_f32(),
            )
        }) {
            shapes.push(Shape::Circle {
                at: g.place(when),
                radius: 1.5 + 1.5 * alpha,
                fill: Some(faded(p.accent, 0.45 * alpha)),
                ring: None,
            });
        }
        let mut names = Vec::new();
        for (spot, at, action) in &pad.pulses {
            if *at > now {
                continue;
            }
            let age = now.saturating_duration_since(*at);
            let t = (age.as_secs_f32() / PULSE.as_secs_f32()).min(1.0);
            let eased = EASE_OUT.at(t);
            let grow = if reduced { 0.0 } else { eased };
            let (centre, base) = match spot {
                Some((towards, index)) => (
                    g.along(*towards, mark_of(*towards) * (*index + 1) as f64),
                    5.0,
                ),
                None => (g.centre, NODE),
            };
            if t < 1.0 {
                shapes.push(Shape::Circle {
                    at: centre,
                    radius: base + 9.0 * grow,
                    fill: reduced.then(|| faded(p.accent, 0.5 * (1.0 - eased))),
                    ring: Some((
                        2.0,
                        faded(p.accent, 0.85 * (1.0 - eased)),
                        BorderStyle::Solid,
                    )),
                });
            }
            if let Some(action) = action {
                let named = age.as_secs_f32() / NAMED.as_secs_f32();
                let lift = if reduced {
                    0.0
                } else {
                    10.0 * EASE_OUT.at(named)
                };
                names.push((centre, lift, 1.0 - named.powi(2), l.action(*action)));
            }
        }
        if let Some((at, alpha)) = ghost {
            shapes.push(Shape::Circle {
                at: g.place(at),
                radius: 7.0,
                fill: Some(faded(p.accent, alpha)),
                ring: Some((2.5, faded(p.card, alpha), BorderStyle::Solid)),
            });
        }
        drop(pad);

        let first_ring = g.out(step);
        let step_label = l.fill(msg::STEP_POINTS, &[&(step.round() as u32)]);
        let tap_chosen = self.slot == Slot::Tap;
        let centre = g.centre;
        let cell = |towards: Direction| {
            let (w, h) = (HEIGHT / 3.0, HEIGHT / 3.0);
            let (left, top) = match towards {
                Direction::Up => (w, 0.0),
                Direction::Down => (w, 2.0 * h),
                Direction::Left => (0.0, h),
                Direction::Right => (2.0 * w, h),
            };
            div()
                .id(("pad-area", towards as usize))
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(w))
                .h(px(h))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.pick_slot(Slot::Swipe(towards), cx);
                }))
        };
        let pad_view = div()
            .relative()
            .flex_none()
            .size(px(HEIGHT))
            .child(
                canvas(
                    move |_, _, _| shapes,
                    move |bounds, shapes, window, _| paint(shapes, centre, bounds, window),
                )
                .absolute()
                .size_full(),
            )
            .children(Direction::ALL.map(cell))
            .children((!apart).then(|| {
                div()
                    .absolute()
                    .left(px(centre.0
                        + first_ring * std::f32::consts::FRAC_1_SQRT_2
                        + 3.0))
                    .top(px(
                        centre.1 + first_ring * std::f32::consts::FRAC_1_SQRT_2 - 2.0
                    ))
                    .text_size(px(10.0))
                    .text_color(p.muted)
                    .child(step_label)
            }))
            .child(
                div()
                    .id("pad-tap")
                    .absolute()
                    .left(px(centre.0 - NODE))
                    .top(px(centre.1 - NODE))
                    .size(px(NODE * 2.0))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .border_1()
                    .map(|node| {
                        if tap_chosen {
                            node.bg(p.accent).border_color(p.accent)
                        } else {
                            node.bg(p.card)
                                .border_color(p.border)
                                .hover(move |style| style.bg(p.control))
                        }
                    })
                    .child(icon(
                        Icon::Tap,
                        16.0,
                        if tap_chosen { p.on_accent } else { p.accent },
                    ))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.pick_slot(Slot::Tap, cx);
                    })),
            )
            .children(names.into_iter().map(|((x, y), lift, alpha, name)| {
                div()
                    .absolute()
                    .left(px(x - 80.0))
                    .top(px(y - 26.0 - lift))
                    .w(px(160.0))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(px(6.0))
                            .bg(faded(p.accent, alpha))
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(faded(p.on_accent, alpha))
                            .child(name),
                    )
            }));

        // Each direction's sensitivity on its own side, the pad in the middle either way.
        let mut side = |towards| {
            div()
                .w(px((width - HEIGHT) / 2.0))
                .flex()
                .justify_center()
                .children(self.side_sensitivity(gesture, towards, cx))
        };
        let (up, left) = (side(Direction::Up), side(Direction::Left));
        let (right, down) = (side(Direction::Right), side(Direction::Down));
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.0))
            .child(up)
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(left)
                    .child(pad_view)
                    .child(right),
            )
            .child(down)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use musubi_core::Swipe;

    use super::*;

    fn volume(repeat: bool) -> Gesture {
        Gesture::new(None)
            .with_swipe(
                Direction::Up,
                Swipe {
                    action: Action::Media(0xe9),
                    repeat,
                    hold: false,
                    back: None,
                },
            )
            .with_step(40)
    }

    #[test]
    fn a_step_lights_the_mark_nearest_where_it_fired() {
        let gesture = volume(true);
        assert_eq!(snap((0.0, -42.0), gesture), Some((Direction::Up, 0)));
        assert_eq!(snap((0.0, -118.0), gesture), Some((Direction::Up, 2)));
        assert_eq!(snap((5.0, 3.0), gesture), None, "near the centre");
    }

    #[test]
    fn the_demo_fires_through_the_engine_once_for_a_one_shot_and_each_step_when_repeating() {
        for (repeat, fires) in [(false, 1), (true, 3)] {
            let gesture = volume(repeat);
            let mut pad = Pad::default();
            let t = Instant::now();
            pad.advance(gesture, false, None, t);
            pad.play(gesture, Direction::Up, t);
            for ms in (0..=2_000).step_by(16) {
                pad.advance(gesture, false, None, t + Duration::from_millis(ms));
            }
            assert_eq!(pad.lit.len(), fires, "repeat {repeat}");
        }
    }
}
