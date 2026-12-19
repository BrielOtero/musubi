//! Finds supported mice, reports which of their controls are held (one bit per control),
//! and reads and changes the settings the mouse keeps itself. Runs on threads of its own
//! and reconnects when a mouse comes back.

mod asus;
mod error;
#[cfg(any(test, debug_assertions))]
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "some switches are only for tests")
)]
mod fake;
mod logitech;
pub mod report;
#[cfg(any(test, debug_assertions))]
mod simulated;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod windows;

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    ffi::{CStr, CString},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use hidapi::{HidApi, HidDevice};

pub use asus::actions::{
    DISABLED as DEVICE_ACTION_DISABLED, is_key as is_key_action, label as device_action_label,
};
pub use error::{DeviceError, LinkError};

/// How often to look again for a mouse that is missing or was unplugged.
const RESCAN: Duration = Duration::from_secs(2);
/// The first wait before asking for a mouse's Bluetooth settings again, doubled each time
/// up to the most: on first run the system's Bluetooth permission prompt may still be open.
#[cfg(any(target_os = "macos", target_os = "linux"))]
const BLUETOOTH_RETRY: Duration = Duration::from_secs(5);
#[cfg(any(target_os = "macos", target_os = "linux"))]
const BLUETOOTH_RETRY_MAX: Duration = Duration::from_secs(60);
/// A blocking read wakes this often, so an unplugged mouse is noticed promptly.
const READ_TIMEOUT_MS: i32 = 500;
/// A Logitech receiver's thread also answers settings and bindings between reads, so it
/// wakes this often; its reports come at once either way.
const LOGITECH_READ_MS: i32 = 20;
/// Longer than the requests a Logitech read makes, each waiting up to
/// `logitech::client::Timing::DEVICE`'s reply time, so they time out there first.
const LOGITECH_ANSWER: Duration = Duration::from_secs(10);
/// How long a settings request waits for its reply.
const REPLY_TIMEOUT: Duration = Duration::from_secs(1);
/// Requests are sent this many times before giving up. Right after waking, and while
/// another app asks at the same moment, the receiver loses some requests: three of four
/// changes failed that way on an MD301. Every request is safe to repeat, since writes
/// set absolute values.
const ATTEMPTS: u32 = 3;
const RETRY_PAUSE: Duration = Duration::from_millis(150);
/// Settings are read again this often, for the battery and for changes made on the
/// mouse itself.
const REFRESH: Duration = Duration::from_secs(60);
/// After a failed read, a press says the mouse is awake again; this keeps a burst of
/// presses from queueing a read each.
const AWAKE_HINT: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    /// `brand:name`, the id a mouse's assignments are keyed by.
    pub id: String,
    pub name: String,
    pub controls: Vec<Control>,
    /// What the mouse's own settings allow, for a mouse that has them.
    pub limits: Option<Limits>,
    /// For a mouse whose buttons come through the system's own events, as any mouse's do:
    /// each of those controls (`musubi_core::any_mouse`) and the control it is here. Empty
    /// when the mouse's own protocol reports every control.
    pub through_system: Vec<(u16, u16)>,
    /// Over Bluetooth some controls never reach Musubi.
    pub bluetooth: bool,
    pub memory: Memory,
    /// The product id on each link the mouse supports, which tells models apart that share
    /// a name; empty where the protocol does not say.
    pub models: Vec<u16>,
}

/// Controls that reach Musubi only once the mouse's own memory is changed, as a gaming
/// mouse's DPI button. Musubi writes it when one is first bound, after asking, and leaves it
/// so, even while closed, until none is bound or the person restores the mouse.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    /// The controls that need the write before they can be bound.
    pub needs: u16,
    /// Those whose memory holds Musubi's key now; while Musubi runs and a profile leaves one
    /// unbound, Musubi does its own job for it (`Change::OwnJob`).
    pub written: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Control {
    pub name: &'static str,
    pub bit: u16,
    /// A wheel direction: it reports each step and never a release.
    pub step: bool,
    /// What the control does on its own, for a control Musubi takes from the mouse even
    /// when unbound: Musubi does it in the mouse's place.
    pub native: Option<musubi_core::Action>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    pub presets: usize,
    pub dpi_min: u16,
    pub dpi_max: u16,
    pub dpi_step: u16,
    pub polling: &'static [u16],
    /// Button response choices in milliseconds; empty when the mouse has none.
    pub debounce: &'static [u8],
    pub profiles: u8,
    /// Sleep timer choices; empty when the mouse has none.
    pub sleep: Vec<Sleep>,
    /// Controls whose action in the mouse can be changed.
    pub remappable: Vec<&'static str>,
    pub actions: &'static [DeviceAction],
    /// The key each control sends over Bluetooth while Musubi acts on it in place of the
    /// mouse, so the system passes it on to Musubi; turned off again on the receiver.
    pub spare_keys: &'static [(&'static str, u16)],
    /// The wheel switches between notches and free spin by itself, with no setting for
    /// when, as the MD301's does.
    pub wheel_shifts_itself: bool,
}

/// Something the mouse can do by itself when a control is pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceAction {
    pub group: ActionGroup,
    pub label: &'static str,
    pub code: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionGroup {
    Mouse,
    Dpi,
    Scroll,
    Media,
    Keyboard,
    Off,
}

