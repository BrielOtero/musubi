//! The receiver itself, over HID++ 1.0: its registers, and its notice that a paired device
//! connected or dropped. The layouts are Logitech's HID++ 1.0 receiver registers.

use super::frame::{Message, SHORT_REPORT_ID, SHORT_REPORT_LEN};

/// The device index that addresses the receiver rather than a paired device.
pub const INDEX: u8 = 0xff;

pub const SET_REGISTER: u8 = 0x80;
pub const GET_REGISTER: u8 = 0x81;

pub mod register {
    /// Which notifications the receiver sends, as three flag bytes.
    pub const NOTIFICATIONS: u8 = 0x00;
}

/// In `register::NOTIFICATIONS`, byte 1: send connection notices.
pub const WIRELESS_NOTIFICATIONS: u8 = 0x01;

/// The sub-id of a connection notice.
const CONNECTION: u8 = 0x41;
/// In a connection notice's first byte: set while the radio link is down.
const LINK_DOWN: u8 = 0x40;

pub fn request(sub_id: u8, register: u8, value: [u8; 3]) -> [u8; SHORT_REPORT_LEN] {
    let [a, b, c] = value;
    [SHORT_REPORT_ID, INDEX, sub_id, register, a, b, c]
}

/// A paired device connecting, as when it wakes, or dropping, as when it sleeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Connection {
    pub index: u8,
    pub linked: bool,
    pub wireless_pid: u16,
}

/// What a connection notice says; `None` for any other report.
pub fn connection(message: &Message) -> Option<Connection> {
    (message.feature == CONNECTION && message.device != INDEX).then(|| Connection {
        index: message.device,
        linked: message.params[0] & LINK_DOWN == 0,
        wireless_pid: u16::from_le_bytes([message.params[1], message.params[2]]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connection_notice_says_which_slot_and_whether_its_link_is_up() {
        // Slot 3, Bolt (0x10), link up then down, wireless pid 0xB034 little-endian.
        let up = Message::parse(&[0x10, 0x03, 0x41, 0x10, 0x02, 0x34, 0xb0]).unwrap();
        assert_eq!(
            connection(&up),
            Some(Connection {
                index: 3,
                linked: true,
                wireless_pid: 0xb034
            })
        );
        let down = Message::parse(&[0x10, 0x03, 0x41, 0x10, 0x42, 0x34, 0xb0]).unwrap();
        assert!(!connection(&down).unwrap().linked);
        let reply = Message::parse(&[0x10, 0xff, 0x81, 0x00, 0x00, 0x01, 0x00]).unwrap();
        assert_eq!(connection(&reply), None);
    }

    #[test]
    fn a_register_request_is_a_short_report_to_the_receiver() {
        assert_eq!(
            request(
                SET_REGISTER,
                register::NOTIFICATIONS,
                [0x00, WIRELESS_NOTIFICATIONS, 0x00]
            ),
            [0x10, 0xff, 0x80, 0x00, 0x00, 0x01, 0x00]
        );
    }
}
