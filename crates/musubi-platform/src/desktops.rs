//! How each Linux desktop does Musubi's system actions, from its own default shortcuts and
//! services. Plain data, so its tests run on every system.

use musubi_core::SystemAction;

use crate::keymaps::linux::{ALT, CONTROL, SHIFT, SUPER};

/// `KEY_*` codes the plans press beyond the modifiers.
const LEFT: u16 = 105;
const RIGHT: u16 = 106;
const PAGE_UP: u16 = 104;
const PAGE_DOWN: u16 = 109;
const PRINT: u16 = 99;
const A: u16 = 30;
const D: u16 = 32;
const W: u16 = 17;
const SLASH: u16 = 53;
const SPACE: u16 = 57;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Desktop {
    Gnome,
    Kde,
    Cosmic,
    Hyprland,
    Other,
}

impl Desktop {
    /// From `XDG_CURRENT_DESKTOP`, a colon-separated list such as `ubuntu:GNOME`.
    pub fn from_current(current: &str) -> Self {
        let names: Vec<String> = current.split(':').map(str::to_lowercase).collect();
        let has = |name: &str| names.iter().any(|listed| listed == name);
        if has("kde") {
            Desktop::Kde
        } else if has("cosmic") {
            Desktop::Cosmic
        } else if has("hyprland") {
            Desktop::Hyprland
        } else if has("gnome") || has("unity") {
            Desktop::Gnome
        } else {
            Desktop::Other
        }
    }
}

/// What carrying out an action takes on a desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// Keys held together, the last pressed last.
    Keys(&'static [u16]),
    /// A command, run without waiting.
    Run(&'static [&'static str]),
    /// The desktop has no way to do it.
    Nothing,
}

/// KDE's global shortcut service runs a KWin shortcut by its name, whatever keys the
/// person gave it.
macro_rules! kwin {
    ($name:literal) => {
        &[
            "dbus-send",
            "--session",
            "--type=method_call",
            "--dest=org.kde.kglobalaccel",
            "/component/kwin",
            "org.kde.kglobalaccel.Component.invokeShortcut",
            concat!("string:", $name),
        ]
    };
}

/// logind locks whichever desktop runs the session.
const LOCK: Way = Way::Run(&["loginctl", "lock-session"]);

pub fn way(desktop: Desktop, action: SystemAction) -> Way {
    use Desktop::{Cosmic, Gnome, Hyprland, Kde, Other};
    use SystemAction::{
        AppWindows, Apps, LockScreen, NextDesktop, Overview, PreviousDesktop, Screenshot, Search,
        ShowDesktop,
    };
    match (desktop, action) {
        (_, LockScreen) => LOCK,
        // A lone Super tap opens GNOME's overview, with its search.
        (Gnome, Overview | Search) => Way::Keys(&[SUPER]),
        (Gnome, Apps) => Way::Keys(&[SUPER, A]),
        // Unbound in GNOME itself; Ubuntu and most GNOME distributions bind Super+D.
        (Gnome, ShowDesktop) => Way::Keys(&[SUPER, D]),
        (Gnome, PreviousDesktop) => Way::Keys(&[SUPER, PAGE_UP]),
        (Gnome, NextDesktop) => Way::Keys(&[SUPER, PAGE_DOWN]),
        (Gnome, Screenshot) => Way::Keys(&[PRINT]),
        (Kde, Overview) => Way::Run(kwin!("Overview")),
        (Kde, AppWindows) => Way::Run(kwin!("ExposeClass")),
        (Kde, ShowDesktop) => Way::Run(kwin!("Show Desktop")),
        (Kde, Apps) => Way::Keys(&[SUPER]),
        (Kde, PreviousDesktop) => Way::Run(kwin!("Switch One Desktop to the Left")),
        (Kde, NextDesktop) => Way::Run(kwin!("Switch One Desktop to the Right")),
        (Kde, Search) => Way::Keys(&[ALT, SPACE]),
        (Kde, Screenshot) => Way::Keys(&[SUPER, SHIFT, PRINT]),
        (Cosmic, Overview) => Way::Keys(&[SUPER, W]),
        (Cosmic, Apps) => Way::Keys(&[SUPER, A]),
        (Cosmic, PreviousDesktop) => Way::Keys(&[SUPER, CONTROL, LEFT]),
        (Cosmic, NextDesktop) => Way::Keys(&[SUPER, CONTROL, RIGHT]),
        (Cosmic, Search) => Way::Keys(&[SUPER, SLASH]),
        (Cosmic, Screenshot) => Way::Keys(&[PRINT]),
        (Hyprland, PreviousDesktop) => Way::Run(&["hyprctl", "dispatch", "workspace", "e-1"]),
        (Hyprland, NextDesktop) => Way::Run(&["hyprctl", "dispatch", "workspace", "e+1"]),
        (Gnome | Cosmic | Hyprland | Other, _) => Way::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_is_read_from_its_list_of_names() {
        assert_eq!(Desktop::from_current("ubuntu:GNOME"), Desktop::Gnome);
        assert_eq!(Desktop::from_current("KDE"), Desktop::Kde);
        assert_eq!(Desktop::from_current("COSMIC"), Desktop::Cosmic);
        assert_eq!(Desktop::from_current("Hyprland"), Desktop::Hyprland);
        assert_eq!(Desktop::from_current("XFCE"), Desktop::Other);
    }

    #[test]
    fn every_desktop_locks_and_switches_desktops_its_own_way() {
        for desktop in [
            Desktop::Gnome,
            Desktop::Kde,
            Desktop::Cosmic,
            Desktop::Hyprland,
        ] {
            assert_eq!(way(desktop, SystemAction::LockScreen), LOCK);
            assert_ne!(
                way(desktop, SystemAction::NextDesktop),
                Way::Nothing,
                "{desktop:?}"
            );
        }
        let Way::Run(command) = way(Desktop::Kde, SystemAction::NextDesktop) else {
            panic!("KDE switches through its shortcut service");
        };
        assert_eq!(
            command.last(),
            Some(&"string:Switch One Desktop to the Right")
        );
        assert_eq!(way(Desktop::Other, SystemAction::Overview), Way::Nothing);
    }
}
