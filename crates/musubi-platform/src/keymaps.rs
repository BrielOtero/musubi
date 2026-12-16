//! HID usages as each system's own key codes: Windows virtual keys and Linux input event
//! codes. Plain tables, so their tests run on every system.

/// Media keys by their HID consumer usage: play/pause, next, previous, stop, volume up,
/// volume down, mute.
pub const PLAY_PAUSE: u16 = 0xcd;
pub const NEXT: u16 = 0xb5;
pub const PREVIOUS: u16 = 0xb6;
pub const STOP: u16 = 0xb7;
pub const VOLUME_UP: u16 = 0xe9;
pub const VOLUME_DOWN: u16 = 0xea;
pub const MUTE: u16 = 0xe2;

/// Windows virtual-key codes (WinUser.h `VK_*`).
#[cfg_attr(
    not(windows),
    allow(dead_code, reason = "used on Windows; tested everywhere")
)]
pub mod windows {
    use musubi_core::action::modifier;

    /// Each modifier bit of `Action::Key` and its key, in the order they go down: control,
    /// shift, alt, and the Windows key for the command bit.
    pub const MODIFIERS: [(u8, u16); 4] = [
        (modifier::CONTROL, 0x11),
        (modifier::SHIFT, 0x10),
        (modifier::OPTION, 0x12),
        (modifier::COMMAND, 0x5b),
    ];
    pub const WINDOWS_KEY: u16 = 0x5b;
    pub const CONTROL: u16 = 0x11;
    pub const SHIFT: u16 = 0x10;

    pub fn key(usage: u8) -> Option<u16> {
        Some(match usage {
            0x04..=0x1d => 0x41 + u16::from(usage - 0x04), // A to Z
            0x1e..=0x26 => 0x31 + u16::from(usage - 0x1e), // 1 to 9
            0x27 => 0x30,                                  // 0
            0x28 => 0x0d,                                  // Enter
            0x29 => 0x1b,                                  // Escape
            0x2a => 0x08,                                  // Backspace
            0x2b => 0x09,                                  // Tab
            0x2c => 0x20,                                  // Space
            0x2d => 0xbd,                                  // -
            0x2e => 0xbb,                                  // =
            0x2f => 0xdb,                                  // [
            0x30 => 0xdd,                                  // ]
            0x31 => 0xdc,                                  // \
            0x33 => 0xba,                                  // ;
            0x34 => 0xde,                                  // '
            0x35 => 0xc0,                                  // `
            0x36 => 0xbc,                                  // ,
            0x37 => 0xbe,                                  // .
            0x38 => 0xbf,                                  // /
            0x39 => 0x14,                                  // Caps Lock
            0x3a..=0x45 => 0x70 + u16::from(usage - 0x3a), // F1 to F12
            0x46 => 0x2c,                                  // Print Screen
            0x47 => 0x91,                                  // Scroll Lock
            0x48 => 0x13,                                  // Pause
            0x49 => 0x2d,                                  // Insert
            0x4a => 0x24,                                  // Home
            0x4b => 0x21,                                  // Page Up
            0x4c => 0x2e,                                  // Delete
            0x4d => 0x23,                                  // End
            0x4e => 0x22,                                  // Page Down
            0x4f => 0x27,                                  // Right
            0x50 => 0x25,                                  // Left
            0x51 => 0x28,                                  // Down
            0x52 => 0x26,                                  // Up
            0x68..=0x73 => 0x7c + u16::from(usage - 0x68), // F13 to F24
            _ => return None,
        })
    }

    /// Keys whose scan code carries the 0xE0 prefix: sent without the extended flag, the
    /// arrows and their block arrive as the number pad's.
    pub fn extended(key: u16) -> bool {
        matches!(key, 0x21..=0x28 | 0x2c | 0x2d | 0x2e | 0x5b | 0xad..=0xb3)
    }

    pub fn media(usage: u16) -> Option<u16> {
        use super::{MUTE, NEXT, PLAY_PAUSE, PREVIOUS, STOP, VOLUME_DOWN, VOLUME_UP};
        Some(match usage {
            PLAY_PAUSE => 0xb3,
            NEXT => 0xb0,
            PREVIOUS => 0xb1,
            STOP => 0xb2,
            VOLUME_UP => 0xaf,
            VOLUME_DOWN => 0xae,
            MUTE => 0xad,
            _ => return None,
        })
    }
}

/// Linux input event codes (input-event-codes.h `KEY_*` and `BTN_*`).
#[cfg_attr(
    not(target_os = "linux"),
    allow(dead_code, reason = "used on Linux; tested everywhere")
)]
pub mod linux {
    use musubi_core::action::modifier;

    /// Each modifier bit of `Action::Key` and its key, in the order they go down: control,
    /// shift, alt, and the Super key for the command bit.
    pub const MODIFIERS: [(u8, u16); 4] = [
        (modifier::CONTROL, 29),
        (modifier::SHIFT, 42),
        (modifier::OPTION, 56),
        (modifier::COMMAND, 125),
    ];
    pub const SUPER: u16 = 125;
    pub const CONTROL: u16 = 29;
    pub const SHIFT: u16 = 42;
    pub const ALT: u16 = 56;

