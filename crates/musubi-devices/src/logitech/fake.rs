//! A simulated Logi Bolt receiver with a mouse on slot 2: empty slots answer HID++ 1.0
//! "unknown device", and the controls are an MX Master 4 capture. Switches make it silent,
//! refusing or noisy.

use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    rc::Rc,
    thread,
    time::Duration,
};

use super::{
    Transport,
    detect::DIRECT_INDEX,
    features::feature,
    frame::{Error, LONG_PARAMS, LONG_REPORT_ID, LONG_REPORT_LEN, SHORT_REPORT_ID},
    onboard, receiver,
};

pub const SLOT: u8 = 0x02;
// Feature indexes; any free ones serve.
pub const FIRMWARE_INDEX: u8 = 0x02;
pub const CONTROLS_INDEX: u8 = 0x0a;
pub const DPI_INDEX: u8 = 0x14;
pub const NAME_INDEX: u8 = 0x05;
pub const BATTERY_INDEX: u8 = 0x08;
pub const SMART_SHIFT_INDEX: u8 = 0x0d;
/// Where the older SmartShift feature sits, for a fake that has it instead.
pub const SMART_SHIFT_V1_INDEX: u8 = 0x0e;
pub const HIRES_WHEEL_INDEX: u8 = 0x0f;
pub const THUMB_WHEEL_INDEX: u8 = 0x10;
/// Where onboard profiles sit, for a fake given them.
pub const ONBOARD_INDEX: u8 = 0x11;
/// The MX Master 3S's own answers: 15 counts a notch, ratchet and invertible;
/// a thumb wheel of 18 steps a turn natively and 120 diverted, a positive turn leftward.
const HIRES_CAPABILITIES: [u8; 2] = [0x0f, 0x1c];
const THUMB_INFO: [u8; 8] = [0x00, 0x12, 0x00, 0x78, 0x00, 0x0f, 0x03, 0xe8];

/// getCidInfo payloads captured from an MX Master 4 over a Logi Bolt receiver.
pub const MX_MASTER_4_CONTROLS: [[u8; 9]; 9] = [
    [0x00, 0x50, 0x00, 0x38, 0x01, 0x00, 0x01, 0x00, 0x04], // Left click
    [0x00, 0x51, 0x00, 0x39, 0x01, 0x00, 0x01, 0x00, 0x04], // Right click
    [0x00, 0x52, 0x00, 0x3a, 0x31, 0x00, 0x02, 0x03, 0x05], // Middle click
    [0x00, 0x53, 0x00, 0x3c, 0x31, 0x00, 0x02, 0x03, 0x05], // Back
    [0x00, 0x56, 0x00, 0x3e, 0x31, 0x00, 0x02, 0x03, 0x05], // Forward
    [0x00, 0xc3, 0x00, 0x9c, 0x31, 0x00, 0x02, 0x03, 0x05], // Gesture button
    [0x00, 0xc4, 0x00, 0x9d, 0x31, 0x00, 0x02, 0x03, 0x05], // SmartShift button
    [0x01, 0xa0, 0x01, 0x09, 0x31, 0x00, 0x02, 0x03, 0x05], // Actions Ring
    [0x00, 0xd7, 0x00, 0xb4, 0xa0, 0x00, 0x03, 0x00, 0x03], // Virtual gesture button
];

/// getDeviceInfo, constructed since no capture of it exists, for a Bolt-only mouse: Bluetooth
/// LE with product id 0xB034, the MX Master 3S's.
const IDENTITY: [u8; 13] = [
    0x03, 0x12, 0x34, 0x56, 0x78, 0x00, 0x02, 0xb0, 0x34, 0, 0, 0, 0,
];
/// getSensorDpiList after the sensor index, constructed: 200 to 8000 DPI by 50.
const DPI_LIST: [u8; 6] = [0x00, 0xc8, 0xe0, 0x32, 0x1f, 0x40];

pub type Report = Vec<u8>;

const CONNECT_FAILED: u8 = 0x04;

/// The receiver's notice that the mouse in `SLOT` linked or dropped, with its wireless pid.
pub fn connection(linked: bool) -> Report {
    let flags = if linked { 0x02 } else { 0x42 };
    vec![SHORT_REPORT_ID, SLOT, 0x41, 0x10, flags, 0x34, 0xb0]
}

