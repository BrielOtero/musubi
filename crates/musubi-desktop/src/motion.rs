//! Eased values that change target from where they are, so a second click never jumps back.
//! Each takes under 300 ms. What responds eases out and what travels eases in and out; none
//! only eases in, which would delay the moment the eye is on.

use std::{
    collections::HashMap,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

/// A CSS timing curve: a cubic Bézier from (0, 0) to (1, 1) through two control points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
}

/// For what appears or answers a click: quick at once, gentle as it settles.
pub const EASE_OUT: Curve = Curve::new(0.23, 1.0, 0.32, 1.0);
/// For what travels across the screen, like a tab's highlight.
pub const EASE_IN_OUT: Curve = Curve::new(0.77, 0.0, 0.175, 1.0);
/// A soft ease-out for fades and for the light that crosses the window after an update,
/// which `EASE_OUT` would throw most of the way at once.
pub const SOFT_OUT: Curve = Curve::new(0.25, 0.1, 0.35, 1.0);
/// Runs a little past its end and settles back, for the onigiri's hop.
pub const OVERSHOOT: Curve = Curve::new(0.34, 1.56, 0.64, 1.0);

/// How far along a quick spring is, 0 to 1, `seconds` after it lets go: stiffness 500,
/// damping 25 and mass 1, so it passes its mark by about 12 % and settles within
/// `SPRING_SETTLES`.
pub fn quick_spring(seconds: f32) -> f32 {
    const STIFFNESS: f32 = 500.0;
    const DAMPING: f32 = 25.0;
    if seconds <= 0.0 {
        return 0.0;
    }
    let natural = STIFFNESS.sqrt();
    let ratio = DAMPING / (2.0 * natural);
    let damped = natural * (1.0 - ratio * ratio).sqrt();
    let decay = (-ratio * natural * seconds).exp();
    1.0 - decay * ((damped * seconds).cos() + ratio * natural / damped * (damped * seconds).sin())
}

pub const SPRING_SETTLES: Duration = Duration::from_millis(500);

impl Curve {
    pub const fn new(x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        Self { x1, y1, x2, y2 }
    }

    /// The curve's progress at `x` of the time, both from 0 to 1.
    pub fn at(self, x: f32) -> f32 {
        if x <= 0.0 {
            return 0.0;
        }
        if x >= 1.0 {
            return 1.0;
        }
        bezier(self.solve(x), self.y1, self.y2)
    }

    /// The curve parameter whose x is `x`: Newton's method, with bisection where the
    /// slope is too flat for it.
    fn solve(self, x: f32) -> f32 {
        let mut t = x;
        for _ in 0..8 {
            let error = bezier(t, self.x1, self.x2) - x;
            if error.abs() < 1e-5 {
                return t;
            }
            let slope = slope(t, self.x1, self.x2);
            if slope.abs() < 1e-6 {
                break;
            }
            t -= error / slope;
        }
        let (mut low, mut high) = (0.0, 1.0);
        t = x;
        for _ in 0..30 {
            let value = bezier(t, self.x1, self.x2);
            if (value - x).abs() < 1e-5 {
                break;
            }
            if value < x {
                low = t;
            } else {
                high = t;
            }
            t = (low + high) / 2.0;
        }
        t
    }
}

fn bezier(t: f32, p1: f32, p2: f32) -> f32 {
    let u = 1.0 - t;
    3.0 * u * u * t * p1 + 3.0 * u * t * t * p2 + t * t * t
}

fn slope(t: f32, p1: f32, p2: f32) -> f32 {
    let u = 1.0 - t;
    3.0 * u * u * p1 + 6.0 * u * t * (p2 - p1) + 3.0 * t * t * (1.0 - p2)
}

/// A value on its way from one target to another.
#[derive(Clone, Copy, Debug)]
pub struct Tween {
    from: f32,
    to: f32,
    start: Instant,
    duration: Duration,
    curve: Curve,
}

impl Tween {
    pub fn settled(value: f32, now: Instant) -> Self {
        Self {
            from: value,
            to: value,
            start: now,
            duration: Duration::ZERO,
            curve: EASE_OUT,
        }
    }

    pub fn value(&self, now: Instant) -> f32 {
        if self.duration.is_zero() {
            return self.to;
        }
        let x =
            now.saturating_duration_since(self.start).as_secs_f32() / self.duration.as_secs_f32();
        self.from + (self.to - self.from) * self.curve.at(x)
    }

    pub fn is_running(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) < self.duration
    }

    /// Heads for `to` from wherever the value is now.
    pub fn retarget(&mut self, to: f32, now: Instant, duration: Duration, curve: Curve) {
        if to == self.to {
            return;
        }
        self.from = self.value(now);
        self.to = to;
        self.start = now;
        self.duration = duration;
        self.curve = curve;
    }
}

/// A motion's durations and curve: rising and falling differ, since what leaves goes
/// faster than what arrives.
pub struct Timing {
    pub rising: Duration,
    pub falling: Duration,
    pub curve: Curve,
    /// Movement rather than a fade, which Reduce Motion skips.
    pub moves: bool,
}

impl Timing {
    pub const fn new(ms: u64, curve: Curve) -> Self {
        Self::asymmetric(ms, ms, curve)
    }

    pub const fn asymmetric(rising_ms: u64, falling_ms: u64, curve: Curve) -> Self {
        Self {
            rising: Duration::from_millis(rising_ms),
            falling: Duration::from_millis(falling_ms),
            curve,
            moves: true,
        }
    }

    pub const fn fade(self) -> Self {
        Self {
            moves: false,
            ..self
        }
    }
}

/// Every eased value in a window, by name, read once per frame.
pub struct Motions<K> {
    tweens: HashMap<K, Tween>,
    now: Instant,
    busy: bool,
}

