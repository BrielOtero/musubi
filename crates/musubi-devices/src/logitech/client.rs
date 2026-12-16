//! A HID++ 2.0 client over any `Transport`. It sends one request at a time, as receivers
//! expect, and keeps what arrives meanwhile for the caller.

use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};

use super::{
    Transport,
    controls::{self, ControlInfo, Diversion, Reporting},
    features::{
        Battery, Identity, decode_battery_status, decode_dpi, decode_dpi_list, decode_identity,
        decode_name, decode_unified_battery, feature,
        function::{
            adjustable_dpi, battery_status, device_name, firmware, hires_wheel, root, smart_shift,
            thumb_wheel, unified_battery,
        },
    },
    frame::{self, Error, LONG_PARAMS, Message},
    receiver,
};

/// Every device has the root feature at index 0, which is why 0 marks a missing one.
const ROOT_INDEX: u8 = 0;
/// The MX Master 3S has one sensor, so sensor 0 alone is addressed.
const SENSOR: u8 = 0;
/// Reports kept for the caller while nobody reads them; past this the oldest go first.
const PENDING_LIMIT: usize = 64;
/// Wider than a long report, so a longer one on the same handle is skipped whole.
const READ_BUFFER: usize = 64;

/// How long to wait for answers and before asking again; tests shorten them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    pub reply: Duration,
    /// For a probe of an index that may have nothing on it.
    pub probe: Duration,
    /// Before asking again a mouse that did not say what it is; doubled each time, up to
    /// `MOST_RETRY`.
    pub retry: Duration,
}

impl Timing {
    /// A Bolt mouse that is awake answers within tens of milliseconds; past 2 s it has gone
    /// to sleep, and a re-divert waits for its next report instead. A request that times out
    /// is not sent again.
    pub const DEVICE: Self = Self {
        reply: Duration::from_millis(2000),
        probe: Duration::from_millis(800),
        retry: Duration::from_secs(3),
    };
}

/// A device that answered on one of the indexes probed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Paired {
    pub index: u8,
    /// `None` when the device does not list one.
    pub wireless_pid: Option<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The diverted controls held now, by CID; empty once all are released.
    Buttons(Vec<u16>),
    /// Sensor counts moved while a control diverted with movement is held.
    Movement { dx: i16, dy: i16 },
    /// The main wheel turned, while diverted: positive is up, in hi-res counts or notches.
    Wheel { delta: i16, hires: bool },
    /// The thumb wheel turned, while diverted, in its diverted steps as the mouse counts
    /// them.
    ThumbWheel { rotation: i16 },
}

/// What a mouse's wheels are, for the ones it has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wheels {
    /// Hi-res counts per notch of the main wheel; `None` without feature 0x2121.
    pub notch: Option<u8>,
    pub thumb: Option<ThumbWheel>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThumbWheel {
    /// Steps per turn natively, and when diverted.
    pub native: u16,
    pub diverted: u16,
    /// Whether a positive rotation is to the right.
    pub rightward: bool,
}

pub struct Client<T> {
    transport: T,
    timing: Timing,
    /// By device index and feature id; `None` for a feature the device lacks.
    features: HashMap<(u8, u16), Option<u8>>,
    /// Each device's control table, read once.
    controls: HashMap<u8, Vec<ControlInfo>>,
    /// Reports that arrived while a reply was awaited, oldest first.
    pending: VecDeque<Message>,
}

impl<T: Transport> Client<T> {
    pub fn new(transport: T) -> Self {
        Self::with_timing(transport, Timing::DEVICE)
    }

    pub fn with_timing(transport: T, timing: Timing) -> Self {
        Self {
            transport,
            timing,
            features: HashMap::new(),
            controls: HashMap::new(),
            pending: VecDeque::new(),
        }
    }

    pub fn timing(&self) -> Timing {
        self.timing
    }

    /// Sends one long request and waits for its reply or its error.
    pub fn request(
        &mut self,
        device: u8,
        feature: u8,
        function: u8,
        params: &[u8],
    ) -> Result<Message, Error> {
        self.exchange(device, feature, function, params, self.timing.reply)
    }