    pub const BUTTON_LEFT: u16 = 0x110;
    pub const BUTTON_RIGHT: u16 = 0x111;
    pub const BUTTON_MIDDLE: u16 = 0x112;
    /// The side buttons: most mice report back and forward as these two.
    pub const BUTTON_SIDE: u16 = 0x113;
    pub const BUTTON_EXTRA: u16 = 0x114;
    /// The same buttons as some other mice report them.
    pub const BUTTON_FORWARD: u16 = 0x115;
    pub const BUTTON_BACK: u16 = 0x116;
    pub const BUTTON_TASK: u16 = 0x117;

    pub const REL_X: u16 = 0x00;
    pub const REL_Y: u16 = 0x01;
    pub const REL_HWHEEL: u16 = 0x06;
    pub const REL_WHEEL: u16 = 0x08;
    pub const REL_WHEEL_HI_RES: u16 = 0x0b;
    pub const REL_HWHEEL_HI_RES: u16 = 0x0c;

    /// `KEY_A` to `KEY_Z`, in HID order (usage 0x04 is A).
    const LETTERS: [u16; 26] = [
        30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38, 50, 49, 24, 25, 16, 19, 31, 20, 22, 47, 17,
        45, 21, 44,
    ];

    pub fn key(usage: u8) -> Option<u16> {
        Some(match usage {
            0x04..=0x1d => LETTERS[usize::from(usage - 0x04)],
            0x1e..=0x27 => 2 + u16::from(usage - 0x1e), // 1 to 9, then 0
            0x28 => 28,                                 // Enter
            0x29 => 1,                                  // Escape
            0x2a => 14,                                 // Backspace
            0x2b => 15,                                 // Tab
            0x2c => 57,                                 // Space
            0x2d => 12,                                 // -
            0x2e => 13,                                 // =
            0x2f => 26,                                 // [
            0x30 => 27,                                 // ]
            0x31 => 43,                                 // \
            0x33 => 39,                                 // ;
            0x34 => 40,                                 // '
            0x35 => 41,                                 // `
            0x36 => 51,                                 // ,
            0x37 => 52,                                 // .
            0x38 => 53,                                 // /
            0x39 => 58,                                 // Caps Lock
            0x3a..=0x43 => 59 + u16::from(usage - 0x3a), // F1 to F10
            0x44 => 87,                                 // F11
            0x45 => 88,                                 // F12
            0x46 => 99,                                 // Print Screen
            0x47 => 70,                                 // Scroll Lock
            0x48 => 119,                                // Pause
            0x49 => 110,                                // Insert
            0x4a => 102,                                // Home
            0x4b => 104,                                // Page Up
            0x4c => 111,                                // Delete
            0x4d => 107,                                // End
            0x4e => 109,                                // Page Down
            0x4f => 106,                                // Right
            0x50 => 105,                                // Left
            0x51 => 108,                                // Down
            0x52 => 103,                                // Up
            0x68..=0x73 => 183 + u16::from(usage - 0x68), // F13 to F24
            _ => return None,
        })
    }

    pub fn media(usage: u16) -> Option<u16> {
        use super::{MUTE, NEXT, PLAY_PAUSE, PREVIOUS, STOP, VOLUME_DOWN, VOLUME_UP};
        Some(match usage {
            PLAY_PAUSE => 164,
            NEXT => 163,
            PREVIOUS => 165,
            STOP => 166,
            VOLUME_UP => 115,
            VOLUME_DOWN => 114,
            MUTE => 113,
            _ => return None,
        })
    }

    /// Every key the virtual keyboard may press: what `key` and `media` can give, and the
    /// modifiers.
    pub fn all() -> Vec<u16> {
        let mut keys: Vec<u16> = (0..=u8::MAX).filter_map(key).collect();
        keys.extend(
            [
                super::PLAY_PAUSE,
                super::NEXT,
                super::PREVIOUS,
                super::STOP,
                super::VOLUME_UP,
                super::VOLUME_DOWN,
                super::MUTE,
            ]
            .into_iter()
            .filter_map(media),
        );
        keys.extend(MODIFIERS.map(|(_, key)| key));
        keys.sort_unstable();
        keys.dedup();
        keys
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_digits_and_arrows_land_on_each_systems_codes() {
        // A, 1, 0, F11, Up and F24 in each system's own numbers.
        for (usage, windows_key, linux_key) in [
            (0x04, 0x41, 30),
            (0x1e, 0x31, 2),
            (0x27, 0x30, 11),
            (0x44, 0x7a, 87),
            (0x52, 0x26, 103),
            (0x73, 0x87, 194),
        ] {
            assert_eq!(windows::key(usage), Some(windows_key), "usage {usage:#x}");
            assert_eq!(linux::key(usage), Some(linux_key), "usage {usage:#x}");
        }
    }

    #[test]
    fn no_two_usages_share_a_key_and_the_arrows_are_extended() {
        for table in [windows::key, linux::key] {
            let mut keys: Vec<u16> = (0..=u8::MAX).filter_map(table).collect();
            let all = keys.len();
            keys.sort_unstable();
            keys.dedup();
            assert_eq!(keys.len(), all);
        }
        assert!(windows::extended(windows::key(0x50).unwrap()), "Left");
        assert!(!windows::extended(windows::key(0x04).unwrap()), "A");
    }

    #[test]
    fn every_media_key_has_a_code_on_both() {
        for usage in [
            PLAY_PAUSE,
            NEXT,
            PREVIOUS,
            STOP,
            VOLUME_UP,
            VOLUME_DOWN,
            MUTE,
        ] {
            assert!(windows::media(usage).is_some() && linux::media(usage).is_some());
        }
        assert!(linux::all().contains(&linux::SUPER));
    }
}
