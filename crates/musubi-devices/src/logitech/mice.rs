//! The mice behind one HID++ handle, a receiver's or a mouse's own: which are linked, the
//! diverted presses of the controls Musubi acts on, and their settings. Driven one step at
//! a time by the thread that owns the handle, so tests can drive it the same way.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::mpsc::Sender,
    time::{Duration, Instant},
};

use super::{
    Transport,
    client::{Client, Event, Wheels},
    controls::{Diversion, cid},
    detect::{Connection, DIRECT_INDEX},
    features::feature,
    frame::Error,
    onboard,
    receiver::{self, WIRELESS_NOTIFICATIONS, register},
};
use musubi_core::{Action, MouseButton, ScrollDirection, any_mouse};

use crate::{
    Battery, Change, Control, DeviceError, DeviceEvent, DeviceInfo, Limits, Memory, Settings, Wheel,
};

/// The controls Musubi takes over, each by its CID, with its bit in `DeviceInfo` and what
/// it does on its own, which Musubi then does for it. Bits are stored in the settings file,
/// so they never change. The gesture button and the haptic panel do nothing without
/// Logitech's own app.
const TAKEN: [(u16, &str, u16, Option<Action>); 6] = [
    (
        cid::MIDDLE,
        "Middle",
        1 << 0,
        Some(Action::Click(MouseButton::Middle)),
    ),
    (
        cid::BACK,
        "Back",
        1 << 1,
        Some(Action::Click(MouseButton::Back)),
    ),
    (
        cid::FORWARD,
        "Forward",
        1 << 2,
        Some(Action::Click(MouseButton::Forward)),
    ),
    (cid::GESTURE, "Gesture", 1 << 3, None),
    (cid::SMART_SHIFT, "Mode shift", MODE_SHIFT, None),
    (cid::ACTIONS_RING, "Haptic panel", 1 << 5, None),
];
/// A DPI button set to send the spare key, which the system reports.
const DPI: u16 = 1 << 10;
/// The buttons the system reports for a mouse with none to take over HID++, by the system's
/// bit, with `TAKEN`'s bits so assignments carry over.
const SYSTEM_BUTTONS: [(u16, &str, u16); 3] = [
    (any_mouse::MIDDLE, "Middle", 1 << 0),
    (any_mouse::BACK, "Back", 1 << 1),
    (any_mouse::FORWARD, "Forward", 1 << 2),
];
/// Its own job, switching the wheel's ratchet, is a request to the mouse, so the mouse's
/// thread does it rather than the agent.
const MODE_SHIFT: u16 = 1 << 4;
/// The wheels' directions, each a step. A wheel is diverted only while one of its
/// directions is bound, so an unbound wheel keeps the system's own scrolling; the other
/// direction of a diverted wheel then scrolls through Musubi.
const SCROLL_UP: u16 = 1 << 6;
const SCROLL_DOWN: u16 = 1 << 7;
const THUMB_LEFT: u16 = 1 << 8;
const THUMB_RIGHT: u16 = 1 << 9;
const WHEEL: u16 = SCROLL_UP | SCROLL_DOWN;
const THUMB: u16 = THUMB_LEFT | THUMB_RIGHT;

/// What the rest of Musubi asks of a mouse, by its device index.
pub enum Request {
    Read(u8, Sender<Result<Settings, DeviceError>>),
    Apply(u8, Change, Sender<Result<Settings, DeviceError>>),
    /// The controls bound in Musubi now, while Musubi acts on the mouse; `None` hands every
    /// control back to the mouse. A control kept in the mouse's memory (`Memory`) counts as
    /// bound while any profile binds it.
    Bind(u8, Option<u16>),
    /// Hands every diverted control back, as Musubi quits; the mouse's memory stays as set.
    Release(Sender<()>),
}

struct Mouse {
    info: DeviceInfo,
    /// Its controls Musubi can take, as (CID, bit).
    controls: Vec<(u16, u16)>,
    /// What the receiver reported last, to tell another device taking the slot.
    wireless_pid: Option<u16>,
    /// Musubi acts on the mouse: every control is taken, and the unbound ones do their own
    /// job through Musubi, so each press shows in the window.
    active: bool,
    bound: u16,
    /// As last set. A mouse forgets its diversions when switched off and on, so a reconnect
    /// starts from none and sets every control again.
    diverted: u16,
    /// Setting a control timed out: the next report from the mouse, which says it is
    /// awake, tries again.
    stale: bool,
    held: u16,
    linked: bool,
    wheels: Wheels,
    /// Whether each wheel goes to Musubi now, main then thumb.
    wheels_diverted: [bool; 2],
    /// Turns short of a step, main then thumb, in steps.
    turned: [f64; 2],
    /// A gaming mouse's DPI button, which Musubi sets to send a spare key while it is bound.
    dpi_button: Option<DpiButton>,
    /// As last read, shown again when a read fails.
    wheel: Option<Wheel>,
}

struct DpiButton {
    /// Feature 0x8100's index on the mouse.
    feature: u8,
    snapshot: onboard::Snapshot,
    /// From 0.
    button: usize,
    /// Its job when Musubi leaves it be, never `SPARE_KEY` (`read_onboard` says where it
    /// comes from).
    own: [u8; 4],
    /// The spare key is written only over a memory Musubi has a copy of.
    backed_up: bool,
    /// Whether it was last asked to send the spare key; `None` until the first ask.
    wanted: Option<bool>,
    /// When each write in the last day was made, for `WRITES_A_DAY`.
    writes: Vec<Instant>,
}

/// Writes to a mouse's memory allowed in a day. Musubi writes only when a binding changes,
/// so more means a fault in Musubi, which must not wear out the mouse's flash: how many
/// erases it takes is not published, and small controllers are often rated for 10,000.
const WRITES_A_DAY: usize = 20;

impl DpiButton {
    fn written(&self) -> bool {
        self.snapshot.button(self.button) == Some(onboard::SPARE_KEY)
    }
}

impl Mouse {
    /// Whether each wheel should go to Musubi: while it acts, and one of its directions is
    /// bound.
    fn wheels_wanted(&self) -> [bool; 2] {
        [WHEEL, THUMB].map(|bits| self.active && self.bound & bits != 0)
    }

    /// The wheel's turn as step events: each with its direction's bit held, then without.
    fn steps(&mut self, wheel: usize, steps: f64, forward: u16, back: u16) -> Vec<u16> {
        self.turned[wheel] += steps;
        let mut masks = Vec::new();
        while self.turned[wheel].abs() >= 1.0 {
            let bit = if self.turned[wheel] > 0.0 {
                forward
            } else {
                back
            };
            self.turned[wheel] -= self.turned[wheel].signum();
            masks.extend([self.held | bit, self.held]);
        }
        masks
    }

    fn wanted(&self) -> u16 {
        if self.active {
            self.controls.iter().fold(0, |all, (_, bit)| all | bit)
        } else {
            0
        }
    }
}

pub struct Mice<T> {
    client: Client<T>,
    connection: Connection,
    mice: BTreeMap<u8, Mouse>,
    /// The indexes to ask again, when, and after how long the time after that. Asleep, a mouse
    /// on Bluetooth or its own cable does not answer, and nothing says when it wakes.
    silent: BTreeSet<u8>,
    ask_at: Instant,
    retry: Duration,
    backups: Backups,
}

const MOST_RETRY: Duration = Duration::from_secs(60);

/// Where a mouse's onboard memory is backed up, once, before Musubi first changes it.
#[derive(Clone, Debug, Default)]
pub enum Backups {
    Folder(PathBuf),
    /// No folder to keep them in, so the memory is never given the spare key.
    Nowhere,
    /// A simulated mouse keeps none: its backup would pass for a real mouse's.
    #[default]
    Simulated,
}

impl<T: Transport> Mice<T> {
    pub fn new(client: Client<T>, connection: Connection) -> Self {
        let retry = client.timing().retry;
        Self {
            client,
            connection,
            mice: BTreeMap::new(),
            silent: BTreeSet::new(),
            ask_at: Instant::now() + retry,
            retry,
            backups: Backups::default(),
        }
    }

    pub fn backing_up_to(self, backups: Backups) -> Self {
        Self { backups, ..self }
    }

    /// Where the mouse with device id `id` is on this handle.
    pub fn index(&self, id: &str) -> Option<u8> {
        self.mice
            .iter()
            .find(|(_, mouse)| mouse.info.id == id)
            .map(|(index, _)| *index)
    }

