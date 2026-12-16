//! How Musubi changes mouse-wheel scrolling: direction per axis, and smoothing where each
//! notch moves at least a step, times a speed, and glides there a share of the way each
//! frame. Wheels only: trackpads and other continuous scrolling keep the system's behaviour.

use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Scrolling {
    /// For every app not listed in `apps`.
    #[serde(flatten)]
    pub feel: Feel,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub apps: Vec<AppScrolling>,
}

/// An app scrolled its own way.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppScrolling {
    /// The app's executable, as macOS names the process a wheel event goes to.
    pub path: String,
    pub name: String,
    /// `None` leaves the app's scrolling to the system.
    pub feel: Option<Feel>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Feel {
    /// Apart from the trackpad's natural scrolling.
    pub reverse_vertical: bool,
    pub reverse_horizontal: bool,
    #[serde(alias = "smooth")]
    pub smooth_vertical: bool,
    pub smooth_horizontal: bool,
    /// In pixels: a smoothed notch moves at least this far.
    pub step: f64,
    /// The Speed setting: a smoothed notch's distance is multiplied by this.
    pub gain: f64,
    /// From 0 to 5: how long a smoothed notch glides, longer as it grows.
    pub duration: f64,
    /// Held while scrolling: smoothed notches go `DASH` times as far.
    pub dash: Hold,
    /// Held: the vertical wheel scrolls sideways.
    pub toggle: Hold,
    /// Held: no smoothing.
    pub block: Hold,
}

impl Default for Feel {
    /// Step, gain and duration are the defaults of the smoothing model Musubi follows.
    /// Nothing changes until a switch is on.
    fn default() -> Self {
        Self {
            reverse_vertical: false,
            reverse_horizontal: false,
            smooth_vertical: false,
            smooth_horizontal: false,
            step: 33.6,
            gain: 2.7,
            duration: 4.35,
            dash: Hold::None,
            toggle: Hold::None,
            block: Hold::None,
        }
    }
}

/// A modifier key held while scrolling.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Hold {
    #[default]
    None,
    Shift,
    Control,
    Option,
    Command,
}

impl Hold {
    pub const ALL: [Hold; 5] = [
        Hold::None,
        Hold::Shift,
        Hold::Control,
        Hold::Option,
        Hold::Command,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Hold::None => "None",
            Hold::Shift => "Shift",
            Hold::Control => "Control",
            Hold::Option => "Option",
            Hold::Command => "Command",
        }
    }
}

impl Feel {
    pub const STEP: (f64, f64) = (1.0, 100.0);
    pub const GAIN: (f64, f64) = (1.0, 10.0);
    pub const DURATION: (f64, f64) = (0.0, 5.0);
    /// How many times as far a smoothed notch goes with `dash` held.
    pub const DASH: f64 = 5.0;

    pub fn changes_anything(&self) -> bool {
        self.reverse_vertical
            || self.reverse_horizontal
            || self.smooth_vertical
            || self.smooth_horizontal
            || self.toggle != Hold::None
    }

    pub fn sign(&self, horizontal: bool) -> f64 {
        let reverse = if horizontal {
            self.reverse_horizontal
        } else {
            self.reverse_vertical
        };
        if reverse { -1.0 } else { 1.0 }
    }

    /// A smoothed notch's distance, already turned: at least `step` in its direction, times
    /// the gain and the dash.
    pub fn notch(&self, pixels: f64, dash: bool) -> f64 {
        if pixels == 0.0 {
            return 0.0;
        }
        let amplification = if dash { Self::DASH } else { 1.0 };
        pixels.signum() * pixels.abs().max(self.step) * self.gain * amplification
    }

    /// The share of what is left that one 60 Hz frame glides: 5.2 is `DURATION`'s top plus
    /// 0.2, so it never reaches 0.
    pub fn transition(&self) -> f64 {
        1.0 - (self.duration.clamp(Self::DURATION.0, Self::DURATION.1) / 5.2).sqrt()
    }
}

