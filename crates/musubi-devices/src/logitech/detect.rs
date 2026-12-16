//! Which HID collections carry HID++, from the numbers hidapi lists for each one.

use super::frame::{LONG_REPORT_ID, LONG_REPORT_LEN, SHORT_REPORT_ID, SHORT_REPORT_LEN};

pub const VENDOR: u16 = 0x046d;
pub const BOLT_RECEIVER: u16 = 0xc548;
/// HID++ over USB, on a receiver or a mouse's own cable: usage 1 carries the short
/// reports, usage 2 the long ones.
pub const USB_USAGE_PAGE: u16 = 0xff00;
/// HID++ over Bluetooth LE, long reports only. Matched by page alone, since firmware
/// numbers its usage differently.
pub const BLUETOOTH_USAGE_PAGE: u16 = 0xff43;

/// The device index of the mouse itself, over its cable or Bluetooth.
pub const DIRECT_INDEX: u8 = 0xff;
/// A receiver's pairing slots, which are the device indexes of what it pairs.
pub const PAIRING_SLOTS: [u8; 6] = [1, 2, 3, 4, 5, 6];

/// Unifying, Nano, Lightspeed and Bolt receivers.
const RECEIVERS: [u16; 26] = [
    0xc54d,
    0xc543,
    0xc539,
    0xc0a8,
    0xc547,
    0x40bd,
    0xc54f,
    0xc52b,
    0xc532,
    0xc53a,
    0xc53d,
    0xc53f,
    0xc541,
    0xc545,
    0xc518,
    0xc51a,
    0xc51b,
    0xc521,
    0xc525,
    0xc526,
    0xc52e,
    0xc52f,
    0xc531,
    0xc534,
    0xc537,
    BOLT_RECEIVER,
];
/// Mice whose own cable carries HID++, and 0xC09D, a newer G102 and G203 LIGHTSYNC id.
const WIRED: [u16; 32] = [
    0xc084, 0xc089, 0xc092, 0xc07d, 0xc07e, 0xc07f, 0xc080, 0xc097, 0xc332, 0xc081, 0xc082, 0xc083,
    0xc085, 0xc086, 0xc087, 0xc088, 0xc08b, 0xc08c, 0xc08d, 0xc08e, 0xc08f, 0xc090, 0xc091, 0xc096,
    0xc094, 0xc09b, 0xc0a0, 0xc09a, 0xc095, 0xc098, 0xc099, 0xc09d,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connection {
    Bolt,
    /// A Unifying, Nano or Lightspeed receiver.
    Receiver,
    /// A mouse on its own cable, or a product neither list knows.
    Wired,
    Bluetooth,
}

impl Connection {
    pub fn is_receiver(self) -> bool {
        matches!(self, Self::Bolt | Self::Receiver)
    }

    /// The device indexes to probe, in order.
    pub fn device_indexes(self) -> &'static [u8] {
        match self {
            Self::Bolt | Self::Receiver => &PAIRING_SLOTS,
            // 0xFF can be a pass-through with the mouse on index 1 behind it: a PRO X
            // Superlight does this.
            Self::Wired => &[DIRECT_INDEX, 1],
            Self::Bluetooth => &[DIRECT_INDEX],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reports {
    /// Report 0x10, 7 bytes.
    Short,
    /// Report 0x11, 20 bytes.
    Long,
}

impl Reports {
    pub fn id(self) -> u8 {
        match self {
            Self::Short => SHORT_REPORT_ID,
            Self::Long => LONG_REPORT_ID,
        }
    }

    /// Bytes, report id included.
    pub fn size(self) -> usize {
        match self {
            Self::Short => SHORT_REPORT_LEN,
            Self::Long => LONG_REPORT_LEN,
        }
    }
}

/// A HID collection that carries HID++.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Collection {
    pub connection: Connection,
    pub reports: Reports,
}

impl Collection {
    /// Whether to open this one for the client, which sends long reports only. A Bolt
    /// receiver answers device features on long reports alone.
    pub fn carries_requests(self) -> bool {
        self.reports == Reports::Long
    }
}

/// The HID++ collection these hidapi numbers describe, if they describe one.
pub fn collection(
    vendor_id: u16,
    product_id: u16,
    usage_page: u16,
    usage: u16,
) -> Option<Collection> {
    if vendor_id != VENDOR {
        return None;
    }
    let reports = match (usage_page, usage) {
        (USB_USAGE_PAGE, 0x0001) => Reports::Short,
        (USB_USAGE_PAGE, 0x0002) | (BLUETOOTH_USAGE_PAGE, _) => Reports::Long,
        _ => return None,
    };
    let connection = if product_id == BOLT_RECEIVER {
        Connection::Bolt
    } else if RECEIVERS.contains(&product_id) {
        Connection::Receiver
    } else if usage_page == BLUETOOTH_USAGE_PAGE && !WIRED.contains(&product_id) {
        // Newer USB mice (a PRO X 3 Superstrike) use this page too, so it means
        // Bluetooth only for a product neither list knows.
        Connection::Bluetooth
    } else {
        Connection::Wired
    };
    Some(Collection {
        connection,
        reports,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_linux_rules_open_every_receiver_and_wired_mouse_and_no_keyboard() {
        let rules = include_str!("../../../../packaging/linux/70-musubi.rules");
        for product in RECEIVERS.iter().chain(&WIRED) {
            let name = format!("KERNELS==\"0003:046D:{product:04X}.*\"");
            assert!(
                rules.contains(&name),
                "{name} is missing from 70-musubi.rules"
            );
        }
        assert!(!rules.contains(":046D:*"), "a vendor's every device");
    }

    #[test]
    fn a_bolt_receiver_offers_short_and_long_collections() {
        assert_eq!(
            collection(VENDOR, BOLT_RECEIVER, 0xff00, 0x0001),
            Some(Collection {
                connection: Connection::Bolt,
                reports: Reports::Short
            })
        );
        let long = collection(VENDOR, BOLT_RECEIVER, 0xff00, 0x0002);
        assert_eq!(long.map(Collection::carries_requests), Some(true));
        assert_eq!(
            long.map(|found| (found.reports.id(), found.reports.size())),
            Some((0x11, 20))
        );
        assert_eq!(Reports::Short.id(), 0x10);
        assert_eq!(Reports::Short.size(), 7);
    }

    #[test]
    fn a_bolt_receiver_is_probed_on_all_six_slots() {
        let bolt = Connection::Bolt;
        assert!(bolt.is_receiver());
        assert_eq!(bolt.device_indexes(), [1, 2, 3, 4, 5, 6]);
        assert!(!Connection::Bluetooth.is_receiver());
    }

    #[test]
    fn a_mouse_paired_over_bluetooth_is_found_on_its_own_page() {
        // A captured MX Master 4 over Bluetooth on macOS: one vendor collection, 0xFF43 usage
        // 0x0202, and nothing on 0xFF00.
        let found = collection(VENDOR, 0xb042, 0xff43, 0x0202);
        assert_eq!(
            found,
            Some(Collection {
                connection: Connection::Bluetooth,
                reports: Reports::Long
            })
        );
        assert_eq!(
            found.map(|found| found.connection.device_indexes()),
            Some(&[DIRECT_INDEX][..])
        );
    }

    #[test]
    fn known_usb_products_on_the_bluetooth_page_stay_usb() {
        let receiver = collection(VENDOR, 0xc54f, 0xff43, 0x0202);
        assert_eq!(
            receiver.map(|found| found.connection),
            Some(Connection::Receiver)
        );
        let cable = collection(VENDOR, 0xc099, 0xff43, 0x0202);
        assert_eq!(cable.map(|found| found.connection), Some(Connection::Wired));
        assert_eq!(Connection::Wired.device_indexes(), [DIRECT_INDEX, 1]);
    }

    #[test]
    fn other_collections_and_vendors_are_not_hidpp() {
        assert_eq!(
            collection(VENDOR, BOLT_RECEIVER, 0x0001, 0x0002),
            None,
            "the pointer"
        );
        assert_eq!(collection(VENDOR, BOLT_RECEIVER, 0xff00, 0x0004), None);
        assert_eq!(collection(0x0b05, BOLT_RECEIVER, 0xff00, 0x0002), None);
        assert_eq!(USB_USAGE_PAGE, 0xff00);
        assert_eq!(BLUETOOTH_USAGE_PAGE, 0xff43);
    }
}
