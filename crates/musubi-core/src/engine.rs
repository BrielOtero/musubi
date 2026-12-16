//! Control masks and pointer positions in, steps out: plain bindings hold, settled ones
//! fire once per flick, gestures fire past their step or tap on a quick still release, and
//! views that follow the movement glide frame by frame.

use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use crate::{
    action::{GlideAxis, GlideFrame, GlidePhase, Point, Step},
    binding::{Binding, Direction, Gesture, Latch, Swipe},
};

/// The longest press, without movement, that still counts as a tap: a held control
/// that is let go without moving does nothing.
pub const TAP_MAX: Duration = Duration::from_millis(500);
/// After this a held gesture control stops following the pointer, so a release the mouse
/// never reported cannot leave it gliding forever. A stick goes on (`Track::steer`): a game
/// holds it for minutes, and its key is let go at quit or when the mouse goes.
pub const GESTURE_LIMIT: Duration = Duration::from_secs(10);
/// How long the pointer rests before a gesture left on (`Latch`) takes the next movement as a
/// new swipe, as letting go and pressing again would: longer than the pause of a slow hand.
pub const LATCH_REST: Duration = Duration::from_millis(250);
/// Movement that is no rest, in points.
const LATCH_STILL: f64 = 2.0;
/// How long a stick waits before it repeats an action it cannot hold down: enough to give it
/// one push and come back.
const FIRST_REPEAT: Duration = Duration::from_millis(300);
/// Between repeats just past the stick's edge; a quarter of it at its furthest.
const SLOWEST_REPEAT: Duration = Duration::from_millis(240);
/// How much of the longer way the shorter must be for a stick to hold both: the tangent of
/// 22.5 degrees, so eight ways share the circle evenly.
const DIAGONAL_FROM: f64 = 0.414;
/// And how little, for it to let the shorter go: about 17 degrees.
const DIAGONAL_UNTIL: f64 = 0.3;
/// Pointer travel for one whole glide, in points: the view fully open or one desktop over.
pub const GLIDE_TRAVEL: f64 = 400.0;
/// Movement before a glide starts, in points: enough to tell its axis, little enough that
/// the view moves with the hand from the start. Coming back less than this from the
/// furthest point is the hand settling, not turning back.
pub const GLIDE_START: f64 = 8.0;

#[derive(Default)]
pub struct Engine {
    bindings: BTreeMap<u16, Binding>,
    mask: u16,
    held: BTreeMap<u16, Held>,
    last_flick: BTreeMap<u16, Instant>,
}

/// What a control does while held, fixed when it went down so its release matches its
/// press even if the assignments change in between.
enum Held {
    Hold(crate::action::Action),
    Gesture(Box<Track>),
    Nothing,
}

struct Track {
    gesture: Gesture,
    started: Instant,
    /// Where the pointer was when the control went down; a stick's centre, which follows a
    /// hand that keeps going.
    start: Option<Point>,
    /// Where the next swipe is measured from: the start, then the pointer at each step since.
    anchor: Option<Point>,
    /// Set once the pointer moved a swipe's distance; the gesture then stays on its axis.
    axis: Option<Axis>,
    /// A swipe fired, so letting go is not a tap.
    swiped: bool,
    /// The direction of a swipe that fired once, and what coming back to the start does.
    out: Option<(Direction, crate::action::Action)>,
    gliding: Option<Gliding>,
    /// The ways a steering gesture points now, two on a diagonal.
    steering: Vec<Steered>,
    /// Left on with its control let go (`Latch`), until the control is pressed again.
    latched: bool,
    /// Where the pointer last rested while left on, and since when.
    resting: Option<(Point, Instant)>,
}

struct Steered {
    towards: Direction,
    /// Held down until it points elsewhere.
    held: Option<crate::action::Action>,
    /// Repeated instead, and when next.
    again: Option<(crate::action::Action, Instant)>,
}

/// A swipe the system animates, from the pointer's travel along its axis.
struct Gliding {
    axis: GlideAxis,
    /// The way the pointer travels for it, which need not be the view's: a left swipe can
    /// open the overview.
    along: Axis,
    /// The pointer where the glide started.
    origin: Point,
    /// Progress per point of travel along the axis, signed so the way that opens a bound
    /// view counts towards it.
    per_point: f64,
    /// The sides of the axis a bound action opens: below zero, above zero.
    sides: (bool, bool),
    /// The gesture's step, in points: short of it, letting go is no swipe.
    step: f64,
    /// The furthest the pointer got from the origin along the axis, in points.
    reached: f64,
    progress: f64,
    /// The furthest progress on the side the glide is on now.
    peak: f64,
    /// The progress the last movement added, for the speed at release.
    last: f64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Axis {
    Vertical,
    Horizontal,
}

impl Engine {
    pub fn new(bindings: BTreeMap<u16, Binding>) -> Self {
        Self {
            bindings,
            ..Self::default()
        }
    }

    /// Takes new assignments, releasing anything still held under the old ones.
    pub fn set_bindings(&mut self, bindings: BTreeMap<u16, Binding>) -> Vec<Step> {
        let steps = self.release_all();
        self.bindings = bindings;
        steps
    }

    pub fn release_all(&mut self) -> Vec<Step> {
        let mut steps = Vec::new();
        for (_, held) in std::mem::take(&mut self.held) {
            match held {
                Held::Hold(action) => steps.push(Step::Release(action)),
                Held::Gesture(track) => steps.extend(track.cancelled()),
                Held::Nothing => {}
            }
        }
        self.mask = 0;
        steps
    }

    /// The controls whose gesture is left on though they are not held (`Latch`).
    pub fn latched(&self) -> u16 {
        self.held
            .iter()
            .filter(|(_, held)| matches!(held, Held::Gesture(track) if track.latched))
            .fold(0, |mask, (bit, _)| mask | bit)
    }

    /// Turns off every gesture left on, as when another app comes forward.
    pub fn unlatch(&mut self) -> Vec<Step> {
        let mut steps = Vec::new();
        self.held.retain(|_, held| match held {
            Held::Gesture(track) if track.latched => {
                steps.extend(track.cancelled());
                false
            }
            _ => true,
        });
        steps
    }

    /// Nothing is held, so new bindings can take over without cutting a press short.
    pub fn idle(&self) -> bool {
        self.held.is_empty()
    }

    /// Whether a gesture control is held, so the caller should report pointer movement.
    pub fn tracking(&self) -> bool {
        self.held
            .values()
            .any(|held| matches!(held, Held::Gesture(_)))
    }