    fn exchange(
        &mut self,
        device: u8,
        feature: u8,
        function: u8,
        params: &[u8],
        timeout: Duration,
    ) -> Result<Message, Error> {
        let request = frame::request(device, feature, function, params)?;
        self.send(&request, device, feature, frame::address(function), timeout)
    }

    /// Writes `request` and waits for what answers `device`, `feature` and `address`.
    fn send(
        &mut self,
        request: &[u8],
        device: u8,
        feature: u8,
        address: u8,
        timeout: Duration,
    ) -> Result<Message, Error> {
        self.transport.write(request).map_err(Error::Transport)?;
        let deadline = Instant::now() + timeout;
        let mut buffer = [0; READ_BUFFER];
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::Timeout);
            }
            let length = self
                .transport
                .read_timeout(&mut buffer, millis(left))
                .map_err(Error::Transport)?;
            let Some(message) = Message::parse(&buffer[..length.min(READ_BUFFER)]) else {
                continue;
            };
            match frame::answer(&message, device, feature, address) {
                Some(outcome) => return outcome,
                None => self.keep(message),
            }
        }
    }

    fn keep(&mut self, message: Message) {
        if self.pending.len() == PENDING_LIMIT {
            self.pending.pop_front();
        }
        self.pending.push_back(message);
    }

    /// The next report that is not a reply: first those kept while replies were awaited,
    /// then one read within `timeout_ms`. `None` when none came.
    pub fn next_notification(&mut self, timeout_ms: i32) -> Result<Option<Message>, Error> {
        if let Some(message) = self.pending.pop_front() {
            return Ok(Some(message));
        }
        let mut buffer = [0; READ_BUFFER];
        let length = self
            .transport
            .read_timeout(&mut buffer, timeout_ms)
            .map_err(Error::Transport)?;
        Ok(Message::parse(&buffer[..length.min(READ_BUFFER)]))
    }

    /// What a notification from `next_notification` means, for a device whose controls
    /// were read or diverted through this client.
    pub fn event(&self, message: &Message) -> Option<Event> {
        if message.software_id() != 0 {
            return None;
        }
        let index = |id| self.features.get(&(message.device, id)).copied().flatten();
        let params = &message.params;
        if index(feature::HIRES_WHEEL) == Some(message.feature) {
            return (message.function() == hires_wheel::MOVEMENT).then(|| Event::Wheel {
                delta: i16::from_be_bytes([params[1], params[2]]),
                hires: params[0] & hires_wheel::HIRES_EVENT != 0,
            });
        }
        if index(feature::THUMB_WHEEL) == Some(message.feature) {
            return (message.function() == thumb_wheel::ROTATION).then(|| Event::ThumbWheel {
                rotation: i16::from_be_bytes([params[0], params[1]]),
            });
        }
        if index(feature::REPROG_CONTROLS) != Some(message.feature) {
            return None;
        }
        match message.function() {
            controls::function::DIVERTED_BUTTONS => {
                Some(Event::Buttons(controls::held_controls(&message.params)))
            }
            controls::function::DIVERTED_MOVEMENT => {
                controls::movement(&message.params).map(|(dx, dy)| Event::Movement { dx, dy })
            }
            _ => None,
        }
    }

    /// A receiver register's three bytes. A register reply echoes the sub-id and register
    /// where a HID++ 2.0 reply echoes the feature and function, so it is matched the same way.
    pub fn register(&mut self, register: u8) -> Result<[u8; 3], Error> {
        let request = receiver::request(receiver::GET_REGISTER, register, [0; 3]);
        let reply = self.send(
            &request,
            receiver::INDEX,
            receiver::GET_REGISTER,
            register,
            self.timing.reply,
        )?;
        Ok([reply.params[0], reply.params[1], reply.params[2]])
    }

    pub fn set_register(&mut self, register: u8, value: [u8; 3]) -> Result<(), Error> {
        let request = receiver::request(receiver::SET_REGISTER, register, value);
        self.send(
            &request,
            receiver::INDEX,
            receiver::SET_REGISTER,
            register,
            self.timing.reply,
        )
        .map(drop)
    }

    /// Drops what is known about `device`, for when another device takes its index.
    pub fn forget(&mut self, device: u8) {
        self.features.retain(|(index, _), _| *index != device);
        self.controls.remove(&device);
    }

    /// The HID++ protocol version the device speaks, as (major, minor).
    pub fn ping(&mut self, device: u8) -> Result<(u8, u8), Error> {
        let reply = self.request(device, ROOT_INDEX, root::PING, &[0, 0, 0])?;
        Ok((reply.params[0], reply.params[1]))
    }

    /// The device's index for a feature id, or `None` when it lacks it; asked once.
    pub fn feature(&mut self, device: u8, id: u16) -> Result<Option<u8>, Error> {
        self.lookup(device, id, self.timing.reply)
    }

    fn lookup(&mut self, device: u8, id: u16, timeout: Duration) -> Result<Option<u8>, Error> {
        if let Some(&known) = self.features.get(&(device, id)) {
            return Ok(known);
        }
        let reply = self.exchange(
            device,
            ROOT_INDEX,
            root::GET_FEATURE,
            &id.to_be_bytes(),
            timeout,
        )?;
        let index = Some(reply.params[0]).filter(|index| *index != ROOT_INDEX);
        self.features.insert((device, id), index);
        Ok(index)
    }

    fn require(&mut self, device: u8, id: u16) -> Result<u8, Error> {
        self.feature(device, id)?.ok_or(Error::Unsupported(id))
    }

    /// The devices that answer on `indexes`, such as a receiver's pairing slots. Asks
    /// for feature 0x0003: any HID++ 2.0 answer means a device, while a HID++ 1.0 error or
    /// silence means none.
    pub fn find_devices(&mut self, indexes: &[u8]) -> Result<Vec<Paired>, Error> {
        let mut found = Vec::new();
        for &index in indexes {
            if let Some(paired) = self.probe(index)? {
                found.push(paired);
            }
        }
        Ok(found)
    }

    fn probe(&mut self, index: u8) -> Result<Option<Paired>, Error> {
        let identity = match self.lookup(index, feature::FIRMWARE, self.timing.probe) {
            // It answered, so it counts even if it says no more.
            Ok(Some(firmware)) => match self.read_identity(index, firmware) {
                Err(error @ Error::Transport(_)) => return Err(error),
                outcome => outcome.ok().flatten(),
            },
            Ok(None) | Err(Error::Device { .. }) => None,
            Err(Error::Timeout | Error::Receiver { .. }) => return Ok(None),
            Err(error) => return Err(error),
        };
        Ok(Some(Paired {
            index,
            wireless_pid: identity.and_then(|identity| identity.wireless_pid()),
        }))
    }

    /// The product id the device uses on each link; `None` when it does not say.
    pub fn identity(&mut self, device: u8) -> Result<Option<Identity>, Error> {
        match self.feature(device, feature::FIRMWARE)? {
            Some(firmware) => self.read_identity(device, firmware),
            None => Ok(None),
        }
    }

    fn read_identity(&mut self, device: u8, firmware: u8) -> Result<Option<Identity>, Error> {
        match self.request(device, firmware, firmware::GET_DEVICE_INFO, &[]) {
            Ok(reply) => Ok(decode_identity(&reply.params)),
            Err(Error::Device { .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn name(&mut self, device: u8) -> Result<String, Error> {
        let index = self.require(device, feature::DEVICE_NAME)?;
        let length = self
            .request(device, index, device_name::GET_LENGTH, &[])?
            .params[0];
        let mut bytes = Vec::with_capacity(length.into());
        for offset in (0..length).step_by(LONG_PARAMS) {
            let reply = self.request(device, index, device_name::GET_NAME, &[offset])?;
            let take = usize::from(length - offset).min(LONG_PARAMS);
            bytes.extend_from_slice(&reply.params[..take]);
        }
        Ok(decode_name(&bytes))
    }

    /// From 0x1004, or 0x1000 on a mouse without it.
    pub fn battery(&mut self, device: u8) -> Result<Battery, Error> {
        if let Some(index) = self.feature(device, feature::UNIFIED_BATTERY)? {
            let reply = self.request(device, index, unified_battery::GET_STATUS, &[])?;
            return decode_unified_battery(&reply.params).ok_or(Error::Malformed("battery"));
        }
        let index = self
            .feature(device, feature::BATTERY_STATUS)?
            .ok_or(Error::Unsupported(feature::UNIFIED_BATTERY))?;
        let reply = self.request(device, index, battery_status::GET_LEVEL, &[])?;
        decode_battery_status(&reply.params).ok_or(Error::Malformed("battery"))
    }

    /// Every DPI the sensor offers, lowest first.
    pub fn dpi_options(&mut self, device: u8) -> Result<Vec<u16>, Error> {
        let index = self.require(device, feature::ADJUSTABLE_DPI)?;
        let reply = self.request(device, index, adjustable_dpi::GET_DPI_LIST, &[SENSOR])?;
        Ok(decode_dpi_list(&reply.params[1..]))
    }

    pub fn dpi(&mut self, device: u8) -> Result<u16, Error> {
        let index = self.require(device, feature::ADJUSTABLE_DPI)?;
        let reply = self.request(device, index, adjustable_dpi::GET_DPI, &[SENSOR])?;
        decode_dpi(&reply.params).ok_or(Error::Malformed("DPI"))
    }

    /// Refuses a DPI the sensor does not offer before writing, and reads the result back.
    pub fn set_dpi(&mut self, device: u8, dpi: u16) -> Result<u16, Error> {
        if !self.dpi_options(device)?.contains(&dpi) {
            return Err(Error::Refused(format!(
                "this mouse does not offer {dpi} DPI"
            )));
        }
        let index = self.require(device, feature::ADJUSTABLE_DPI)?;
        let [high, low] = dpi.to_be_bytes();
        self.request(device, index, adjustable_dpi::SET_DPI, &[SENSOR, high, low])?;
        let kept = self.dpi(device)?;
        if kept != dpi {
            return Err(Error::NotKept(format!(
                "the mouse kept {kept} DPI instead of {dpi}"
            )));
        }
        Ok(kept)
    }

    /// The device's control table. A row that does not decode is left out rather than
    /// guessed at.
    pub fn controls(&mut self, device: u8) -> Result<Vec<ControlInfo>, Error> {
        if let Some(table) = self.controls.get(&device) {
            return Ok(table.clone());
        }
        let index = self.require(device, feature::REPROG_CONTROLS)?;
        let count = self
            .request(device, index, controls::function::GET_COUNT, &[])?
            .params[0];
        let mut table = Vec::with_capacity(count.into());
        for position in 0..count {
            let reply = self.request(device, index, controls::function::GET_INFO, &[position])?;
            table.extend(controls::decode_info(&reply.params));
        }
        self.controls.insert(device, table.clone());
        Ok(table)
    }

    pub fn reporting(&mut self, device: u8, cid: u16) -> Result<Reporting, Error> {
        let index = self.require(device, feature::REPROG_CONTROLS)?;
        let reply = self.request(
            device,
            index,
            controls::function::GET_REPORTING,
            &cid.to_be_bytes(),
        )?;
        controls::decode_reporting(&reply.params)
            .filter(|reporting| reporting.cid == cid)
            .ok_or(Error::Malformed("control reporting"))
    }

    /// The wheels the mouse has, read once when it is found.
    pub fn wheels(&mut self, device: u8) -> Result<Wheels, Error> {
        let mut wheels = Wheels::default();
        if let Some(index) = self.feature(device, feature::HIRES_WHEEL)? {
            let reply = self.request(device, index, hires_wheel::GET_CAPABILITIES, &[])?;
            wheels.notch = Some(reply.params[0].max(1));
        }
        if let Some(index) = self.feature(device, feature::THUMB_WHEEL)? {
            let reply = self.request(device, index, thumb_wheel::GET_INFO, &[])?;
            let params = reply.params;
            wheels.thumb = Some(ThumbWheel {
                native: u16::from_be_bytes([params[0], params[1]]).max(1),
                diverted: u16::from_be_bytes([params[2], params[3]]).max(1),
                rightward: params[4] != 0,
            });
        }
        Ok(wheels)
    }

    /// Sends the main wheel's turns to HID++ events, or back to scrolling, keeping its
    /// hi-res and inverted settings.
    pub fn divert_wheel(&mut self, device: u8, divert: bool) -> Result<(), Error> {
        let index = self.require(device, feature::HIRES_WHEEL)?;
        let mode = self
            .request(device, index, hires_wheel::GET_MODE, &[])?
            .params[0];
        let wanted = if divert {
            mode | hires_wheel::TARGET
        } else {
            mode & !hires_wheel::TARGET
        };
        if wanted != mode {
            self.request(device, index, hires_wheel::SET_MODE, &[wanted])?;
        }
        Ok(())
    }

    /// The same for the thumb wheel, keeping whether it is inverted.
    pub fn divert_thumb_wheel(&mut self, device: u8, divert: bool) -> Result<(), Error> {
        let index = self.require(device, feature::THUMB_WHEEL)?;
        let status = self
            .request(device, index, thumb_wheel::GET_STATUS, &[])?
            .params;
        if (status[0] != 0) != divert {
            self.request(
                device,
                index,
                thumb_wheel::SET_REPORTING,
                &[u8::from(divert), status[1] & thumb_wheel::INVERTED],
            )?;
        }
        Ok(())
    }

    /// Switches the wheel between ratchet and free spin, as the mode shift button does on
    /// its own; true when it is now ratchet.
    pub fn toggle_ratchet(&mut self, device: u8) -> Result<bool, Error> {
        let feature = self.smart_shift_feature(device)?;
        let [mode, threshold, force] = self.smart_shift_status(device, feature)?;
        let ratchet = mode != smart_shift::RATCHET;
        self.write_smart_shift(device, feature, [ratchet_mode(ratchet), threshold, force])?;
        Ok(ratchet)
    }

    /// `None` without SmartShift or a thumb wheel.
    pub fn wheel(&mut self, device: u8) -> Result<Option<crate::Wheel>, Error> {
        let smart_shift = match self.smart_shift_feature(device) {
            Ok(feature) => {
                let [mode, threshold, _] = self.smart_shift_status(device, feature)?;
                Some(crate::SmartShift {
                    ratchet: mode == smart_shift::RATCHET,
                    threshold: (threshold < smart_shift::NOTCHED_FROM).then_some(threshold.max(1)),
                })
            }
            Err(Error::Unsupported(_)) => None,
            Err(error) => return Err(error),
        };
        let thumb_reversed = match self.feature(device, feature::THUMB_WHEEL)? {
            Some(index) => {
                let status = self.request(device, index, thumb_wheel::GET_STATUS, &[])?;
                Some(status.params[1] & thumb_wheel::INVERTED != 0)
            }
            None => None,
        };
        Ok(
            (smart_shift.is_some() || thumb_reversed.is_some()).then_some(crate::Wheel {
                smart_shift,
                thumb_reversed,
            }),
        )
    }

    pub fn set_ratchet(&mut self, device: u8, ratchet: bool) -> Result<(), Error> {
        let feature = self.smart_shift_feature(device)?;
        let [_, threshold, force] = self.smart_shift_status(device, feature)?;
        self.write_smart_shift(device, feature, [ratchet_mode(ratchet), threshold, force])
    }

    /// `None` for never. SmartShift acts only on a notched wheel, so a threshold notches it.
    pub fn set_threshold(&mut self, device: u8, threshold: Option<u8>) -> Result<(), Error> {
        let feature = self.smart_shift_feature(device)?;
        let [mode, _, force] = self.smart_shift_status(device, feature)?;
        let (mode, threshold) = match threshold {
            Some(threshold) => (
                smart_shift::RATCHET,
                threshold.clamp(1, smart_shift::NOTCHED_FROM - 1),
            ),
            None => (mode, smart_shift::NEVER),
        };
        self.write_smart_shift(device, feature, [mode, threshold, force])
    }

    pub fn set_thumb_reversed(&mut self, device: u8, reversed: bool) -> Result<(), Error> {
        let index = self.require(device, feature::THUMB_WHEEL)?;
        let diverted = self
            .request(device, index, thumb_wheel::GET_STATUS, &[])?
            .params[0];
        self.request(
            device,
            index,
            thumb_wheel::SET_REPORTING,
            &[diverted, u8::from(reversed)],
        )?;
        let flags = self
            .request(device, index, thumb_wheel::GET_STATUS, &[])?
            .params[1];
        if (flags & thumb_wheel::INVERTED != 0) != reversed {
            return Err(Error::NotKept(format!(
                "the thumb wheel stayed {}",
                if reversed { "unreversed" } else { "reversed" }
            )));
        }
        Ok(())
    }

    /// 0x2111, or the older 0x2110, which the MX Master 3S has.
    fn smart_shift_feature(&mut self, device: u8) -> Result<SmartShiftFeature, Error> {
        if let Some(index) = self.feature(device, feature::SMART_SHIFT_TUNABLE)? {
            return Ok(SmartShiftFeature {
                index,
                write: smart_shift::v2::SET_STATUS,
                read: smart_shift::v2::GET_STATUS,
                tunable: true,
            });
        }
        Ok(SmartShiftFeature {
            index: self.require(device, feature::SMART_SHIFT)?,
            write: smart_shift::v1::SET_STATUS,
            read: smart_shift::v1::GET_STATUS,
            tunable: false,
        })
    }

    /// `[mode, threshold, force]`, ready to be written back. 0x2110 reads its default
    /// threshold in the last byte and takes 0 there, which keeps it.
    fn smart_shift_status(
        &mut self,
        device: u8,
        feature: SmartShiftFeature,
    ) -> Result<[u8; 3], Error> {
        let status = self
            .request(device, feature.index, feature.read, &[])?
            .params;
        Ok([
            status[0],
            status[1],
            if feature.tunable { status[2] } else { 0 },
        ])
    }

    /// Writes the status, then reads it back: a mouse can take a write and keep its own.
    fn write_smart_shift(
        &mut self,
        device: u8,
        feature: SmartShiftFeature,
        status: [u8; 3],
    ) -> Result<(), Error> {
        self.request(device, feature.index, feature.write, &status)?;
        let [mode, threshold, _] = self.smart_shift_status(device, feature)?;
        if [mode, threshold] != [status[0], status[1]] {
            return Err(Error::NotKept(format!(
                "SmartShift stayed at mode {mode} and threshold {threshold}"
            )));
        }
        Ok(())
    }

    /// Diverts a control's presses to `Event`s, or hands it back to the mouse with
    /// `Diversion::Off`, then reads it back. The mouse forgets a diversion when switched
    /// off and on, so divert again whenever it reconnects.
    pub fn set_diversion(
        &mut self,
        device: u8,
        cid: u16,
        diversion: Diversion,
    ) -> Result<Reporting, Error> {
        let control = self
            .controls(device)?
            .into_iter()
            .find(|control| control.cid == cid)
            .ok_or_else(|| Error::Refused(format!("this mouse has no control 0x{cid:04X}")))?;
        if let Some(refusal) = controls::refusal(&control, diversion) {
            return Err(refusal);
        }
        let index = self.require(device, feature::REPROG_CONTROLS)?;
        let write = controls::diversion_write(&control, diversion);
        self.request(device, index, controls::function::SET_REPORTING, &write)?;
        let reporting = self.reporting(device, cid)?;
        if reporting.diversion() != diversion {
            return Err(Error::NotKept(format!(
                "control 0x{cid:04X} stayed {:?} instead of {diversion:?}",
                reporting.diversion()
            )));
        }
        Ok(reporting)
    }
}

#[derive(Clone, Copy)]
struct SmartShiftFeature {
    index: u8,
    read: u8,
    write: u8,
    /// 0x2111, whose last status byte is the force, kept as read.
    tunable: bool,
}

fn ratchet_mode(ratchet: bool) -> u8 {
    if ratchet {
        smart_shift::RATCHET
    } else {
        smart_shift::FREE_SPIN
    }
}

/// At least 1, since hidapi takes -1 as wait forever and 0 as do not wait.
fn millis(duration: Duration) -> i32 {
    i32::try_from(duration.as_millis())
        .unwrap_or(i32::MAX)
        .max(1)
}
