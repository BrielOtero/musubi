//! The onboard profiles gaming mice keep in their own memory (feature 0x8100): what each
//! button does, a backup taken before Musubi ever writes there, and the one write Musubi
//! makes, a single binding in the profile in use. Memory comes in sectors, each closed by a
//! CRC; the directory sits in sector 0, the profiles after it, and the factory set in ROM.

use std::fmt::{self, Write as _};

use super::{Transport, client::Client, frame::Error};

mod function {
    pub const DESCRIPTION: u8 = 0;
    pub const GET_MODE: u8 = 2;
    pub const GET_PROFILE: u8 = 4;
    /// Takes `[sector (2), offset (2)]`, big-endian, and replies with 16 bytes.
    pub const READ: u8 = 5;
    /// Takes `[sector (2), offset (2), length (2)]`, big-endian, then 16 bytes a frame, then
    /// the end, which may report an error though the data was written.
    pub const WRITE_START: u8 = 6;
    pub const WRITE: u8 = 7;
    pub const WRITE_END: u8 = 8;
    /// Replies with the DPI slot in use, from 0; only in onboard mode.
    pub const GET_DPI_INDEX: u8 = 0x0b;
    /// Takes the slot to use, held in RAM: nothing is written to memory.
    pub const SET_DPI_INDEX: u8 = 0x0c;
}

/// The mode in which the mouse runs its stored profile; in the other, host mode, the
/// computer drives its buttons.
pub const ONBOARD_MODE: u8 = 1;
pub const DIRECTORY: u16 = 0x0000;
/// The first factory profile, in ROM.
pub const ROM_PROFILE: u16 = 0x0101;
/// ROM sectors start here, and are never written.
const ROM: u16 = 0x0100;
/// F16 with no modifier, sent in place of the button's own job; reported as
/// `any_mouse::KEY_F16`, which says why F16.
pub const SPARE_KEY: [u8; 4] = [0x80, 0x02, 0x00, 0x6b];
/// The special functions that mark a button as the DPI button: next, previous and cycle
/// (not default 0x06 or shift 0x07).
const DPI_FUNCTIONS: [u8; 3] = [0x03, 0x04, 0x05];
/// The G203's DPI button as it leaves the factory, in every public dump: cycle the DPI.
pub const CYCLE_DPI: [u8; 4] = [0x90, 0x05, 0xff, 0xff];
/// A profile's button bindings start here, 4 bytes each.
const BINDINGS: usize = 32;
/// A profile's DPI slots, five little-endian u16 from offset 3; a 0 ends the list the DPI
/// button cycles through.
const DPI_SLOTS: std::ops::Range<usize> = 3..13;
/// A read returns this much; one past `size - 16` is refused, so the last read of a sector
/// overlaps the one before it.
const CHUNK: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Description {
    pub profiles: u8,
    pub rom_profiles: u8,
    pub buttons: u8,
    pub sectors: u16,
    /// 256 on the G203 Prodigy, 255 on the G203 LIGHTSYNC: never assume it.
    pub sector_size: u16,
}

impl Description {
    fn decode(params: &[u8]) -> Self {
        Self {
            profiles: params[3],
            rom_profiles: params[4],
            buttons: params[5],
            sectors: u16::from(params[6]),
            sector_size: u16::from_be_bytes([params[7], params[8]]),
        }
    }
}

/// A button's binding in a profile, as the mouse stores it in 4 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binding {
    /// A bitmap of mouse buttons, 0x0001 being the left.
    Button(u16),
    /// A HID keyboard usage with its modifier bitmap, 0 for none.
    Key {
        modifiers: u8,
        usage: u8,
    },
    Consumer(u16),
    /// One of the mouse's own functions, as 0x05 cycles the DPI.
    Special(u8),
    Nothing,
    Unused,
    Other([u8; 4]),
}

impl Binding {
    pub fn decode(bytes: [u8; 4]) -> Self {
        match bytes {
            [0xff, 0xff, 0xff, 0xff] => Self::Unused,
            [0x80, 0x00, ..] => Self::Nothing,
            [0x80, 0x01, high, low] => Self::Button(u16::from_be_bytes([high, low])),
            [0x80, 0x02, modifiers, usage] => Self::Key { modifiers, usage },
            [0x80, 0x03, high, low] => Self::Consumer(u16::from_be_bytes([high, low])),
            [0x90, code, ..] => Self::Special(code),
            other => Self::Other(other),
        }
    }
}

