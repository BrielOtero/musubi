//! The controls of any mouse as the system reports them, without its maker's own protocol:
//! the buttons past left and right, the wheel's tilt and the spare keys. One bit each, for
//! the engine and the window alike.

pub const MIDDLE: u16 = 1 << 0;
pub const BACK: u16 = 1 << 1;
pub const FORWARD: u16 = 1 << 2;
pub const BUTTON_6: u16 = 1 << 3;
pub const BUTTON_7: u16 = 1 << 4;
pub const BUTTON_8: u16 = 1 << 5;
pub const WHEEL_LEFT: u16 = 1 << 6;
pub const WHEEL_RIGHT: u16 = 1 << 7;
/// Every button and tilt, without the spare keys sent through the same mask.
pub const CONTROLS: u16 =
    MIDDLE | BACK | FORWARD | BUTTON_6 | BUTTON_7 | BUTTON_8 | WHEEL_LEFT | WHEEL_RIGHT;
/// Keys a mouse sends in place of a control the system would never see, such as an ASUS
/// mouse's DPI button over Bluetooth: function keys macOS gives no job, and few keyboards
/// have, though Apple's full-size ones go up to F19. F14 and F15 are left out, since macOS
/// dims and brightens the display with them.
pub const KEY_F13: u16 = 1 << 8;
pub const KEY_F16: u16 = 1 << 9;
pub const KEY_F17: u16 = 1 << 10;
pub const KEY_F18: u16 = 1 << 11;
pub const KEY_F19: u16 = 1 << 12;
pub const KEY_F20: u16 = 1 << 13;

/// The spare keys by USB HID keyboard usage (HID Usage Tables, page 0x07).
const SPARE_KEYS: [(u8, u16); 6] = [
    (0x68, KEY_F13),
    (0x6b, KEY_F16),
    (0x6c, KEY_F17),
    (0x6d, KEY_F18),
    (0x6e, KEY_F19),
    (0x6f, KEY_F20),
];

/// The bit for a spare key, by its keyboard usage.
pub fn spare_key(usage: u8) -> Option<u16> {
    SPARE_KEYS
        .iter()
        .find(|(key, _)| *key == usage)
        .map(|(_, bit)| *bit)
}

/// The bit for a button by macOS's number for it, counted from 0 for left; left and right
/// are not offered, so a binding cannot take away the clicks it would be undone with.
pub fn button(number: i64) -> Option<u16> {
    match number {
        2 => Some(MIDDLE),
        3 => Some(BACK),
        4 => Some(FORWARD),
        5 => Some(BUTTON_6),
        6 => Some(BUTTON_7),
        7 => Some(BUTTON_8),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spare_keys_have_bits_of_their_own() {
        assert_eq!(spare_key(0x6f), Some(KEY_F20));
        assert_eq!(spare_key(0x68), Some(KEY_F13));
        assert_eq!(
            spare_key(0x69),
            None,
            "F14 changes the display's brightness"
        );
        let all = SPARE_KEYS.iter().fold(0, |all, (_, bit)| all | bit);
        let others = MIDDLE | BACK | FORWARD | BUTTON_6 | BUTTON_7 | BUTTON_8;
        assert_eq!(all & (others | WHEEL_LEFT | WHEEL_RIGHT), 0);
        assert_eq!(all.count_ones(), 6);
    }

    #[test]
    fn only_the_buttons_past_left_and_right_have_bits() {
        assert_eq!(button(0), None);
        assert_eq!(button(1), None);
        assert_eq!(button(3), Some(BACK));
        assert_eq!(button(7), Some(BUTTON_8));
        assert_eq!(button(8), None);
    }
}
