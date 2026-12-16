//! A simulated ProArt MD301 settings channel for tests. It starts from the values read on a
//! 0x1cd3 receiver, answers in the layout of the replies captured there, and takes writes as
//! ASUS's app sends them. Switches make it behave like a sleeping, refusing or unreliable
//! mouse.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::Duration,
};

use crate::{LinkError, Transport};

const SIZE: usize = 64;
pub type Report = [u8; SIZE];

/// Each control's factory action code by binding group and slot; the side wheel sits in
/// group 1, slots 6 and 7.
const FACTORY: [[u16; 8]; 2] = [
    [
        0x01f0, 0x01f1, 0x01f2, 0x01e4, 0x01e5, 0x01e6, 0x01e8, 0x01e9,
    ],
    [0, 0, 0, 0, 0, 0, 0x01ee, 0x01ef],
];

#[derive(Clone, Debug)]
pub struct State {
    /// Wire values: DPI / 50 - 1.
    pub dpi: [u16; 4],
    pub polling: u8,
    pub debounce: u8,
    /// From 1.
    pub active: u8,
    /// From 0.
    pub profile: u8,
    pub battery: u8,
    pub charging: bool,
    pub sleep: u8,
    pub low_battery: u8,
    pub battery_type: u8,
    pub full_charge_effect: u8,
    pub bindings: [[u16; 8]; 2],

    /// Answers nothing at all, as an asleep MD301's receiver does.
    pub asleep: bool,
    /// Answers `FF AA` to everything.
    pub refuses: bool,
    /// The replies to this many coming requests are lost.
    pub lose_replies: u32,
    /// Takes the first write, then answers nothing more: a lost confirmation.
    pub silent_after_write: bool,
    /// Echoes writes but keeps its values.
    pub ignores_writes: bool,
    /// Sends a button report ahead of every reply, as the mouse does while in use.
    pub noise: bool,

    /// Every request received, in order.
    pub requests: Vec<Report>,
    pub saves: u32,
    outbox: VecDeque<Report>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            dpi: [0x17, 0x1f, 0x2f, 0x00],
            polling: 3,
            debounce: 0,
            active: 2,
            profile: 0,
            battery: 52,
            charging: false,
            sleep: 0x02,
            low_battery: 0x14,
            battery_type: 0x01,
            full_charge_effect: 0x00,
            bindings: FACTORY,
            asleep: false,
            refuses: false,
            lose_replies: 0,
            silent_after_write: false,
            ignores_writes: false,
            noise: false,
            requests: Vec::new(),
            saves: 0,
            outbox: VecDeque::new(),
        }
    }
}

impl State {
    /// A report waiting before the next request, such as a reply nobody read.
    pub fn queue(&mut self, report: Report) {
        self.outbox.push_back(report);
    }

    /// The reports waiting, oldest first, taken.
    pub fn take_waiting(&mut self) -> Vec<Report> {
        self.outbox.drain(..).collect()
    }

    pub fn reply_to(&self, request: &Report) -> Option<Report> {
        let mut reply = [0; SIZE];
        let echo = |reply: &mut Report| reply[..8].copy_from_slice(&request[..8]);
        match request {
            [0x12, 0x04, 0x00, ..] => {
                reply[..4].copy_from_slice(&[0x12, 0x04, 0x00, 0x00]);
                for (slot, value) in self.dpi.iter().enumerate() {
                    reply[4 + slot * 2..6 + slot * 2].copy_from_slice(&value.to_le_bytes());
                }
                reply[12] = self.polling;
                reply[14] = self.debounce;
            }
            [0x12, 0x00, 0x00, ..] => {
                let active = self.dpi[usize::from(self.active.max(1)) - 1].to_le_bytes();
                reply[..15].copy_from_slice(&[
                    0x12,
                    0x00,
                    0x00,
                    0x00,
                    0x18,
                    0x00,
                    0x00,
                    0x00,
                    0x03,
                    0x00,
                    self.profile,
                    self.active,
                    active[0],
                    active[1],
                    0x26,
                ]);
            }
            [0x12, 0x07, ..] => {
                reply[..12].copy_from_slice(&[
                    0x12,
                    0x07,
                    0x00,
                    0x00,
                    self.battery,
                    self.sleep,
                    self.low_battery,
                    0x27,
                    0x36,
                    u8::from(self.charging),
                    self.battery_type,
                    self.full_charge_effect,
                ]);
            }
            [0x12, 0x05, group @ 0..=1, ..] => {
                reply[..4].copy_from_slice(&[0x12, 0x05, *group, 0x00]);
                for (slot, code) in self.bindings[usize::from(*group)].iter().enumerate() {
                    reply[4 + slot * 2..6 + slot * 2].copy_from_slice(&code.to_le_bytes());
                }
            }
            [0x51, 0x31, ..]
            | [0x50, 0x02, ..]
            | [0x51, 0x37, ..]
            | [0x51, 0x21, ..]
            | [0x50, 0x03, ..] => {
                echo(&mut reply);
            }
            _ => return None,
        }
        Some(reply)
    }