impl fmt::Display for Binding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Button(mask) => write!(f, "mouse button {mask:#06x}"),
            Self::Key { modifiers, usage } => {
                write!(f, "key {usage:#04x} with modifiers {modifiers:#04x}")
            }
            Self::Consumer(usage) => write!(f, "media key {usage:#06x}"),
            Self::Special(0x05) => f.write_str("cycle DPI"),
            Self::Special(code) => write!(f, "the mouse's function {code:#04x}"),
            Self::Nothing => f.write_str("nothing"),
            Self::Unused => f.write_str("unused"),
            Self::Other(bytes) => write!(f, "{}", hex(&bytes)),
        }
    }
}

/// CRC-16/CCITT-FALSE: polynomial 0x1021 from 0xFFFF, unreflected, as each sector carries it.
pub fn crc(data: &[u8]) -> u16 {
    data.iter().fold(0xffff, |crc, byte| {
        (0..8).fold(crc ^ (u16::from(*byte) << 8), |crc, _| {
            if crc & 0x8000 == 0 {
                crc << 1
            } else {
                (crc << 1) ^ 0x1021
            }
        })
    })
}

/// Whether a sector's last two bytes, big-endian, are the CRC of the rest.
pub fn intact(sector: &[u8]) -> bool {
    let Some(split) = sector.len().checked_sub(2) else {
        return false;
    };
    let (data, stored) = sector.split_at(split);
    crc(data).to_be_bytes() == stored
}

/// The binding of `button`, from 0, in a profile sector.
pub fn binding(profile: &[u8], button: usize) -> Option<[u8; 4]> {
    let at = BINDINGS + 4 * button;
    profile.get(at..at + 4)?.try_into().ok()
}

/// Recomputes a sector's CRC after a change: the mouse drops a profile whose CRC fails for
/// its factory one.
pub fn seal(sector: &mut [u8]) {
    let Some(end) = sector.len().checked_sub(2) else {
        return;
    };
    let crc = crc(&sector[..end]).to_be_bytes();
    sector[end..].copy_from_slice(&crc);
}

fn is_dpi_function(bytes: [u8; 4]) -> bool {
    matches!(Binding::decode(bytes), Binding::Special(code) if DPI_FUNCTIONS.contains(&code))
}

/// What the mouse's memory holds now, read twice and checked, enough to put it back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub description: Description,
    description_bytes: Vec<u8>,
    /// `ONBOARD_MODE`, or 2 for host mode.
    pub mode: u8,
    /// The profile in use, as its sector.
    pub profile: u16,
    /// Each sector read, by its number: the directory, the profile in use, and the factory
    /// profile when the mouse lets it be read.
    pub sectors: Vec<(u16, Vec<u8>)>,
}

/// `button`'s binding in `sector` as a backup (`Snapshot::backup`) holds it.
pub fn binding_in_backup(text: &str, sector: u16, button: usize) -> Option<[u8; 4]> {
    let wanted = format!("sector {sector:04x} ");
    let hex = text
        .lines()
        .find_map(|line| line.strip_prefix(wanted.as_str()))?;
    let bytes: Vec<u8> = (0..hex.len() / 2)
        .map(|at| u8::from_str_radix(hex.get(2 * at..2 * at + 2)?, 16).ok())
        .collect::<Option<_>>()?;
    binding(&bytes, button)
}

impl Snapshot {
    /// `index` is feature 0x8100's on the device. A sector that differs between two reads,
    /// or fails its CRC, is refused rather than kept as a backup.
    pub fn read<T: Transport>(
        client: &mut Client<T>,
        device: u8,
        index: u8,
    ) -> Result<Self, Error> {
        let description_bytes = client
            .request(device, index, function::DESCRIPTION, &[])?
            .params
            .to_vec();
        let description = Description::decode(&description_bytes);
        if usize::from(description.sector_size) < CHUNK + 2 {
            return Err(Error::Malformed("onboard memory sector size"));
        }
        let mode = client
            .request(device, index, function::GET_MODE, &[])?
            .params[0];
        let reply = client.request(device, index, function::GET_PROFILE, &[])?;
        let profile = u16::from_be_bytes([reply.params[0], reply.params[1]]);
        let mut sectors = Vec::new();
        for sector in [DIRECTORY, profile] {
            sectors.push((
                sector,
                read_checked(client, device, index, sector, description)?,
            ));
        }
        // The factory profile is a reference for later, not needed to read the buttons.
        match read_checked(client, device, index, ROM_PROFILE, description) {
            Ok(rom) => sectors.push((ROM_PROFILE, rom)),
            Err(error @ Error::Transport(_)) => return Err(error),
            Err(error) => tracing::debug!(%error, "could not read the factory profile"),
        }
        Ok(Self {
            description,
            description_bytes,
            mode,
            profile,
            sectors,
        })
    }

    pub fn sector(&self, number: u16) -> Option<&[u8]> {
        self.sectors
            .iter()
            .find(|(sector, _)| *sector == number)
            .map(|(_, data)| data.as_slice())
    }