impl<K: std::hash::Hash + Eq> Motions<K> {
    pub fn new() -> Self {
        Self {
            tweens: HashMap::new(),
            now: Instant::now(),
            busy: false,
        }
    }

    /// Starts a frame. Returns whether the last one left anything moving, so the window
    /// knows to draw another.
    pub fn frame(&mut self, now: Instant) -> bool {
        self.now = now;
        std::mem::take(&mut self.busy)
    }

    /// When the frame started, for motion timed outside these tweens to read the same moment.
    pub fn now(&self) -> Instant {
        self.now
    }

    /// Marks the frame as moving, for motion timed outside these tweens.
    pub fn keep_busy(&mut self) {
        self.busy = true;
    }

    /// Whether anything read this frame is still moving.
    pub fn is_busy(&self) -> bool {
        self.busy
    }

    /// The value for `key` heading to `target`. A key seen for the first time starts at
    /// its target, so nothing animates when the window first opens.
    pub fn follow(&mut self, key: K, target: f32, timing: &Timing) -> f32 {
        let now = self.now;
        let tween = self
            .tweens
            .entry(key)
            .or_insert_with(|| Tween::settled(target, now));
        let rising = target > tween.value(now);
        let duration = if timing.moves && reduced() {
            Duration::ZERO
        } else if rising {
            timing.rising
        } else {
            timing.falling
        };
        tween.retarget(target, now, duration, timing.curve);
        self.busy |= tween.is_running(now);
        tween.value(now)
    }
}

static REDUCED: AtomicBool = AtomicBool::new(false);

/// Whether the person asked the system for less motion.
pub fn reduced() -> bool {
    REDUCED.load(Ordering::Relaxed)
}

pub fn refresh_reduced() {
    // Tests share this, and the computer they run on may reduce motion, as GitHub's Macs do.
    if !cfg!(test) {
        REDUCED.store(system_reduces_motion(), Ordering::Relaxed);
    }
}

#[cfg(target_os = "macos")]
fn system_reduces_motion() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

#[cfg(not(target_os = "macos"))]
fn system_reduces_motion() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_quick_spring_rises_past_its_mark_and_settles() {
        assert_eq!(quick_spring(0.0), 0.0);
        let peak = (1..60)
            .map(|ms| quick_spring(ms as f32 / 200.0))
            .fold(0.0, f32::max);
        assert!((1.08..1.16).contains(&peak), "about 12 % past: {peak}");
        let settled = quick_spring(SPRING_SETTLES.as_secs_f32());
        assert!((settled - 1.0).abs() < 0.02, "settled by then: {settled}");
    }

    #[test]
    fn curves_start_at_zero_end_at_one_and_never_go_back() {
        for curve in [EASE_OUT, EASE_IN_OUT, SOFT_OUT] {
            assert_eq!(curve.at(0.0), 0.0);
            assert_eq!(curve.at(1.0), 1.0);
            let mut last = 0.0;
            for step in 1..=100 {
                let value = curve.at(step as f32 / 100.0);
                assert!(value >= last - 1e-4, "{curve:?} goes back at {step}");
                last = value;
            }
        }
    }

    #[test]
    fn the_overshoot_runs_past_its_end_and_settles_back() {
        let peak = (1..100)
            .map(|step| OVERSHOOT.at(step as f32 / 100.0))
            .fold(0.0, f32::max);
        assert!(peak > 1.05, "{peak}");
        assert_eq!(OVERSHOOT.at(1.0), 1.0);
    }

    /// Reference values from a separate bisection of the same Bézier curves.
    #[test]
    fn curves_match_their_css_definitions() {
        for (curve, x, expected) in [
            (EASE_OUT, 0.1, 0.398),
            (EASE_OUT, 0.3, 0.843),
            (EASE_OUT, 0.5, 0.966),
            (EASE_IN_OUT, 0.1, 0.006),
            (EASE_IN_OUT, 0.3, 0.086),
            (EASE_IN_OUT, 0.5, 0.596),
        ] {
            let value = curve.at(x);
            assert!(
                (value - expected).abs() < 0.003,
                "{curve:?} at {x}: {value}"
            );
        }
    }

    #[test]
    fn a_retargeted_tween_carries_on_from_where_it_is() {
        let start = Instant::now();
        let mut tween = Tween::settled(0.0, start);
        tween.retarget(1.0, start, Duration::from_millis(200), EASE_IN_OUT);
        let midway = start + Duration::from_millis(100);
        let there = tween.value(midway);
        assert!(there > 0.3 && there < 0.7, "{there}");
        tween.retarget(0.0, midway, Duration::from_millis(200), EASE_IN_OUT);
        assert!((tween.value(midway) - there).abs() < 1e-6, "no jump");
        assert_eq!(tween.value(midway + Duration::from_millis(200)), 0.0);
        assert!(!tween.is_running(midway + Duration::from_millis(200)));
    }

    #[test]
    fn a_new_key_starts_at_its_target_and_a_change_animates() {
        let start = Instant::now();
        let mut motions = Motions::new();
        let timing = Timing::asymmetric(200, 100, EASE_OUT);
        motions.frame(start);
        assert_eq!(motions.follow("toggle", 1.0, &timing), 1.0);
        assert!(!motions.is_busy());
        motions.frame(start + Duration::from_millis(10));
        let leaving = motions.follow("toggle", 0.0, &timing);
        assert_eq!(leaving, 1.0, "starts where it was");
        assert!(motions.is_busy());
        assert!(motions.frame(start + Duration::from_millis(120)));
        assert_eq!(
            motions.follow("toggle", 0.0, &timing),
            0.0,
            "falls in 100 ms"
        );
    }
}
