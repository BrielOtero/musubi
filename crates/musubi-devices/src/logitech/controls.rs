//! Feature 0x1B04, reprogrammable controls v4: which controls a mouse has, and whether
//! each acts as the mouse's own button or is diverted to HID++ events.

use super::frame::Error;

/// Control ids (CIDs) of the MX Master family, as captured from an MX Master 4 over Bolt. No
/// 3S capture exists, so `Client::controls` is what says which ones a mouse really has.
pub mod cid {
    pub const LEFT: u16 = 0x0050;
    pub const RIGHT: u16 = 0x0051;
    pub const MIDDLE: u16 = 0x0052;
    pub const BACK: u16 = 0x0053;
    pub const FORWARD: u16 = 0x0056;
    /// Under the thumb.
    pub const GESTURE: u16 = 0x00c3;
    /// Behind the wheel; it switches the wheel between ratchet and free spin.
    pub const SMART_SHIFT: u16 = 0x00c4;
    /// The MX Master 4's haptic panel under the thumb, which opens Logitech's Actions Ring.
    pub const ACTIONS_RING: u16 = 0x01a0;
    /// Has no physical button.
    pub const VIRTUAL_GESTURE: u16 = 0x00d7;
}

pub mod function {
    pub const GET_COUNT: u8 = 0;
    /// Takes the control's position in the table.
    pub const GET_INFO: u8 = 1;
    /// Takes the CID.
    pub const GET_REPORTING: u8 = 2;
    pub const SET_REPORTING: u8 = 3;
    /// Events, sent with software id 0, numbered like functions.
    pub const DIVERTED_BUTTONS: u8 = 0;
    pub const DIVERTED_MOVEMENT: u8 = 1;
}

/// getCidInfo key flags.
const KEY_REPROGRAMMABLE: u8 = 0x10;
const KEY_DIVERTABLE: u8 = 0x20;
const KEY_VIRTUAL: u8 = 0x80;
/// getCidInfo additional flags (byte 8, v4): the control can divert movement too.
const MORE_RAW_XY: u8 = 0x01;

/// Mapping flags; in a write each takes effect only with its valid bit, one position higher.
const DIVERTED: u8 = 0x01;
const PERSISTENTLY_DIVERTED: u8 = 0x04;
const RAW_XY: u8 = 0x10;

/// One row of the control table, which never changes for a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControlInfo {
    pub cid: u16,
    /// What the control does natively.
    pub task: u16,
    pub flags: u8,
    /// Zero when the reply stops short of them.
    pub more_flags: u8,
    /// The group this control belongs to as a remap target; 0 for none.
    pub group: u8,
    /// The groups whose controls it may be remapped to, one bit each from group 1.
    pub group_mask: u8,
}

impl ControlInfo {
    pub fn reprogrammable(&self) -> bool {
        self.flags & KEY_REPROGRAMMABLE != 0
    }

    pub fn divertable(&self) -> bool {
        self.flags & KEY_DIVERTABLE != 0
    }

    pub fn is_virtual(&self) -> bool {
        self.flags & KEY_VIRTUAL != 0
    }

    pub fn diverts_movement(&self) -> bool {
        self.more_flags & MORE_RAW_XY != 0
    }
}

/// getCidInfo: [cid (2), task (2), flags, position, group, group mask, additional flags].
/// Short of the group mask it is `None`: a guess there would offer remaps the firmware
/// refuses.
pub fn decode_info(params: &[u8]) -> Option<ControlInfo> {
    let row: &[u8; 8] = params.first_chunk()?;
    Some(ControlInfo {
        cid: u16::from_be_bytes([row[0], row[1]]),
        task: u16::from_be_bytes([row[2], row[3]]),
        flags: row[4],
        more_flags: params.get(8).copied().unwrap_or(0),
        group: row[6],
        group_mask: row[7],
    })
}

/// How a control reports right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reporting {
    pub cid: u16,
    /// One 16-bit field sent in two halves that are not adjacent.
    pub flags: u16,
    /// The CID whose action the control performs; its own when not remapped.
    pub remap: u16,
}

impl Reporting {
    /// Whether some application, this one or another, takes the control's presses.
    pub fn diverted(&self) -> bool {
        self.flags & u16::from(DIVERTED | PERSISTENTLY_DIVERTED) != 0
    }

    /// The temporary diversion this client sets, apart from a persistent one.
    pub fn diversion(&self) -> Diversion {
        if self.flags & u16::from(DIVERTED) == 0 {
            Diversion::Off
        } else if self.flags & u16::from(RAW_XY) == 0 {
            Diversion::Buttons
        } else {
            Diversion::ButtonsAndMovement
        }
    }
}

/// getCidReporting: [cid (2), flags low, remap (2), flags high]. Reading the flags as
/// adjacent bytes would mistake a remap to 0x01xx for diversion.
pub fn decode_reporting(params: &[u8]) -> Option<Reporting> {
    let row: &[u8; 6] = params.first_chunk()?;
    Some(Reporting {
        cid: u16::from_be_bytes([row[0], row[1]]),
        flags: u16::from_be_bytes([row[5], row[2]]),
        remap: u16::from_be_bytes([row[3], row[4]]),
    })
}