pub struct State {
    /// Feature id to index on the mouse in `SLOT`.
    pub features: HashMap<u16, u8>,
    pub name: &'static str,
    /// Its product id over the air, which getDeviceInfo reports.
    pub product: u16,
    /// The battery reply's first three bytes: percent, level, status.
    pub battery: [u8; 3],
    pub dpi: u16,
    /// SmartShift's status: mode (1 free spin, 2 ratchet), threshold, force.
    pub smart_shift: [u8; 3],
    /// The main wheel's mode byte, and the thumb wheel's `[diverted, flags]`.
    pub hires_mode: u8,
    pub thumb_status: [u8; 2],
    /// Onboard profiles: the description reply, and each sector of memory by its number.
    pub onboard_description: [u8; LONG_PARAMS],
    pub memory: HashMap<u16, Vec<u8>>,
    /// The DPI slot in use, from 0, as the onboard profile runs.
    pub dpi_index: u8,
    /// A write under way: its sector, its length, and the frames so far.
    writing: Option<(u16, usize, Vec<u8>)>,
    /// getCidInfo's answers, in order.
    pub controls: Vec<[u8; 9]>,
    /// Mapping flags by CID; each control maps to itself.
    pub reporting: HashMap<u16, u16>,
    /// The receiver's HID++ 1.0 registers, all zero until written.
    pub registers: HashMap<u8, [u8; 3]>,

    /// The mouse is on its own cable, answering as `DIRECT_INDEX` rather than `SLOT`.
    pub corded: bool,
    /// Answers nothing.
    pub silent: bool,
    /// The mouse is paired but its link is down: the receiver answers for it with HID++ 1.0
    /// "connect failed", as a Bolt receiver does for a sleeping MX Master 3S.
    pub asleep: bool,
    /// Fails every write, as a handle that went away does.
    pub broken: bool,
    /// Acknowledges writes and keeps its values.
    pub sticky: bool,
    /// Answers this feature index and function with this HID++ 2.0 error code.
    pub reject: Option<(u8, u8, u8)>,
    /// Sent ahead of every reply, as notifications arrive while a reply is awaited.
    pub noise: Vec<Report>,

    /// Every request received, in order.
    pub requests: Vec<Report>,
    outbox: VecDeque<Report>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            features: HashMap::from([
                (0x0003, FIRMWARE_INDEX),
                (0x0005, NAME_INDEX),
                (0x1004, BATTERY_INDEX),
                (0x1b04, CONTROLS_INDEX),
                (0x2201, DPI_INDEX),
                (0x2111, SMART_SHIFT_INDEX),
                (0x2121, HIRES_WHEEL_INDEX),
                (0x2150, THUMB_WHEEL_INDEX),
            ]),
            name: "MX Master 3S",
            product: 0xb034,
            // 68 % and discharging.
            battery: [68, 0x04, 0x00],
            dpi: 1000,
            smart_shift: [2, 30, 50],
            hires_mode: 0,
            thumb_status: [0, 0],
            onboard_description: [0; LONG_PARAMS],
            memory: HashMap::new(),
            dpi_index: 0,
            writing: None,
            controls: MX_MASTER_4_CONTROLS.to_vec(),
            reporting: MX_MASTER_4_CONTROLS
                .iter()
                .map(|row| (u16::from_be_bytes([row[0], row[1]]), 0))
                .collect(),
            registers: HashMap::new(),
            corded: false,
            silent: false,
            asleep: false,
            broken: false,
            sticky: false,
            reject: None,
            noise: Vec::new(),
            requests: Vec::new(),
            outbox: VecDeque::new(),
        }
    }
}

pub fn long(device: u8, feature: u8, address: u8, params: &[u8]) -> Report {
    let mut report = vec![0; LONG_REPORT_LEN];
    report[..4].copy_from_slice(&[LONG_REPORT_ID, device, feature, address]);
    report[4..4 + params.len()].copy_from_slice(params);
    report
}

/// A sector of `size` bytes filled by `fill`, closed by its CRC.
pub fn sector(size: usize, fill: impl Fn(usize) -> u8) -> Vec<u8> {
    let mut data: Vec<u8> = (0..size).map(fill).collect();
    onboard::seal(&mut data);
    data
}

impl State {
    /// Leaves the mouse only these controls.
    pub fn keep_controls(&mut self, cids: &[u16]) {
        self.controls
            .retain(|row| cids.contains(&u16::from_be_bytes([row[0], row[1]])));
    }

