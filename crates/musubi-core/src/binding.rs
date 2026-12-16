use std::time::Duration;

use crate::action::Action;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binding {
    /// Held down for as long as the control is.
    Hold(Action),
    /// Pressed once, then not again until the control has been still for `settle`. A wheel
    /// reports every step, so this turns a flick into one action.
    Settle {
        action: Action,
        settle: Duration,
    },
    Gesture(Gesture),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gesture {
    /// A quick press without movement.
    pub tap: Option<Action>,
    swipes: [Option<Swipe>; 4],
    /// In points of pointer travel: the movement that makes a swipe, and each further step
    /// of a repeating one. Smaller is more sensitive.
    pub step: u16,
    /// The directions with a step of their own, in place of `step`.
    steps: [Option<u16>; 4],
    /// Views and desktops follow the movement, as on a trackpad, where the system can animate
    /// them; otherwise they open once a swipe's distance is reached.
    pub follow: bool,
    pub latch: Latch,
    /// Between two directions both act, as a game's keys take to walk diagonally; otherwise
    /// only the nearer. It makes the gesture a stick (`Gesture::steers`).
    pub diagonals: bool,
}

/// What keeps a gesture on once its control is let go, until the control is pressed again.
/// Holding the control and moving works the same with any of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Latch {
    /// Nothing: it lasts while the control is held.
    #[default]
    Held,
    /// A quick press without movement, in place of the gesture's tap.
    Tap,
    /// A longer press without movement; a quick one is still the tap.
    LongPress,
}

impl Default for Gesture {
    fn default() -> Self {
        Self::new(None)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Swipe {
    pub action: Action,
    /// Pressed again for every further step of movement, like a volume slider. Kept as
    /// set, and ignored for an action that does not repeat or a held swipe.
    pub repeat: bool,
    /// Goes on while the pointer points this way (`Gesture::steers`): a key stays down, and
    /// what cannot be held repeats. Kept as set; ignored for an action that does neither.
    pub hold: bool,
    pub back: Option<Back>,
}

impl Swipe {
    pub fn holding(&self) -> bool {
        self.hold && self.can_hold()
    }

    pub fn can_hold(&self) -> bool {
        self.action.holds() || self.action.repeats()
    }

    /// In a stick, whether it goes on while pointed at: one set to repeat does too.
    pub fn goes_on(&self) -> bool {
        self.can_hold() && (self.hold || self.repeat)
    }

    pub fn repeating(&self) -> bool {
        self.repeat && !self.holding() && self.action.repeats()
    }

    /// What coming back does, for a swipe that fires once: a repeating swipe already steps
    /// back the other way, and a held one lets go.
    pub fn coming_back(&self) -> Option<Action> {
        if self.repeating() || self.holding() {
            return None;
        }
        match self.back? {
            Back::Again => Some(self.action),
            Back::Action(action) => Some(action),
        }
    }
}

/// What coming back to where a swipe started does, the control still held: a view the swipe
/// opened can close again, so a held control peeks at it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Back {
    /// The swipe's own action again.
    Again,
    Action(Action),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

impl Direction {
    pub const ALL: [Direction; 4] = [
        Direction::Up,
        Direction::Down,
        Direction::Left,
        Direction::Right,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Direction::Up => "up",
            Direction::Down => "down",
            Direction::Left => "left",
            Direction::Right => "right",
        }
    }
}

impl Gesture {
    /// Some direction holds or diagonals count, so the whole gesture works as a stick
    /// (`Track::steer`): no glides, steps or coming back.
    pub fn steers(&self) -> bool {
        self.diagonals || self.swipes.iter().flatten().any(Swipe::holding)
    }

    /// A step's travel unless set, in points: enough that a hand resting on the mouse does
    /// not swipe, and 40 stepped too eagerly on an accelerated pointer.
    pub const STEP: u16 = 80;
    pub const STEP_RANGE: (u16, u16) = (5, 400);

    pub fn new(tap: Option<Action>) -> Self {
        Self {
            tap,
            swipes: [None; 4],
            step: Self::STEP,
            steps: [None; 4],
            follow: true,
            latch: Latch::Held,
            diagonals: false,
        }
    }

    pub fn with_diagonals(mut self, diagonals: bool) -> Self {
        self.diagonals = diagonals;
        self
    }

    pub fn with_latch(mut self, latch: Latch) -> Self {
        self.latch = latch;
        self
    }

    pub fn with_follow(mut self, follow: bool) -> Self {
        self.follow = follow;
        self
    }

    pub fn with_step(mut self, step: u16) -> Self {
        self.step = step.clamp(Self::STEP_RANGE.0, Self::STEP_RANGE.1);
        self
    }