    pub fn buttons(&mut self, mask: u16, now: Instant, pointer: Option<Point>) -> Vec<Step> {
        let mut steps = Vec::new();
        let changed = mask ^ self.mask;
        for bit in (0..16)
            .map(|index| 1u16 << index)
            .filter(|bit| changed & bit != 0)
        {
            if mask & bit != 0 {
                self.press(bit, now, pointer, &mut steps);
            } else {
                self.release(bit, now, &mut steps);
            }
        }
        self.mask = mask;
        steps
    }

    pub fn moved(&mut self, pointer: Point, now: Instant) -> Vec<Step> {
        let mut steps = Vec::new();
        for held in self.held.values_mut() {
            if let Held::Gesture(track) = held {
                track.follow(pointer, now, &mut steps);
            }
        }
        steps
    }

    fn press(&mut self, bit: u16, now: Instant, pointer: Option<Point>, steps: &mut Vec<Step>) {
        // Only a gesture left on is still there when its control goes down: this turns it off.
        if let Some(Held::Gesture(track)) = self.held.insert(bit, Held::Nothing) {
            steps.extend(track.let_go().0);
            return;
        }
        let held = match self.bindings.get(&bit) {
            Some(&Binding::Hold(action)) => {
                steps.push(Step::Press(action));
                Held::Hold(action)
            }
            Some(&Binding::Settle { action, settle }) => {
                let quiet = self
                    .last_flick
                    .insert(bit, now)
                    .is_none_or(|last| now.saturating_duration_since(last) >= settle);
                if quiet {
                    steps.extend(action.tap());
                }
                Held::Nothing
            }
            Some(&Binding::Gesture(gesture)) => Held::Gesture(Box::new(Track {
                gesture,
                started: now,
                start: pointer,
                swiped: false,
                out: None,
                anchor: pointer,
                axis: None,
                gliding: None,
                steering: Vec::new(),
                latched: false,
                resting: None,
            })),
            None => Held::Nothing,
        };
        self.held.insert(bit, held);
    }

    fn release(&mut self, bit: u16, now: Instant, steps: &mut Vec<Step>) {
        match self.held.remove(&bit) {
            Some(Held::Hold(action)) => steps.push(Step::Release(action)),
            Some(Held::Gesture(mut track)) => {
                let quick = now.saturating_duration_since(track.started) <= TAP_MAX;
                let (ended, swiped) = track.let_go();
                steps.extend(ended);
                if swiped {
                    return;
                }
                let stays = match track.gesture.latch {
                    Latch::Held => false,
                    Latch::Tap => quick,
                    Latch::LongPress => !quick,
                };
                if stays {
                    track.latched = true;
                    track.start_over(None);
                    self.held.insert(bit, Held::Gesture(track));
                } else if let (true, Some(tap)) = (quick, track.gesture.tap) {
                    steps.extend(tap.tap());
                }
            }
            Some(Held::Nothing) | None => {}
        }
    }
}

impl Track {
    /// What ends it when its control is let go, and whether it swiped, so that was no tap.
    fn let_go(&self) -> (Vec<Step>, bool) {
        let mut steps: Vec<Step> = self.steered().collect();
        let swiped = match &self.gliding {
            Some(gliding) => {
                steps.push(gliding.end());
                gliding.committed()
            }
            None => self.swiped,
        };
        (steps, swiped)
    }

    fn steered(&self) -> impl Iterator<Item = Step> + '_ {
        self.steering
            .iter()
            .filter_map(|steered| steered.held.map(Step::Release))
    }

    /// What ends it cut short: a view springs back.
    fn cancelled(&self) -> Vec<Step> {
        let glide = self.gliding.as_ref();
        glide
            .map(|gliding| gliding.frame(GlidePhase::Cancelled))
            .into_iter()
            .chain(self.steered())
            .collect()
    }

    /// Ready for a new movement from `pointer`, or from wherever it is next.
    fn start_over(&mut self, pointer: Option<Point>) {
        self.start = pointer;
        self.anchor = pointer;
        self.axis = None;
        self.out = None;
        self.gliding = None;
        self.steering.clear();
    }

    /// Left on, a pointer that rests ends the swipe it made, and the next movement is a new
    /// one. A stick has no such end: resting keeps its direction held.
    fn rest(&mut self, pointer: Point, now: Instant, steps: &mut Vec<Step>) {
        let moved = |from: Point| (pointer.0 - from.0).hypot(pointer.1 - from.1) > LATCH_STILL;
        match self.resting {
            Some((from, since)) if !moved(from) => {
                if now.saturating_duration_since(since) >= LATCH_REST {
                    steps.extend(self.let_go().0);
                    self.start_over(Some(pointer));
                }
            }
            _ => self.resting = Some((pointer, now)),
        }
    }

    fn follow(&mut self, pointer: Point, now: Instant, steps: &mut Vec<Step>) {
        if self.latched && !self.gesture.steers() {
            self.rest(pointer, now, steps);
        } else if !self.gesture.steers()
            && now.saturating_duration_since(self.started) >= GESTURE_LIMIT
        {
            if let Some(gliding) = self.gliding.take() {
                steps.push(gliding.frame(GlidePhase::Cancelled));
            }
            return;
        }
        let Some(anchor) = self.anchor else {
            self.anchor = Some(pointer);
            self.start = Some(pointer);
            return;
        };
        if self.gesture.steers() {
            self.steer(pointer, now, steps);
            return;
        }
        if let Some(gliding) = &mut self.gliding {
            steps.extend(gliding.moved(pointer));
            return;
        }
        if self.glide(anchor, pointer, steps) {
            return;
        }
        if self.came_back(pointer, steps) {
            return;
        }
        let (dx, dy) = (pointer.0 - anchor.0, pointer.1 - anchor.1);
        match self.axis {
            None => {
                let axis = larger(dx, dy);
                let towards = direction(axis, dx, dy);
                if along(towards, dx, dy) < f64::from(self.gesture.step_of(towards)) {
                    return;
                }
                self.axis = Some(axis);
                self.anchor = Some(pointer);
                self.swiped = true;
                if let Some(swipe) = self.gesture.swipe(towards) {
                    steps.extend(swipe.action.tap());
                    self.out = swipe.coming_back().map(|back| (towards, back));
                }
            }
            Some(axis) => {
                let towards = direction(axis, dx, dy);
                if along(towards, dx, dy) < f64::from(self.gesture.step_of(towards)) {
                    return;
                }
                self.anchor = Some(pointer);
                if let Some(swipe) = self.gesture.swipe(towards).filter(Swipe::repeating) {
                    steps.extend(swipe.action.tap());
                }
            }
        }
    }
}

/// The axis `(dx, dy)` goes further along.
fn larger(dx: f64, dy: f64) -> Axis {
    if dy.abs() >= dx.abs() {
        Axis::Vertical
    } else {
        Axis::Horizontal
    }
}

