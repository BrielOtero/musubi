//! The HID++ 2.0 features this client reads besides 0x1B04, and their reply layouts. Each
//! decoder takes a reply's parameters.

/// HID++ 2.0 feature ids. A device lists the ones it has at indexes of its own, which
/// the root feature looks up.
pub mod feature {
    /// Firmware versions; its function 0 also lists the device's product id per link.
    pub const FIRMWARE: u16 = 0x0003;
    pub const DEVICE_NAME: u16 = 0x0005;
    /// The battery reading older mice have instead of 0x1004.
    pub const BATTERY_STATUS: u16 = 0x1000;
    pub const UNIFIED_BATTERY: u16 = 0x1004;
    pub const REPROG_CONTROLS: u16 = 0x1b04;
    /// The MX Master 3S's DPI feature; it has no 0x2202.
    pub const ADJUSTABLE_DPI: u16 = 0x2201;
    /// The wheel's ratchet and free spin; 0x2111 adds the switching force.
    pub const SMART_SHIFT: u16 = 0x2110;
    pub const HIRES_WHEEL: u16 = 0x2121;
    pub const THUMB_WHEEL: u16 = 0x2150;
    pub const SMART_SHIFT_TUNABLE: u16 = 0x2111;
    /// The profiles a gaming mouse keeps itself, button bindings among them (`onboard`).
    pub const ONBOARD_PROFILES: u16 = 0x8100;
}

/// Function numbers, per feature.
pub mod function {
    /// The main wheel.
    pub mod hires_wheel {
        /// Replies `[notch divider, flags]`: in hi-res mode a notch moves the wheel this many
        /// counts.
        pub const GET_CAPABILITIES: u8 = 0;
        pub const GET_MODE: u8 = 1;
        pub const SET_MODE: u8 = 2;
        /// In the mode byte: the wheel reports to HID++ instead of scrolling.
        pub const TARGET: u8 = 0x01;
        pub const HIRES: u8 = 0x02;
        /// Event `[flags, delta high, delta low]`; the flags' bit 4 says the delta is in
        /// hi-res counts, and a positive delta is up.
        pub const MOVEMENT: u8 = 0;
        pub const HIRES_EVENT: u8 = 0x10;
    }
    pub mod thumb_wheel {
        /// Replies `[native steps (2), diverted steps (2), default direction, ...]`: per turn,
        /// and a 0 direction means a positive rotation is to the left.
        pub const GET_INFO: u8 = 0;
        /// Replies `[diverted, flags]`.
        pub const GET_STATUS: u8 = 1;
        /// In GET_STATUS's flags.
        pub const INVERTED: u8 = 0x01;
        /// Takes `[divert, invert]`.
        pub const SET_REPORTING: u8 = 2;
        /// Event `[rotation high, rotation low, ...]`.
        pub const ROTATION: u8 = 0;
    }
    /// The status is `[mode, auto-switch threshold, force]`, written back whole; 0x2110 has its
    /// default threshold in place of the force.
    pub mod smart_shift {
        pub const FREE_SPIN: u8 = 1;
        pub const RATCHET: u8 = 2;
        pub const NOTCHED_FROM: u8 = crate::SmartShift::MAX_THRESHOLD + 1;
        /// Written for staying in notches.
        pub const NEVER: u8 = 0xff;
        pub mod v1 {
            pub const GET_STATUS: u8 = 0;
            pub const SET_STATUS: u8 = 1;
        }
        pub mod v2 {
            pub const GET_STATUS: u8 = 1;
            pub const SET_STATUS: u8 = 2;
        }
    }
    /// The root feature, which every device has at index 0.
    pub mod root {
        pub const GET_FEATURE: u8 = 0;
        pub const PING: u8 = 1;
    }
    pub mod firmware {
        pub const GET_DEVICE_INFO: u8 = 0;
    }
    pub mod device_name {
        pub const GET_LENGTH: u8 = 0;
        /// Takes the offset of the first byte wanted.
        pub const GET_NAME: u8 = 1;
    }
    pub mod battery_status {
        pub const GET_LEVEL: u8 = 0;
    }
    pub mod unified_battery {
        pub const GET_STATUS: u8 = 1;
    }
    /// Each takes the sensor index first.
    pub mod adjustable_dpi {
        pub const GET_DPI_LIST: u8 = 1;
        pub const GET_DPI: u8 = 2;
        pub const SET_DPI: u8 = 3;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Bluetooth,
    BluetoothLe,
    /// Logitech's own radio, as Unifying and Lightspeed receivers use.
    Wireless,
    Usb,
}

/// The product id the device uses on each link it supports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub links: Vec<(Link, u16)>,
}