    /// Makes it a G203 on its cable, as public dumps read: no buttons to take, one profile at
    /// sector 1 with three DPI slots, and G6 cycling them. Sectors are 256 bytes on the
    /// Prodigy and 255 on the LIGHTSYNC.
    pub fn g203(&mut self, name: &'static str, sector_size: u16) {
        self.name = name;
        self.corded = true;
        self.features.remove(&feature::REPROG_CONTROLS);
        self.features
            .insert(feature::ONBOARD_PROFILES, ONBOARD_INDEX);
        let [high, low] = sector_size.to_be_bytes();
        self.onboard_description = [1, 4, 1, 1, 1, 6, 16, high, low, 0x0a, 0x01, 0, 0, 0, 0, 0];
        let size = usize::from(sector_size);
        self.memory.insert(
            onboard::DIRECTORY,
            sector(size, |at| {
                [0x00, 0x01, 0x01, 0x00].get(at).copied().unwrap_or(0xff)
            }),
        );
        // 400, 800 and 1600 DPI, then the end.
        let slots = [0x90, 0x01, 0x20, 0x03, 0x40, 0x06, 0, 0, 0, 0];
        let profile = sector(size, |at| match at {
            0 => 1,
            3..=12 => slots[at - 3],
            // G1 to G5: a mouse button each, one bit higher than the last.
            32..=51 => [0x80, 0x01, 0x00, 1 << ((at - 32) / 4)][at % 4],
            52..=55 => onboard::CYCLE_DPI[at - 52],
            _ => 0xff,
        });
        self.memory.insert(0x0001, profile.clone());
        self.memory.insert(onboard::ROM_PROFILE, profile);
    }

    /// A report waiting before the next request, such as a notification.
    pub fn queue(&mut self, report: Report) {
        self.outbox.push_back(report);
    }

    fn reply_to(&mut self, request: &[u8]) -> Option<Report> {
        if let &[SHORT_REPORT_ID, receiver::INDEX, sub_id, register, a, b, c] = request {
            if sub_id == receiver::SET_REGISTER {
                self.registers.insert(register, [a, b, c]);
            }
            let [a, b, c] = self.registers.get(&register).copied().unwrap_or_default();
            return Some(vec![
                SHORT_REPORT_ID,
                receiver::INDEX,
                sub_id,
                register,
                a,
                b,
                c,
            ]);
        }
        let &[LONG_REPORT_ID, device, feature, address, ref params @ ..] = request else {
            return None;
        };
        let params: &[u8; LONG_PARAMS] = params.try_into().ok()?;
        let here = if self.corded { DIRECT_INDEX } else { SLOT };
        if device != here || self.asleep {
            let code = if device == here {
                CONNECT_FAILED
            } else {
                Error::UNKNOWN_DEVICE
            };
            return Some(vec![
                SHORT_REPORT_ID,
                device,
                0x8f,
                feature,
                address,
                code,
                0x00,
            ]);
        }
        if let Some((index, function, code)) = self.reject
            && (index, function) == (feature, address >> 4)
        {
            return Some(long(device, 0xff, feature, &[address, code]));
        }
        let data = self.answer(feature, address >> 4, params)?;
        Some(long(device, feature, address, &data))
    }