/// Where a control's presses go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Diversion {
    /// To the system, as the mouse's own button.
    Off,
    /// To HID++ diverted-buttons events instead.
    Buttons,
    /// As `Buttons`, and the mouse's movement while it is held goes to raw XY events
    /// instead of the pointer.
    ButtonsAndMovement,
}

/// Why `control` cannot take `diversion`, before anything is sent.
pub fn refusal(control: &ControlInfo, diversion: Diversion) -> Option<Error> {
    let why = match diversion {
        Diversion::Off => return None,
        _ if !control.divertable() => "cannot be diverted",
        Diversion::ButtonsAndMovement if !control.diverts_movement() => {
            "cannot divert the mouse's movement"
        }
        _ => return None,
    };
    let cid = control.cid;
    Some(Error::Refused(format!("control 0x{cid:04X} {why}")))
}

/// setCidReporting: [cid (2), flags, remap (2)]. Only diversion and raw XY carry their
/// valid bits, so a persistent diversion stays as it was, and a remap of zero keeps the
/// control's mapping.
pub fn diversion_write(control: &ControlInfo, diversion: Diversion) -> [u8; 5] {
    let mut flags = DIVERTED << 1;
    if diversion != Diversion::Off {
        flags |= DIVERTED;
    }
    // Left unmarked on a control without raw XY, so the write names nothing it lacks.
    if control.diverts_movement() {
        flags |= RAW_XY << 1;
        if diversion == Diversion::ButtonsAndMovement {
            flags |= RAW_XY;
        }
    }
    let [high, low] = control.cid.to_be_bytes();
    [high, low, flags, 0, 0]
}

/// divertedButtonsEvent: the CIDs held now, up to four, big-endian and zero where none.
/// Every press and release sends the whole list, so an empty one means all released.
pub fn held_controls(params: &[u8]) -> Vec<u16> {
    params
        .as_chunks::<2>()
        .0
        .iter()
        .take(4)
        .map(|pair| u16::from_be_bytes(*pair))
        .filter(|cid| *cid != 0)
        .collect()
}