/// The settings a mouse keeps in its own memory, as last read from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub dpi_presets: Vec<u16>,
    /// From 0.
    pub active_preset: usize,
    pub polling_hz: u16,
    /// `None` when the mouse reports a value outside its documented choices.
    pub debounce_ms: Option<u8>,
    /// From 1.
    pub profile: u8,
    pub battery: Option<Battery>,
    pub sleep: Option<Sleep>,
    /// Each remappable control's action in the mouse, as an action code.
    pub bindings: Vec<(&'static str, u16)>,
    /// `None` when the mouse keeps no wheel settings.
    pub wheel: Option<Wheel>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wheel {
    /// `None` without SmartShift.
    pub smart_shift: Option<SmartShift>,
    /// `None` without a thumb wheel.
    pub thumb_reversed: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SmartShift {
    /// Notches rather than free spin.
    pub ratchet: bool,
    /// How fast a turn sends the notched wheel into free spin, in the mouse's own units from
    /// 1 (the gentlest) to `MAX_THRESHOLD`; `None` when it stays in notches.
    pub threshold: Option<u8>,
}

impl SmartShift {
    /// Above it the wheel stays in notches.
    pub const MAX_THRESHOLD: u8 = 49;
}

impl Settings {
    pub fn binding(&self, control: &str) -> Option<u16> {
        self.bindings
            .iter()
            .find(|(name, _)| *name == control)
            .map(|(_, code)| *code)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sleep {
    Minutes(u8),
    Never,
}

/// A change to the mouse's own settings, which are read again after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    DpiPreset {
        preset: usize,
        dpi: u16,
    },
    ActivePreset(usize),
    PollingRate(u16),
    Debounce(u8),
    Profile(u8),
    Sleep(Sleep),
    Binding {
        control: &'static str,
        action: u16,
    },
    /// Every remappable control back to its factory action.
    ResetBindings,
    /// The main wheel in notches, or spinning free.
    Ratchet(bool),
    /// When the notched wheel spins free by itself (`SmartShift::threshold`).
    SmartShift(Option<u8>),
    ThumbReversed(bool),
    /// Does a control's own job, for one whose memory sends Musubi a key in its place.
    OwnJob(u16),
    /// Everything Musubi changed in the mouse's own memory back as it was: the controls it
    /// set to send keys, and on a mouse that keeps its remapped buttons, every button.
    RestoreMemory,
}

#[derive(Clone, Debug, PartialEq, Eq)]
/// What the mice report, each by its `DeviceInfo::id`: several can be read at once.
pub enum DeviceEvent {
    Connected(DeviceInfo),
    /// The controls held now on a device, one bit each.
    Buttons(String, u16),
    Disconnected(String),
    Settings(String, Settings),
    /// A read or a change did not go through.
    SettingsFailed(String, DeviceError),
    /// The products (vendor, product) whose buttons Musubi reads through their own
    /// protocol now, so the system's reports of the same presses are left to them.
    OwnProtocol(BTreeSet<(u16, u16)>),
}

/// The mice Musubi can describe with none plugged in: ASUS's only, since a Logitech mouse is
/// described from its own answers.
pub fn catalog() -> Vec<DeviceInfo> {
    asus::catalog()
}

/// Bindings for the buttons of whatever mouse is in use, read through the system rather
/// than the mouse's own protocol: its id in the settings.
pub const ANY_MOUSE: &str = "Any:Mouse";

/// Any mouse, as the system reports it: the buttons past left and right, and the wheel's
/// tilt (`musubi_core::any_mouse`). It has no settings of its own to read.
pub fn any_mouse() -> DeviceInfo {
    use musubi_core::any_mouse::{
        BACK, BUTTON_6, BUTTON_7, BUTTON_8, FORWARD, MIDDLE, WHEEL_LEFT, WHEEL_RIGHT,
    };
    let control = |name, bit, step| Control {
        name,
        bit,
        step,
        native: None,
    };
    DeviceInfo {
        models: Vec::new(),
        id: ANY_MOUSE.to_owned(),
        name: "Any mouse".to_owned(),
        controls: vec![
            control("Middle", MIDDLE, false),
            control("Back", BACK, false),
            control("Forward", FORWARD, false),
            control("Button 6", BUTTON_6, false),
            control("Button 7", BUTTON_7, false),
            control("Button 8", BUTTON_8, false),
            control("Wheel left", WHEEL_LEFT, true),
            control("Wheel right", WHEEL_RIGHT, true),
        ],
        through_system: Vec::new(),
        limits: None,
        bluetooth: false,
        memory: Default::default(),
    }
}

/// Asks the settings thread to read or change the connected mouse's settings; the
/// answers arrive as `DeviceEvent::Settings` or `SettingsFailed`.
#[derive(Clone)]
pub struct SettingsHandle {
    inputs: Sender<SettingsInput>,
    /// Each Logitech mouse connected now, by device id: its receiver's thread and its index
    /// there. Bindings go straight to that thread, not behind slow reads on this one.
    routes: Routes,
}

type Routes = Arc<Mutex<HashMap<String, (Sender<logitech::mice::Request>, u8)>>>;

impl SettingsHandle {
    pub fn read(&self, device: &str) {
        let _ = self.inputs.send(SettingsInput::Read(device.to_owned()));
    }

    pub fn apply(&self, device: &str, change: Change) {
        let _ = self
            .inputs
            .send(SettingsInput::Apply(device.to_owned(), change));
    }

    /// The controls bound in Musubi while it acts on `device`, or `None` to hand every
    /// control back to the mouse: a Logitech mouse diverts them, an ASUS one on Bluetooth
    /// gives them spare keys.
    pub fn bind(&self, device: &str, bound: Option<u16>) {
        if let Some((requests, index)) = lock(&self.routes).get(device) {
            let _ = requests.send(logitech::mice::Request::Bind(*index, bound));
            return;
        }
        let _ = self
            .inputs
            .send(SettingsInput::Bind(device.to_owned(), bound.unwrap_or(0)));
    }

    /// Hands every control taken back to the system, waiting up to `wait`, as Musubi quits:
    /// a Logitech mouse keeps a control diverted until switched off.
    pub fn release(&self, wait: Duration) {
        let deadline = Instant::now() + wait;
        let receivers: Vec<_> = lock(&self.routes)
            .values()
            .map(|(requests, _)| requests.clone())
            .collect();
        let mut answers: Vec<_> = receivers
            .iter()
            .filter_map(|requests| {
                let (done, answer) = mpsc::channel();
                requests
                    .send(logitech::mice::Request::Release(done))
                    .ok()
                    .map(|()| answer)
            })
            .collect();
        let (done, answer) = mpsc::channel();
        if self.inputs.send(SettingsInput::Release(done)).is_ok() {
            answers.push(answer);
        }
        for answer in answers {
            let _ = answer.recv_timeout(deadline.saturating_duration_since(Instant::now()));
        }
    }
}

/// What the settings thread asks of a mouse's own settings, whatever its protocol.
trait SettingsChannel: Send {
    fn read(&mut self) -> Result<Settings, DeviceError>;
    fn apply(&mut self, change: Change) -> Result<Settings, DeviceError>;

    /// The changes that suit how the mouse is connected, made after a read; `None` when
    /// none are needed.
    fn adapt(&mut self, _settings: &Settings) -> Option<Result<Settings, DeviceError>> {
        None
    }

    /// Takes the controls Musubi binds now; true when the mouse should be read again to
    /// adapt to them.
    fn bind(&mut self, _bound: u16) -> bool {
        false
    }

    /// Hands the mouse back as Musubi quits, quickly and without reading it back.
    fn release(&mut self) {}

    /// The mouse as this connection shows it, when that depends on its settings.
    fn describe(&self, _settings: &Settings) -> Option<DeviceInfo> {
        None
    }
}

/// Each by the device's id.
enum SettingsInput {
    Attach(String, Box<dyn SettingsChannel>),
    Detach(String),
    Read(String),
    Apply(String, Change),
    /// The mouse reported a control, so it is awake. An asleep MD301's receiver does
    /// not answer settings requests at all, so a failed read waits for this.
    Awake(String),
    /// The controls Musubi binds on a device now.
    Bind(String, u16),
    /// Musubi quits: every mouse is handed back, then `done` is told.
    Release(Sender<()>),
}

/// Whether every supported mouse is simulated in place of the real ones (`just hardware`);
/// never in a release build.
pub fn simulating() -> bool {
    #[cfg(debug_assertions)]
    return simulated::asked();
    #[cfg(not(debug_assertions))]
    false
}

/// `listen`, to every supported mouse simulated and to no real one, for the window's tests.
#[cfg(debug_assertions)]
pub fn listen_to_simulated(events: Sender<DeviceEvent>) -> SettingsHandle {
    listen_through(events, simulated::run).1
}

pub fn listen(events: Sender<DeviceEvent>) -> (JoinHandle<()>, SettingsHandle) {
    #[cfg(debug_assertions)]
    if simulated::asked() {
        return listen_through(events, simulated::run);
    }
    listen_through(events, run)
}

fn listen_through(
    events: Sender<DeviceEvent>,
    run: fn(&Sender<DeviceEvent>, &SettingsHandle),
) -> (JoinHandle<()>, SettingsHandle) {
    let (settings, inputs) = mpsc::channel();
    let settings_events = events.clone();
    thread::Builder::new()
        .name("musubi-settings".into())
        .spawn(move || run_settings(&inputs, &settings_events, REFRESH))
        .expect("the settings thread starts");
    let handle = SettingsHandle {
        inputs: settings,
        routes: Arc::default(),
    };
    let attach = handle.clone();
    let thread = thread::Builder::new()
        .name("musubi-devices".into())
        .spawn(move || run(&events, &attach))
        .expect("the devices thread starts");
    (thread, handle)
}

fn run(events: &Sender<DeviceEvent>, settings: &SettingsHandle) {
    // This thread alone lists and opens the mice, so each is opened once, and hands each to a
    // reader of its own.
    let mut api = match HidApi::new() {
        Ok(api) => api,
        Err(error) => {
            tracing::error!(%error, "HID is not available, so no mouse can be read");
            return;
        }
    };
    let open: Arc<Mutex<Open>> = Arc::default();
    let left_on_another: Arc<Mutex<HashSet<String>>> = Arc::default();
    let to_system: Arc<Mutex<HashSet<CString>>> = Arc::default();
    let listening = Arc::new(AtomicBool::new(true));
    // Any mouse is there while some mouse no driver here reads is plugged in.
    let mut others = BTreeSet::new();
    // A mouse on Bluetooth, shown in place of its receiver's entry while it is there; its
    // receiver's reader, unplugged meanwhile, leaves the mouse be.
    let mut on_bluetooth: Option<&'static asus::Model> = None;
    let bluetooth_ids: Arc<Mutex<HashSet<String>>> = Arc::default();
    let mut own_protocol: BTreeSet<(u16, u16)> = BTreeSet::new();
    while listening.load(Ordering::Relaxed) {
        if let Err(error) = api.refresh_devices() {
            tracing::warn!(%error, "could not list HID devices");
        }
        let now = other_mice(api.device_list());
        if now.is_empty() != others.is_empty() {
            let event = if now.is_empty() {
                tracing::info!("no mouse left to read through the system");
                DeviceEvent::Disconnected(ANY_MOUSE.to_owned())
            } else {
                tracing::info!(mice = ?now, "reading these mice through the system");
                DeviceEvent::Connected(any_mouse())
            };
            if events.send(event).is_err() {
                return;
            }
        }
        others = now;
        let found: Vec<(&'static asus::Model, CString, Option<CString>)> = api
            .device_list()
            .filter_map(|info| {
                let model = asus::model(info)?;
                let settings_path = api
                    .device_list()
                    .find(|other| asus::is_settings_of(other, info))
                    .map(|other| other.path().to_owned());
                Some((model, info.path().to_owned(), settings_path))
            })
            .collect();
        let logitech: Vec<(logitech::detect::Connection, CString)> = api
            .device_list()
            .filter_map(|info| {
                let collection = logitech::detect::collection(
                    info.vendor_id(),
                    info.product_id(),
                    info.usage_page(),
                    info.usage(),
                )?;
                collection
                    .carries_requests()
                    .then(|| (collection.connection, info.path().to_owned()))
            })
            .collect();
        for (connection, path) in logitech {
            let Some(place) = Place::take(&open, &path, "Logitech") else {
                continue;
            };
            match api.open_path(&path) {
                Ok(device) => {
                    let reader = LogitechReader {
                        events: events.clone(),
                        settings: settings.clone(),
                        place,
                        to_system: Arc::clone(&to_system),
                        listening: Arc::clone(&listening),
                        connection,
                        backups: match musubi_core::store::backup_dir() {
                            Ok(folder) => logitech::mice::Backups::Folder(folder),
                            Err(error) => {
                                tracing::warn!(%error, "no folder for the mice's backups");
                                logitech::mice::Backups::Nowhere
                            }
                        },
                    };
                    let spawned = thread::Builder::new()
                        .name("musubi-logitech".into())
                        .spawn(move || reader.serve(device));
                    if let Err(error) = spawned {
                        tracing::warn!(%error, "could not start reading the Logitech receiver");
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "could not open the Logitech receiver");
                }
            }
        }
        for id in std::mem::take(&mut *lock(&left_on_another)) {
            let left = found.iter().find(|(model, path, _)| {
                model.info().id == id && lock(&open).contains_key(path.as_c_str())
            });
            if let Some((model, _, settings_path)) = left
                && on_bluetooth.is_none_or(|on| on.info().id != id)
            {
                attach_wired(&api, settings, model, settings_path.as_deref());
            }
        }
        for (model, path, settings_path) in found {
            let id = model.info().id;
            let Some(place) = Place::take(&open, &path, &id) else {
                continue;
            };
            let device = match api.open_path(&path) {
                Ok(device) => device,
                Err(error) => {
                    tracing::warn!(%error, name = model.name, "could not open the mouse");
                    continue;
                }
            };
            tracing::info!(name = model.name, "reading the mouse");
            // A receiver plugged in while its mouse is on Bluetooth waits for the mouse.
            let elsewhere = on_bluetooth.is_some_and(|on| on.info().id == id);
            if !elsewhere {
                if events.send(DeviceEvent::Connected(model.info())).is_err() {
                    return;
                }
                attach_wired(&api, settings, model, settings_path.as_deref());
            }
            let reader = Reader {
                id,
                on_bluetooth: Arc::clone(&bluetooth_ids),
                events: events.clone(),
                settings: settings.clone(),
                place,
                left_on_another: Arc::clone(&left_on_another),
                listening: Arc::clone(&listening),
            };
            let spawned = thread::Builder::new()
                .name(format!("musubi-mouse-{}", model.name))
                .spawn(move || reader.serve(&device, model));
            if let Err(error) = spawned {
                tracing::warn!(%error, "could not start reading the mouse");
            }
        }
        // From the paths being read, not those listed, and not those whose buttons the system
        // reports (`to_system`): a mouse listed but not opened is left to the system.
        let read_itself: BTreeSet<(u16, u16)> = {
            let open = lock(&open);
            let to_system = lock(&to_system);
            api.device_list()
                .filter(|info| open.contains_key(info.path()) && !to_system.contains(info.path()))
                .map(|info| (info.vendor_id(), info.product_id()))
                .collect()
        };
        if read_itself != own_protocol {
            own_protocol.clone_from(&read_itself);
            if events.send(DeviceEvent::OwnProtocol(read_itself)).is_err() {
                return;
            }
        }
        // After the receivers, so the mouse on Bluetooth wins over its receiver's entry.
        let bluetooth = api.device_list().find_map(|info| {
            let model = asus::bluetooth(info).filter(|_| connected(info))?;
            Some((model, info.product_string()?.to_owned()))
        });
        *lock(&bluetooth_ids) = bluetooth.iter().map(|(model, _)| model.info().id).collect();
        let event = match (bluetooth, on_bluetooth) {
            (Some((model, name)), None) => {
                tracing::info!(
                    name = model.name,
                    "reading the mouse through the system, on Bluetooth"
                );
                #[cfg(any(target_os = "macos", target_os = "linux"))]
                open_bluetooth_settings(model, name, &bluetooth_ids, settings);
                #[cfg(not(any(target_os = "macos", target_os = "linux")))]
                let _ = name;
                on_bluetooth = Some(model);
                Some(DeviceEvent::Connected(model.bluetooth_info(None)))
            }
            // Back on its receiver or cable, if that is plugged in.
            (None, Some(model)) => {
                on_bluetooth = None;
                let wired = api.device_list().find(|info| asus::model(info).is_some());
                Some(match wired {
                    Some(buttons) => {
                        let settings_path = api
                            .device_list()
                            .find(|other| asus::is_settings_of(other, buttons))
                            .map(|other| other.path().to_owned());
                        attach_wired(&api, settings, model, settings_path.as_deref());
                        DeviceEvent::Connected(model.info())
                    }
                    None => {
                        let _ = settings.inputs.send(SettingsInput::Detach(model.info().id));
                        DeviceEvent::Disconnected(model.info().id)
                    }
                })
            }
            _ => None,
        };
        if let Some(event) = event
            && events.send(event).is_err()
        {
            return;
        }
        thread::sleep(RESCAN);
    }
}

/// Hands the mouse's settings to its receiver or cable, through the settings collection.
fn attach_wired(
    api: &HidApi,
    settings: &SettingsHandle,
    model: &'static asus::Model,
    path: Option<&CStr>,
) {
    match path.map(|path| api.open_path(path)) {
        Some(Ok(channel)) => {
            let _ = settings.inputs.send(SettingsInput::Attach(
                model.info().id,
                Box::new(Channel::new(
                    Box::new(channel),
                    model,
                    asus::Link::Wired,
                    Timing::DEVICE,
                )),
            ));
        }
        Some(Err(error)) => tracing::warn!(%error, "could not open the mouse's settings"),
        None => tracing::info!("this connection offers no settings channel"),
    }
}

/// Opens the mouse's settings service over Bluetooth on a thread of its own, since
/// connecting takes a moment; the settings thread describes the mouse once it read them.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn open_bluetooth_settings(
    model: &'static asus::Model,
    name: String,
    on_bluetooth: &Arc<Mutex<HashSet<String>>>,
    settings: &SettingsHandle,
) {
    let on_bluetooth = Arc::clone(on_bluetooth);
    let settings = settings.clone();
    let spawned = thread::Builder::new()
        .name("musubi-bluetooth".into())
        .spawn(move || {
            let id = model.info().id;
            let mut pause = BLUETOOTH_RETRY;
            let gatt = loop {
                match asus::bluetooth::Gatt::open(&name) {
                    Ok(gatt) => break gatt,
                    Err(error) => {
                        tracing::warn!(%error, ?pause, "the mouse's settings are not reachable over Bluetooth; trying again");
                        thread::sleep(pause);
                        pause = (pause * 2).min(BLUETOOTH_RETRY_MAX);
                    }
                }
                if !lock(&on_bluetooth).contains(&id) {
                    return;
                }
            };
            if !lock(&on_bluetooth).contains(&id) {
                return;
            }
            tracing::info!(
                name = model.name,
                "reading the mouse's settings over Bluetooth"
            );
            let _ = settings.inputs.send(SettingsInput::Attach(
                id,
                Box::new(Channel::new(
                    Box::new(asus::bluetooth::OverBluetooth(gatt)),
                    model,
                    asus::Link::Bluetooth,
                    Timing::DEVICE,
                )),
            ));
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not start the Bluetooth settings thread");
    }
}

/// The paths being read now, each with the id of the mouse read there (a Logitech handle,
/// which may serve several, has its maker's name), so each is opened once.
type Open = HashMap<CString, String>;

/// A path taken in `Open`, freed for the next scan when its reader ends, however it does.
struct Place {
    open: Arc<Mutex<Open>>,
    path: CString,
    left: bool,
}

impl Place {
    /// `None` when the path is being read already.
    fn take(open: &Arc<Mutex<Open>>, path: &CStr, id: &str) -> Option<Self> {
        let mut paths = lock(open);
        if paths.contains_key(path) {
            return None;
        }
        paths.insert(path.to_owned(), id.to_owned());
        Some(Self {
            open: Arc::clone(open),
            path: path.to_owned(),
            left: false,
        })
    }

    /// Frees the path, then tells `say` whether its mouse is still read on another one, before
    /// another reader can come or go.
    fn leave(&mut self, say: impl FnOnce(bool)) {
        let mut paths = lock(&self.open);
        self.left = true;
        let id = paths.remove(&self.path);
        say(id.is_some_and(|id| paths.values().any(|other| *other == id)));
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        if !self.left {
            self.leave(|_| {});
        }
    }
}

/// Reads one mouse until it goes away, then says so and frees its path for the next scan.
struct Reader {
    id: String,
    /// The mice on Bluetooth now: one of them is not gone when its receiver is.
    on_bluetooth: Arc<Mutex<HashSet<String>>>,
    events: Sender<DeviceEvent>,
    settings: SettingsHandle,
    place: Place,
    /// The mice that lost their cable or their receiver and stay on the other, for the next
    /// scan to hand their settings to it.
    left_on_another: Arc<Mutex<HashSet<String>>>,
    listening: Arc<AtomicBool>,
}

impl Reader {
    fn serve(mut self, device: &impl Transport, model: &'static asus::Model) {
        if !self.read(device, model) {
            self.listening.store(false, Ordering::Relaxed);
            return;
        }
        let Self {
            id,
            on_bluetooth,
            events,
            settings,
            place,
            left_on_another,
            listening,
        } = &mut self;
        place.leave(|on_another| {
            let event = if lock(on_bluetooth).contains(id) {
                tracing::info!(
                    name = model.name,
                    "the receiver went away; the mouse stays, on Bluetooth"
                );
                return;
            } else if on_another {
                tracing::info!(
                    name = model.name,
                    "the mouse stays, on its other connection"
                );
                lock(left_on_another).insert(id.clone());
                // What it held here is never let go otherwise.
                DeviceEvent::Buttons(id.clone(), 0)
            } else {
                tracing::info!(name = model.name, "the mouse went away");
                let _ = settings.inputs.send(SettingsInput::Detach(id.clone()));
                DeviceEvent::Disconnected(id.clone())
            };
            listening_or_stop(listening, events.send(event));
        });
    }

    /// Reads until the mouse goes away; false once nobody listens any more.
    fn read(&self, device: &impl Transport, model: &asus::Model) -> bool {
        let mut decoder = asus::Decoder::new(model);
        let mut buffer = [0u8; 64];
        let mut hinted: Option<Instant> = None;
        loop {
            let length = match device.read_timeout(&mut buffer, READ_TIMEOUT_MS) {
                Ok(length) => length,
                Err(error) => {
                    tracing::debug!(%error, "read failed");
                    return true;
                }
            };
            let masks = decoder.report(&buffer[..length]);
            if !masks.is_empty() && hinted.is_none_or(|at| at.elapsed() > AWAKE_HINT) {
                hinted = Some(Instant::now());
                let _ = self
                    .settings
                    .inputs
                    .send(SettingsInput::Awake(self.id.clone()));
            }
            for mask in masks {
                if self
                    .events
                    .send(DeviceEvent::Buttons(self.id.clone(), mask))
                    .is_err()
                {
                    return false;
                }
            }
        }
    }
}

/// Apple's vendor id: its trackpads and Magic Mouse report as mice too, and macOS handles them.
const APPLE: u16 = 0x05ac;
/// HID usage page 1 (Generic Desktop), usage 2 (Mouse).
const GENERIC_DESKTOP: u16 = 0x01;
const MOUSE: u16 = 0x02;

/// One HID collection, as far as telling other mice apart goes.
struct Collection {
    vendor: u16,
    product: u16,
    usage_page: u16,
    usage: u16,
    /// A collection of a mouse a driver here reads.
    served: bool,
    name: String,
}

/// The mice plugged in that no driver here reads, by name: any mouse's buttons are read
/// through the system for these.
fn other_mice<'a>(devices: impl Iterator<Item = &'a hidapi::DeviceInfo>) -> BTreeSet<String> {
    let collections: Vec<Collection> = devices
        .map(|info| Collection {
            vendor: info.vendor_id(),
            product: info.product_id(),
            usage_page: info.usage_page(),
            usage: info.usage(),
            served: asus::supports(info)
                || logitech::detect::collection(
                    info.vendor_id(),
                    info.product_id(),
                    info.usage_page(),
                    info.usage(),
                )
                .is_some(),
            name: info.product_string().unwrap_or("Mouse").to_owned(),
        })
        .collect();
    unserved_mice(&collections)
}

/// A mouse collection of a product with no served collection, leaving out Apple's and
/// those with no vendor at all, as the system's own sensors report.
fn unserved_mice(collections: &[Collection]) -> BTreeSet<String> {
    let served: HashSet<(u16, u16)> = collections
        .iter()
        .filter(|collection| collection.served)
        .map(|collection| (collection.vendor, collection.product))
        .collect();
    collections
        .iter()
        .filter(|collection| {
            (collection.usage_page, collection.usage) == (GENERIC_DESKTOP, MOUSE)
                && collection.vendor != APPLE
                && collection.vendor != 0
                && !served.contains(&(collection.vendor, collection.product))
        })
        .map(|collection| collection.name.clone())
        .collect()
}

/// Serves a Logitech receiver, or a Logitech mouse on its own connection, until it goes
/// away: its mice connect and drop as their links do, and their settings and bindings are
/// answered on this thread, which owns the handle.
struct LogitechReader {
    events: Sender<DeviceEvent>,
    settings: SettingsHandle,
    place: Place,
    /// The open paths whose mouse leaves its buttons to the system.
    to_system: Arc<Mutex<HashSet<CString>>>,
    listening: Arc<AtomicBool>,
    connection: logitech::detect::Connection,
    backups: logitech::mice::Backups,
}

impl LogitechReader {
    fn serve<T: logitech::Transport>(self, device: T) {
        let (requests, inbox) = mpsc::channel();
        let mut mice =
            logitech::mice::Mice::new(logitech::client::Client::new(device), self.connection)
                .backing_up_to(self.backups.clone());
        match self.read(&mut mice, &requests, &inbox) {
            Ok(()) => self.listening.store(false, Ordering::Relaxed),
            Err(error) => tracing::info!(%error, "the Logitech receiver went away"),
        }
        for id in mice.linked() {
            self.said(DeviceEvent::Disconnected(id), &mice, &requests);
        }
        lock(&self.to_system).remove(&self.place.path);
    }

    /// Reads until the handle fails, or `Ok` once nobody listens any more.
    fn read<T: logitech::Transport>(
        &self,
        mice: &mut logitech::mice::Mice<T>,
        requests: &Sender<logitech::mice::Request>,
        inbox: &Receiver<logitech::mice::Request>,
    ) -> Result<(), logitech::frame::Error> {
        for event in mice.start()? {
            if !self.said(event, mice, requests) {
                return Ok(());
            }
        }
        loop {
            while let Ok(request) = inbox.try_recv() {
                for event in mice.handle(request)? {
                    if !self.said(event, mice, requests) {
                        return Ok(());
                    }
                }
            }
            for event in mice.next(LOGITECH_READ_MS)? {
                if !self.said(event, mice, requests) {
                    return Ok(());
                }
            }
        }
    }

    /// Passes an event on, routing a mouse's settings and bindings here while it is
    /// connected; false once nobody listens any more.
    fn said<T: logitech::Transport>(
        &self,
        event: DeviceEvent,
        mice: &logitech::mice::Mice<T>,
        requests: &Sender<logitech::mice::Request>,
    ) -> bool {
        match &event {
            DeviceEvent::Connected(info) => {
                // Only on a cable is the handle's product the mouse's own, so its presses through
                // the system can be kept; a receiver's covers mice whose presses must stay out.
                if !info.through_system.is_empty() && !self.connection.is_receiver() {
                    lock(&self.to_system).insert(self.place.path.clone());
                }
                if let Some(index) = mice.index(&info.id) {
                    lock(&self.settings.routes).insert(info.id.clone(), (requests.clone(), index));
                    let _ = self.settings.inputs.send(SettingsInput::Attach(
                        info.id.clone(),
                        Box::new(LogitechSettings {
                            index,
                            requests: requests.clone(),
                        }),
                    ));
                }
            }
            DeviceEvent::Disconnected(id) => {
                lock(&self.to_system).remove(&self.place.path);
                lock(&self.settings.routes).remove(id);
                let _ = self.settings.inputs.send(SettingsInput::Detach(id.clone()));
            }
            _ => {}
        }
        let sent = self.events.send(event).is_ok();
        listening_or_stop(&self.listening, sent.then_some(()).ok_or(()));
        sent
    }
}

/// A Logitech mouse's settings, asked of the thread that owns its receiver's handle.
struct LogitechSettings {
    index: u8,
    requests: Sender<logitech::mice::Request>,
}

impl LogitechSettings {
    fn ask(
        &self,
        request: impl FnOnce(Sender<Result<Settings, DeviceError>>) -> logitech::mice::Request,
    ) -> Result<Settings, DeviceError> {
        let (reply, answer) = mpsc::channel();
        self.requests
            .send(request(reply))
            .map_err(|_| DeviceError::NotConnected)?;
        answer
            .recv_timeout(LOGITECH_ANSWER)
            .map_err(|_| DeviceError::ReceiverSilent)?
    }
}

impl SettingsChannel for LogitechSettings {
    fn read(&mut self) -> Result<Settings, DeviceError> {
        self.ask(|reply| logitech::mice::Request::Read(self.index, reply))
    }

    fn apply(&mut self, change: Change) -> Result<Settings, DeviceError> {
        self.ask(|reply| logitech::mice::Request::Apply(self.index, change, reply))
    }
}

fn listening_or_stop<T, E>(listening: &AtomicBool, sent: Result<T, E>) {
    if sent.is_err() {
        listening.store(false, Ordering::Relaxed);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What the settings thread needs from a connection to the mouse, so tests can put a
/// simulated mouse in its place.
trait Transport {
    fn write(&self, data: &[u8]) -> Result<usize, LinkError>;
    /// Waits up to `timeout_ms` for an input report; zero bytes when none came.
    fn read_timeout(&self, buffer: &mut [u8], timeout_ms: i32) -> Result<usize, LinkError>;
}

impl Transport for HidDevice {
    fn write(&self, data: &[u8]) -> Result<usize, LinkError> {
        HidDevice::write(self, data).map_err(LinkError::from)
    }

    fn read_timeout(&self, buffer: &mut [u8], timeout_ms: i32) -> Result<usize, LinkError> {
        HidDevice::read_timeout(self, buffer, timeout_ms).map_err(LinkError::from)
    }
}

/// How long to wait for answers and between tries; tests shorten both.
#[derive(Clone, Copy, Debug)]
struct Timing {
    reply: Duration,
    pause: Duration,
}

impl Timing {
    const DEVICE: Self = Self {
        reply: REPLY_TIMEOUT,
        pause: RETRY_PAUSE,
    };
}

struct Channel {
    device: Box<dyn Transport + Send>,
    model: &'static asus::Model,
    link: asus::Link,
    /// Switches the mouse read back without keeping, so it is not written to again on
    /// every read.
    tried: Vec<(&'static str, u16)>,
    /// The controls Musubi binds, once it said; until then nothing is switched on
    /// Bluetooth, where switching is saved in the mouse.
    bound: Option<u16>,
    /// Each control's action in the mouse, as last read.
    codes: Vec<(&'static str, u16)>,
    /// The power settings besides the sleep timer, as last read; written back with it.
    power: asus::settings::PowerRest,
    timing: Timing,
}

fn run_settings(inputs: &Receiver<SettingsInput>, events: &Sender<DeviceEvent>, refresh: Duration) {
    let mut channels: HashMap<String, Box<dyn SettingsChannel>> = HashMap::new();
    // How each mouse was last described from its settings, so it is described again only
    // when that changes.
    let mut described: HashMap<String, DeviceInfo> = HashMap::new();
    // The devices whose last read failed, so their next sign of life reads again.
    let mut stale: HashSet<String> = HashSet::new();
    // A time of its own, not a wait between inputs: a mouse in use sends them all the while.
    let mut due = Instant::now() + refresh;
    loop {
        let input = match inputs.recv_timeout(due.saturating_duration_since(Instant::now())) {
            Ok(input) => input,
            Err(RecvTimeoutError::Timeout) => {
                // Reads nobody asked for fail quietly: a mouse sleeps after a few idle minutes.
                for (id, channel) in &mut channels {
                    let outcome = channel.read();
                    let outcome = followed(id, channel.as_mut(), outcome, &mut described, events);
                    if !settle(id, outcome, true, &mut stale, events) {
                        return;
                    }
                }
                due = Instant::now() + refresh;
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let (id, outcome, quiet) = match input {
            SettingsInput::Attach(id, channel) => {
                described.remove(&id);
                let outcome = channels
                    .entry(id.clone())
                    .insert_entry(channel)
                    .get_mut()
                    .read();
                (id, outcome, false)
            }
            SettingsInput::Detach(id) => {
                channels.remove(&id);
                stale.remove(&id);
                described.remove(&id);
                continue;
            }
            SettingsInput::Bind(id, bound) => {
                let Some(channel) = channels.get_mut(&id) else {
                    continue;
                };
                if !channel.bind(bound) {
                    continue;
                }
                let outcome = channel.read();
                (id, outcome, true)
            }
            SettingsInput::Release(done) => {
                for channel in channels.values_mut() {
                    channel.release();
                }
                let _ = done.send(());
                continue;
            }
            SettingsInput::Awake(id) => match channels.get_mut(&id) {
                Some(channel) if stale.contains(&id) => {
                    let outcome = channel.read();
                    (id, outcome, true)
                }
                _ => continue,
            },
            SettingsInput::Read(id) => match channels.get_mut(&id) {
                Some(channel) => {
                    let outcome = channel.read();
                    (id, outcome, false)
                }
                None => continue,
            },
            SettingsInput::Apply(id, change) => {
                let outcome = match channels.get_mut(&id) {
                    Some(channel) => channel.apply(change),
                    None => Err(DeviceError::NotConnected),
                };
                (id, outcome, false)
            }
        };
        let outcome = match channels.get_mut(&id) {
            Some(channel) => followed(&id, channel.as_mut(), outcome, &mut described, events),
            None => outcome,
        };
        if !settle(&id, outcome, quiet, &mut stale, events) {
            return;
        }
    }
}

/// A read or change, followed by what the connection needs: the changes that suit it, then
/// the mouse described again when what it reports there changed.
fn followed(
    id: &str,
    channel: &mut dyn SettingsChannel,
    outcome: Result<Settings, DeviceError>,
    described: &mut HashMap<String, DeviceInfo>,
    events: &Sender<DeviceEvent>,
) -> Result<Settings, DeviceError> {
    let Ok(settings) = outcome else {
        return outcome;
    };
    let settings = match channel.adapt(&settings) {
        Some(Ok(adapted)) => adapted,
        Some(Err(error)) => {
            tracing::warn!(%error, "could not set what controls Musubi acts on send");
            settings
        }
        None => settings,
    };
    if let Some(info) = channel.describe(&settings)
        && described.get(id) != Some(&info)
    {
        described.insert(id.to_owned(), info.clone());
        let _ = events.send(DeviceEvent::Connected(info));
    }
    Ok(settings)
}

/// Reports a read or a change; false once nobody listens any more.
fn settle(
    id: &str,
    outcome: Result<Settings, DeviceError>,
    quiet: bool,
    stale: &mut HashSet<String>,
    events: &Sender<DeviceEvent>,
) -> bool {
    if outcome.is_err() {
        stale.insert(id.to_owned());
    } else {
        stale.remove(id);
    }
    let event = match outcome {
        Ok(settings) => DeviceEvent::Settings(id.to_owned(), settings),
        Err(error) if quiet => {
            tracing::debug!(%error, "mouse settings, read in the background");
            return true;
        }
        Err(error) => {
            tracing::warn!(%error, "mouse settings");
            DeviceEvent::SettingsFailed(id.to_owned(), error)
        }
    };
    events.send(event).is_ok()
}

impl SettingsChannel for Channel {
    fn read(&mut self) -> Result<Settings, DeviceError> {
        Channel::read(self)
    }

    fn apply(&mut self, change: Change) -> Result<Settings, DeviceError> {
        Channel::apply(self, change)
    }

    fn adapt(&mut self, settings: &Settings) -> Option<Result<Settings, DeviceError>> {
        let bound = match (self.link, self.bound) {
            (asus::Link::Bluetooth, None) => return None,
            (_, bound) => bound.unwrap_or(0),
        };
        let switches = self.model.switches(self.link, &settings.bindings, bound);
        if switches.is_empty() {
            self.tried.clear();
            return None;
        }
        if switches == self.tried {
            return None;
        }
        tracing::info!(?switches, link = ?self.link, "setting what controls Musubi acts on send");
        let outcome = self.switch(&switches);
        // Read back without the change, it would be refused again; a lost answer may pass.
        self.tried = if matches!(outcome, Err(DeviceError::NotKept)) {
            switches
        } else {
            Vec::new()
        };
        Some(outcome)
    }

    fn bind(&mut self, bound: u16) -> bool {
        self.bound = Some(bound);
        self.link == asus::Link::Bluetooth
            && !self
                .model
                .switches(self.link, &self.codes, bound)
                .is_empty()
    }

    fn release(&mut self) {
        if self.link != asus::Link::Bluetooth {
            return;
        }
        let switches = self.model.switches(self.link, &self.codes, 0);
        if switches.is_empty() {
            return;
        }
        let sent = switches.iter().try_for_each(|&(control, action)| {
            let change = Change::Binding { control, action };
            asus::settings::encode(&self.model.settings, &change, self.power)?
                .into_iter()
                .try_for_each(|exchange| self.exchange(exchange).map(drop))
        });
        if let Err(error) = sent.and_then(|()| self.exchange(asus::settings::save()).map(drop)) {
            tracing::warn!(%error, "could not turn the spare keys off as Musubi quits");
        }
    }

    fn describe(&self, settings: &Settings) -> Option<DeviceInfo> {
        (self.link == asus::Link::Bluetooth)
            .then(|| self.model.bluetooth_info(Some(&settings.bindings)))
    }
}

impl Channel {
    fn new(
        device: Box<dyn Transport + Send>,
        model: &'static asus::Model,
        link: asus::Link,
        timing: Timing,
    ) -> Self {
        Self {
            device,
            model,
            link,
            tried: Vec::new(),
            bound: None,
            codes: Vec::new(),
            power: asus::settings::PowerRest::default(),
            timing,
        }
    }

    fn exchange(
        &self,
        exchange: asus::settings::Exchange,
    ) -> Result<asus::settings::Report, DeviceError> {
        let mut outcome = self.exchange_once(exchange);
        for attempt in 1..ATTEMPTS {
            match &outcome {
                Err(error) if error.is_silence() => {
                    tracing::debug!(attempt, "no answer from the mouse; asking again");
                    std::thread::sleep(self.timing.pause);
                    outcome = self.exchange_once(exchange);
                }
                _ => break,
            }
        }
        outcome
    }

    /// Sends one request and waits for the reply that echoes it, skipping the button
    /// and preset reports the mouse sends meanwhile.
    fn exchange_once(
        &self,
        (request, echo): asus::settings::Exchange,
    ) -> Result<asus::settings::Report, DeviceError> {
        // A reply left over from an earlier request, or from another app reading the
        // same mouse, would otherwise pass for the answer to this one.
        let mut stale = [0u8; asus::settings::REPORT_SIZE];
        while matches!(self.device.read_timeout(&mut stale, 0), Ok(length) if length > 0) {}
        // The collection has no report id, so hidapi takes a leading zero for none.
        let mut out = [0u8; asus::settings::REPORT_SIZE + 1];
        out[1..].copy_from_slice(&request);
        let written = self.device.write(&out).map_err(DeviceError::Write)?;
        tracing::debug!(request = ?&request[..8], written, "sent to the mouse");
        let deadline = Instant::now() + self.timing.reply;
        let mut reply = [0u8; asus::settings::REPORT_SIZE];
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(DeviceError::NoAnswer);
            }
            let wait_ms = i32::try_from(left.as_millis().max(1)).unwrap_or(i32::MAX);
            let length = self
                .device
                .read_timeout(&mut reply, wait_ms)
                .map_err(DeviceError::Read)?;
            if length == 0 {
                continue;
            }
            if asus::settings::is_refusal(&reply) {
                return Err(DeviceError::Refused);
            }
            if reply[..echo] == request[..echo] {
                return Ok(reply);
            }
            tracing::debug!(report = ?&reply[..length.min(12)], "skipped a report while waiting");
        }
    }

    fn read(&mut self) -> Result<Settings, DeviceError> {
        use asus::settings::{
            decode_battery, decode_bindings, decode_profile, decode_settings, read_battery,
            read_bindings, read_profile, read_settings,
        };
        let model = &self.model.settings;
        let (dpi_presets, polling_hz, debounce_ms) =
            decode_settings(model, &self.exchange(read_settings())?)?;
        let (profile, active_preset) = decode_profile(model, &self.exchange(read_profile())?)?;
        let (battery, sleep) = if model.sleep {
            let (battery, sleep, power) = decode_battery(&self.exchange(read_battery())?)?;
            self.power = power;
            (Some(battery), sleep)
        } else {
            (None, None)
        };
        let mut groups = Vec::new();
        for group in self.model.binding_groups() {
            let codes = decode_bindings(&self.exchange(read_bindings(group))?, group)?;
            groups.push((group, codes));
        }
        let bindings: Vec<_> = model
            .codes
            .iter()
            .filter_map(|(name, _)| {
                let index = self.model.bit_index(name)?;
                let (_, codes) = groups.iter().find(|(group, _)| *group == index / 8)?;
                Some((*name, codes[usize::from(index % 8)]))
            })
            .collect();
        self.codes.clone_from(&bindings);
        Ok(Settings {
            dpi_presets,
            active_preset,
            polling_hz,
            debounce_ms,
            profile,
            battery,
            sleep,
            bindings,
            wheel: None,
        })
    }

    /// Several controls' actions in the mouse at once, saved once.
    fn switch(&mut self, switches: &[(&'static str, u16)]) -> Result<Settings, DeviceError> {
        let mut sent = false;
        let outcome = (|| {
            for &(control, action) in switches {
                let change = Change::Binding { control, action };
                for exchange in asus::settings::encode(&self.model.settings, &change, self.power)? {
                    self.exchange(exchange)?;
                    sent = true;
                }
            }
            self.exchange(asus::settings::save())?;
            self.read()
        })();
        match outcome {
            Ok(settings)
                if switches
                    .iter()
                    .all(|switch| settings.bindings.contains(switch)) =>
            {
                Ok(settings)
            }
            Ok(_) => Err(DeviceError::NotKept),
            Err(error) if sent => Err(DeviceError::Unconfirmed(Box::new(error))),
            Err(error) => Err(error),
        }
    }

    fn apply(&mut self, change: Change) -> Result<Settings, DeviceError> {
        tracing::info!(?change, "changing the mouse's settings");
        if matches!(change, Change::Sleep(_)) {
            // The sleep write carries the other power settings, so they are read fresh.
            let reply = self.exchange(asus::settings::read_battery())?;
            let (_, _, power) = asus::settings::decode_battery(&reply)?;
            self.power = power;
        }
        let exchanges = asus::settings::encode(&self.model.settings, &change, self.power)?;
        let mut sent = false;
        let outcome = (|| {
            for exchange in exchanges {
                self.exchange(exchange)?;
                sent = true;
            }
            self.exchange(asus::settings::save())?;
            self.read()
        })();
        match outcome {
            Ok(settings) if asus::settings::confirms(&change, &settings, &self.model.settings) => {
                Ok(settings)
            }
            Ok(_) => Err(DeviceError::NotKept),
            Err(error) if sent => Err(DeviceError::Unconfirmed(Box::new(error))),
            Err(error) => Err(error),
        }
    }
}

/// Whether the system has the device connected now, not only paired.
fn connected(info: &hidapi::DeviceInfo) -> bool {
    #[cfg(windows)]
    return windows::connected(info.path());
    #[cfg(not(windows))]
    {
        let _ = info;
        true
    }
}
