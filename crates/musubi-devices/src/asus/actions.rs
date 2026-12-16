//! What an ASUS mouse can do by itself when a control is pressed, as binding action codes.
//! Mouse and media codes are ASUS's own table for the MD301: 0x00f2 is the previous track and
//! 0x00f3 the next, though another driver has them swapped. Keys are USB HID keyboard usages
//! (HID Usage Tables, page 0x07).

use crate::{ActionGroup, DeviceAction};

const fn action(group: ActionGroup, label: &'static str, code: u16) -> DeviceAction {
    DeviceAction { group, label, code }
}

use ActionGroup::{Dpi, Media, Mouse, Off, Scroll};

pub const DISABLED: u16 = 0x01ff;

pub static ACTIONS: &[DeviceAction] = &[
    action(Mouse, "Left click", 0x01f0),
    action(Mouse, "Right click", 0x01f1),
    action(Mouse, "Middle click", 0x01f2),
    action(Mouse, "Back", 0x01e4),
    action(Mouse, "Forward", 0x01e5),
    action(Mouse, "Double click", 0x01e3),
    action(Dpi, "DPI cycle", 0x01e6),
    action(Dpi, "DPI up", 0x01f3),
    action(Dpi, "DPI down", 0x01f4),
    action(Scroll, "Scroll up", 0x01e8),
    action(Scroll, "Scroll down", 0x01e9),
    action(Scroll, "Side wheel up", 0x01ee),
    action(Scroll, "Side wheel down", 0x01ef),
    action(Media, "Play/Pause", 0x00f0),
    action(Media, "Stop", 0x00f1),
    action(Media, "Previous track", 0x00f2),
    action(Media, "Next track", 0x00f3),
    action(Media, "Mute", 0x00f4),
    action(Media, "Volume down", 0x00f5),
    action(Media, "Volume up", 0x00f6),
    action(Off, "Disabled", DISABLED),
];

/// Any keyboard usage up to Right GUI is a key action.
pub const fn is_key(code: u16) -> bool {
    code >= 0x04 && code <= 0xe7
}

/// A label for any action code, keys included.
pub fn label(code: u16) -> String {
    if let Some(action) = ACTIONS.iter().find(|action| action.code == code) {
        return action.label.to_owned();
    }
    if !is_key(code) {
        return format!("Code {code:#06x}");
    }
    let key = code as u8;
    match key {
        0x04..=0x1d => char::from(b'A' + key - 0x04).to_string(),
        0x1e..=0x26 => char::from(b'1' + key - 0x1e).to_string(),
        0x27 => "0".to_owned(),
        0x3a..=0x45 => format!("F{}", key - 0x3a + 1),
        0x68..=0x73 => format!("F{}", key - 0x68 + 13),
        0x28 => "Enter".to_owned(),
        0x29 => "Escape".to_owned(),
        0x2a => "Backspace".to_owned(),
        0x2b => "Tab".to_owned(),
        0x2c => "Space".to_owned(),
        0x4a => "Home".to_owned(),
        0x4b => "Page Up".to_owned(),
        0x4c => "Delete".to_owned(),
        0x4d => "End".to_owned(),
        0x4e => "Page Down".to_owned(),
        0x4f => "Right arrow".to_owned(),
        0x50 => "Left arrow".to_owned(),
        0x51 => "Down arrow".to_owned(),
        0x52 => "Up arrow".to_owned(),
        0xe0..=0xe7 => [
            "Left Ctrl",
            "Left Shift",
            "Left Option",
            "Left Command",
            "Right Ctrl",
            "Right Shift",
            "Right Option",
            "Right Command",
        ][usize::from(key - 0xe0)]
        .to_owned(),
        _ => format!("Key {key:#04x}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_and_keys_get_labels() {
        assert_eq!(label(0x01e6), "DPI cycle");
        assert_eq!(label(DISABLED), "Disabled");
        assert_eq!(label(0x006d), "F18");
        assert_eq!(label(0x0004), "A");
        assert_eq!(label(0x0027), "0");
        assert_eq!(label(0x00e3), "Left Command");
    }

    #[test]
    fn media_codes_are_not_keys() {
        assert!(!is_key(0x00f0));
        assert!(is_key(0x00e7));
    }
}
