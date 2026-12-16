//! Things every app understands, pressed with the keys each system uses for them, so a
//! gesture made on one system means the same on another.

/// The system whose keys a command presses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Mac,
    Windows,
    Linux,
}

impl Os {
    pub const CURRENT: Os = if cfg!(target_os = "macos") {
        Os::Mac
    } else if cfg!(target_os = "windows") {
        Os::Windows
    } else {
        Os::Linux
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
    NewTab,
    CloseTab,
    ReopenTab,
    PreviousTab,
    NextTab,
    Reload,
    ZoomIn,
    ZoomOut,
    ActualSize,
}

use crate::action::modifier::{COMMAND, CONTROL, SHIFT};

/// HID keyboard usages.
mod usage {
    pub const C: u8 = 0x06;
    pub const R: u8 = 0x15;
    pub const T: u8 = 0x17;
    pub const V: u8 = 0x19;
    pub const W: u8 = 0x1a;
    pub const X: u8 = 0x1b;
    pub const Y: u8 = 0x1c;
    pub const Z: u8 = 0x1d;
    pub const ZERO: u8 = 0x27;
    pub const TAB: u8 = 0x2b;
    pub const MINUS: u8 = 0x2d;
    pub const EQUALS: u8 = 0x2e;
    pub const INSERT: u8 = 0x49;
    pub const PAGE_UP: u8 = 0x4b;
    pub const DELETE: u8 = 0x4c;
    pub const PAGE_DOWN: u8 = 0x4e;
}

impl Command {
    pub const ALL: [Command; 14] = [
        Command::Copy,
        Command::Cut,
        Command::Paste,
        Command::Undo,
        Command::Redo,
        Command::NewTab,
        Command::CloseTab,
        Command::ReopenTab,
        Command::PreviousTab,
        Command::NextTab,
        Command::Reload,
        Command::ZoomIn,
        Command::ZoomOut,
        Command::ActualSize,
    ];

    /// Its name in the settings file.
    pub fn id(self) -> &'static str {
        match self {
            Command::Copy => "copy",
            Command::Cut => "cut",
            Command::Paste => "paste",
            Command::Undo => "undo",
            Command::Redo => "redo",
            Command::NewTab => "newTab",
            Command::CloseTab => "closeTab",
            Command::ReopenTab => "reopenTab",
            Command::PreviousTab => "previousTab",
            Command::NextTab => "nextTab",
            Command::Reload => "reload",
            Command::ZoomIn => "zoomIn",
            Command::ZoomOut => "zoomOut",
            Command::ActualSize => "actualSize",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|command| command.id() == id)
    }

    pub fn label(self) -> &'static str {
        match self {
            Command::Copy => "Copy",
            Command::Cut => "Cut",
            Command::Paste => "Paste",
            Command::Undo => "Undo",
            Command::Redo => "Redo",
            Command::NewTab => "New tab",
            Command::CloseTab => "Close tab",
            Command::ReopenTab => "Reopen closed tab",
            Command::PreviousTab => "Previous tab",
            Command::NextTab => "Next tab",
            Command::Reload => "Reload",
            Command::ZoomIn => "Zoom in",
            Command::ZoomOut => "Zoom out",
            Command::ActualSize => "Actual size",
        }
    }

    /// The HID usage and modifiers that do this on `os`.
    pub fn keys(self, os: Os) -> (u8, u8) {
        use usage::*;
        let primary = if os == Os::Mac { COMMAND } else { CONTROL };
        match (self, os) {
            // Control+C would stop the program in a terminal; the Insert and Delete keys
            // copy, cut and paste in GTK, Qt and terminals alike.
            (Command::Copy, Os::Linux) => (INSERT, CONTROL),
            (Command::Cut, Os::Linux) => (DELETE, SHIFT),
            (Command::Paste, Os::Linux) => (INSERT, SHIFT),
            (Command::Copy, _) => (C, primary),
            (Command::Cut, _) => (X, primary),
            (Command::Paste, _) => (V, primary),
            (Command::Undo, _) => (Z, primary),
            (Command::Redo, Os::Windows) => (Y, CONTROL),
            (Command::Redo, _) => (Z, primary | SHIFT),
            (Command::NewTab, _) => (T, primary),
            (Command::CloseTab, _) => (W, primary),
            (Command::ReopenTab, _) => (T, primary | SHIFT),
            // Page keys keep tab order in every browser; Control+Tab may follow recent use.
            (Command::PreviousTab, Os::Mac) => (TAB, CONTROL | SHIFT),
            (Command::NextTab, Os::Mac) => (TAB, CONTROL),
            (Command::PreviousTab, _) => (PAGE_UP, CONTROL),
            (Command::NextTab, _) => (PAGE_DOWN, CONTROL),
            (Command::Reload, _) => (R, primary),
            (Command::ZoomIn, _) => (EQUALS, primary),
            (Command::ZoomOut, _) => (MINUS, primary),
            (Command::ActualSize, _) => (ZERO, primary),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_has_its_own_name_and_keys_on_each_system() {
        for os in [Os::Mac, Os::Windows, Os::Linux] {
            let mut seen = Vec::new();
            for command in Command::ALL {
                assert_eq!(Command::from_id(command.id()), Some(command));
                let keys = command.keys(os);
                assert!(
                    !seen.contains(&keys),
                    "{command:?} shares its keys on {os:?}"
                );
                seen.push(keys);
            }
        }
    }

    #[test]
    fn a_mac_uses_command_and_the_others_control() {
        assert_eq!(Command::NewTab.keys(Os::Mac), (usage::T, COMMAND));
        assert_eq!(Command::NewTab.keys(Os::Windows), (usage::T, CONTROL));
        assert_eq!(Command::Redo.keys(Os::Windows), (usage::Y, CONTROL));
        assert_eq!(Command::Redo.keys(Os::Linux), (usage::Z, CONTROL | SHIFT));
    }
}