/// How far `(dx, dy)` goes `towards`, negative the other way; y grows downwards.
fn along(towards: Direction, dx: f64, dy: f64) -> f64 {
    match towards {
        Direction::Up => -dy,
        Direction::Down => dy,
        Direction::Left => -dx,
        Direction::Right => dx,
    }
}

impl Track {
    /// Past half a step from the centre holds that way's action (or fires one that does not
    /// hold); back inside, or turning, lets go. The centre trails the hand by two steps at most.
    fn steer(&mut self, pointer: Point, now: Instant, steps: &mut Vec<Step>) {
        let Some(mut start) = self.start else {
            return;
        };
        let step_of = |towards| f64::from(self.gesture.step_of(towards));
        let (dx, dy) = (pointer.0 - start.0, pointer.1 - start.1);
        let towards = direction(larger(dx, dy), dx, dy);
        let (reach, most) = (dx.hypot(dy), 2.0 * step_of(towards));
        if reach > most {
            let pull = (reach - most) / reach;
            start = (start.0 + dx * pull, start.1 + dy * pull);
            self.start = Some(start);
        }
        let (dx, dy) = (pointer.0 - start.0, pointer.1 - start.1);
        let wanted = self.pointed(dx, dy);
        let (kept, left): (Vec<_>, Vec<_>) = std::mem::take(&mut self.steering)
            .into_iter()
            .partition(|steered| wanted.contains(&steered.towards));
        self.steering = kept;
        let released = left.into_iter().filter_map(|steered| steered.held);
        steps.extend(released.map(Step::Release));
        // As far out as four times the edge, where the centre starts to trail the hand.
        let pace = |towards| {
            let edge = f64::from(self.gesture.step_of(towards)) / 2.0;
            SLOWEST_REPEAT.div_f64((along(towards, dx, dy) / edge).clamp(1.0, 4.0))
        };
        for steered in &mut self.steering {
            if let Some((action, next)) = &mut steered.again
                && now >= *next
            {
                steps.extend(action.tap());
                *next = now + pace(steered.towards);
            }
        }
        for towards in wanted {
            if self.steering.iter().any(|on| on.towards == towards) {
                continue;
            }
            self.swiped = true;
            let mut steered = Steered {
                towards,
                held: None,
                again: None,
            };
            if let Some(swipe) = self.gesture.swipe(towards) {
                if swipe.goes_on() && swipe.action.holds() {
                    steps.push(Step::Press(swipe.action));
                    steered.held = Some(swipe.action);
                } else {
                    steps.extend(swipe.action.tap());
                    steered.again = swipe.goes_on().then(|| (swipe.action, now + FIRST_REPEAT));
                }
            }
            self.steering.push(steered);
        }
    }

    /// The directions a stick this far from its centre points: one, or the two either side of
    /// a diagonal where the gesture takes them. Each edge gives a little to the way it already
    /// points, so it does not flicker between two.
    fn pointed(&self, dx: f64, dy: f64) -> Vec<Direction> {
        let half = |towards| f64::from(self.gesture.step_of(towards)) / 2.0;
        let on = |towards| self.steering.iter().any(|on| on.towards == towards);
        let out = |towards| along(towards, dx, dy);
        let sides = [
            direction(Axis::Vertical, dx, dy),
            direction(Axis::Horizontal, dx, dy),
        ];
        if self.gesture.diagonals {
            let [up, across] = sides.map(|towards| out(towards) / half(towards));
            if up.hypot(across) < 1.0 {
                return Vec::new();
            }
            let most = dx.abs().max(dy.abs());
            return sides
                .into_iter()
                .filter(|towards| {
                    let part = if on(*towards) {
                        DIAGONAL_UNTIL
                    } else {
                        DIAGONAL_FROM
                    };
                    out(*towards) >= part * most
                })
                .collect();
        }
        let towards = direction(larger(dx, dy), dx, dy);
        let undecided = (dx.abs() - dy.abs()).abs() < half(towards) / 2.0;
        if undecided
            && let Some(pointing) = self.steering.first().map(|on| on.towards)
            && out(pointing) >= half(pointing)
        {
            return vec![pointing];
        }
        if out(towards) >= half(towards) {
            vec![towards]
        } else {
            Vec::new()
        }
    }

    /// Starts a glide once the pointer has moved a little towards a direction whose view
    /// follows the movement; false when it does not, for the swipe to wait for its step.
    fn glide(&mut self, anchor: Point, pointer: Point, steps: &mut Vec<Step>) -> bool {
        if !self.gesture.follow || self.axis.is_some() {
            return false;
        }
        let (dx, dy) = (pointer.0 - anchor.0, pointer.1 - anchor.1);
        if dx.abs().max(dy.abs()) < GLIDE_START {
            return false;
        }
        let axis = larger(dx, dy);
        let Some(gliding) = Gliding::start(&self.gesture, axis, direction(axis, dx, dy), anchor)
        else {
            return false;
        };
        self.axis = Some(axis);
        self.swiped = true;
        let mut gliding = gliding;
        gliding.advance(pointer);
        steps.push(gliding.frame(GlidePhase::Began));
        self.gliding = Some(gliding);
        true
    }

    /// Within half a step of the start after a swipe that waits for it: does the coming-back
    /// action and starts over, so the next move can swipe again.
    fn came_back(&mut self, pointer: Point, steps: &mut Vec<Step>) -> bool {
        let (Some((towards, back)), Some(start)) = (self.out, self.start) else {
            return false;
        };
        let out = along(towards, pointer.0 - start.0, pointer.1 - start.1);
        if out >= f64::from(self.gesture.step_of(towards)) / 2.0 {
            return false;
        }
        steps.extend(back.tap());
        self.out = None;
        self.axis = None;
        self.anchor = Some(start);
        true
    }
}

impl Gliding {
    /// A glide for the swipe towards `towards`, when its action is a view or desktop the
    /// system animates. The other way along the axis glides too when its action is the
    /// other side of the same view.
    fn start(gesture: &Gesture, axis: Axis, towards: Direction, origin: Point) -> Option<Self> {
        let (glide_axis, side) = GlideAxis::of(gesture.swipe(towards)?.action)?;
        // Up and left are negative travel.
        let travel = |direction: Direction| match direction {
            Direction::Up | Direction::Left => -1.0,
            Direction::Down | Direction::Right => 1.0,
        };
        let sign = travel(towards) * side;
        let mut sides = (side < 0.0, side > 0.0);
        let (negative, positive) = match axis {
            Axis::Vertical => (Direction::Up, Direction::Down),
            Axis::Horizontal => (Direction::Left, Direction::Right),
        };
        let opposite = if towards == negative {
            positive
        } else {
            negative
        };
        if let Some((other_axis, other_side)) = gesture
            .swipe(opposite)
            .and_then(|swipe| GlideAxis::of(swipe.action))
            && other_axis == glide_axis
            && travel(opposite) * other_side == sign
        {
            sides = (sides.0 || other_side < 0.0, sides.1 || other_side > 0.0);
        }
        Some(Self {
            axis: glide_axis,
            along: axis,
            origin,
            per_point: sign / GLIDE_TRAVEL,
            sides,
            step: f64::from(gesture.step_of(towards)),
            reached: 0.0,
            progress: 0.0,
            peak: 0.0,
            last: 0.0,
        })
    }