    /// Asks a receiver to say when a device connects or drops, then finds the mice linked
    /// now. A paired mouse that sleeps is found once it wakes and connects.
    pub fn start(&mut self) -> Result<Vec<DeviceEvent>, Error> {
        if self.connection.is_receiver() {
            match self.notify_connections() {
                Err(error @ Error::Transport(_)) => return Err(error),
                Err(error) => {
                    tracing::warn!(%error, "the receiver will not say when its mice wake");
                }
                Ok(()) => {}
            }
        }
        self.find(self.connection.device_indexes())
    }

    /// The mice that say now they are on `indexes`; a paired one that is silent says so itself
    /// later, through its receiver, and the rest are asked again (`silent`).
    fn find(&mut self, indexes: &[u8]) -> Result<Vec<DeviceEvent>, Error> {
        let found = self.client.find_devices(indexes)?;
        if found.is_empty() && !self.connection.is_receiver() {
            self.silent.extend(indexes);
        }
        let mut said = Vec::new();
        for paired in found {
            said.extend(self.link(paired.index, paired.wireless_pid)?);
        }
        if !self.connection.is_receiver() && !self.mice.is_empty() {
            self.silent.clear();
        }
        Ok(said)
    }

    /// Asks the `silent` indexes again once it is time.
    fn ask_again(&mut self) -> Result<Vec<DeviceEvent>, Error> {
        if self.silent.is_empty() || Instant::now() < self.ask_at {
            return Ok(Vec::new());
        }
        let asked: Vec<u8> = std::mem::take(&mut self.silent).into_iter().collect();
        let said = self.find(&asked);
        self.retry = if self.silent.is_empty() {
            self.client.timing().retry
        } else {
            (self.retry * 2).min(MOST_RETRY)
        };
        self.ask_at = Instant::now() + self.retry;
        said
    }

    fn notify_connections(&mut self) -> Result<(), Error> {
        let mut flags = self.client.register(register::NOTIFICATIONS)?;
        if flags[1] & WIRELESS_NOTIFICATIONS == 0 {
            flags[1] |= WIRELESS_NOTIFICATIONS;
            self.client.set_register(register::NOTIFICATIONS, flags)?;
        }
        Ok(())
    }

    /// Reads one report within `timeout_ms` and says what it means.
    pub fn next(&mut self, timeout_ms: i32) -> Result<Vec<DeviceEvent>, Error> {
        let Some(message) = self.client.next_notification(timeout_ms)? else {
            return self.ask_again();
        };
        if let Some(connection) = receiver::connection(&message) {
            if connection.linked {
                return self
                    .link(connection.index, Some(connection.wireless_pid))
                    .map(|said| said.into_iter().collect());
            }
            return Ok(self.unlink(connection.index).into_iter().collect());
        }
        let index = message.device;
        if self
            .mice
            .get(&index)
            .is_some_and(|mouse| mouse.stale && mouse.linked)
        {
            self.divert(index, true)?;
        }
        let event = self.client.event(&message);
        let Some(mouse) = self.mice.get_mut(&index) else {
            return Ok(Vec::new());
        };
        let id = mouse.info.id.clone();
        let masks = match event {
            Some(Event::Wheel { delta, hires }) => {
                let notch = if hires {
                    f64::from(mouse.wheels.notch.unwrap_or(1))
                } else {
                    1.0
                };
                mouse.steps(0, f64::from(delta) / notch, SCROLL_UP, SCROLL_DOWN)
            }
            Some(Event::ThumbWheel { rotation }) => match mouse.wheels.thumb {
                Some(thumb) => {
                    let toward_right = if thumb.rightward { 1.0 } else { -1.0 };
                    let steps = f64::from(rotation) * toward_right * f64::from(thumb.native)
                        / f64::from(thumb.diverted);
                    mouse.steps(1, steps, THUMB_RIGHT, THUMB_LEFT)
                }
                None => Vec::new(),
            },
            _ => Vec::new(),
        };
        if !masks.is_empty() {
            return Ok(masks
                .into_iter()
                .map(|mask| DeviceEvent::Buttons(id.clone(), mask))
                .collect());
        }
        let Some(Event::Buttons(held)) = event else {
            return Ok(Vec::new());
        };
        let mask = held
            .iter()
            .filter_map(|held| mouse.controls.iter().find(|(cid, _)| cid == held))
            .fold(0, |mask, (_, bit)| mask | bit);
        let pressed = mask & !mouse.held;
        mouse.held = mask;
        let mut events = vec![DeviceEvent::Buttons(id.clone(), mask)];
        if pressed & MODE_SHIFT != 0 && mouse.active && mouse.bound & MODE_SHIFT == 0 {
            match self.client.toggle_ratchet(index) {
                Ok(ratchet) => {
                    tracing::debug!(ratchet, "switched the wheel");
                    // The Wheel tab shows the wheel's mode, which this press just changed.
                    match self.settings(index) {
                        Ok(settings) => events.push(DeviceEvent::Settings(id, settings)),
                        Err(error) => tracing::debug!(%error, "could not read the switched wheel"),
                    }
                }
                Err(error @ Error::Transport(_)) => return Err(error),
                Err(error) => tracing::warn!(%error, "could not switch the wheel"),
            }
        }
        Ok(events)
    }

    /// Carries out a request; a mouse whose memory it changed is said connected again, with
    /// its `Memory` as it now is.
    pub fn handle(&mut self, request: Request) -> Result<Vec<DeviceEvent>, Error> {
        let index = match request {
            Request::Read(index, reply) => {
                let _ = reply.send(self.settings(index));
                return Ok(Vec::new());
            }
            Request::Apply(index, change, reply) => {
                let _ = reply.send(self.apply(index, change));
                index
            }
            Request::Bind(index, bound) => {
                let Some(mouse) = self.mice.get_mut(&index) else {
                    return Ok(Vec::new());
                };
                mouse.active = bound.is_some();
                mouse.bound = bound.unwrap_or(0);
                if !mouse.linked {
                    return Ok(Vec::new());
                }
                self.divert(index, false)?;
                if let Some(bound) = bound {
                    self.spare_dpi(index, bound & DPI != 0);
                }
                index
            }
            Request::Release(done) => {
                let linked: Vec<u8> = self
                    .mice
                    .iter_mut()
                    .filter(|(_, mouse)| mouse.linked)
                    .map(|(index, mouse)| {
                        mouse.active = false;
                        *index
                    })
                    .collect();
                for index in linked {
                    self.divert(index, false)?;
                }
                let _ = done.send(());
                return Ok(Vec::new());
            }
        };
        Ok(self.memory_changed(index).into_iter().collect())
    }

    /// The mouse said connected again when its memory no longer holds what its info says.
    fn memory_changed(&mut self, index: u8) -> Option<DeviceEvent> {
        let mouse = self.mice.get_mut(&index)?;
        let written = mouse
            .dpi_button
            .as_ref()
            .filter(|dpi| dpi.written())
            .map_or(0, |_| DPI);
        if mouse.info.memory.written == written {
            return None;
        }
        mouse.info.memory.written = written;
        Some(DeviceEvent::Connected(mouse.info.clone()))
    }

    /// The ids of the mice linked now, to report gone when the handle goes away.
    pub fn linked(&self) -> Vec<String> {
        self.mice
            .values()
            .filter(|mouse| mouse.linked)
            .map(|mouse| mouse.info.id.clone())
            .collect()
    }

    /// A device answered or connected on `index`: a mouse there is read once, and its
    /// controls set as wanted on every connect.
    fn link(&mut self, index: u8, wireless_pid: Option<u16>) -> Result<Option<DeviceEvent>, Error> {
        let known = self.mice.get(&index).map(|mouse| mouse.wireless_pid);
        if known
            .is_some_and(|known| known.is_some() && wireless_pid.is_some() && known != wireless_pid)
        {
            self.mice.remove(&index);
            self.client.forget(index);
        }
        if !self.mice.contains_key(&index) {
            match self.identify(index, wireless_pid) {
                Ok(Some(mouse)) => {
                    tracing::info!(name = mouse.info.name, index, "found a Logitech mouse");
                    self.mice.insert(index, mouse);
                }
                Ok(None) => return Ok(None),
                Err(error @ Error::Transport(_)) => return Err(error),
                // A cable is also asked at slot 1, which a mouse found at its own index may
                // refuse: nothing is missing then.
                Err(error) if self.mice.contains_key(&DIRECT_INDEX) => {
                    tracing::debug!(%error, index, "no other Logitech device on this cable");
                    return Ok(None);
                }
                Err(error) => {
                    tracing::warn!(%error, index, "could not read the Logitech device");
                    if matches!(error, Error::Timeout) {
                        self.silent.insert(index);
                    }
                    return Ok(None);
                }
            }
        }
        self.divert(index, true)?;
        let Some(mouse) = self.mice.get_mut(&index) else {
            return Ok(None);
        };
        let was_linked = std::mem::replace(&mut mouse.linked, true);
        Ok((!was_linked).then(|| DeviceEvent::Connected(mouse.info.clone())))
    }