impl Scrolling {
    /// The feel for the app at `path`, or `None` when that app keeps the system's scrolling.
    pub fn feel_for(&self, path: &str) -> Option<&Feel> {
        match self.apps.iter().find(|app| app.path == path) {
            Some(app) => app.feel.as_ref(),
            None => Some(&self.feel),
        }
    }

    /// Whether wheel events need watching at all.
    pub fn changes_anything(&self) -> bool {
        self.feel.changes_anything()
            || self
                .apps
                .iter()
                .any(|app| app.feel.is_some_and(|feel| feel.changes_anything()))
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// What is left of smoothed notches, eased out a share each frame, per axis (vertical,
/// horizontal). A notch the same way as what is left adds to it; one the other way starts
/// over from it.
#[derive(Debug, Default)]
pub struct Glide {
    target: [f64; 2],
    done: [f64; 2],
    /// The share of what is left that a 60 Hz frame covers, from the last notch's feel.
    transition: f64,
}

impl Glide {
    /// Within this many pixels of the target, the glide ends there.
    const DEAD_ZONE: f64 = 1.0;
    const REFERENCE_FRAME: f64 = 1.0 / 60.0;

    pub const fn new() -> Self {
        Self {
            target: [0.0, 0.0],
            done: [0.0, 0.0],
            transition: 0.0,
        }
    }

    pub fn add(&mut self, notch: [f64; 2], transition: f64) {
        self.transition = transition;
        for (axis, distance) in notch.into_iter().enumerate() {
            if distance == 0.0 {
                continue;
            }
            let left = self.target[axis] - self.done[axis];
            if left * distance > 0.0 {
                self.target[axis] += distance;
            } else {
                self.target[axis] = distance;
                self.done[axis] = 0.0;
            }
        }
    }

    pub fn moving(&self) -> bool {
        (0..2).any(|axis| self.target[axis] != self.done[axis])
    }

    /// The pixels to scroll this frame, `elapsed` after the last: the same share of what is
    /// left over the same time whatever the frame rate, and the rest once inside the dead
    /// zone.
    pub fn frame(&mut self, elapsed: Duration) -> [f64; 2] {
        let frames = elapsed.as_secs_f64() / Self::REFERENCE_FRAME;
        let share = if self.transition >= 1.0 {
            1.0
        } else {
            -((1.0 - self.transition).ln() * frames).exp_m1()
        };
        [0, 1].map(|axis| {
            let left = self.target[axis] - self.done[axis];
            let step = if left.abs() <= Self::DEAD_ZONE {
                left
            } else {
                left * share
            };
            self.done[axis] += step;
            if (self.target[axis] - self.done[axis]).abs() < f64::EPSILON {
                self.target[axis] = 0.0;
                self.done[axis] = 0.0;
            }
            step
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn smooth() -> Feel {
        Feel {
            smooth_vertical: true,
            smooth_horizontal: true,
            ..Feel::default()
        }
    }

    /// Frames of `elapsed` until the glide stops, summed per axis.
    fn run_out(glide: &mut Glide, elapsed: Duration) -> ([f64; 2], usize) {
        let mut total = [0.0, 0.0];
        let mut frames = 0;
        while glide.moving() && frames < 10_000 {
            let step = glide.frame(elapsed);
            total[0] += step[0];
            total[1] += step[1];
            frames += 1;
        }
        (total, frames)
    }

    #[test]
    fn the_default_changes_nothing_and_smooths_with_the_model_defaults() {
        let scrolling = Scrolling::default();
        assert!(!scrolling.changes_anything());
        assert_eq!(
            (
                scrolling.feel.step,
                scrolling.feel.gain,
                scrolling.feel.duration
            ),
            (33.6, 2.7, 4.35)
        );
    }

    #[test]
    fn a_notch_moves_at_least_a_step_times_the_gain() {
        let feel = smooth();
        assert_eq!(feel.notch(10.0, false), 33.6 * 2.7);
        assert_eq!(feel.notch(-50.0, false), -50.0 * 2.7);
        assert_eq!(feel.notch(10.0, true), 33.6 * 2.7 * Feel::DASH);
        assert_eq!(feel.notch(0.0, true), 0.0);
    }

    #[test]
    fn duration_sets_the_share_a_frame_covers() {
        let feel = |duration| Feel {
            duration,
            ..smooth()
        };
        // 1 - sqrt(3.9 / 5.2) and 1 - sqrt(4.35 / 5.2), rounded as the model's own demo shows
        // them.
        assert!((feel(3.9).transition() - 0.134).abs() < 0.001);
        assert!((feel(4.35).transition() - 0.085).abs() < 0.001);
        assert_eq!(feel(0.0).transition(), 1.0);
        assert!(feel(9.0).transition() > 0.0, "clamped to 5");
    }

    #[test]
    fn a_glide_covers_exactly_its_notches_and_ends() {
        let mut glide = Glide::new();
        glide.add([100.0, -40.0], smooth().transition());
        glide.add([50.0, 0.0], smooth().transition());
        let (total, frames) = run_out(&mut glide, Duration::from_secs_f64(1.0 / 60.0));
        assert!((total[0] - 150.0).abs() < 1e-9 && (total[1] + 40.0).abs() < 1e-9);
        assert!(frames > 10, "it glides over several frames: {frames}");
    }

    #[test]
    fn a_notch_the_other_way_starts_over() {
        let mut glide = Glide::new();
        glide.add([100.0, 0.0], 0.2);
        glide.frame(Duration::from_secs_f64(1.0 / 60.0));
        glide.add([-30.0, 0.0], 0.2);
        let (total, _) = run_out(&mut glide, Duration::from_secs_f64(1.0 / 60.0));
        assert!((total[0] + 30.0).abs() < 1e-9, "{total:?}");
    }

    #[test]
    fn the_same_time_covers_the_same_share_at_any_frame_rate() {
        let at = |hz: f64| {
            let mut glide = Glide::new();
            glide.add([1000.0, 0.0], 0.134);
            let frame = Duration::from_secs_f64(1.0 / hz);
            (0..(hz / 10.0) as usize)
                .map(|_| glide.frame(frame)[0])
                .sum::<f64>()
        };
        assert!(
            (at(60.0) - at(120.0)).abs() < 1.0,
            "{} {}",
            at(60.0),
            at(120.0)
        );
    }

    #[test]
    fn an_app_listed_scrolls_its_own_way_or_not_at_all() {
        let own = Feel {
            gain: 5.0,
            ..smooth()
        };
        let scrolling = Scrolling {
            feel: smooth(),
            apps: vec![
                AppScrolling {
                    path: "/Applications/Editor.app/Contents/MacOS/Editor".into(),
                    name: "Editor".into(),
                    feel: Some(own),
                },
                AppScrolling {
                    path: "/Applications/Game.app/Contents/MacOS/Game".into(),
                    name: "Game".into(),
                    feel: None,
                },
            ],
        };
        assert_eq!(
            scrolling.feel_for("/Applications/Editor.app/Contents/MacOS/Editor"),
            Some(&own)
        );
        assert_eq!(
            scrolling.feel_for("/Applications/Game.app/Contents/MacOS/Game"),
            None
        );
        assert_eq!(scrolling.feel_for("/System/Finder"), Some(&scrolling.feel));
    }

    #[test]
    fn an_older_file_keeps_its_direction_and_smoothing() {
        let old: Scrolling = serde_json::from_str(
            r#"{"speed": 200, "reverseVertical": true, "smooth": true, "acceleration": true}"#,
        )
        .expect("parses");
        assert!(old.feel.reverse_vertical && old.feel.smooth_vertical);
        assert_eq!(
            old.feel.gain,
            Feel::default().gain,
            "the old percentage is not a gain"
        );
    }
}