    /// Takes the pointer's travel along the axis as progress, kept to the bound sides.
    fn advance(&mut self, pointer: Point) {
        let along = match self.along {
            Axis::Vertical => pointer.1 - self.origin.1,
            Axis::Horizontal => pointer.0 - self.origin.0,
        };
        self.reached = self.reached.max(along.abs());
        let low = if self.sides.0 { f64::NEG_INFINITY } else { 0.0 };
        let high = if self.sides.1 { f64::INFINITY } else { 0.0 };
        let progress = (along * self.per_point).clamp(low, high);
        self.last = progress - self.progress;
        self.progress = progress;
        if progress * self.peak <= 0.0 || progress.abs() > self.peak.abs() {
            self.peak = progress;
        }
    }

    /// Whether the pointer went a whole step: a glide that never did is a tap or nothing,
    /// as the same swipe without following would be.
    fn committed(&self) -> bool {
        self.reached >= self.step
    }

    fn moved(&mut self, pointer: Point) -> Option<Step> {
        let before = self.progress;
        self.advance(pointer);
        (self.progress != before).then(|| self.frame(GlidePhase::Changed))
    }

    /// Let go: finished by the system when it went a step out and stayed out, else sprung
    /// back.
    fn end(&self) -> Step {
        let came_back = (self.peak - self.progress).abs() * GLIDE_TRAVEL > GLIDE_START;
        let finished = self.committed() && self.progress != 0.0 && !came_back;
        self.frame(if finished {
            GlidePhase::Ended
        } else {
            GlidePhase::Cancelled
        })
    }

    fn frame(&self, phase: GlidePhase) -> Step {
        let speed = match phase {
            // The hand settling backwards must not tell the system to spring it shut.
            GlidePhase::Ended if self.last * self.progress < 0.0 => 0.0,
            GlidePhase::Ended | GlidePhase::Cancelled => self.last * 100.0,
            GlidePhase::Began | GlidePhase::Changed => 0.0,
        };
        Step::Glide(GlideFrame {
            axis: self.axis,
            phase,
            progress: self.progress,
            speed,
        })
    }
}