    fn answer(&mut self, feature: u8, function: u8, params: &[u8; LONG_PARAMS]) -> Option<Vec<u8>> {
        let cid = u16::from_be_bytes([params[0], params[1]]);
        Some(match (feature, function) {
            (0x00, 0) => {
                let index = self.features.get(&cid).copied().unwrap_or(0);
                vec![index, 0x00, 0x02]
            }
            // Protocol 4.5, with the ping byte echoed.
            (0x00, 1) => vec![0x04, 0x05, params[2]],
            (FIRMWARE_INDEX, 0) => {
                let mut identity = IDENTITY;
                identity[7..9].copy_from_slice(&self.product.to_be_bytes());
                identity.to_vec()
            }
            (NAME_INDEX, 0) => vec![u8::try_from(self.name.len()).ok()?],
            (NAME_INDEX, 1) => {
                let rest = self.name.as_bytes().get(usize::from(params[0])..)?;
                rest[..rest.len().min(LONG_PARAMS)].to_vec()
            }
            (BATTERY_INDEX, _) => self.battery.to_vec(),
            (DPI_INDEX, 1) => [&[0x00][..], &DPI_LIST].concat(),
            (DPI_INDEX, 2) => [&[0x00][..], &self.dpi.to_be_bytes(), &[0x03, 0xe8]].concat(),
            (DPI_INDEX, 3) => {
                if !self.sticky {
                    self.dpi = u16::from_be_bytes([params[1], params[2]]);
                }
                params[..3].to_vec()
            }
            (HIRES_WHEEL_INDEX, 0) => HIRES_CAPABILITIES.to_vec(),
            (HIRES_WHEEL_INDEX, 1) => vec![self.hires_mode],
            (HIRES_WHEEL_INDEX, 2) => {
                self.hires_mode = params[0];
                vec![self.hires_mode]
            }
            (THUMB_WHEEL_INDEX, 0) => THUMB_INFO.to_vec(),
            (THUMB_WHEEL_INDEX, 1) => self.thumb_status.to_vec(),
            (THUMB_WHEEL_INDEX, 2) => {
                if !self.sticky {
                    self.thumb_status = [params[0], params[1]];
                }
                self.thumb_status.to_vec()
            }
            (SMART_SHIFT_V1_INDEX, 0) | (SMART_SHIFT_INDEX, 1) => self.smart_shift.to_vec(),
            (SMART_SHIFT_V1_INDEX, 1) | (SMART_SHIFT_INDEX, 2) => {
                if !self.sticky {
                    self.smart_shift = [params[0], params[1], params[2]];
                }
                Vec::new()
            }
            (ONBOARD_INDEX, 0) => self.onboard_description.to_vec(),
            (ONBOARD_INDEX, 2) => vec![1],
            (ONBOARD_INDEX, 4) => vec![0x00, 0x01],
            // Refuses a read starting past a sector's last 16 bytes; silently, where the mouse
            // answers invalid argument.
            (ONBOARD_INDEX, 5) => {
                let sector = u16::from_be_bytes([params[0], params[1]]);
                let offset = usize::from(u16::from_be_bytes([params[2], params[3]]));
                self.memory.get(&sector)?.get(offset..offset + 16)?.to_vec()
            }
            (ONBOARD_INDEX, 6) => {
                let sector = u16::from_be_bytes([params[0], params[1]]);
                let length = usize::from(u16::from_be_bytes([params[4], params[5]]));
                self.writing = Some((sector, length, Vec::new()));
                Vec::new()
            }
            (ONBOARD_INDEX, 7) => {
                let (_, _, frames) = self.writing.as_mut()?;
                frames.extend_from_slice(&params[..16]);
                vec![0, u8::try_from(frames.len() / 16).ok()?]
            }
            (ONBOARD_INDEX, 8) => {
                let (sector, length, frames) = self.writing.take()?;
                if !self.sticky {
                    self.memory.insert(sector, frames.get(..length)?.to_vec());
                }
                Vec::new()
            }
            (ONBOARD_INDEX, 0x0b) => vec![self.dpi_index],
            (ONBOARD_INDEX, 0x0c) => {
                self.dpi_index = params[0];
                Vec::new()
            }
            (CONTROLS_INDEX, 0) => vec![u8::try_from(self.controls.len()).ok()?],
            (CONTROLS_INDEX, 1) => self.controls.get(usize::from(params[0]))?.to_vec(),
            (CONTROLS_INDEX, 2) => {
                let flags = self.reporting.get(&cid)?.to_be_bytes();
                vec![
                    params[0], params[1], flags[1], params[0], params[1], flags[0],
                ]
            }
            (CONTROLS_INDEX, 3) => {
                if !self.sticky {
                    self.set_reporting(cid, params[2]);
                }
                Vec::new()
            }
            _ => Vec::new(),
        })
    }

    /// A flag changes only when its valid bit, one position higher, is set too: a fake that
    /// took the byte as is would let a wrong flags value pass.
    fn set_reporting(&mut self, cid: u16, written: u8) {
        let Some(flags) = self.reporting.get_mut(&cid) else {
            return;
        };
        for flag in [0x01, 0x04, 0x10] {
            if written & (flag << 1) != 0 {
                *flags = if written & flag != 0 {
                    *flags | u16::from(flag)
                } else {
                    *flags & !u16::from(flag)
                };
            }
        }
    }
}

/// Shared, so a test keeps a handle on the state while the client owns the transport.
#[derive(Clone, Default)]
pub struct FakeBolt(Rc<RefCell<State>>);

impl FakeBolt {
    pub fn with(change: impl FnOnce(&mut State)) -> Self {
        let fake = Self::default();
        change(&mut fake.0.borrow_mut());
        fake
    }

    pub fn state(&self) -> std::cell::RefMut<'_, State> {
        self.0.borrow_mut()
    }
}

impl Transport for FakeBolt {
    fn write(&self, data: &[u8]) -> Result<usize, crate::LinkError> {
        let mut state = self.0.borrow_mut();
        if state.broken {
            return Err(crate::LinkError::new("the device was unplugged"));
        }
        state.requests.push(data.to_vec());
        if state.silent {
            return Ok(data.len());
        }
        let noise = state.noise.clone();
        if let Some(reply) = state.reply_to(data) {
            state.outbox.extend(noise);
            state.outbox.push_back(reply);
        }
        Ok(data.len())
    }

    fn read_timeout(&self, buffer: &mut [u8], timeout_ms: i32) -> Result<usize, crate::LinkError> {
        if let Some(report) = self.0.borrow_mut().outbox.pop_front() {
            buffer[..report.len()].copy_from_slice(&report);
            return Ok(report.len());
        }
        thread::sleep(Duration::from_millis(
            u64::try_from(timeout_ms.min(1)).unwrap_or(0),
        ));
        Ok(0)
    }
}