impl Identity {
    /// The product id over the air, such as 0xB034 for an MX Master 3S on Bolt.
    pub fn wireless_pid(&self) -> Option<u16> {
        self.links
            .iter()
            .find(|(link, _)| *link != Link::Usb)
            .map(|(_, pid)| *pid)
    }
}

/// 0x0003 getDeviceInfo: [entity count, unit id (4), transport flags (2), model ids (6)].
/// The model ids hold one big-endian product id per transport flag set, in flag order.
pub fn decode_identity(params: &[u8]) -> Option<Identity> {
    let flags = *params.get(6)?;
    let models = params.get(7..13)?;
    let links = [
        (Link::Bluetooth, 0x01),
        (Link::BluetoothLe, 0x02),
        (Link::Wireless, 0x04),
        (Link::Usb, 0x08),
    ]
    .into_iter()
    .filter(|(_, flag)| flags & flag != 0)
    .zip(models.as_chunks::<2>().0)
    .map(|((link, _), pid)| (link, u16::from_be_bytes(*pid)))
    .collect();
    Some(Identity { links })
}

/// Lossy; firmware may pad the last chunk with zeros.
pub fn decode_name(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .trim_end_matches('\0')
        .to_owned()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    /// `None` when the mouse reports no percentage.
    pub percent: Option<u8>,
    pub charge: Charge,
}