/// divertedRawMouseXYEvent: dx then dy, big-endian signed sensor counts.
pub fn movement(params: &[u8]) -> Option<(i16, i16)> {
    let [dx_high, dx_low, dy_high, dy_low] = *params.first_chunk()?;
    Some((
        i16::from_be_bytes([dx_high, dx_low]),
        i16::from_be_bytes([dy_high, dy_low]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logitech::fake::MX_MASTER_4_CONTROLS;

    fn table() -> Vec<ControlInfo> {
        MX_MASTER_4_CONTROLS
            .iter()
            .filter_map(|row| decode_info(row))
            .collect()
    }

    fn by_cid(cid: u16) -> ControlInfo {
        table()
            .into_iter()
            .find(|control| control.cid == cid)
            .expect("the capture has this control")
    }

    #[test]
    fn the_capture_holds_every_mx_master_control() {
        use cid::*;
        let cids: Vec<u16> = table().iter().map(|control| control.cid).collect();
        for wanted in [
            LEFT,
            RIGHT,
            MIDDLE,
            BACK,
            FORWARD,
            GESTURE,
            SMART_SHIFT,
            VIRTUAL_GESTURE,
        ] {
            assert!(cids.contains(&wanted), "0x{wanted:04X}");
        }
        assert_eq!(cids.len(), 9);
    }

    #[test]
    fn control_info_decodes_from_the_wire_layout() {
        let back = by_cid(cid::BACK);
        assert_eq!(back.task, 0x003c);
        assert_eq!(back.group, 2);
        assert_eq!(back.group_mask, 0b011);
        assert_eq!(back.more_flags, 0x05);
        let ring = by_cid(0x01a0);
        assert_eq!(ring.task, 0x0109);
    }

    #[test]
    fn a_truncated_control_info_decodes_as_none() {
        assert_eq!(decode_info(&[0x00, 0x53, 0x00, 0x3c, 0x31, 0x00]), None);
        assert_eq!(decode_info(&[]), None);
        let without_more_flags = decode_info(&MX_MASTER_4_CONTROLS[3][..8]);
        assert_eq!(
            without_more_flags.map(|control| control.more_flags),
            Some(0)
        );
    }

    #[test]
    fn the_primary_buttons_are_neither_reprogrammable_nor_divertable() {
        for primary in [cid::LEFT, cid::RIGHT] {
            let control = by_cid(primary);
            // The exact byte: a flags field read from the wrong offset also lacks the bits.
            assert_eq!(control.flags, 0x01);
            assert!(!control.reprogrammable());
            assert!(!control.divertable());
            assert_eq!(control.group_mask, 0);
        }
    }

    #[test]
    fn the_buttons_musubi_acts_on_can_divert_presses_and_movement() {
        for wanted in [
            cid::MIDDLE,
            cid::BACK,
            cid::FORWARD,
            cid::GESTURE,
            cid::SMART_SHIFT,
        ] {
            let control = by_cid(wanted);
            assert!(
                control.reprogrammable() && control.divertable(),
                "0x{wanted:04X}"
            );
            assert!(control.diverts_movement(), "0x{wanted:04X}");
            assert!(!control.is_virtual());
        }
        assert!(by_cid(cid::VIRTUAL_GESTURE).is_virtual());
    }

    #[test]
    fn the_reporting_flags_join_two_bytes_that_are_not_adjacent() {
        let reporting = decode_reporting(&[0x00, 0xc3, 0x01, 0x00, 0x52, 0x04]);
        assert_eq!(
            reporting,
            Some(Reporting {
                cid: cid::GESTURE,
                flags: 0x0401,
                remap: cid::MIDDLE
            })
        );
        assert_eq!(reporting.map(|found| found.diverted()), Some(true));
    }

    #[test]
    fn a_remap_to_a_high_cid_is_not_taken_for_diversion() {
        let reporting = decode_reporting(&[0x00, 0xc3, 0x00, 0x01, 0xa0, 0x00]);
        assert_eq!(
            reporting.map(|found| (found.remap, found.flags)),
            Some((0x01a0, 0))
        );
        assert_eq!(reporting.map(|found| found.diverted()), Some(false));
    }

    #[test]
    fn persistent_diversion_counts_as_diverted_but_is_not_this_clients() {
        let persistent = decode_reporting(&[0x00, 0x53, 0x04, 0x00, 0x53, 0x00]);
        assert_eq!(persistent.map(|found| found.diverted()), Some(true));
        assert_eq!(
            persistent.map(|found| found.diversion()),
            Some(Diversion::Off)
        );
        let analytics_only = decode_reporting(&[0x00, 0x53, 0x00, 0x00, 0x53, 0x01]);
        assert_eq!(analytics_only.map(|found| found.diverted()), Some(false));
        let with_movement = decode_reporting(&[0x00, 0xc3, 0x11, 0x00, 0xc3, 0x00]);
        assert_eq!(
            with_movement.map(|found| found.diversion()),
            Some(Diversion::ButtonsAndMovement)
        );
        assert_eq!(decode_reporting(&[0x00, 0xc3, 0x01, 0x00, 0x52]), None);
    }

    #[test]
    fn diversion_writes_mark_only_diversion_and_raw_xy_valid() {
        let gesture = by_cid(cid::GESTURE);
        assert_eq!(
            diversion_write(&gesture, Diversion::Buttons),
            [0x00, 0xc3, 0x23, 0, 0]
        );
        assert_eq!(
            diversion_write(&gesture, Diversion::ButtonsAndMovement),
            [0x00, 0xc3, 0x33, 0, 0]
        );
        assert_eq!(
            diversion_write(&gesture, Diversion::Off),
            [0x00, 0xc3, 0x22, 0, 0]
        );
        let no_raw_xy = ControlInfo {
            more_flags: 0,
            ..gesture
        };
        assert_eq!(
            diversion_write(&no_raw_xy, Diversion::Buttons),
            [0x00, 0xc3, 0x03, 0, 0]
        );
        assert_eq!(
            diversion_write(&no_raw_xy, Diversion::Off),
            [0x00, 0xc3, 0x02, 0, 0]
        );
        // The persistent flag's valid bit (0x08) is never set: another app's stays.
        for diversion in [
            Diversion::Off,
            Diversion::Buttons,
            Diversion::ButtonsAndMovement,
        ] {
            assert_eq!(diversion_write(&gesture, diversion)[2] & 0x0c, 0);
        }
    }

    #[test]
    fn a_control_that_cannot_divert_is_refused() {
        assert!(refusal(&by_cid(cid::LEFT), Diversion::Buttons).is_some());
        assert_eq!(refusal(&by_cid(cid::LEFT), Diversion::Off), None);
        let no_raw_xy = ControlInfo {
            more_flags: 0,
            ..by_cid(cid::GESTURE)
        };
        assert_eq!(refusal(&no_raw_xy, Diversion::Buttons), None);
        assert!(refusal(&no_raw_xy, Diversion::ButtonsAndMovement).is_some());
    }

    #[test]
    fn held_controls_are_the_nonzero_cids() {
        let mut params = [0u8; 16];
        params[..4].copy_from_slice(&[0x00, 0xc3, 0x00, 0x53]);
        assert_eq!(held_controls(&params), [cid::GESTURE, cid::BACK]);
        assert_eq!(held_controls(&[0; 16]), Vec::<u16>::new(), "all released");
        params[8..10].copy_from_slice(&[0x00, 0x56]);
        assert_eq!(
            held_controls(&params),
            [cid::GESTURE, cid::BACK],
            "only four slots"
        );
    }

    #[test]
    fn movement_is_signed() {
        assert_eq!(movement(&[0xff, 0xfe, 0x00, 0x05]), Some((-2, 5)));
        assert_eq!(movement(&[0x00, 0x01]), None);
    }
}