    fn unlink(&mut self, index: u8) -> Option<DeviceEvent> {
        let mouse = self.mice.get_mut(&index).filter(|mouse| mouse.linked)?;
        mouse.linked = false;
        mouse.diverted = 0;
        mouse.wheels_diverted = [false, false];
        mouse.held = 0;
        tracing::info!(
            name = mouse.info.name,
            "the Logitech mouse dropped its link"
        );
        Some(DeviceEvent::Disconnected(mouse.info.id.clone()))
    }

    /// A mouse on `index`, or `None` for another kind of device. A mouse is told by its
    /// adjustable DPI, which keyboards and remotes lack.
    fn identify(&mut self, index: u8, wireless_pid: Option<u16>) -> Result<Option<Mouse>, Error> {
        if self
            .client
            .feature(index, feature::ADJUSTABLE_DPI)?
            .is_none()
        {
            return Ok(None);
        }
        let name = self.client.name(index)?;
        let mut models: Vec<u16> = self
            .client
            .identity(index)
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "could not read the mouse's product ids");
                None
            })
            .map(|identity| identity.links.iter().map(|(_, pid)| *pid).collect())
            .unwrap_or_default();
        models.extend(wireless_pid.filter(|pid| !models.contains(pid)));
        let options = self.client.dpi_options(index)?;
        let table = match self.client.controls(index) {
            Ok(table) => table,
            Err(Error::Unsupported(_)) => Vec::new(),
            Err(error) => return Err(error),
        };
        let taken: Vec<(u16, &'static str, u16, Option<Action>)> = TAKEN
            .into_iter()
            .filter(|(cid, _, _, _)| {
                table
                    .iter()
                    .any(|control| control.cid == *cid && control.divertable())
            })
            .collect();
        let wheels = self.client.wheels(index).unwrap_or_else(|error| {
            tracing::warn!(%error, "could not read the mouse's wheels");
            Wheels::default()
        });
        let step = |name, bit, direction| Control {
            name,
            bit,
            step: true,
            native: Some(Action::Scroll(direction)),
        };
        let mut wheel_controls = Vec::new();
        if wheels.notch.is_some() {
            wheel_controls.push(step("Scroll up", SCROLL_UP, ScrollDirection::Up));
            wheel_controls.push(step("Scroll down", SCROLL_DOWN, ScrollDirection::Down));
        }
        if wheels.thumb.is_some() {
            wheel_controls.push(step("Thumb wheel left", THUMB_LEFT, ScrollDirection::Left));
            wheel_controls.push(step(
                "Thumb wheel right",
                THUMB_RIGHT,
                ScrollDirection::Right,
            ));
        }
        // A mouse with none to take, as gaming mice without 0x1B04, still has the usual
        // buttons, which the system reports. Only on its own handle: a receiver's presses
        // cannot be told from its other mice's.
        let through_system: Vec<(u16, u16)> = if taken.is_empty() && !self.connection.is_receiver()
        {
            SYSTEM_BUTTONS
                .iter()
                .map(|&(system, _, bit)| (system, bit))
                .collect()
        } else {
            Vec::new()
        };
        let to_system = !through_system.is_empty();
        let dpi_button = if to_system {
            self.read_onboard(index, &name)
        } else {
            None
        };
        let spare_key = any_mouse::spare_key(onboard::SPARE_KEY[3]);
        let through_system: Vec<(u16, u16)> = through_system
            .into_iter()
            .chain(
                spare_key
                    .filter(|_| dpi_button.is_some())
                    .map(|key| (key, DPI)),
            )
            .collect();
        let buttons = taken
            .iter()
            .map(|&(_, name, bit, native)| Control {
                name,
                bit,
                step: false,
                native,
            })
            .chain(
                SYSTEM_BUTTONS
                    .iter()
                    .filter(|_| to_system)
                    .map(|&(_, name, bit)| Control {
                        name,
                        bit,
                        step: false,
                        native: None,
                    }),
            )
            .chain(dpi_button.as_ref().map(|_| Control {
                name: "DPI",
                bit: DPI,
                step: false,
                native: None,
            }));
        let info = DeviceInfo {
            id: format!("Logitech:{name}"),
            name,
            models,
            controls: buttons.chain(wheel_controls).collect(),
            limits: Some(limits(&options)),
            through_system,
            bluetooth: self.connection == Connection::Bluetooth,
            memory: Memory {
                needs: dpi_button.as_ref().map_or(0, |_| DPI),
                written: dpi_button
                    .as_ref()
                    .filter(|dpi| dpi.written())
                    .map_or(0, |_| DPI),
            },
        };
        Ok(Some(Mouse {
            info,
            controls: taken.iter().map(|&(cid, _, bit, _)| (cid, bit)).collect(),
            wireless_pid,
            active: false,
            bound: 0,
            diverted: 0,
            stale: false,
            held: 0,
            linked: false,
            wheels,
            wheels_diverted: [false, false],
            turned: [0.0, 0.0],
            dpi_button,
            wheel: None,
        }))
    }

    /// For a mouse whose buttons Musubi cannot take over HID++: logs its onboard profile,
    /// backs it up the first time, and finds its DPI button when Musubi may write the profile.
    fn read_onboard(&mut self, index: u8, name: &str) -> Option<DpiButton> {
        let feature = match self.client.feature(index, feature::ONBOARD_PROFILES) {
            Ok(Some(feature)) => feature,
            Ok(None) => return None,
            Err(error) => {
                tracing::debug!(%error, "could not look for onboard profiles");
                return None;
            }
        };
        let snapshot = match onboard::Snapshot::read(&mut self.client, index, feature) {
            Ok(snapshot) => snapshot,
            Err(error) => {
                tracing::warn!(%error, name, "could not read the mouse's onboard profile");
                return None;
            }
        };
        let buttons: Vec<String> = snapshot
            .bindings()
            .iter()
            .enumerate()
            .map(|(button, binding)| format!("G{}: {binding}", button + 1))
            .collect();
        tracing::info!(
            name,
            mode = snapshot.mode,
            profile = format!("{:04x}", snapshot.profile),
            sector_size = snapshot.description.sector_size,
            buttons = buttons.join(", "),
            "read the mouse's onboard profile"
        );
        if let Backups::Folder(dir) = &self.backups {
            match keep_first_backup(dir, name, &snapshot.backup(name)) {
                Ok(Some(path)) => {
                    tracing::info!(path = %path.display(), "backed up the mouse's onboard memory");
                }
                Ok(None) => {}
                Err(error) => tracing::warn!(%error, "could not back up the onboard memory"),
            }
        }
        // In host mode the profile does not run, so changing it would change nothing; a
        // factory profile in use cannot be written at all.
        if snapshot.mode != onboard::ONBOARD_MODE || !snapshot.writable() {
            return None;
        }
        let before = match &self.backups {
            Backups::Folder(dir) => fs::read_to_string(backup_path(dir, name)).ok(),
            Backups::Nowhere | Backups::Simulated => None,
        };
        let backed_up = before.is_some() || matches!(self.backups, Backups::Simulated);
        let (button, bytes) = snapshot.dpi_button(before.as_deref())?;
        // Musubi set it and was stopped before setting it back: its own job is in the first
        // backup, else the ROM profile, else the G203's `CYCLE_DPI`.
        let own = if bytes == onboard::SPARE_KEY {
            before
                .as_deref()
                .and_then(|text| onboard::binding_in_backup(text, snapshot.profile, button))
                .filter(|own| *own != onboard::SPARE_KEY)
                .or_else(|| snapshot.factory(button))
                .unwrap_or(onboard::CYCLE_DPI)
        } else {
            bytes
        };
        Some(DpiButton {
            feature,
            snapshot,
            button,
            own,
            backed_up,
            wanted: None,
            writes: Vec::new(),
        })
    }

    /// Sets the DPI button to send the spare key once it is bound, and back to its own job
    /// once it no longer is. A spare key found with nothing bound stays until the person
    /// restores the mouse (`Change::RestoreMemory`): Musubi writes only when bindings change.
    fn spare_dpi(&mut self, index: u8, spare: bool) {
        let Some(dpi) = self
            .mice
            .get_mut(&index)
            .and_then(|mouse| mouse.dpi_button.as_mut())
        else {
            return;
        };
        if spare && !dpi.backed_up {
            tracing::warn!("not changing the mouse's memory: there is no backup of it");
            return;
        }
        let before = dpi.wanted.replace(spare);
        if spare || before == Some(true) {
            let bytes = if spare { onboard::SPARE_KEY } else { dpi.own };
            self.write_dpi(index, bytes);
        }
    }

    /// Writes the DPI button's binding when it differs, within `WRITES_A_DAY`. Errors are
    /// logged, not returned: the window shows what the memory holds (`memory_changed`).
    fn write_dpi(&mut self, index: u8, bytes: [u8; 4]) {
        let Self { client, mice, .. } = self;
        let Some(dpi) = mice
            .get_mut(&index)
            .and_then(|mouse| mouse.dpi_button.as_mut())
        else {
            return;
        };
        if dpi.snapshot.button(dpi.button) == Some(bytes) {
            return;
        }
        let now = Instant::now();
        dpi.writes
            .retain(|at| now.saturating_duration_since(*at) < Duration::from_secs(24 * 60 * 60));
        if dpi.writes.len() >= WRITES_A_DAY {
            tracing::warn!("not writing the DPI button: too many writes to the mouse today");
            return;
        }
        dpi.writes.push(now);
        let spare = bytes == onboard::SPARE_KEY;
        match dpi
            .snapshot
            .set_binding(client, index, dpi.feature, dpi.button, bytes)
        {
            Ok(true) if spare => tracing::info!("the DPI button now sends F16 for Musubi"),
            Ok(true) => tracing::info!("the DPI button has its own job back"),
            Ok(false) => {}
            Err(error) => tracing::warn!(%error, spare, "could not set the DPI button"),
        }
    }

    /// Takes every control while Musubi is active and hands them all back otherwise: those
    /// that changed, or every one when the mouse may have forgotten. A timeout stops the
    /// rest, since the mouse has gone back to sleep, and the next report tries again.
    fn divert(&mut self, index: u8, every: bool) -> Result<(), Error> {
        let Some(mouse) = self.mice.get(&index) else {
            return Ok(());
        };
        let (wanted_all, mut diverted, controls) =
            (mouse.wanted(), mouse.diverted, mouse.controls.clone());
        let mut stale = false;
        for (cid, bit) in controls {
            let wanted = wanted_all & bit != 0;
            if !every && (diverted & bit != 0) == wanted {
                continue;
            }
            let diversion = if wanted {
                Diversion::Buttons
            } else {
                Diversion::Off
            };
            match self.client.set_diversion(index, cid, diversion) {
                Ok(_) if wanted => diverted |= bit,
                Ok(_) => diverted &= !bit,
                Err(error @ Error::Transport(_)) => return Err(error),
                Err(Error::Timeout) => {
                    stale = true;
                    break;
                }
                Err(error) => {
                    tracing::warn!(%error, cid, "could not set where the control's presses go");
                }
            }
        }
        if let Some(mouse) = self.mice.get_mut(&index) {
            mouse.diverted = diverted;
            mouse.stale = stale;
        }
        if !stale {
            self.divert_wheels(index, every)?;
        }
        Ok(())
    }

    fn divert_wheels(&mut self, index: u8, every: bool) -> Result<(), Error> {
        let Some(mouse) = self.mice.get(&index) else {
            return Ok(());
        };
        let (wanted, mut diverted, wheels) =
            (mouse.wheels_wanted(), mouse.wheels_diverted, mouse.wheels);
        let present = [wheels.notch.is_some(), wheels.thumb.is_some()];
        let mut stale = false;
        for wheel in 0..2 {
            if !present[wheel] || (!every && diverted[wheel] == wanted[wheel]) {
                continue;
            }
            let outcome = if wheel == 0 {
                self.client.divert_wheel(index, wanted[wheel])
            } else {
                self.client.divert_thumb_wheel(index, wanted[wheel])
            };
            match outcome {
                Ok(()) => diverted[wheel] = wanted[wheel],
                Err(error @ Error::Transport(_)) => return Err(error),
                Err(Error::Timeout) => {
                    stale = true;
                    break;
                }
                Err(error) => tracing::warn!(%error, wheel, "could not set where a wheel goes"),
            }
        }
        if let Some(mouse) = self.mice.get_mut(&index) {
            mouse.wheels_diverted = diverted;
            mouse.stale |= stale;
        }
        Ok(())
    }

    fn settings(&mut self, index: u8) -> Result<Settings, DeviceError> {
        if !self.mice.get(&index).is_some_and(|mouse| mouse.linked) {
            return Err(DeviceError::Unlinked);
        }
        let dpi = self.client.dpi(index)?;
        let battery = match self.client.battery(index) {
            Ok(battery) => battery.percent.map(|percent| Battery {
                percent,
                charging: battery.charging(),
            }),
            Err(error) => {
                tracing::debug!(%error, "could not read the battery");
                None
            }
        };
        Ok(Settings {
            dpi_presets: vec![dpi],
            active_preset: 0,
            polling_hz: 0,
            debounce_ms: None,
            profile: 1,
            battery,
            sleep: None,
            bindings: Vec::new(),
            wheel: match self.client.wheel(index) {
                Ok(wheel) => {
                    if let Some(mouse) = self.mice.get_mut(&index) {
                        mouse.wheel = wheel;
                    }
                    wheel
                }
                Err(error) => {
                    tracing::debug!(%error, "could not read the wheels");
                    self.mice.get(&index).and_then(|mouse| mouse.wheel)
                }
            },
        })
    }

    fn apply(&mut self, index: u8, change: Change) -> Result<Settings, DeviceError> {
        if !self.mice.get(&index).is_some_and(|mouse| mouse.linked) {
            return Err(DeviceError::Unlinked);
        }
        match change {
            Change::ActivePreset(0) => return self.settings(index),
            Change::DpiPreset { dpi, .. } => {
                self.client.set_dpi(index, dpi)?;
            }
            Change::Ratchet(ratchet) => self.client.set_ratchet(index, ratchet)?,
            Change::SmartShift(threshold) => self.client.set_threshold(index, threshold)?,
            Change::ThumbReversed(reversed) => self.client.set_thumb_reversed(index, reversed)?,
            Change::OwnJob(DPI) => {
                let Self { client, mice, .. } = self;
                let dpi = mice
                    .get(&index)
                    .and_then(|mouse| mouse.dpi_button.as_ref())
                    .ok_or(DeviceError::Unsupported)?;
                dpi.snapshot.next_dpi(client, index, dpi.feature)?;
            }
            Change::RestoreMemory => {
                let own = self
                    .mice
                    .get_mut(&index)
                    .and_then(|mouse| mouse.dpi_button.as_mut())
                    .map(|dpi| {
                        dpi.wanted = Some(false);
                        dpi.own
                    });
                if let Some(own) = own {
                    self.write_dpi(index, own);
                }
            }
            _ => return Err(DeviceError::Unsupported),
        }
        self.settings(index)
            .map_err(|error| DeviceError::Unconfirmed(Box::new(error)))
    }
}