impl Battery {
    pub fn charging(&self) -> bool {
        matches!(self.charge, Charge::Charging | Charge::ChargingSlowly)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Charge {
    Discharging,
    Charging,
    ChargingSlowly,
    AlmostFull,
    Full,
    /// A charging fault, or a state the mouse does not name.
    Unknown,
}

/// 0x1004 getStatus: [percent, level, charging status, external power].
pub fn decode_unified_battery(params: &[u8]) -> Option<Battery> {
    let [percent, _, status] = *params.first_chunk()?;
    // Numbered unlike 0x1000's states: here 2 is a slow charge and 4 a fault.
    let charge = match status {
        0 => Charge::Discharging,
        1 => Charge::Charging,
        2 => Charge::ChargingSlowly,
        3 => Charge::Full,
        _ => Charge::Unknown,
    };
    Some(battery(percent, charge))
}

/// 0x1000 getBatteryLevelStatus: [percent, next level, status].
pub fn decode_battery_status(params: &[u8]) -> Option<Battery> {
    let [percent, _, status] = *params.first_chunk()?;
    // 5 to 7 are battery and charging faults.
    let charge = match status {
        0 => Charge::Discharging,
        1 => Charge::Charging,
        2 => Charge::AlmostFull,
        3 => Charge::Full,
        4 => Charge::ChargingSlowly,
        _ => Charge::Unknown,
    };
    Some(battery(percent, charge))
}

fn battery(percent: u8, charge: Charge) -> Battery {
    Battery {
        percent: (percent <= 100).then_some(percent),
        charge,
    }
}

/// Marks a range in a DPI list: `0xE000 | step`, from the value before it to the one after.
const DPI_RANGE: u16 = 0xe000;

/// 0x2201 getSensorDpiList, after the sensor index: big-endian values up to the first
/// zero. A range that does not climb ends the list.
pub fn decode_dpi_list(bytes: &[u8]) -> Vec<u16> {
    let mut values = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_be_bytes(*pair))
        .take_while(|value| *value != 0);
    let mut options = Vec::new();
    while let Some(value) = values.next() {
        if value & DPI_RANGE != DPI_RANGE {
            options.push(value);
            continue;
        }
        let step = usize::from(value & !DPI_RANGE);
        match (options.last().copied(), values.next()) {
            (Some(first), Some(last)) if step > 0 && last > first => {
                options.extend((first..=last).step_by(step).skip(1));
            }
            _ => break,
        }
    }
    options
}

/// 0x2201 getSensorDpi: [sensor, DPI (2), default DPI (2)].
pub fn decode_dpi(params: &[u8]) -> Option<u16> {
    let [_, high, low] = *params.first_chunk()?;
    Some(u16::from_be_bytes([high, low]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_battery_features_number_their_states_differently() {
        // 2 and 4 mean different things in 0x1004 and 0x1000.
        let unified = |status| decode_unified_battery(&[50, 0, status]).map(|found| found.charge);
        let level = |status| decode_battery_status(&[50, 0, status]).map(|found| found.charge);
        assert_eq!(unified(0), Some(Charge::Discharging));
        assert_eq!(unified(1), Some(Charge::Charging));
        assert_eq!(unified(2), Some(Charge::ChargingSlowly));
        assert_eq!(unified(3), Some(Charge::Full));
        assert_eq!(
            unified(4),
            Some(Charge::Unknown),
            "a charging fault is not charging"
        );
        assert_eq!(level(0), Some(Charge::Discharging));
        assert_eq!(level(1), Some(Charge::Charging));
        assert_eq!(level(2), Some(Charge::AlmostFull));
        assert_eq!(level(3), Some(Charge::Full));
        assert_eq!(level(4), Some(Charge::ChargingSlowly));
        for status in 5..=7 {
            assert_eq!(level(status), Some(Charge::Unknown), "status {status}");
        }
    }

    #[test]
    fn a_battery_reading_says_whether_it_charges() {
        let charging = decode_unified_battery(&[68, 0x04, 0x02, 0x01]);
        assert_eq!(
            charging.map(|found| (found.percent, found.charging())),
            Some((Some(68), true))
        );
        let full = decode_battery_status(&[100, 0, 3]);
        assert_eq!(full.map(|found| found.charging()), Some(false));
        let no_percent = decode_unified_battery(&[0xff, 0, 0]);
        assert_eq!(no_percent.map(|found| found.percent), Some(None));
        assert_eq!(decode_unified_battery(&[50, 0]), None);
    }

    #[test]
    fn a_dpi_range_expands_between_its_ends() {
        // Constructed in 0x2201's layout, not captured: 200 to 8000 by 50.
        let options = decode_dpi_list(&[0x00, 0xc8, 0xe0, 0x32, 0x1f, 0x40, 0x00, 0x00]);
        assert_eq!(options.first(), Some(&200));
        assert_eq!(options.get(1), Some(&250));
        assert_eq!(options.last(), Some(&8000));
        assert_eq!(options.len(), 157);
    }

    #[test]
    fn a_dpi_list_of_plain_values_stops_at_zero() {
        let options = decode_dpi_list(&[0x01, 0x90, 0x03, 0x20, 0x00, 0x00, 0x06, 0x40]);
        assert_eq!(options, [400, 800]);
    }

    #[test]
    fn a_range_that_does_not_climb_ends_the_list() {
        assert_eq!(
            decode_dpi_list(&[0x03, 0x20, 0xe0, 0x32, 0x01, 0x90]),
            [800]
        );
        assert_eq!(
            decode_dpi_list(&[0x03, 0x20, 0xe0, 0x00, 0x06, 0x40]),
            [800],
            "a zero step"
        );
        assert_eq!(
            decode_dpi_list(&[0xe0, 0x32, 0x06, 0x40]),
            Vec::<u16>::new(),
            "no start"
        );
    }

    #[test]
    fn the_current_dpi_follows_the_sensor_index() {
        assert_eq!(decode_dpi(&[0x00, 0x03, 0xe8, 0x03, 0xe8]), Some(1000));
        assert_eq!(decode_dpi(&[0x00, 0x03]), None);
    }

    #[test]
    fn the_identity_lists_a_product_id_per_link() {
        // Constructed: Bluetooth LE and USB.
        let params = [
            0x03, 0x12, 0x34, 0x56, 0x78, 0x00, 0x0a, 0xb0, 0x34, 0xc0, 0x99, 0, 0,
        ];
        let identity = decode_identity(&params);
        assert_eq!(
            identity.as_ref().map(|found| found.links.clone()),
            Some(vec![(Link::BluetoothLe, 0xb034), (Link::Usb, 0xc099)])
        );
        assert_eq!(
            identity.and_then(|found| found.wireless_pid()),
            Some(0xb034)
        );
        let wired_only = decode_identity(&[0, 0, 0, 0, 0, 0, 0x08, 0xc0, 0x99, 0, 0, 0, 0]);
        assert_eq!(wired_only.and_then(|found| found.wireless_pid()), None);
        let all = decode_identity(&[0, 0, 0, 0, 0, 0, 0x05, 0xb0, 0x23, 0x40, 0x82, 0, 0]);
        assert_eq!(
            all.map(|found| found.links),
            Some(vec![(Link::Bluetooth, 0xb023), (Link::Wireless, 0x4082)])
        );
        assert_eq!(decode_identity(&params[..12]), None);
    }

    #[test]
    fn a_name_drops_the_padding_of_its_last_chunk() {
        assert_eq!(decode_name(b"MX Master 3S\0\0\0\0"), "MX Master 3S");
    }
}
