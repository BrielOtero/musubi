use crate::command::Command;

/// A pointer position in global screen points, y growing downward.
pub type Point = (f64, f64);

/// The modifier bits `Action::Key` takes, as assignments store them.
pub mod modifier {
    pub const CONTROL: u8 = 1;
    pub const SHIFT: u8 = 2;
    pub const OPTION: u8 = 4;
    pub const COMMAND: u8 = 8;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// A HID keyboard usage and its `modifier` bits.
    Key {
        usage: u8,
        modifiers: u8,
    },
    /// A media key, by its HID consumer usage.
    Media(u16),
    Click(MouseButton),
    /// One notch of a wheel.
    Scroll(ScrollDirection),
    /// Something the desktop itself does, carried out the system's own way.
    System(SystemAction),
    /// Something every app understands, pressed with this system's keys for it.
    Command(Command),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemAction {
    /// Every window and desktop at once: Mission Control on macOS.
    Overview,
    /// The windows of the app in front.
    AppWindows,
    ShowDesktop,
    /// The grid of apps.
    Apps,
    PreviousDesktop,
    NextDesktop,
    Search,
    Screenshot,
    LockScreen,
}

impl SystemAction {
    pub const ALL: [SystemAction; 9] = [
        SystemAction::Overview,
        SystemAction::AppWindows,
        SystemAction::ShowDesktop,
        SystemAction::Apps,
        SystemAction::PreviousDesktop,
        SystemAction::NextDesktop,
        SystemAction::Search,
        SystemAction::Screenshot,
        SystemAction::LockScreen,
    ];