    pub fn apply(&mut self, request: &Report) {
        if request[..2] == [0x50, 0x03] {
            self.saves += 1;
            return;
        }
        if self.ignores_writes {
            return;
        }
        match *request {
            [0x51, 0x31, field @ 0..=3, 0x00, low, high, ..] => {
                self.dpi[usize::from(field)] = u16::from_le_bytes([low, high]);
            }
            [0x51, 0x31, 0x04, 0x00, value, ..] => self.polling = value,
            [0x51, 0x31, 0x05, 0x00, value, ..] => self.debounce = value,
            [0x51, 0x31, 0x09, 0x00, value, ..] => self.active = value,
            [0x50, 0x02, profile, ..] => self.profile = profile,
            [0x51, 0x37, 0x00, 0x00, sleep, 0x00, low, kind, effect, ..] => {
                self.sleep = sleep;
                self.low_battery = low;
                self.battery_type = kind;
                self.full_charge_effect = effect;
            }
            [0x51, 0x21, 0x00, 0x00, code_low, code_high, low, high, ..] => {
                let code = u16::from_le_bytes([code_low, code_high]);
                for (group, slots) in FACTORY.iter().enumerate() {
                    if let Some(slot) = slots
                        .iter()
                        .position(|factory| *factory == code && code != 0)
                    {
                        self.bindings[group][slot] = u16::from_le_bytes([low, high]);
                    }
                }
            }
            _ => {}
        }
    }

    fn is_write(request: &Report) -> bool {
        matches!(request[..2], [0x51, _] | [0x50, 0x02])
    }
}

/// Shared, so a test keeps a handle on the state while the channel owns the transport,
/// also from the settings thread.
#[derive(Clone, Default)]
pub struct FakeMd301(Arc<Mutex<State>>);

impl FakeMd301 {
    pub fn with(change: impl FnOnce(&mut State)) -> Self {
        let fake = Self::default();
        change(&mut fake.lock());
        fake
    }

    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.0
            .lock()
            .expect("no test panicked while holding the fake mouse")
    }

    pub fn state(&self) -> State {
        self.lock().clone()
    }
}

impl Transport for FakeMd301 {
    fn write(&self, data: &[u8]) -> Result<usize, LinkError> {
        let request: Report = data
            .get(1..)
            .and_then(|bytes| bytes.try_into().ok())
            .filter(|_| data[0] == 0)
            .ok_or_else(|| LinkError::new("a request must be a zero report id and 64 bytes"))?;
        let mut state = self.lock();
        state.requests.push(request);
        if state.asleep {
            return Ok(data.len());
        }
        if state.refuses {
            let mut refusal = [0; SIZE];
            refusal[..2].copy_from_slice(&[0xff, 0xaa]);
            state.outbox.push_back(refusal);
            return Ok(data.len());
        }
        let write = State::is_write(&request);
        state.apply(&request);
        if state.lose_replies > 0 {
            state.lose_replies -= 1;
            return Ok(data.len());
        }
        if let Some(reply) = state.reply_to(&request) {
            if state.noise {
                let mut button = [0; SIZE];
                button[..6].copy_from_slice(&[0x12, 0x01, 0x00, 0x00, 0x20, 0x00]);
                state.outbox.push_back(button);
            }
            state.outbox.push_back(reply);
        }
        if write && state.silent_after_write {
            state.asleep = true;
        }
        Ok(data.len())
    }

    fn read_timeout(&self, buffer: &mut [u8], timeout_ms: i32) -> Result<usize, LinkError> {
        if let Some(report) = self.lock().outbox.pop_front() {
            buffer[..SIZE].copy_from_slice(&report);
            return Ok(SIZE);
        }
        thread::sleep(Duration::from_millis(
            u64::try_from(timeout_ms.min(1)).unwrap_or(0),
        ));
        Ok(0)
    }
}
