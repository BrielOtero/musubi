//! HID keyboard usages as macOS virtual keycodes (`kVK_*` in Carbon's Events.h).

use musubi_core::action::modifier;

/// `kVK_ANSI_A` to `kVK_ANSI_Z`, in HID order (usage 0x04 is A).
const LETTERS: [u16; 26] = [
    0x00, 0x0b, 0x08, 0x02, 0x0e, 0x03, 0x05, 0x04, 0x22, 0x26, 0x28, 0x25, 0x2e, 0x2d, 0x1f, 0x23,
    0x0c, 0x0f, 0x01, 0x11, 0x20, 0x09, 0x0d, 0x07, 0x10, 0x06,
];

/// `kVK_ANSI_1` to `kVK_ANSI_9`, then `kVK_ANSI_0`, in HID order (usage 0x1e is 1).
const DIGITS: [u16; 10] = [0x12, 0x13, 0x14, 0x15, 0x17, 0x16, 0x1a, 0x1c, 0x19, 0x1d];

/// `kVK_F1` to `kVK_F12`, in HID order (usage 0x3a is F1).
const F1_TO_F12: [u16; 12] = [
    0x7a, 0x78, 0x63, 0x76, 0x60, 0x61, 0x62, 0x64, 0x65, 0x6d, 0x67, 0x6f,
];

/// `kVK_F13` to `kVK_F20` (usage 0x68 is F13); a Mac keyboard has no F21 to F24.
const F13_TO_F20: [u16; 8] = [0x69, 0x6b, 0x71, 0x6a, 0x40, 0x4f, 0x50, 0x5a];

pub fn key(usage: u8) -> Option<u16> {
    Some(match usage {
        0x04..=0x1d => LETTERS[usize::from(usage - 0x04)],
        0x1e..=0x27 => DIGITS[usize::from(usage - 0x1e)],
        0x28 => 0x24, // Return
        0x29 => 0x35, // Escape
        0x2a => 0x33, // Delete (backspace)
        0x2b => 0x30, // Tab
        0x2c => 0x31, // Space
        0x2d => 0x1b, // -
        0x2e => 0x18, // =
        0x2f => 0x21, // [
        0x30 => 0x1e, // ]
        0x31 => 0x2a, // \
        0x33 => 0x29, // ;
        0x34 => 0x27, // '
        0x35 => 0x32, // `
        0x36 => 0x2b, // ,
        0x37 => 0x2f, // .
        0x38 => 0x2c, // /
        0x3a..=0x45 => F1_TO_F12[usize::from(usage - 0x3a)],
        0x49 => 0x72, // Insert (Help)
        0x4a => 0x73, // Home
        0x4b => 0x74, // Page Up
        0x4c => 0x75, // Forward Delete
        0x4d => 0x77, // End
        0x4e => 0x79, // Page Down
        0x4f => 0x7c, // Right
        0x50 => 0x7b, // Left
        0x51 => 0x7d, // Down
        0x52 => 0x7e, // Up
        0x68..=0x6f => F13_TO_F20[usize::from(usage - 0x68)],
        _ => return None,
    })
}

/// Control, shift, option and command: each modifier bit's keycode and its
/// `kCGEventFlagMask*` bit (CGEventTypes.h), in the order they go down.
pub const MODIFIERS: [(u8, u16, u64); 4] = [
    (modifier::CONTROL, 0x3b, 1 << 18),
    (modifier::SHIFT, 0x38, 1 << 17),
    (modifier::OPTION, 0x3a, 1 << 19),
    (modifier::COMMAND, 0x37, 1 << 20),
];

pub const MODIFIER_FLAGS: u64 = (1 << 17) | (1 << 18) | (1 << 19) | (1 << 20);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usages_follow_the_virtual_keycodes() {
        assert_eq!(key(0x04), Some(0x00), "A");
        assert_eq!(key(0x1d), Some(0x06), "Z");
        assert_eq!(key(0x1e), Some(0x12), "1");
        assert_eq!(key(0x27), Some(0x1d), "0");
        assert_eq!(key(0x3a), Some(0x7a), "F1");
        assert_eq!(key(0x44), Some(0x67), "F11");
        assert_eq!(key(0x45), Some(0x6f), "F12");
        assert_eq!(key(0x68), Some(0x69), "F13");
        assert_eq!(key(0x6f), Some(0x5a), "F20");
        assert_eq!(key(0x50), Some(0x7b), "Left");
        assert_eq!(key(0x70), None, "F21 has no Mac key");
    }
}