    /// Whether Musubi may write the profile in use: never the directory or ROM.
    pub fn writable(&self) -> bool {
        self.profile != DIRECTORY && self.profile < ROM
    }

    /// `button`'s binding in the profile in use.
    pub fn button(&self, button: usize) -> Option<[u8; 4]> {
        binding(self.sector(self.profile)?, button)
    }

    /// The button that changes the DPI, from 0, with its binding as the mouse keeps it: one
    /// set to a DPI function, else the spare key on a button `before` (the first backup) or
    /// the factory profile says changed the DPI. With neither to go by, any spare key: only
    /// Musubi sets it.
    pub fn dpi_button(&self, before: Option<&str>) -> Option<(usize, [u8; 4])> {
        let buttons = 0..usize::from(self.description.buttons);
        let as_set = |button| Some((button, self.button(button)?));
        if let Some(found) = buttons
            .clone()
            .filter_map(as_set)
            .find(|(_, bytes)| is_dpi_function(*bytes))
        {
            return Some(found);
        }
        let mut spare = buttons
            .filter_map(as_set)
            .filter(|(_, bytes)| *bytes == SPARE_KEY);
        if before.is_none() && self.sector(ROM_PROFILE).is_none() {
            return spare.next();
        }
        spare.find(|(button, _)| {
            before
                .and_then(|text| binding_in_backup(text, self.profile, *button))
                .or_else(|| self.factory(*button))
                .is_some_and(is_dpi_function)
        })
    }

    /// The DPI slots the DPI button cycles through, in DPI.
    pub fn dpi_slots(&self) -> Vec<u16> {
        let Some(slots) = self.sector(self.profile).and_then(|p| p.get(DPI_SLOTS)) else {
            return Vec::new();
        };
        slots
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .take_while(|dpi| *dpi != 0 && *dpi != 0xffff)
            .collect()
    }

    /// Moves to the next DPI slot, as the DPI button does on its own; in RAM, so it writes
    /// nothing. The new slot, from 0.
    pub fn next_dpi<T: Transport>(
        &self,
        client: &mut Client<T>,
        device: u8,
        index: u8,
    ) -> Result<u8, Error> {
        let slots = u8::try_from(self.dpi_slots().len()).unwrap_or(u8::MAX);
        if slots == 0 {
            return Err(Error::Refused("the profile has no DPI slots".into()));
        }
        let now = client
            .request(device, index, function::GET_DPI_INDEX, &[])?
            .params[0];
        let next = now.saturating_add(1) % slots;
        client.request(device, index, function::SET_DPI_INDEX, &[next])?;
        Ok(next)
    }

    /// The button's binding as the factory sets it, from the ROM profile when it was read.
    pub fn factory(&self, button: usize) -> Option<[u8; 4]> {
        binding(self.sector(ROM_PROFILE)?, button)
    }

    /// Writes the profile in use only when `button`'s binding changes, then reads it back;
    /// true when it wrote. Never writes the directory or ROM.
    pub fn set_binding<T: Transport>(
        &mut self,
        client: &mut Client<T>,
        device: u8,
        index: u8,
        button: usize,
        bytes: [u8; 4],
    ) -> Result<bool, Error> {
        if !self.writable() {
            return Err(Error::Refused(format!(
                "sector {:04x} is not a writable profile",
                self.profile
            )));
        }
        let Some(profile) = self.sector(self.profile) else {
            return Err(Error::Refused("the profile in use was not read".into()));
        };
        let at = BINDINGS + 4 * button;
        if profile.get(at..at + 4) == Some(&bytes[..]) {
            return Ok(false);
        }
        let mut changed = profile.to_vec();
        let Some(slot) = changed.get_mut(at..at + 4) else {
            return Err(Error::Refused(format!(
                "the profile has no button {button}"
            )));
        };
        slot.copy_from_slice(&bytes);
        seal(&mut changed);
        let sector = self.profile;
        let size = self.description.sector_size;
        let Some((_, cached)) = self.sectors.iter_mut().find(|(n, _)| *n == sector) else {
            return Err(Error::Refused("the profile in use was not read".into()));
        };
        // Taken as written before it is: a write cut short may have reached the mouse, and
        // the next change must then write again rather than find it already so.
        *cached = changed.clone();
        write_sector(client, device, index, sector, &changed)?;
        let read = read_sector(client, device, index, sector, size)?;
        if read != changed {
            if intact(&read) {
                *cached = read.clone();
            }
            return Err(Error::NotKept(format!(
                "the profile's button {} kept {}",
                button + 1,
                binding(&read, button).map_or_else(String::new, |b| hex(&b))
            )));
        }
        Ok(true)
    }

    pub fn bindings(&self) -> Vec<Binding> {
        let Some(profile) = self.sector(self.profile) else {
            return Vec::new();
        };
        (0..usize::from(self.description.buttons))
            .filter_map(|button| binding(profile, button).map(Binding::decode))
            .collect()
    }