    /// Its name in the settings file.
    pub fn id(self) -> &'static str {
        match self {
            SystemAction::Overview => "overview",
            SystemAction::AppWindows => "appWindows",
            SystemAction::ShowDesktop => "showDesktop",
            SystemAction::Apps => "apps",
            SystemAction::PreviousDesktop => "previousDesktop",
            SystemAction::NextDesktop => "nextDesktop",
            SystemAction::Search => "search",
            SystemAction::Screenshot => "screenshot",
            SystemAction::LockScreen => "lockScreen",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.id() == id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollDirection {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Middle,
    Back,
    Forward,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Press(Action),
    Release(Action),
    Glide(GlideFrame),
}

/// One frame of a swipe the system animates as it goes, as a trackpad's swipes drive
/// Mission Control and the desktops: the view opens with the movement, and on the last
/// frame the system finishes or springs back by how far and how fast it went.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlideFrame {
    pub axis: GlideAxis,
    pub phase: GlidePhase,
    /// How far along, in whole transitions: one is the view fully open or one desktop over.
    pub progress: f64,
    /// The progress the last movement added, times 100; set on the last frame only.
    pub speed: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlideAxis {
    /// Positive is the next desktop.
    Desktops,
    /// Negative is the overview of every window, positive the front app's windows.
    Views,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlidePhase {
    Began,
    Changed,
    /// Let go: the system finishes or springs back.
    Ended,
    /// Turned back, or cut short: the system springs back.
    Cancelled,
}

impl GlideFrame {
    /// The view or desktop a glide was let go towards; `None` before its end and when it
    /// springs back. The system still has the last word.
    pub fn finished(&self) -> Option<Action> {
        if self.phase != GlidePhase::Ended || self.progress == 0.0 {
            return None;
        }
        let action = match (self.axis, self.progress < 0.0) {
            (GlideAxis::Views, true) => SystemAction::Overview,
            (GlideAxis::Views, false) => SystemAction::AppWindows,
            (GlideAxis::Desktops, true) => SystemAction::PreviousDesktop,
            (GlideAxis::Desktops, false) => SystemAction::NextDesktop,
        };
        Some(Action::System(action))
    }
}

impl GlideAxis {
    /// The side of the axis an action takes the view to, when the system animates it.
    pub fn of(action: Action) -> Option<(GlideAxis, f64)> {
        match action {
            Action::System(SystemAction::Overview) => Some((GlideAxis::Views, -1.0)),
            Action::System(SystemAction::AppWindows) => Some((GlideAxis::Views, 1.0)),
            Action::System(SystemAction::PreviousDesktop) => Some((GlideAxis::Desktops, -1.0)),
            Action::System(SystemAction::NextDesktop) => Some((GlideAxis::Desktops, 1.0)),
            _ => None,
        }
    }
}

impl Action {
    /// Whether pressing it again and again makes sense: a view opened once closes when
    /// asked again, and one lock or capture is enough.
    pub fn repeats(self) -> bool {
        !matches!(
            self,
            Action::System(
                SystemAction::Overview
                    | SystemAction::AppWindows
                    | SystemAction::ShowDesktop
                    | SystemAction::Apps
                    | SystemAction::Search
                    | SystemAction::Screenshot
                    | SystemAction::LockScreen
            )
        )
    }

    /// Whether a stick should keep repeating it without being asked to one by one: what is
    /// taken in small steps, and not a paste or a skipped track.
    pub fn flows(self) -> bool {
        match self {
            Action::Scroll(_) | Action::Media(0xe9 | 0xea) => true,
            Action::Command(command) => matches!(command, Command::ZoomIn | Command::ZoomOut),
            _ => self.holds(),
        }
    }

    /// Whether holding it down means something: a key, or a mouse button.
    pub fn holds(self) -> bool {
        matches!(self, Action::Key { .. } | Action::Click(_))
    }

    pub fn tap(self) -> [Step; 2] {
        [Step::Press(self), Step::Release(self)]
    }

    /// "Ctrl + Alt + F12", "Play/pause", "Back click": for status and logs.
    pub fn label(self) -> String {
        match self {
            Action::Key { usage, modifiers } => {
                let mut parts: Vec<String> = [
                    (modifier::CONTROL, "Ctrl"),
                    (modifier::SHIFT, "Shift"),
                    (modifier::OPTION, "Alt"),
                    (modifier::COMMAND, "Cmd"),
                ]
                .into_iter()
                .filter(|(bit, _)| modifiers & bit != 0)
                .map(|(_, name)| name.to_owned())
                .collect();
                parts.push(key_name(usage));
                parts.join(" + ")
            }
            Action::Media(usage) => match usage {
                0xcd => "Play/pause".into(),
                0xb5 => "Next track".into(),
                0xb6 => "Previous track".into(),
                0xb7 => "Stop".into(),
                0xe9 => "Volume up".into(),
                0xea => "Volume down".into(),
                0xe2 => "Mute".into(),
                _ => format!("Media 0x{usage:02x}"),
            },
            Action::Scroll(ScrollDirection::Up) => "Scroll up".into(),
            Action::Scroll(ScrollDirection::Down) => "Scroll down".into(),
            Action::Scroll(ScrollDirection::Left) => "Scroll left".into(),
            Action::Scroll(ScrollDirection::Right) => "Scroll right".into(),
            Action::Command(command) => command.label().into(),
            Action::System(action) => match action {
                SystemAction::Overview if cfg!(target_os = "macos") => "Mission Control",
                SystemAction::Overview => "Overview",
                SystemAction::AppWindows => "App windows",
                SystemAction::ShowDesktop => "Show desktop",
                SystemAction::Apps => "Apps",
                SystemAction::PreviousDesktop => "Previous desktop",
                SystemAction::NextDesktop => "Next desktop",
                SystemAction::Search if cfg!(target_os = "macos") => "Spotlight",
                SystemAction::Search => "Search",
                SystemAction::Screenshot => "Screenshot",
                SystemAction::LockScreen => "Lock screen",
            }
            .into(),
            Action::Click(MouseButton::Middle) => "Middle click".into(),
            Action::Click(MouseButton::Back) => "Back click".into(),
            Action::Click(MouseButton::Forward) => "Forward click".into(),
        }
    }
}

/// A HID keyboard usage's display name (HID Usage Tables, page 0x07).
fn key_name(usage: u8) -> String {
    match usage {
        0x04..=0x1d => char::from(b'A' + usage - 0x04).to_string(),
        0x1e..=0x26 => (usage - 0x1d).to_string(),
        0x27 => "0".into(),
        0x3a..=0x45 => format!("F{}", usage - 0x39),
        0x68..=0x73 => format!("F{}", usage - 0x68 + 13),
        0x28 => "Enter".into(),
        0x29 => "Esc".into(),
        0x2a => "Backspace".into(),
        0x2b => "Tab".into(),
        0x2c => "Space".into(),
        0x4f => "→".into(),
        0x50 => "←".into(),
        0x51 => "↓".into(),
        0x52 => "↑".into(),
        _ => format!("Key 0x{usage:02x}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finished_glide_names_the_action_that_set_it_going() {
        for system in [
            SystemAction::Overview,
            SystemAction::AppWindows,
            SystemAction::PreviousDesktop,
            SystemAction::NextDesktop,
        ] {
            let action = Action::System(system);
            let (axis, side) = GlideAxis::of(action).expect("it glides");
            let frame = |phase| GlideFrame {
                axis,
                phase,
                progress: side * 0.6,
                speed: 0.0,
            };
            assert_eq!(frame(GlidePhase::Ended).finished(), Some(action));
            assert_eq!(frame(GlidePhase::Cancelled).finished(), None);
            assert_eq!(frame(GlidePhase::Changed).finished(), None);
        }
    }

    #[test]
    fn labels_read_like_shortcuts() {
        assert_eq!(
            Action::Key {
                usage: 0x45,
                modifiers: 0b0101
            }
            .label(),
            "Ctrl + Alt + F12"
        );
        assert_eq!(
            Action::Key {
                usage: 0x04,
                modifiers: 0b1000
            }
            .label(),
            "Cmd + A"
        );
        assert_eq!(
            Action::Key {
                usage: 0x68,
                modifiers: 0
            }
            .label(),
            "F13"
        );
        assert_eq!(Action::Media(0xcd).label(), "Play/pause");
        assert_eq!(Action::Click(MouseButton::Back).label(), "Back click");
    }
}