/// Writes `text` as `name`'s backup in `dir` unless one is there: the first backup is the
/// memory as it was before Musubi, so it is never replaced. The new file's path, if written.
fn keep_first_backup(dir: &Path, name: &str, text: &str) -> std::io::Result<Option<PathBuf>> {
    let path = backup_path(dir, name);
    if path.try_exists()? {
        return Ok(None);
    }
    fs::create_dir_all(dir)?;
    // Written aside, then linked, which fails rather than replace a backup another reader
    // kept meanwhile; a crash mid-write leaves only the part.
    let part = path.with_extension("part");
    fs::write(&part, text)?;
    let linked = fs::hard_link(&part, &path);
    fs::remove_file(&part)?;
    match linked {
        Ok(()) => Ok(Some(path)),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(None),
        Err(error) => Err(error),
    }
}

/// Keep it stable: the first backup is found by it, and is the only record of the button's
/// own job once the spare key is left on it.
fn backup_path(dir: &Path, name: &str) -> PathBuf {
    let file: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    dir.join(format!("logitech-{file}.txt"))
}

/// One DPI, set anywhere in the sensor's range in its own steps.
fn limits(options: &[u16]) -> Limits {
    let (min, max) = (
        options.first().copied().unwrap_or(0),
        options.last().copied().unwrap_or(0),
    );
    let step = options
        .windows(2)
        .map(|pair| pair[1].saturating_sub(pair[0]))
        .filter(|step| *step > 0)
        .min()
        .unwrap_or(1);
    Limits {
        presets: 1,
        dpi_min: min,
        dpi_max: max,
        dpi_step: step,
        polling: &[],
        debounce: &[],
        profiles: 1,
        sleep: Vec::new(),
        remappable: Vec::new(),
        spare_keys: &[],
        actions: &[],
        wheel_shifts_itself: false,
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc, time::Duration};

    use super::*;
    use crate::SmartShift;
    use crate::logitech::{
        client::Timing,
        fake::{
            CONTROLS_INDEX, FakeBolt, HIRES_WHEEL_INDEX, ONBOARD_INDEX, SLOT, SMART_SHIFT_V1_INDEX,
            THUMB_WHEEL_INDEX, connection, long,
        },
    };

    /// Every control the fake's table lets Musubi take, by CID.
    const ALL: [u16; 6] = [
        cid::MIDDLE,
        cid::BACK,
        cid::FORWARD,
        cid::GESTURE,
        cid::SMART_SHIFT,
        cid::ACTIONS_RING,
    ];

    const FAST: Timing = Timing {
        reply: Duration::from_millis(30),
        probe: Duration::from_millis(10),
        retry: Duration::from_millis(40),
    };
    const ID: &str = "Logitech:MX Master 3S";
    const GESTURE: u16 = 1 << 3;
    const BACK: u16 = 1 << 1;
    const DIVERTED: u16 = 0x01;

    fn mice(fake: &FakeBolt) -> Mice<FakeBolt> {
        Mice::new(Client::with_timing(fake.clone(), FAST), Connection::Bolt)
    }

    fn diverted(fake: &FakeBolt) -> Vec<u16> {
        let mut cids: Vec<u16> = fake
            .state()
            .reporting
            .iter()
            .filter(|(_, flags)| **flags & DIVERTED != 0)
            .map(|(cid, _)| *cid)
            .collect();
        cids.sort_unstable();
        cids
    }

    fn drain(mice: &mut Mice<FakeBolt>) -> Vec<DeviceEvent> {
        let mut said = Vec::new();
        for _ in 0..8 {
            said.extend(mice.next(0).expect("read"));
        }
        said
    }

    fn connected(said: &[DeviceEvent]) -> Option<&DeviceInfo> {
        said.iter().find_map(|event| match event {
            DeviceEvent::Connected(info) => Some(info),
            _ => None,
        })
    }

    #[test]
    fn the_mouse_on_the_receiver_is_found_with_its_controls_and_dpi_range() {
        let fake = FakeBolt::default();
        let mut mice = mice(&fake);
        let said = mice.start().expect("started");
        let info = connected(&said).expect("the mouse connects");
        assert_eq!(info.id, ID);
        assert!(
            info.models.contains(&0xb034),
            "its product ids, for its picture: {:x?}",
            info.models
        );
        let names: Vec<&str> = info.controls.iter().map(|control| control.name).collect();
        // The fake answers with the MX Master 4's table, haptic panel and all.
        assert_eq!(
            names,
            [
                "Middle",
                "Back",
                "Forward",
                "Gesture",
                "Mode shift",
                "Haptic panel",
                "Scroll up",
                "Scroll down",
                "Thumb wheel left",
                "Thumb wheel right"
            ]
        );
        assert!(info.controls[6..].iter().all(|control| control.step));
        let limits = info.limits.as_ref().expect("DPI limits");
        assert_eq!(
            (limits.dpi_min, limits.dpi_max, limits.dpi_step),
            (200, 8000, 50)
        );
        assert_eq!(
            fake.state().registers.get(&register::NOTIFICATIONS),
            Some(&[0x00, WIRELESS_NOTIFICATIONS, 0x00]),
            "the receiver is asked to say when the mouse connects"
        );
        assert!(
            diverted(&fake).is_empty(),
            "nothing is taken before Musubi acts on the mouse"
        );
        let native: Vec<Option<Action>> =
            info.controls.iter().map(|control| control.native).collect();
        assert_eq!(
            native[..3],
            [
                Some(Action::Click(MouseButton::Middle)),
                Some(Action::Click(MouseButton::Back)),
                Some(Action::Click(MouseButton::Forward))
            ]
        );
    }

    #[test]
    fn a_device_without_adjustable_dpi_is_not_taken_for_a_mouse() {
        let fake = FakeBolt::with(|state| {
            state.features.remove(&feature::ADJUSTABLE_DPI);
        });
        assert!(mice(&fake).start().expect("started").is_empty());
    }

    #[test]
    fn while_musubi_acts_every_control_is_taken_and_none_hands_them_back() {
        let fake = FakeBolt::default();
        let mut mice = mice(&fake);
        mice.start().expect("started");
        mice.handle(Request::Bind(SLOT, Some(0))).expect("bound");
        assert_eq!(diverted(&fake), ALL, "bound or not, so every press shows");
        mice.handle(Request::Bind(SLOT, None)).expect("handed back");
        assert!(diverted(&fake).is_empty());
    }

    #[test]
    fn a_diverted_press_arrives_as_its_controls_bit_until_released() {
        let fake = FakeBolt::default();
        let mut mice = mice(&fake);
        mice.start().expect("started");
        mice.handle(Request::Bind(SLOT, Some(GESTURE | BACK)))
            .expect("bound");
        {
            let mut state = fake.state();
            state.queue(long(SLOT, CONTROLS_INDEX, 0x00, &[0x00, 0xc3, 0x00, 0x53]));
            state.queue(long(SLOT, CONTROLS_INDEX, 0x00, &[]));
        }
        assert_eq!(
            drain(&mut mice),
            [
                DeviceEvent::Buttons(ID.into(), GESTURE | BACK),
                DeviceEvent::Buttons(ID.into(), 0),
            ]
        );
    }

    #[test]
    fn a_mouse_that_drops_and_reconnects_has_its_controls_taken_again() {
        let fake = FakeBolt::default();
        let mut mice = mice(&fake);
        mice.start().expect("started");
        mice.handle(Request::Bind(SLOT, Some(GESTURE)))
            .expect("bound");
        fake.state().queue(connection(false));
        assert_eq!(drain(&mut mice), [DeviceEvent::Disconnected(ID.into())]);
        // Switched off and on, it forgets.
        for flags in fake.state().reporting.values_mut() {
            *flags = 0;
        }
        fake.state().queue(connection(true));
        let said = drain(&mut mice);
        assert_eq!(connected(&said).map(|info| info.id.as_str()), Some(ID));
        assert_eq!(diverted(&fake), ALL);
    }

    #[test]
    fn an_unbound_mode_shift_switches_the_wheel_and_a_bound_one_leaves_it() {
        let fake = FakeBolt::default();
        let mut mice = mice(&fake);
        mice.start().expect("started");
        mice.handle(Request::Bind(SLOT, Some(0))).expect("bound");
        let press = |fake: &FakeBolt| {
            let mut state = fake.state();
            state.queue(long(SLOT, CONTROLS_INDEX, 0x00, &[0x00, 0xc4]));
            state.queue(long(SLOT, CONTROLS_INDEX, 0x00, &[]));
        };
        press(&fake);
        let said = drain(&mut mice);
        assert_eq!(
            said[0],
            DeviceEvent::Buttons(ID.into(), MODE_SHIFT),
            "it shows"
        );
        assert_eq!(
            fake.state().smart_shift,
            [1, 30, 50],
            "free spin, its threshold and force kept"
        );
        let shown = said.iter().find_map(|event| match event {
            DeviceEvent::Settings(id, settings) if id == ID => settings.wheel,
            _ => None,
        });
        assert_eq!(
            shown
                .and_then(|wheel| wheel.smart_shift)
                .map(|shift| shift.ratchet),
            Some(false),
            "the window hears the new mode"
        );
        mice.handle(Request::Bind(SLOT, Some(MODE_SHIFT)))
            .expect("bound");
        press(&fake);
        drain(&mut mice);
        assert_eq!(fake.state().smart_shift[0], 1, "its binding acts instead");
    }

    #[test]
    fn the_older_smart_shift_switches_too_and_takes_0_for_its_default() {
        let fake = FakeBolt::with(|state| {
            state.features.remove(&feature::SMART_SHIFT_TUNABLE);
            state
                .features
                .insert(feature::SMART_SHIFT, SMART_SHIFT_V1_INDEX);
        });
        let mut mice = mice(&fake);
        mice.start().expect("started");
        mice.handle(Request::Bind(SLOT, Some(0))).expect("bound");
        fake.state()
            .queue(long(SLOT, CONTROLS_INDEX, 0x00, &[0x00, 0xc4]));
        drain(&mut mice);
        assert_eq!(fake.state().smart_shift, [1, 30, 0]);
    }

    /// Whether the main wheel and the thumb wheel go to HID++ now.
    fn wheels(fake: &FakeBolt) -> (u8, u8) {
        let state = fake.state();
        (state.hires_mode, state.thumb_status[0])
    }

    #[test]
    fn a_wheel_goes_to_musubi_only_while_one_of_its_directions_is_bound() {
        let fake = FakeBolt::default();
        let mut mice = mice(&fake);
        mice.start().expect("started");
        mice.handle(Request::Bind(SLOT, Some(0))).expect("bound");
        assert_eq!(wheels(&fake), (0, 0));
        mice.handle(Request::Bind(SLOT, Some(SCROLL_UP)))
            .expect("bound");
        assert_eq!(wheels(&fake), (1, 0));
        mice.handle(Request::Bind(SLOT, Some(THUMB_LEFT)))
            .expect("bound");
        assert_eq!(wheels(&fake), (0, 1));
        mice.handle(Request::Bind(SLOT, None)).expect("handed back");
        assert_eq!(wheels(&fake), (0, 0));
    }

    #[test]
    fn wheel_turns_arrive_as_steps_each_way() {
        let fake = FakeBolt::default();
        let mut mice = mice(&fake);
        mice.start().expect("started");
        mice.handle(Request::Bind(SLOT, Some(SCROLL_UP | THUMB_RIGHT)))
            .expect("bound");
        {
            let mut state = fake.state();
            // A notch up, then two down in hi-res counts (15 each).
            state.queue(long(SLOT, HIRES_WHEEL_INDEX, 0x00, &[0x00, 0x00, 0x01]));
            state.queue(long(SLOT, HIRES_WHEEL_INDEX, 0x00, &[0x10, 0xff, 0xe2]));
            // The thumb wheel 7 diverted steps the way its numbers call left, so right: one
            // native step of 120/18, and a little over.
            state.queue(long(SLOT, THUMB_WHEEL_INDEX, 0x00, &[0xff, 0xf9]));
        }
        let ups = |said: &[DeviceEvent], bit: u16| {
            said.iter()
                .filter(|event| matches!(event, DeviceEvent::Buttons(_, mask) if mask & bit != 0))
                .count()
        };
        let said = drain(&mut mice);
        assert_eq!(ups(&said, SCROLL_UP), 1);
        assert_eq!(ups(&said, SCROLL_DOWN), 2);
        assert_eq!(ups(&said, THUMB_RIGHT), 1);
        assert_eq!(ups(&said, THUMB_LEFT), 0);
        assert!(
            said.windows(2).all(|pair| !matches!(
                pair,
                [DeviceEvent::Buttons(_, a), DeviceEvent::Buttons(_, b)] if a & b & (WHEEL | THUMB) != 0
            )),
            "each step is let go before the next"
        );
    }

    #[test]
    fn controls_not_taken_for_a_timeout_are_taken_on_the_next_report() {
        let fake = FakeBolt::default();
        let mut mice = mice(&fake);
        mice.start().expect("started");
        fake.state().silent = true;
        mice.handle(Request::Bind(SLOT, Some(0))).expect("bound");
        fake.state().silent = false;
        assert!(diverted(&fake).is_empty());
        fake.state().queue(long(SLOT, CONTROLS_INDEX, 0x00, &[]));
        drain(&mut mice);
        assert_eq!(diverted(&fake), ALL, "the mouse spoke, so it is awake");
    }

    #[test]
    fn a_dropped_link_forgets_what_was_taken() {
        let fake = FakeBolt::default();
        let mut mice = mice(&fake);
        mice.start().expect("started");
        mice.handle(Request::Bind(SLOT, Some(0))).expect("bound");
        fake.state().queue(connection(false));
        drain(&mut mice);
        assert_eq!(mice.mice[&SLOT].diverted, 0);
    }

    #[test]
    fn a_mouse_asleep_at_start_is_found_when_it_connects() {
        let fake = FakeBolt::with(|state| state.asleep = true);
        let mut mice = mice(&fake);
        assert!(mice.start().expect("started").is_empty());
        fake.state().asleep = false;
        fake.state().queue(connection(true));
        assert_eq!(
            connected(&drain(&mut mice)).map(|info| info.id.as_str()),
            Some(ID)
        );
    }

    #[test]
    fn settings_carry_the_dpi_and_battery_and_a_dpi_change_is_written() {
        let fake = FakeBolt::default();
        let mut mice = mice(&fake);
        mice.start().expect("started");
        let (reply, answers) = mpsc::channel();
        mice.handle(Request::Read(SLOT, reply.clone()))
            .expect("read");
        let read = answers.recv().expect("answered").expect("settings");
        assert_eq!(read.dpi_presets, [1000]);
        assert_eq!(
            read.battery,
            Some(Battery {
                percent: 68,
                charging: false
            })
        );
        let change = Change::DpiPreset {
            preset: 0,
            dpi: 1600,
        };
        mice.handle(Request::Apply(SLOT, change, reply.clone()))
            .expect("applied");
        assert_eq!(
            answers.recv().unwrap().expect("settings").dpi_presets,
            [1600]
        );
        mice.handle(Request::Apply(SLOT, Change::PollingRate(500), reply))
            .expect("answered");
        assert!(
            answers.recv().unwrap().is_err(),
            "it has no polling rate to set"
        );
    }

    fn apply_to(mice: &mut Mice<FakeBolt>, change: Change) -> Settings {
        let (reply, answers) = mpsc::channel();
        mice.handle(Request::Apply(SLOT, change, reply))
            .expect("answered");
        answers.recv().unwrap().expect("settings")
    }

    #[test]
    fn the_wheels_settings_are_read_and_each_change_keeps_the_others() {
        let fake = FakeBolt::default();
        let mut mice = mice(&fake);
        mice.start().expect("started");
        let (reply, answers) = mpsc::channel();
        mice.handle(Request::Read(SLOT, reply)).expect("read");
        let read = answers.recv().unwrap().expect("settings");
        assert_eq!(
            read.wheel,
            Some(Wheel {
                smart_shift: Some(SmartShift {
                    ratchet: true,
                    threshold: Some(30)
                }),
                thumb_reversed: Some(false),
            })
        );

        apply_to(&mut mice, Change::Ratchet(false));
        assert_eq!(
            fake.state().smart_shift,
            [1, 30, 50],
            "threshold and force kept"
        );
        apply_to(&mut mice, Change::SmartShift(Some(10)));
        assert_eq!(
            fake.state().smart_shift,
            [2, 10, 50],
            "a threshold notches the wheel"
        );
        let never = apply_to(&mut mice, Change::SmartShift(None));
        assert_eq!(fake.state().smart_shift, [2, 0xff, 50]);
        assert_eq!(
            never.wheel.and_then(|wheel| wheel.smart_shift),
            Some(SmartShift {
                ratchet: true,
                threshold: None
            })
        );

        fake.state().thumb_status = [1, 0];
        let reversed = apply_to(&mut mice, Change::ThumbReversed(true));
        assert_eq!(fake.state().thumb_status, [1, 1], "still diverted");
        assert_eq!(
            reversed.wheel.and_then(|wheel| wheel.thumb_reversed),
            Some(true)
        );
    }

    /// The mouse on its own cable, as gaming mice without a receiver are.
    fn corded(fake: &FakeBolt) -> Mice<FakeBolt> {
        fake.state().corded = true;
        Mice::new(Client::with_timing(fake.clone(), FAST), Connection::Wired)
    }

    const CORD: u8 = DIRECT_INDEX;

    /// Turns the handle until a mouse connects, or gives up.
    fn connects_within(mice: &mut Mice<FakeBolt>, wait: Duration) -> bool {
        let started = Instant::now();
        while started.elapsed() < wait {
            if connected(&mice.next(5).expect("read")).is_some() {
                return true;
            }
        }
        false
    }

    #[test]
    fn a_mouse_asleep_at_the_start_is_found_once_it_wakes() {
        for connection in [Connection::Bluetooth, Connection::Wired] {
            let fake = FakeBolt::default();
            fake.state().corded = true;
            fake.state().silent = true;
            let mut mice = Mice::new(Client::with_timing(fake.clone(), FAST), connection);
            assert_eq!(mice.start().expect("started"), []);
            assert!(!connects_within(&mut mice, Duration::from_millis(100)));
            fake.state().silent = false;
            assert!(
                connects_within(&mut mice, Duration::from_secs(5)),
                "{connection:?}"
            );
            let asked = fake.state().requests.len();
            assert!(!connects_within(&mut mice, Duration::from_millis(100)));
            assert_eq!(
                fake.state().requests.len(),
                asked,
                "found, so asked no more"
            );
        }
    }

    #[test]
    fn a_receivers_empty_slots_are_not_asked_again() {
        let fake = FakeBolt::with(|state| state.asleep = true);
        let mut mice = mice(&fake);
        assert_eq!(mice.start().expect("started"), []);
        let asked = fake.state().requests.len();
        assert!(!connects_within(&mut mice, Duration::from_millis(150)));
        assert_eq!(fake.state().requests.len(), asked);
    }

    #[test]
    fn a_corded_mouse_with_no_buttons_to_take_leaves_them_to_the_system() {
        let fake = FakeBolt::with(|state| {
            state.features.remove(&feature::REPROG_CONTROLS);
        });
        let mut mice = corded(&fake);
        let said = mice.start().expect("started");
        let info = connected(&said).expect("the mouse connects");
        let names: Vec<&str> = info.controls.iter().map(|control| control.name).collect();
        assert!(
            ["Middle", "Back", "Forward"]
                .iter()
                .all(|name| names.contains(name)),
            "{names:?}"
        );
        assert!(info.through_system.contains(&(any_mouse::BACK, BACK)));
        assert!(!info.bluetooth);
        mice.handle(Request::Bind(CORD, Some(BACK))).expect("bound");
        assert!(diverted(&fake).is_empty(), "nothing to divert");
    }

    #[test]
    fn behind_a_receiver_a_mouse_with_no_buttons_to_take_offers_none() {
        let fake = FakeBolt::default();
        g203(&fake);
        fake.state().corded = false;
        let info = connected(&mice(&fake).start().expect("started"))
            .cloned()
            .expect("the mouse");
        assert!(
            info.through_system.is_empty() && info.memory == Memory::default(),
            "its presses cannot be told from the receiver's other mice: {info:?}"
        );
    }

    fn g203(fake: &FakeBolt) {
        fake.state().g203("G203 LIGHTSYNC Gaming Mouse", 255);
    }

    fn g6(fake: &FakeBolt) -> [u8; 4] {
        fake.state().memory[&0x0001][52..56].try_into().unwrap()
    }

    /// How many sector writes the mouse was asked to start.
    fn writes(fake: &FakeBolt) -> usize {
        fake.state()
            .requests
            .iter()
            .filter(|request| request[2] == ONBOARD_INDEX && request[3] >> 4 == 6)
            .count()
    }

    /// The memory a mouse is said to hold after `request`, when it changed.
    fn written_after(mice: &mut Mice<FakeBolt>, request: Request) -> Option<u16> {
        connected(&mice.handle(request).expect("handled")).map(|info| info.memory.written)
    }

    fn apply_to_cord(mice: &mut Mice<FakeBolt>, change: Change) -> Vec<DeviceEvent> {
        let (reply, answer) = mpsc::channel();
        let said = mice
            .handle(Request::Apply(CORD, change, reply))
            .expect("handled");
        answer.recv().expect("answered").expect("applied");
        said
    }

    #[test]
    fn a_bound_dpi_button_is_written_once_and_kept_while_musubi_is_closed() {
        let fake = FakeBolt::default();
        g203(&fake);
        let mut mice = corded(&fake);
        let info = connected(&mice.start().expect("started"))
            .cloned()
            .expect("the mouse");
        assert!(
            info.controls
                .iter()
                .any(|control| control.name == "DPI" && control.bit == DPI)
        );
        assert_eq!(
            info.memory,
            Memory {
                needs: DPI,
                written: 0
            }
        );
        assert_eq!(writes(&fake), 0, "nothing written until it is bound");

        assert_eq!(
            written_after(&mut mice, Request::Bind(CORD, Some(DPI))),
            Some(DPI)
        );
        assert_eq!(g6(&fake), onboard::SPARE_KEY);
        assert!(onboard::intact(&fake.state().memory[&0x0001]));
        assert!(info.through_system.contains(&(any_mouse::KEY_F16, DPI)));
        mice.handle(Request::Bind(CORD, Some(DPI | BACK)))
            .expect("bound");
        let (done, finished) = mpsc::channel();
        mice.handle(Request::Release(done)).expect("released");
        finished.recv().expect("said done");
        assert_eq!(g6(&fake), onboard::SPARE_KEY, "kept as Musubi quits");
        assert_eq!(writes(&fake), 1);

        assert_eq!(
            written_after(&mut mice, Request::Bind(CORD, Some(BACK))),
            Some(0)
        );
        assert_eq!(
            g6(&fake),
            onboard::CYCLE_DPI,
            "unbound, it cycles the DPI again"
        );
        assert_eq!(
            fake.state().memory[&onboard::DIRECTORY][..4],
            [0x00, 0x01, 0x01, 0x00],
            "the directory untouched"
        );
    }

    #[test]
    fn while_unbound_in_the_app_in_front_musubi_cycles_the_dpi_without_writing() {
        let fake = FakeBolt::default();
        g203(&fake);
        let mut mice = corded(&fake);
        mice.start().expect("started");
        mice.handle(Request::Bind(CORD, Some(DPI))).expect("bound");
        let written = writes(&fake);
        for expected in [1, 2, 0] {
            apply_to_cord(&mut mice, Change::OwnJob(DPI));
            assert_eq!(fake.state().dpi_index, expected, "three slots, then round");
        }
        assert_eq!(writes(&fake), written);
    }

    #[test]
    fn a_spare_key_found_with_nothing_bound_waits_for_the_person_to_restore() {
        let fake = FakeBolt::default();
        g203(&fake);
        {
            let mut state = fake.state();
            let profile = state.memory.get_mut(&0x0001).unwrap();
            profile[52..56].copy_from_slice(&onboard::SPARE_KEY);
            onboard::seal(profile);
        }
        let mut mice = corded(&fake);
        let info = connected(&mice.start().expect("started"))
            .cloned()
            .expect("the mouse");
        assert_eq!(info.memory.written, DPI);
        mice.handle(Request::Bind(CORD, Some(BACK))).expect("bound");
        assert_eq!(g6(&fake), onboard::SPARE_KEY, "not written on its own");
        let said = apply_to_cord(&mut mice, Change::RestoreMemory);
        assert_eq!(g6(&fake), onboard::CYCLE_DPI, "the factory's, from ROM");
        assert_eq!(connected(&said).map(|info| info.memory.written), Some(0));
    }

    /// The G203 as Musubi left it bound: F16 on G6, and no ROM to read.
    fn left_with_the_spare_key(fake: &FakeBolt) {
        let mut state = fake.state();
        state.memory.remove(&onboard::ROM_PROFILE);
        let profile = state.memory.get_mut(&0x0001).unwrap();
        profile[52..56].copy_from_slice(&onboard::SPARE_KEY);
        onboard::seal(profile);
    }

    #[test]
    fn restoring_without_rom_gives_back_the_backups_job() {
        let fake = FakeBolt::default();
        g203(&fake);
        let dir = TempDir::new();
        // The first start's backup, with G6 as it left the factory.
        corded(&fake)
            .backing_up_to(Backups::Folder(dir.0.clone()))
            .start()
            .expect("started");
        left_with_the_spare_key(&fake);
        let mut mice = corded(&fake).backing_up_to(Backups::Folder(dir.0.clone()));
        let info = connected(&mice.start().expect("started again"))
            .cloned()
            .expect("the mouse");
        assert!(
            info.controls.iter().any(|control| control.name == "DPI"),
            "still known as the DPI button"
        );
        apply_to_cord(&mut mice, Change::RestoreMemory);
        assert_eq!(g6(&fake), onboard::CYCLE_DPI, "as in the backup");
    }

    #[test]
    fn restoring_with_nothing_to_go_by_cycles_the_dpi_again() {
        let fake = FakeBolt::default();
        g203(&fake);
        left_with_the_spare_key(&fake);
        let mut mice = corded(&fake);
        mice.start().expect("started");
        apply_to_cord(&mut mice, Change::RestoreMemory);
        assert_eq!(g6(&fake), onboard::CYCLE_DPI);
    }

    #[test]
    fn a_spare_key_on_a_button_that_never_changed_the_dpi_is_the_persons_own() {
        let fake = FakeBolt::default();
        g203(&fake);
        {
            let mut state = fake.state();
            for sector in [0x0001, onboard::ROM_PROFILE] {
                let profile = state.memory.get_mut(&sector).unwrap();
                profile[44..48].copy_from_slice(&onboard::SPARE_KEY);
                onboard::seal(profile);
            }
        }
        let mut mice = corded(&fake);
        mice.start().expect("started");
        mice.handle(Request::Bind(CORD, Some(DPI))).expect("bound");
        let profile = fake.state().memory[&0x0001].clone();
        assert_eq!(profile[44..48], onboard::SPARE_KEY, "G4 left as set");
        assert_eq!(profile[52..56], onboard::SPARE_KEY, "G6 is the DPI button");
    }

    #[test]
    fn a_write_cut_short_is_written_again_when_unbound() {
        let fake = FakeBolt::default();
        g203(&fake);
        let mut mice = corded(&fake);
        mice.start().expect("started");
        // HID++ 2.0's invalid argument, on every read back.
        fake.state().reject = Some((ONBOARD_INDEX, 5, 0x02));
        mice.handle(Request::Bind(CORD, Some(DPI))).expect("bound");
        assert_eq!(
            g6(&fake),
            onboard::SPARE_KEY,
            "written, though not read back"
        );
        fake.state().reject = None;
        mice.handle(Request::Bind(CORD, Some(0))).expect("bound");
        assert_eq!(g6(&fake), onboard::CYCLE_DPI, "not taken as already so");
    }

    #[test]
    fn a_mouse_that_does_not_keep_the_write_is_left_as_it_was() {
        let fake = FakeBolt::default();
        g203(&fake);
        let mut mice = corded(&fake);
        mice.start().expect("started");
        fake.state().sticky = true;
        mice.handle(Request::Bind(CORD, Some(DPI)))
            .expect("answered");
        assert_eq!(g6(&fake), onboard::CYCLE_DPI);
        assert!(onboard::intact(&fake.state().memory[&0x0001]));
    }

    #[test]
    fn writes_stop_after_a_days_worth() {
        let fake = FakeBolt::default();
        g203(&fake);
        let mut mice = corded(&fake);
        mice.start().expect("started");
        for _ in 0..WRITES_A_DAY {
            mice.handle(Request::Bind(CORD, Some(DPI))).expect("bound");
            mice.handle(Request::Bind(CORD, Some(0))).expect("bound");
        }
        assert_eq!(writes(&fake), WRITES_A_DAY);
    }

    /// A folder of its own, removed when dropped, a failed test's too.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            Self(scratch_dir())
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn scratch_dir() -> PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        std::env::temp_dir().join(format!(
            "musubi-onboard-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ))
    }

    #[test]
    fn a_gaming_mouses_onboard_profile_is_backed_up_once_and_never_written() {
        let fake = FakeBolt::default();
        g203(&fake);
        let dir = TempDir::new();
        let mut first = corded(&fake).backing_up_to(Backups::Folder(dir.0.clone()));
        first.start().expect("started");
        let path = dir.0.join("logitech-g203-lightsync-gaming-mouse.txt");
        let backup = fs::read_to_string(&path).expect("a backup");
        let profile = fake.state().memory[&0x0001].clone();
        let hex: String = profile.iter().map(|byte| format!("{byte:02x}")).collect();
        assert!(backup.contains(&format!("sector 0001 {hex}")), "{backup}");
        assert!(backup.contains("profile 0001"));
        assert!(
            fake.state()
                .requests
                .iter()
                .all(|request| request[2] != ONBOARD_INDEX || request[3] >> 4 != 6),
            "no memory write"
        );

        fs::write(&path, "kept").unwrap();
        corded(&fake)
            .backing_up_to(Backups::Folder(dir.0.clone()))
            .start()
            .expect("started again");
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "kept",
            "the first stays"
        );
    }

    #[test]
    fn without_a_backup_the_memory_is_never_given_the_spare_key() {
        // A file where the folder should be, so no backup can be written in it.
        let blocked = TempDir::new();
        fs::create_dir_all(&blocked.0).unwrap();
        let file = blocked.0.join("backups");
        fs::write(&file, "").unwrap();
        for backups in [Backups::Folder(file), Backups::Nowhere] {
            let fake = FakeBolt::default();
            g203(&fake);
            let mut mice = corded(&fake).backing_up_to(backups.clone());
            mice.start().expect("started");
            mice.handle(Request::Bind(CORD, Some(DPI))).expect("bound");
            assert_eq!(writes(&fake), 0, "{backups:?}");
            assert_eq!(g6(&fake), onboard::CYCLE_DPI, "{backups:?}");

            left_with_the_spare_key(&fake);
            let mut mice = corded(&fake).backing_up_to(backups.clone());
            mice.start().expect("started again");
            apply_to_cord(&mut mice, Change::RestoreMemory);
            assert_eq!(g6(&fake), onboard::CYCLE_DPI, "still restored: {backups:?}");
        }
    }

    #[test]
    fn with_a_backup_kept_the_dpi_button_is_given_the_spare_key() {
        let fake = FakeBolt::default();
        g203(&fake);
        let dir = TempDir::new();
        let mut mice = corded(&fake).backing_up_to(Backups::Folder(dir.0.clone()));
        mice.start().expect("started");
        mice.handle(Request::Bind(CORD, Some(DPI))).expect("bound");
        assert_eq!(g6(&fake), onboard::SPARE_KEY);
    }

    #[test]
    fn a_profile_that_fails_its_crc_is_not_backed_up() {
        let fake = FakeBolt::default();
        g203(&fake);
        fake.state().memory.get_mut(&0x0001).unwrap()[40] ^= 1;
        let dir = TempDir::new();
        corded(&fake)
            .backing_up_to(Backups::Folder(dir.0.clone()))
            .start()
            .expect("started");
        assert!(!dir.0.exists(), "nothing kept");
    }

    #[test]
    fn a_threshold_from_50_reads_as_staying_in_notches() {
        let fake = FakeBolt::with(|state| state.smart_shift = [2, 60, 50]);
        let mut mice = mice(&fake);
        mice.start().expect("started");
        let (reply, answers) = mpsc::channel();
        mice.handle(Request::Read(SLOT, reply)).expect("read");
        let read = answers.recv().unwrap().expect("settings");
        assert_eq!(
            read.wheel.and_then(|wheel| wheel.smart_shift),
            Some(SmartShift {
                ratchet: true,
                threshold: None
            })
        );
    }

    #[test]
    fn a_wheel_change_the_mouse_does_not_keep_is_said_so() {
        let fake = FakeBolt::with(|state| state.sticky = true);
        let mut mice = mice(&fake);
        mice.start().expect("started");
        for change in [Change::Ratchet(false), Change::ThumbReversed(true)] {
            let (reply, answers) = mpsc::channel();
            mice.handle(Request::Apply(SLOT, change, reply))
                .expect("answered");
            let refused = answers.recv().unwrap();
            assert!(
                matches!(refused, Err(DeviceError::Logitech(Error::NotKept(_)))),
                "{change:?}: {refused:?}"
            );
        }
    }

    #[test]
    fn an_unreadable_wheel_leaves_the_dpi_and_battery_shown() {
        let fake = FakeBolt::with(|state| state.reject = Some((THUMB_WHEEL_INDEX, 1, 0x05)));
        let mut mice = mice(&fake);
        mice.start().expect("started");
        let (reply, answers) = mpsc::channel();
        mice.handle(Request::Read(SLOT, reply)).expect("read");
        let read = answers.recv().unwrap().expect("settings");
        assert_eq!(read.dpi_presets, [1000]);
        assert!(read.battery.is_some());
        assert_eq!(read.wheel, None);
    }

    #[test]
    fn the_older_smart_shift_keeps_its_default_when_its_threshold_is_set() {
        let fake = FakeBolt::with(|state| {
            state.features.remove(&feature::SMART_SHIFT_TUNABLE);
            state
                .features
                .insert(feature::SMART_SHIFT, SMART_SHIFT_V1_INDEX);
        });
        let mut mice = mice(&fake);
        mice.start().expect("started");
        apply_to(&mut mice, Change::SmartShift(Some(12)));
        assert_eq!(fake.state().smart_shift, [2, 12, 0]);
    }

    #[test]
    fn a_dropped_mouse_answers_settings_with_why() {
        let fake = FakeBolt::default();
        let mut mice = mice(&fake);
        mice.start().expect("started");
        fake.state().queue(connection(false));
        drain(&mut mice);
        let (reply, answers) = mpsc::channel();
        mice.handle(Request::Read(SLOT, reply)).expect("answered");
        assert_eq!(answers.recv().unwrap(), Err(DeviceError::Unlinked));
    }

    #[test]
    fn quitting_hands_every_control_back() {
        let fake = FakeBolt::default();
        let mut mice = mice(&fake);
        mice.start().expect("started");
        mice.handle(Request::Bind(SLOT, Some(GESTURE | BACK)))
            .expect("bound");
        let (done, finished) = mpsc::channel();
        mice.handle(Request::Release(done)).expect("released");
        finished.recv().expect("said done");
        assert!(diverted(&fake).is_empty());
    }
}