fn direction(axis: Axis, dx: f64, dy: f64) -> Direction {
    match axis {
        Axis::Vertical if dy < 0.0 => Direction::Up,
        Axis::Vertical => Direction::Down,
        Axis::Horizontal if dx < 0.0 => Direction::Left,
        Axis::Horizontal => Direction::Right,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action::{Action, SystemAction};

    const DPI: u16 = 1 << 5;
    const WHEEL_UP: u16 = 1 << 14;
    const PLAY: Action = Action::Media(0xcd);
    const VOLUME_UP: Action = Action::Media(0xe9);
    const VOLUME_DOWN: Action = Action::Media(0xea);
    const NEXT: Action = Action::Media(0xb5);
    const NEXT_SPACE: Action = Action::Key {
        usage: 0x45,
        modifiers: 0b0101,
    };

    fn media_gesture() -> Engine {
        let gesture = Gesture::new(Some(PLAY))
            .with_swipe(
                Direction::Up,
                Swipe {
                    action: VOLUME_UP,
                    repeat: true,
                    hold: false,
                    back: None,
                },
            )
            .with_swipe(
                Direction::Down,
                Swipe {
                    action: VOLUME_DOWN,
                    repeat: true,
                    hold: false,
                    back: None,
                },
            )
            .with_swipe(
                Direction::Right,
                Swipe {
                    action: NEXT,
                    repeat: false,
                    hold: false,
                    back: None,
                },
            );
        // Steps of 40 points keep the moves below short.
        Engine::new(BTreeMap::from([(
            DPI,
            Binding::Gesture(gesture.with_step(40)),
        )]))
    }

    fn after(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    #[test]
    fn a_quick_still_press_is_the_tap() {
        let mut engine = media_gesture();
        let t = Instant::now();
        assert!(engine.buttons(DPI, t, Some((100.0, 100.0))).is_empty());
        assert!(engine.tracking());
        assert_eq!(engine.buttons(0, after(t, 120), None), PLAY.tap());
        assert!(!engine.tracking());
    }

    #[test]
    fn a_long_still_press_does_nothing() {
        let mut engine = media_gesture();
        let t = Instant::now();
        engine.buttons(DPI, t, Some((100.0, 100.0)));
        assert!(engine.buttons(0, after(t, 900), None).is_empty());
    }

    #[test]
    fn a_swipe_presses_once_and_then_no_tap() {
        let mut engine = media_gesture();
        let t = Instant::now();
        engine.buttons(DPI, t, Some((100.0, 100.0)));
        assert!(
            engine.moved((120.0, 100.0), after(t, 20)).is_empty(),
            "short of a swipe"
        );
        assert_eq!(engine.moved((150.0, 100.0), after(t, 40)), NEXT.tap());
        assert!(
            engine.moved((300.0, 100.0), after(t, 80)).is_empty(),
            "next track does not repeat"
        );
        assert!(
            engine.buttons(0, after(t, 100), None).is_empty(),
            "moved, so no tap"
        );
    }

    #[test]
    fn a_repeating_swipe_steps_both_ways_on_its_axis() {
        let mut engine = media_gesture();
        let t = Instant::now();
        engine.buttons(DPI, t, Some((100.0, 100.0)));
        assert_eq!(
            engine.moved((100.0, 55.0), after(t, 20)),
            VOLUME_UP.tap(),
            "up is negative y"
        );
        assert_eq!(engine.moved((100.0, 10.0), after(t, 40)), VOLUME_UP.tap());
        assert_eq!(
            engine.moved((100.0, 55.0), after(t, 60)),
            VOLUME_DOWN.tap(),
            "back down steps down"
        );
        assert!(
            engine.moved((140.0, 55.0), after(t, 80)).is_empty(),
            "sideways leaves the axis alone"
        );
    }

    #[test]
    fn a_view_opens_once_per_swipe_even_when_set_to_repeat() {
        const OVERVIEW: Action = Action::System(SystemAction::Overview);
        let gesture = Gesture::new(None)
            .with_swipe(
                Direction::Up,
                Swipe {
                    action: OVERVIEW,
                    repeat: true,
                    hold: false,
                    back: None,
                },
            )
            .with_step(40)
            .with_follow(false);
        let mut engine = Engine::new(BTreeMap::from([(DPI, Binding::Gesture(gesture))]));
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 500.0)));
        let steps: Vec<Step> = (1..=6u32)
            .flat_map(|step| {
                engine.moved(
                    (0.0, 500.0 - 50.0 * f64::from(step)),
                    after(t, u64::from(step) * 20),
                )
            })
            .collect();
        assert_eq!(steps, OVERVIEW.tap(), "a second step would close it again");
    }

    /// Up opens the overview at once and coming back does `back`, with steps of 40 points.
    fn peek(back: Option<crate::binding::Back>) -> Engine {
        let gesture = Gesture::new(Some(PLAY))
            .with_swipe(
                Direction::Up,
                Swipe {
                    action: Action::System(SystemAction::Overview),
                    repeat: false,
                    hold: false,
                    back,
                },
            )
            .with_step(40)
            .with_follow(false);
        Engine::new(BTreeMap::from([(DPI, Binding::Gesture(gesture))]))
    }

    /// Up opens the overview and down the front app's windows, following the movement;
    /// right is the next track, which cannot follow.
    fn views() -> Engine {
        let swipe = |action| Swipe {
            action,
            repeat: false,
            hold: false,
            back: None,
        };
        let gesture = Gesture::new(Some(PLAY))
            .with_swipe(Direction::Up, swipe(Action::System(SystemAction::Overview)))
            .with_swipe(
                Direction::Down,
                swipe(Action::System(SystemAction::AppWindows)),
            )
            .with_swipe(Direction::Right, swipe(NEXT));
        Engine::new(BTreeMap::from([(DPI, Binding::Gesture(gesture))]))
    }

    const W: Action = Action::Key {
        usage: 0x1a,
        modifiers: 0,
    };
    const D: Action = Action::Key {
        usage: 0x07,
        modifiers: 0,
    };

    /// W up and D right, held while the pointer stays that way, with steps of 40 points.
    fn stick() -> Engine {
        let held = |action| Swipe {
            action,
            repeat: false,
            hold: true,
            back: None,
        };
        let gesture = Gesture::new(Some(PLAY))
            .with_swipe(Direction::Up, held(W))
            .with_swipe(Direction::Right, held(D))
            .with_step(40)
            .with_follow(false);
        Engine::new(BTreeMap::from([(DPI, Binding::Gesture(gesture))]))
    }

    #[test]
    fn a_held_direction_keeps_its_key_down_like_a_stick() {
        let mut engine = stick();
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        assert!(
            engine.moved((0.0, -10.0), after(t, 10)).is_empty(),
            "inside the centre"
        );
        assert_eq!(engine.moved((0.0, -25.0), after(t, 20)), [Step::Press(W)]);
        assert!(
            engine.moved((0.0, -70.0), after(t, 30)).is_empty(),
            "held, not pressed again"
        );
        assert_eq!(
            engine.moved((60.0, -10.0), after(t, 40)),
            [Step::Release(W), Step::Press(D)],
            "turning lets one go and holds the other"
        );
        assert!(
            engine.moved((62.0, -58.0), after(t, 50)).is_empty(),
            "near the diagonal it keeps pointing as it did"
        );
        assert_eq!(engine.buttons(0, after(t, 60), None), [Step::Release(D)]);
        assert!(engine.idle());
    }

    #[test]
    fn a_stick_keeps_steering_past_the_gesture_limit() {
        let mut engine = stick();
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        assert_eq!(engine.moved((0.0, -40.0), after(t, 10)), [Step::Press(W)]);
        let later = t + GESTURE_LIMIT + Duration::from_secs(50);
        assert_eq!(
            engine.moved((60.0, -40.0), later),
            [Step::Release(W), Step::Press(D)],
            "a minute in, it still turns"
        );
    }

    #[test]
    fn near_the_diagonal_a_hand_that_crossed_over_turns() {
        let mut engine = stick();
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        assert_eq!(engine.moved((0.0, -40.0), after(t, 10)), [Step::Press(W)]);
        assert_eq!(
            engine.moved((25.0, 26.0), after(t, 20)),
            [Step::Release(W)],
            "below the centre, up no longer holds"
        );
    }

    fn left_on(latch: Latch) -> Engine {
        let Some(Binding::Gesture(stick)) = stick().bindings.remove(&DPI) else {
            panic!("a gesture");
        };
        Engine::new(BTreeMap::from([(
            DPI,
            Binding::Gesture(stick.with_latch(latch)),
        )]))
    }

    #[test]
    fn a_long_press_leaves_the_stick_on_until_the_next_press() {
        let mut engine = left_on(Latch::LongPress);
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        assert!(engine.buttons(0, after(t, 700), None).is_empty());
        assert_eq!(engine.latched(), DPI);
        assert!(engine.moved((10.0, 10.0), after(t, 710)).is_empty());
        assert_eq!(
            engine.moved((10.0, -30.0), after(t, 720)),
            [Step::Press(W)],
            "steering, with nothing held"
        );
        assert!(
            engine.moved((10.0, -30.0), after(t, 60_000)).is_empty(),
            "a resting pointer keeps going that way"
        );
        assert_eq!(
            engine.buttons(DPI, after(t, 60_010), None),
            [Step::Release(W)]
        );
        assert!(
            engine.buttons(0, after(t, 60_020), None).is_empty(),
            "the press that turned it off is no tap"
        );
        assert!(engine.idle());
    }

    #[test]
    fn with_a_long_press_a_quick_one_is_still_the_tap_and_holding_still_swipes() {
        let mut engine = left_on(Latch::LongPress);
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        assert_eq!(engine.buttons(0, after(t, 80), None), PLAY.tap());
        engine.buttons(DPI, after(t, 100), Some((0.0, 0.0)));
        engine.moved((0.0, -40.0), after(t, 110));
        assert_eq!(
            engine.buttons(0, after(t, 900), None),
            [Step::Release(W)],
            "moved while held, so it ends with the hold"
        );
        assert!(engine.idle());
    }

    #[test]
    fn a_tap_can_leave_it_on_instead_of_tapping() {
        let mut engine = left_on(Latch::Tap);
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        assert!(engine.buttons(0, after(t, 80), None).is_empty());
        assert_eq!(engine.latched(), DPI);
        engine.moved((0.0, 0.0), after(t, 90));
        engine.moved((0.0, -30.0), after(t, 100));
        assert_eq!(engine.unlatch(), [Step::Release(W)], "another app came up");
        assert!(engine.idle());
    }

    #[test]
    fn left_on_each_movement_after_a_rest_is_a_new_swipe() {
        let gesture = Gesture::new(None)
            .with_swipe(
                Direction::Right,
                Swipe {
                    action: NEXT,
                    repeat: false,
                    hold: false,
                    back: None,
                },
            )
            .with_latch(Latch::Tap);
        let mut engine = Engine::new(BTreeMap::from([(DPI, Binding::Gesture(gesture))]));
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        engine.buttons(0, after(t, 50), None);
        engine.moved((0.0, 0.0), after(t, 60));
        assert_eq!(engine.moved((90.0, 0.0), after(t, 100)), NEXT.tap());
        assert!(
            engine.moved((200.0, 0.0), after(t, 150)).is_empty(),
            "the same movement"
        );
        engine.moved((200.0, 0.0), after(t, 450));
        assert_eq!(engine.moved((290.0, 0.0), after(t, 500)), NEXT.tap());
    }

    #[test]
    fn each_direction_takes_its_own_step() {
        let swipe = |action| Swipe {
            action,
            repeat: true,
            hold: false,
            back: None,
        };
        let gesture = Gesture::new(None)
            .with_swipe(Direction::Right, swipe(VOLUME_UP))
            .with_swipe(Direction::Left, swipe(VOLUME_DOWN))
            .with_step(80)
            .with_own_step(Direction::Right, Some(20));
        let mut engine = Engine::new(BTreeMap::from([(DPI, Binding::Gesture(gesture))]));
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        assert_eq!(engine.moved((20.0, 0.0), after(t, 10)), VOLUME_UP.tap());
        assert_eq!(engine.moved((40.0, 0.0), after(t, 20)), VOLUME_UP.tap());
        assert!(
            engine.moved((-20.0, 0.0), after(t, 30)).is_empty(),
            "60 back, short of left's 80"
        );
        assert_eq!(engine.moved((-40.0, 0.0), after(t, 40)), VOLUME_DOWN.tap());
    }

    #[test]
    fn a_sensitive_direction_does_not_take_a_movement_that_mostly_goes_another_way() {
        let Some(Binding::Gesture(stick)) = stick().bindings.remove(&DPI) else {
            panic!("a gesture");
        };
        let gesture = stick.with_own_step(Direction::Right, Some(10));
        let mut engine = Engine::new(BTreeMap::from([(DPI, Binding::Gesture(gesture))]));
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        assert!(
            engine.moved((8.0, -15.0), after(t, 10)).is_empty(),
            "mostly up, and short of it"
        );
        assert_eq!(engine.moved((8.0, -25.0), after(t, 20)), [Step::Press(W)]);
        engine.buttons(0, after(t, 30), None);
        engine.buttons(DPI, after(t, 40), Some((0.0, 0.0)));
        assert_eq!(engine.moved((6.0, 0.0), after(t, 50)), [Step::Press(D)]);
    }

    #[test]
    fn a_stick_repeats_what_cannot_be_held_faster_the_further_it_goes() {
        let gesture = Gesture::new(None)
            .with_swipe(
                Direction::Up,
                Swipe {
                    action: VOLUME_UP,
                    repeat: false,
                    hold: true,
                    back: None,
                },
            )
            .with_step(40)
            .with_follow(false);
        let mut engine = Engine::new(BTreeMap::from([(DPI, Binding::Gesture(gesture))]));
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        assert_eq!(engine.moved((0.0, -20.0), after(t, 10)), VOLUME_UP.tap());
        assert!(engine.moved((0.0, -20.0), after(t, 300)).is_empty());
        let mut repeats = |from: u64, y: f64| {
            (from..from + 960)
                .step_by(10)
                .filter(|at| !engine.moved((0.0, y), after(t, *at)).is_empty())
                .count()
        };
        assert_eq!(repeats(310, -20.0), 4, "every 240 ms at its edge");
        assert!(repeats(1_300, -80.0) >= 14, "four times as often, far out");
        assert!(engine.moved((0.0, 0.0), after(t, 3_000)).is_empty());
        assert!(
            engine.moved((0.0, 0.0), after(t, 4_000)).is_empty(),
            "back at the centre, it stops"
        );
        assert!(engine.buttons(0, after(t, 4_010), None).is_empty());
    }

    #[test]
    fn diagonals_alone_make_any_gesture_a_stick_that_does_both_once() {
        let swipe = |action| Swipe {
            action,
            repeat: false,
            hold: false,
            back: None,
        };
        let gesture = Gesture::new(None)
            .with_swipe(Direction::Up, swipe(PLAY))
            .with_swipe(Direction::Right, swipe(NEXT))
            .with_step(40)
            .with_diagonals(true);
        let mut engine = Engine::new(BTreeMap::from([(DPI, Binding::Gesture(gesture))]));
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        assert_eq!(
            engine.moved((20.0, -20.0), after(t, 10)),
            [PLAY.tap(), NEXT.tap()].concat()
        );
        assert!(engine.moved((20.0, -20.0), after(t, 2_000)).is_empty());
    }

    #[test]
    fn on_a_diagonal_a_stick_holds_both_directions_when_set_to() {
        let Some(Binding::Gesture(stick)) = stick().bindings.remove(&DPI) else {
            panic!("a gesture");
        };
        let gesture = stick.with_diagonals(true);
        let mut engine = Engine::new(BTreeMap::from([(DPI, Binding::Gesture(gesture))]));
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        assert!(engine.moved((10.0, -10.0), after(t, 10)).is_empty());
        assert_eq!(
            engine.moved((20.0, -20.0), after(t, 20)),
            [Step::Press(W), Step::Press(D)],
            "as far out as a straight way"
        );
        assert_eq!(
            engine.moved((5.0, -40.0), after(t, 30)),
            [Step::Release(D)],
            "up, and W was never let go"
        );
        assert!(
            engine.moved((14.0, -40.0), after(t, 40)).is_empty(),
            "a little aside is still up"
        );
        assert_eq!(engine.moved((20.0, -40.0), after(t, 50)), [Step::Press(D)]);
        assert!(
            engine.moved((14.0, -40.0), after(t, 60)).is_empty(),
            "and the diagonal holds until well past its edge"
        );
        assert_eq!(
            engine.buttons(0, after(t, 70), None),
            [Step::Release(W), Step::Release(D)]
        );
    }

    #[test]
    fn coming_back_to_the_centre_lets_the_key_go() {
        let mut engine = stick();
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        assert_eq!(engine.moved((0.0, -300.0), after(t, 10)), [Step::Press(W)]);
        assert_eq!(
            engine.moved((0.0, -230.0), after(t, 20)),
            [Step::Release(W)],
            "the centre followed the hand out, so coming back is short"
        );
        assert!(
            engine.buttons(0, after(t, 30), None).is_empty(),
            "no tap after moving"
        );
    }

    #[test]
    fn a_held_key_is_let_go_when_the_bindings_change() {
        let mut engine = stick();
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        engine.moved((0.0, -40.0), after(t, 10));
        assert_eq!(engine.set_bindings(BTreeMap::new()), [Step::Release(W)]);
    }

    fn glide(steps: &[Step]) -> Vec<(GlidePhase, f64, f64)> {
        steps
            .iter()
            .filter_map(|step| match step {
                Step::Glide(frame) => Some((frame.phase, frame.progress, frame.speed)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_view_follows_the_movement_and_the_system_finishes_it() {
        let mut engine = views();
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        assert!(
            engine.moved((0.0, -4.0), after(t, 10)).is_empty(),
            "not yet: the axis is not clear"
        );
        let began = engine.moved((0.0, -40.0), after(t, 20));
        assert_eq!(
            glide(&began),
            [(GlidePhase::Began, -0.1, 0.0)],
            "up is the overview's side, a tenth of the way at 40 points"
        );
        assert_eq!(
            glide(&engine.moved((0.0, -200.0), after(t, 40))),
            [(GlidePhase::Changed, -0.5, 0.0)]
        );
        assert!(
            engine.moved((0.0, -200.0), after(t, 60)).is_empty(),
            "still: nothing new to say"
        );
        assert_eq!(
            glide(&engine.buttons(0, after(t, 80), None)),
            [(GlidePhase::Ended, -0.5, 0.0)],
            "let go: the system decides from half way and no speed"
        );
    }

    #[test]
    fn turning_back_springs_the_view_back() {
        let mut engine = views();
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        engine.moved((0.0, -40.0), after(t, 20));
        engine.moved((0.0, -200.0), after(t, 40));
        assert_eq!(
            glide(&engine.moved((0.0, -160.0), after(t, 60))),
            [(GlidePhase::Changed, -0.4, 0.0)],
            "back down closes it as far"
        );
        let released = engine.buttons(0, after(t, 80), None);
        let [(phase, progress, speed)] = glide(&released)[..] else {
            panic!("one last frame");
        };
        assert_eq!(phase, GlidePhase::Cancelled);
        assert_eq!(progress, -0.4);
        assert!(
            speed > 0.0,
            "the speed of the last move, back towards closed"
        );
    }

    #[test]
    fn a_hand_settling_one_point_back_still_lets_the_view_open() {
        let mut engine = views();
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        engine.moved((0.0, -360.0), after(t, 20));
        engine.moved((0.0, -359.0), after(t, 40));
        let released = engine.buttons(0, after(t, 60), None);
        let [(phase, _, speed)] = glide(&released)[..] else {
            panic!("one last frame");
        };
        assert_eq!(phase, GlidePhase::Ended);
        assert_eq!(speed, 0.0, "no speed back towards closed");
    }

    #[test]
    fn a_tap_that_moves_a_little_is_still_a_tap() {
        let mut engine = views();
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        assert_eq!(
            glide(&engine.moved((0.0, -10.0), after(t, 20))),
            [(GlidePhase::Began, -0.025, 0.0)],
            "the view starts to follow"
        );
        let released = engine.buttons(0, after(t, 120), None);
        assert!(matches!(
            glide(&released)[..],
            [(GlidePhase::Cancelled, _, _)]
        ));
        assert!(
            released.ends_with(&PLAY.tap()),
            "short of a step and quick: the tap, {released:?}"
        );
    }

    #[test]
    fn a_view_bound_across_follows_the_pointers_own_axis() {
        let gesture = Gesture::new(None).with_swipe(
            Direction::Left,
            Swipe {
                action: Action::System(SystemAction::Overview),
                repeat: false,
                hold: false,
                back: None,
            },
        );
        let mut engine = Engine::new(BTreeMap::from([(DPI, Binding::Gesture(gesture))]));
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        engine.moved((-40.0, 0.0), after(t, 20));
        assert_eq!(
            glide(&engine.moved((-300.0, 0.0), after(t, 40))),
            [(GlidePhase::Changed, -0.75, 0.0)],
            "left opens the overview as far as the pointer went left"
        );
        assert!(matches!(
            glide(&engine.buttons(0, after(t, 60), None))[..],
            [(GlidePhase::Ended, _, _)]
        ));
    }

    #[test]
    fn a_view_glides_only_to_the_sides_its_actions_open() {
        let swipe = |action| Swipe {
            action,
            repeat: false,
            hold: false,
            back: None,
        };
        let gesture = Gesture::new(None)
            .with_swipe(Direction::Up, swipe(Action::System(SystemAction::Overview)))
            .with_swipe(Direction::Down, swipe(VOLUME_DOWN));
        let mut engine = Engine::new(BTreeMap::from([(DPI, Binding::Gesture(gesture))]));
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        engine.moved((0.0, -40.0), after(t, 20));
        assert_eq!(
            glide(&engine.moved((0.0, 120.0), after(t, 40))),
            [(GlidePhase::Changed, 0.0, 0.0)],
            "down past the start stops at closed: down is the volume, not a view"
        );
    }

    #[test]
    fn desktops_glide_the_way_their_actions_go() {
        let swipe = |action| Swipe {
            action,
            repeat: false,
            hold: false,
            back: None,
        };
        let gesture = Gesture::new(None)
            .with_swipe(
                Direction::Left,
                swipe(Action::System(SystemAction::PreviousDesktop)),
            )
            .with_swipe(
                Direction::Right,
                swipe(Action::System(SystemAction::NextDesktop)),
            );
        let mut engine = Engine::new(BTreeMap::from([(DPI, Binding::Gesture(gesture))]));
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        let began = engine.moved((200.0, 0.0), after(t, 20));
        assert!(matches!(
            began[..],
            [Step::Glide(GlideFrame {
                axis: GlideAxis::Desktops,
                phase: GlidePhase::Began,
                ..
            })]
        ));
        assert_eq!(
            glide(&began),
            [(GlidePhase::Began, 0.5, 0.0)],
            "right is the next desktop"
        );
        assert_eq!(
            glide(&engine.moved((-600.0, 0.0), after(t, 40))),
            [(GlidePhase::Changed, -1.5, 0.0)],
            "and on past the start to the previous ones"
        );
    }

    #[test]
    fn a_swipe_that_cannot_glide_waits_for_its_step() {
        let mut engine = views();
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        assert!(engine.moved((20.0, 0.0), after(t, 20)).is_empty());
        assert_eq!(
            engine.moved((90.0, 0.0), after(t, 40)),
            NEXT.tap(),
            "the next track, at a full step"
        );
    }

    #[test]
    fn without_following_a_view_opens_at_its_step() {
        let mut engine = views();
        if let Some(Binding::Gesture(gesture)) = engine.bindings.get_mut(&DPI) {
            gesture.follow = false;
        }
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        assert!(engine.moved((0.0, -40.0), after(t, 20)).is_empty());
        assert_eq!(
            engine.moved((0.0, -90.0), after(t, 40)),
            Action::System(SystemAction::Overview).tap()
        );
    }

    #[test]
    fn a_glide_cut_short_springs_back() {
        let mut engine = views();
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        engine.moved((0.0, -200.0), after(t, 20));
        assert!(matches!(
            glide(&engine.set_bindings(BTreeMap::new()))[..],
            [(GlidePhase::Cancelled, _, _)]
        ));
        let mut engine = views();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        engine.moved((0.0, -200.0), after(t, 20));
        assert!(matches!(
            glide(&engine.moved((0.0, -300.0), t + GESTURE_LIMIT))[..],
            [(GlidePhase::Cancelled, _, _)]
        ));
    }

    #[test]
    fn coming_back_to_the_start_closes_what_the_swipe_opened() {
        const OVERVIEW: Action = Action::System(SystemAction::Overview);
        let mut engine = peek(Some(crate::binding::Back::Again));
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        assert_eq!(engine.moved((0.0, -50.0), after(t, 20)), OVERVIEW.tap());
        assert!(
            engine.moved((0.0, -25.0), after(t, 40)).is_empty(),
            "not yet within half a step"
        );
        assert_eq!(engine.moved((0.0, -10.0), after(t, 60)), OVERVIEW.tap());
        assert_eq!(
            engine.moved((0.0, -60.0), after(t, 80)),
            OVERVIEW.tap(),
            "and it can swipe again"
        );
        assert!(
            engine.buttons(0, after(t, 100), None).is_empty(),
            "a swipe and back is not a tap"
        );
    }

    #[test]
    fn coming_back_can_do_another_action_or_nothing() {
        let mut other = peek(Some(crate::binding::Back::Action(VOLUME_DOWN)));
        let mut nothing = peek(None);
        let t = Instant::now();
        for engine in [&mut other, &mut nothing] {
            engine.buttons(DPI, t, Some((0.0, 0.0)));
            engine.moved((0.0, -50.0), after(t, 20));
        }
        assert_eq!(other.moved((0.0, 0.0), after(t, 40)), VOLUME_DOWN.tap());
        assert!(nothing.moved((0.0, 0.0), after(t, 40)).is_empty());
    }

    #[test]
    fn a_gestures_own_step_sets_how_far_each_step_travels() {
        let gesture = Gesture::new(None)
            .with_swipe(
                Direction::Right,
                Swipe {
                    action: VOLUME_UP,
                    repeat: true,
                    hold: false,
                    back: None,
                },
            )
            .with_step(100);
        let mut engine = Engine::default();
        engine.set_bindings(BTreeMap::from([(DPI, Binding::Gesture(gesture))]));
        let t = Instant::now();
        engine.buttons(DPI, t, Some((0.0, 0.0)));
        assert!(
            engine.moved((60.0, 0.0), after(t, 20)).is_empty(),
            "short of a step"
        );
        assert_eq!(engine.moved((100.0, 0.0), after(t, 40)), VOLUME_UP.tap());
        assert!(engine.moved((160.0, 0.0), after(t, 60)).is_empty());
        assert_eq!(
            engine.moved((210.0, 0.0), after(t, 80)),
            VOLUME_UP.tap(),
            "without letting go, step after step"
        );
    }

    #[test]
    fn a_held_gesture_stops_following_after_its_limit() {
        let mut engine = media_gesture();
        let t = Instant::now();
        engine.buttons(DPI, t, Some((100.0, 100.0)));
        assert!(engine.moved((300.0, 100.0), t + GESTURE_LIMIT).is_empty());
    }

    #[test]
    fn a_gesture_without_a_starting_pointer_takes_the_first_one() {
        let mut engine = media_gesture();
        let t = Instant::now();
        engine.buttons(DPI, t, None);
        assert!(engine.moved((100.0, 100.0), after(t, 10)).is_empty());
        assert_eq!(engine.moved((150.0, 100.0), after(t, 20)), NEXT.tap());
    }

    #[test]
    fn a_plain_binding_is_held_with_its_control() {
        let mut engine = Engine::new(BTreeMap::from([(DPI, Binding::Hold(NEXT_SPACE))]));
        let t = Instant::now();
        assert_eq!(engine.buttons(DPI, t, None), [Step::Press(NEXT_SPACE)]);
        assert!(
            engine.buttons(DPI, after(t, 10), None).is_empty(),
            "holding changes nothing"
        );
        assert_eq!(
            engine.buttons(0, after(t, 20), None),
            [Step::Release(NEXT_SPACE)]
        );
    }

    #[test]
    fn a_settled_binding_presses_once_per_flick() {
        let settle = Duration::from_millis(300);
        let mut engine = Engine::new(BTreeMap::from([(
            WHEEL_UP,
            Binding::Settle {
                action: NEXT_SPACE,
                settle,
            },
        )]));
        let t = Instant::now();
        let mut flick = |ms| {
            let mut steps = engine.buttons(WHEEL_UP, after(t, ms), None);
            steps.extend(engine.buttons(0, after(t, ms), None));
            steps
        };
        assert_eq!(flick(0), NEXT_SPACE.tap());
        assert!(flick(40).is_empty(), "the same spin");
        assert!(flick(80).is_empty(), "still spinning");
        assert_eq!(
            flick(500),
            NEXT_SPACE.tap(),
            "a new flick after the wheel was still"
        );
    }

    #[test]
    fn new_assignments_release_what_was_held() {
        let mut engine = Engine::new(BTreeMap::from([(DPI, Binding::Hold(NEXT_SPACE))]));
        engine.buttons(DPI, Instant::now(), None);
        assert_eq!(
            engine.set_bindings(BTreeMap::new()),
            [Step::Release(NEXT_SPACE)]
        );
        assert!(engine.buttons(0, Instant::now(), None).is_empty());
    }

    #[test]
    fn an_unassigned_control_does_nothing() {
        let mut engine = media_gesture();
        let t = Instant::now();
        assert!(engine.buttons(WHEEL_UP, t, None).is_empty());
        assert!(engine.buttons(0, after(t, 10), None).is_empty());
    }
}