    /// As text, one line a field, with every byte in hex so it can be written back as read.
    pub fn backup(&self, device: &str) -> String {
        let mut text = format!(
            "# {device}: its onboard memory as read before Musubi changed anything.\n\
             description {}\nmode {}\nprofile {:04x}\n",
            hex(&self.description_bytes),
            self.mode,
            self.profile,
        );
        for (sector, data) in &self.sectors {
            let _ = writeln!(text, "sector {sector:04x} {}", hex(data));
        }
        text
    }
}

fn read_checked<T: Transport>(
    client: &mut Client<T>,
    device: u8,
    index: u8,
    sector: u16,
    description: Description,
) -> Result<Vec<u8>, Error> {
    let first = read_sector(client, device, index, sector, description.sector_size)?;
    let second = read_sector(client, device, index, sector, description.sector_size)?;
    if first != second {
        return Err(Error::Malformed("onboard memory read twice differs"));
    }
    if !intact(&first) {
        return Err(Error::Malformed("onboard memory sector fails its CRC"));
    }
    Ok(first)
}

/// Ignores the end's error (`function::WRITE_START`): the caller reads the sector back.
fn write_sector<T: Transport>(
    client: &mut Client<T>,
    device: u8,
    index: u8,
    sector: u16,
    data: &[u8],
) -> Result<(), Error> {
    let [high, low] = sector.to_be_bytes();
    let [length_high, length_low] = u16::try_from(data.len())
        .map_err(|_| Error::Malformed("onboard memory sector length"))?
        .to_be_bytes();
    client.request(
        device,
        index,
        function::WRITE_START,
        &[high, low, 0, 0, length_high, length_low],
    )?;
    for frame in data.chunks(CHUNK) {
        let mut padded = [0xff; CHUNK];
        padded[..frame.len()].copy_from_slice(frame);
        client.request(device, index, function::WRITE, &padded)?;
    }
    match client.request(device, index, function::WRITE_END, &[]) {
        Ok(_) | Err(Error::Device { .. }) => Ok(()),
        Err(error) => Err(error),
    }
}

fn read_sector<T: Transport>(
    client: &mut Client<T>,
    device: u8,
    index: u8,
    sector: u16,
    size: u16,
) -> Result<Vec<u8>, Error> {
    let size = usize::from(size);
    let mut data = vec![0; size];
    let mut offset = 0;
    while offset < size {
        let at = offset.min(size - CHUNK);
        let at_bytes = u16::try_from(at)
            .map_err(|_| Error::Malformed("onboard memory offset"))?
            .to_be_bytes();
        let [high, low] = sector.to_be_bytes();
        let reply = client.request(
            device,
            index,
            function::READ,
            &[high, low, at_bytes[0], at_bytes[1]],
        )?;
        data[at..at + CHUNK].copy_from_slice(&reply.params[..CHUNK]);
        offset = at + CHUNK;
    }
    Ok(data)
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(2 * bytes.len()), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_crc_is_ccitt_false() {
        assert_eq!(crc(b"123456789"), 0x29b1, "the algorithm's check value");
    }

    #[test]
    fn a_sector_is_intact_only_with_its_own_crc() {
        let mut sector = vec![0x5a; 254];
        sector.extend(crc(&sector).to_be_bytes());
        assert!(intact(&sector));
        sector[10] ^= 1;
        assert!(!intact(&sector));
    }

    #[test]
    fn a_backup_gives_back_a_buttons_binding() {
        let mut sector = vec![0u8; 256];
        sector[52..56].copy_from_slice(&CYCLE_DPI);
        let text = format!("mode 1\nsector 0001 {}\n", hex(&sector));
        assert_eq!(binding_in_backup(&text, 0x0001, 5), Some(CYCLE_DPI));
        assert_eq!(binding_in_backup(&text, 0x0000, 5), None, "another sector");
        assert_eq!(binding_in_backup("sector 0001 zz", 0x0001, 5), None);
    }

    #[test]
    fn bindings_read_as_the_mouse_stores_them() {
        assert_eq!(
            Binding::decode([0x90, 0x05, 0xff, 0xff]),
            Binding::Special(5)
        );
        assert_eq!(Binding::Special(5).to_string(), "cycle DPI");
        assert_eq!(
            Binding::decode([0x80, 0x01, 0x00, 0x10]),
            Binding::Button(0x10)
        );
        assert_eq!(
            Binding::decode([0x80, 0x02, 0x00, 0x6b]),
            Binding::Key {
                modifiers: 0,
                usage: 0x6b
            }
        );
        assert_eq!(Binding::decode([0xff; 4]), Binding::Unused);
    }
}