    /// The step `direction` takes: its own, else the gesture's.
    pub fn step_of(&self, direction: Direction) -> u16 {
        self.own_step(direction).unwrap_or(self.step)
    }

    pub fn own_step(&self, direction: Direction) -> Option<u16> {
        self.steps[direction as usize]
    }

    /// Some direction does not take the gesture's step.
    pub fn has_own_steps(&self) -> bool {
        self.steps.iter().any(Option::is_some)
    }

    /// `None` gives `direction` the gesture's step again.
    pub fn with_own_step(mut self, direction: Direction, step: Option<u16>) -> Self {
        let (least, most) = Self::STEP_RANGE;
        self.steps[direction as usize] = step.map(|step| step.clamp(least, most));
        self
    }

    pub fn swipe(&self, direction: Direction) -> Option<Swipe> {
        self.swipes[direction as usize]
    }

    pub fn with_swipe(mut self, direction: Direction, swipe: Swipe) -> Self {
        self.swipes[direction as usize] = Some(swipe);
        self
    }

    pub fn with_tap(mut self, tap: Option<Action>) -> Self {
        self.tap = tap;
        self
    }

    pub fn without_swipe(mut self, direction: Direction) -> Self {
        self.swipes[direction as usize] = None;
        self
    }

    pub fn is_empty(&self) -> bool {
        self.tap.is_none() && self.swipes.iter().all(Option::is_none)
    }
}

impl Binding {
    pub fn label(&self) -> String {
        match self {
            Binding::Hold(action) => action.label(),
            Binding::Settle { action, .. } => format!("{} · once per flick", action.label()),
            Binding::Gesture(_) => "Gestures".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::MouseButton;

    const PLAY: Action = Action::Media(0xcd);
    const UP: Swipe = Swipe {
        action: Action::Media(0xe9),
        repeat: true,
        hold: false,
        back: None,
    };

    #[test]
    fn each_direction_keeps_its_own_swipe() {
        let gesture = Gesture::new(None).with_swipe(Direction::Up, UP);
        assert_eq!(gesture.swipe(Direction::Up), Some(UP));
        for direction in [Direction::Down, Direction::Left, Direction::Right] {
            assert_eq!(gesture.swipe(direction), None, "{direction:?}");
        }
    }

    #[test]
    fn clearing_a_swipe_or_the_tap_leaves_the_rest() {
        let gesture = Gesture::new(Some(PLAY))
            .with_swipe(Direction::Up, UP)
            .with_swipe(Direction::Left, UP);
        let without_up = gesture.without_swipe(Direction::Up);
        assert_eq!(without_up.swipe(Direction::Up), None);
        assert_eq!(without_up.swipe(Direction::Left), Some(UP));
        assert_eq!(without_up.tap, Some(PLAY));
        assert_eq!(gesture.with_tap(None).swipe(Direction::Up), Some(UP));
    }

    #[test]
    fn a_gesture_is_empty_only_with_nothing_assigned() {
        assert!(Gesture::new(None).is_empty());
        assert!(!Gesture::new(Some(PLAY)).is_empty());
        assert!(
            !Gesture::new(None)
                .with_swipe(Direction::Down, UP)
                .is_empty()
        );
        assert!(
            Gesture::new(Some(PLAY))
                .with_tap(None)
                .with_swipe(Direction::Down, UP)
                .without_swipe(Direction::Down)
                .is_empty()
        );
    }

    #[test]
    fn a_new_swipe_replaces_the_old_one_in_that_direction() {
        let other = Swipe {
            action: Action::Click(MouseButton::Back),
            repeat: false,
            hold: false,
            back: None,
        };
        let gesture = Gesture::new(None)
            .with_swipe(Direction::Right, UP)
            .with_swipe(Direction::Right, other);
        assert_eq!(gesture.swipe(Direction::Right), Some(other));
    }

    #[test]
    fn labels_say_what_each_binding_does() {
        assert_eq!(Binding::Hold(PLAY).label(), PLAY.label());
        assert_eq!(
            Binding::Settle {
                action: PLAY,
                settle: Duration::from_millis(300)
            }
            .label(),
            format!("{} · once per flick", PLAY.label())
        );
        assert_eq!(
            Binding::Gesture(Gesture::new(Some(PLAY))).label(),
            "Gestures"
        );
    }

    #[test]
    fn directions_are_listed_once_each_with_names() {
        let names: Vec<_> = Direction::ALL
            .iter()
            .map(|direction| direction.name())
            .collect();
        let mut unique = names.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), 4, "{names:?}");
    }
}
