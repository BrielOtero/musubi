//! The agent reads the mice, runs the engine and carries out the actions, on a thread of
//! its own. The desktop app runs it in-process; the `musubi-agent` binary runs it alone.

pub mod terminate;

use std::{
    collections::HashMap,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread,
    time::{Duration, Instant},
};

use musubi_core::{App, Binding, Config, Engine, Point, Scrolling, Step};
use musubi_devices::{ANY_MOUSE, Change, DeviceEvent, DeviceInfo, Settings, SettingsHandle};

/// How often the pointer is read while a gesture control is held.
const POINTER_SAMPLE: Duration = Duration::from_millis(10);
/// With nothing to follow, the loop only wakes for the mouse or a command.
const IDLE: Duration = Duration::from_secs(3600);
/// How often the front app is looked at while some app has a profile, beside the system's
/// own notice of each switch: a notice can be missed, and the standalone agent runs no
/// event loop to receive them. A press also looks first.
const APP_WATCH: Duration = Duration::from_secs(2);
/// How often Musubi looks whether it may press keys, until it may.
const ACCESS_WATCH: Duration = Duration::from_secs(2);

#[derive(Clone, Debug)]
/// What happens, each by the device's `DeviceInfo::id`: several mice are read at once, and
/// any mouse's buttons read through the system come as `musubi_devices::ANY_MOUSE`.
pub enum Event {
    Connected(DeviceInfo),
    Disconnected(String),
    /// The controls held now on a device, one bit each, sent on every change.
    Buttons(String, u16),
    /// An action the engine produced; `carried_out` is false in a dry run.
    Step {
        step: Step,
        carried_out: bool,
    },
    /// A mouse's own settings, read after connecting, after each change, and now and
    /// then for the battery.
    Settings(String, Settings),
    SettingsFailed(String, String),
    /// The app whose profile the buttons follow now, by executable; `None` for every app.
    ProfileInUse(Option<String>),
}

pub enum Command {
    SetConfig(Config),
    /// Change a setting a mouse keeps itself; the result arrives as `Event::Settings`.
    ChangeDevice(String, Change),
    ReadDevice(String),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    /// Report the actions instead of carrying them out, to run beside another app that
    /// already acts on the same mouse.
    pub dry_run: bool,
    /// The mice are simulated: a dry run still binds their controls, in them and not in the
    /// system, so the window shows what binding does to each.
    pub simulated: bool,
}

#[derive(Clone)]
pub struct Handle {
    inputs: Sender<Input>,
    settings: SettingsHandle,
}

/// What quitting may wait for the mice to take their controls back: a few writes each.
const RELEASE_WAIT: Duration = Duration::from_millis(500);
/// What quitting may wait for the agent to let go of the keys it holds down.
const KEYS_WAIT: Duration = Duration::from_millis(100);

impl Handle {
    pub fn send(&self, command: Command) {
        if self.inputs.send(Input::Command(command)).is_err() {
            tracing::warn!("the agent has stopped; the command was dropped");
        }
    }

    /// Lets go of every key held down for a control, and hands every control Musubi took
    /// from a mouse back to it, as Musubi quits: a Logitech mouse would otherwise keep them
    /// diverted, and dead, until switched off.
    pub fn release(&self) {
        let (done, released) = mpsc::channel();
        if self.inputs.send(Input::Release(done)).is_ok() {
            let _ = released.recv_timeout(KEYS_WAIT);
        }
        self.settings.release(RELEASE_WAIT);
    }
}

enum Input {
    Device(DeviceEvent),
    /// Any mouse's bound controls held now, from the system's events.
    Any(u16),
    /// Another app came forward, as the system reports it.
    Front(Option<App>),
    Command(Command),
    /// Musubi quits: let go of every held key, then say so.
    Release(mpsc::Sender<()>),
}

pub fn spawn(
    config: Config,
    options: Options,
    on_event: impl Fn(Event) + Send + 'static,
) -> Handle {
    let (sender, inputs) = mpsc::channel();
    let (device_sender, device_events) = mpsc::channel();
    let (_, settings) = musubi_devices::listen(device_sender);
    let any = std::sync::Mutex::new(sender.clone());
    musubi_platform::watch_buttons(move |held| {
        if let Ok(sender) = any.lock() {
            let _ = sender.send(Input::Any(held));
        }
    });
    let front = std::sync::Mutex::new(sender.clone());
    musubi_platform::watch_front_app(move |app| {
        if let Ok(sender) = front.lock() {
            let _ = sender.send(Input::Front(not_musubi(app)));
        }
    });
    let forward = sender.clone();
    thread::Builder::new()
        .name("musubi-device-events".into())
        .spawn(move || {
            for event in device_events {
                if forward.send(Input::Device(event)).is_err() {
                    break;
                }
            }
        })
        .expect("the device events thread starts");
    thread::Builder::new()
        .name("musubi-agent".into())
        .spawn({
            let settings = settings.clone();
            move || {
                let host = System {
                    settings,
                    taken: std::sync::Mutex::default(),
                };
                run(config, options, &inputs, &host, &on_event);
            }
        })
        .expect("the agent thread starts");
    Handle {
        inputs: sender,
        settings,
    }
}

/// The agent with every supported mouse simulated, for the window's tests: what it does
/// reaches those mice and never the system, and no real mouse is read.
#[cfg(debug_assertions)]
pub fn spawn_simulated(config: Config, on_event: impl Fn(Event) + Send + 'static) -> Handle {
    let (sender, inputs) = mpsc::channel();
    let (device_sender, device_events) = mpsc::channel();
    let settings = musubi_devices::listen_to_simulated(device_sender);
    let forward = sender.clone();
    thread::spawn(move || {
        for event in device_events {
            if forward.send(Input::Device(event)).is_err() {
                break;
            }
        }
    });
    let host = OnlyMice(settings.clone());
    let options = Options {
        dry_run: true,
        simulated: true,
    };
    thread::spawn(move || run(config, options, &inputs, &host, &on_event));
    Handle {
        inputs: sender,
        settings,
    }
}

/// The mice, and nothing of the system they are plugged into.
#[cfg(debug_assertions)]
struct OnlyMice(SettingsHandle);

#[cfg(debug_assertions)]
impl Host for OnlyMice {
    fn execute(&self, _step: Step) {}

    fn pointer(&self) -> Option<Point> {
        None
    }

    fn set_scrolling(&self, _scrolling: Scrolling) {}

    fn front_app(&self) -> Option<App> {
        None
    }

    fn bind(&self, device: &str, bound: Option<u16>) {
        self.0.bind(device, bound);
    }

    fn bind_system(&self, _device: &str, _bound: Option<u16>) {}

    fn read_settings(&self, device: &str) {
        self.0.read(device);
    }

    fn change_settings(&self, device: &str, change: Change) {
        self.0.apply(device, change);
    }

    fn leave_to_own_protocol(&self, _products: &std::collections::BTreeSet<(u16, u16)>) {}
}

/// A device's bindings while `app` is in front, and for each control left unbound that its
/// protocol takes from the system all the same, the control's own job.
fn bindings(
    config: &Config,
    info: &DeviceInfo,
    app: Option<&str>,
) -> std::collections::BTreeMap<u16, Binding> {
    let mut bindings = config.bindings_in(&info.id, app);
    for control in &info.controls {
        if let Some(action) = control.native {
            bindings.entry(control.bit).or_insert(Binding::Hold(action));
        }
    }
    bindings
}

/// What the agent does outside itself, so tests can record it instead of pressing keys.
trait Host {
    fn execute(&self, step: Step);
    fn pointer(&self) -> Option<Point>;
    fn set_scrolling(&self, scrolling: Scrolling);
    /// The app in front; `None` when unknown or Musubi's own, so the profile in use stays
    /// while its settings are being changed.
    fn front_app(&self) -> Option<App>;
    /// A device's controls to take from the system and act on; the rest go on to the
    /// apps. Any mouse's are caught from the system's own events, a Logitech mouse's are
    /// diverted in the mouse, an ASUS one's send spare keys on Bluetooth, and on its receiver
    /// or cable it takes none.
    fn bind(&self, device: &str, bound: Option<u16>);
    /// The controls of a mouse read through the system (`musubi_core::any_mouse`) to take
    /// from it; the system reads every such mouse as one, so the host takes them all.
    fn bind_system(&self, device: &str, bound: Option<u16>);
    fn read_settings(&self, device: &str);
    fn change_settings(&self, device: &str, change: Change);
    /// Whether the system lets Musubi press keys and buttons.
    fn allowed(&self) -> bool {
        true
    }
    /// Whether views and desktops can follow the movement, as on a trackpad.
    fn glides(&self) -> bool {
        false
    }
    /// The products whose buttons are read through their own protocol, so the system's
    /// reports of the same presses are left alone.
    fn leave_to_own_protocol(&self, products: &std::collections::BTreeSet<(u16, u16)>);
}

/// The running system and the connected mouse.
struct System {
    settings: SettingsHandle,
    /// What each mouse read through the system takes, any mouse's included.
    taken: std::sync::Mutex<HashMap<String, u16>>,
}

impl Host for System {
    fn execute(&self, step: Step) {
        tracing::debug!(?step, "acting");
        musubi_platform::execute(step);
    }

    fn pointer(&self) -> Option<Point> {
        musubi_platform::pointer()
    }

    fn set_scrolling(&self, scrolling: Scrolling) {
        musubi_platform::set_scrolling(scrolling);
    }

    fn front_app(&self) -> Option<App> {
        not_musubi(musubi_platform::front_app())
    }

    fn bind(&self, device: &str, bound: Option<u16>) {
        if device == ANY_MOUSE {
            self.bind_system(device, bound);
        } else {
            self.settings.bind(device, bound);
        }
    }

    fn bind_system(&self, device: &str, bound: Option<u16>) {
        let mut taken = self
            .taken
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match bound {
            Some(bound) => taken.insert(device.to_owned(), bound),
            None => taken.remove(device),
        };
        musubi_platform::bind_buttons(taken.values().fold(0, |all, bound| all | bound));
    }

    fn read_settings(&self, device: &str) {
        self.settings.read(device);
    }

    fn change_settings(&self, device: &str, change: Change) {
        self.settings.apply(device, change);
    }

    fn leave_to_own_protocol(&self, products: &std::collections::BTreeSet<(u16, u16)>) {
        musubi_platform::leave_to_own_protocol(products.clone());
    }

    fn allowed(&self) -> bool {
        musubi_platform::allowed()
    }

    fn glides(&self) -> bool {
        musubi_platform::glides()
    }
}

fn not_musubi(app: Option<App>) -> Option<App> {
    let own = std::env::current_exe().ok()?;
    app.filter(|app| std::path::Path::new(&app.path) != own)
}

/// A mouse's controls as the system names them, through its map of the two.
fn to_system(map: &[(u16, u16)], mask: u16) -> u16 {
    map.iter()
        .filter(|(_, own)| mask & own != 0)
        .fold(0, |all, (system, _)| all | system)
}

/// The system's controls as a mouse names them.
fn from_system(map: &[(u16, u16)], mask: u16) -> u16 {
    map.iter()
        .filter(|(system, _)| mask & system != 0)
        .fold(0, |all, (_, own)| all | own)
}

struct State {
    config: Config,
    options: Options,
    /// One engine for each mouse being read, any mouse's included while some mouse is read
    /// through the system, each with that device's bindings.
    engines: HashMap<String, Engine>,
    devices: HashMap<String, DeviceInfo>,
    /// The profiled app in front.
    front: Option<String>,
    /// The app whose bindings each engine has; an engine with a control held keeps them
    /// until let go.
    applied: HashMap<String, Option<String>>,
    /// Each device's controls held at its last report.
    held: HashMap<String, u16>,
    /// The app last seen in front, by its path, profiled or not.
    last_app: Option<String>,
    /// What ends the gestures left on (`Latch`) in the app that went to the back.
    ended: Vec<Step>,
    watched: Instant,
    /// Musubi may press keys and buttons. Until it may, no control is taken: a Logitech
    /// mouse's back button, pressed in its place by Musubi, would do nothing.
    allowed: bool,
    /// Views and desktops can follow the movement here; else every gesture's views open at
    /// their step.
    glides: bool,
}

impl State {
    fn bindings(&self, device: &str) -> std::collections::BTreeMap<u16, Binding> {
        let app = self.front.as_deref();
        let mut bindings = match self.devices.get(device) {
            Some(info) => bindings(&self.config, info, app),
            None => self.config.bindings_in(device, app),
        };
        if !self.glides {
            for binding in bindings.values_mut() {
                if let Binding::Gesture(gesture) = binding {
                    gesture.follow = false;
                }
            }
        }
        bindings
    }

    fn scrolling(&self, host: &dyn Host) {
        if self.allowed && !self.options.dry_run {
            host.set_scrolling(self.config.scrolling.clone());
        }
    }

    fn bind(&self, device: &str, host: &dyn Host) {
        let Options { dry_run, simulated } = self.options;
        if !self.allowed || dry_run && (!simulated || device == ANY_MOUSE) {
            return;
        }
        let bound = self.bound(device);
        if let Some(map) = self.through_system(device)
            && !dry_run
        {
            host.bind_system(device, Some(to_system(map, self.taken(device))));
        }
        // Also for a mouse read through the system: its settings switch the controls it
        // turned off to keys the system reports, for as long as they are bound.
        host.bind(device, Some(bound));
    }

    /// The controls `device` binds for the app in front, and those kept in its memory; one
    /// that needs its memory changed only once the person allowed it.
    fn bound(&self, device: &str) -> u16 {
        let (needs, allowed) = self.devices.get(device).map_or((0, false), |info| {
            (info.memory.needs, self.config.mouse_memory.contains(device))
        });
        let here = self
            .config
            .bindings_in(device, self.front.as_deref())
            .keys()
            .fold(0, |bound, bit| bound | bit);
        if allowed {
            // Bound in any profile, so switching apps never writes the mouse.
            here | self.config.bound_anywhere(device, needs)
        } else {
            here & !needs
        }
    }

    /// The controls whose presses through the system are Musubi's: the bound ones, and those
    /// whose memory sends a key in place of their own job, which apps must not get.
    fn taken(&self, device: &str) -> u16 {
        self.bound(device)
            | self
                .devices
                .get(device)
                .map_or(0, |info| info.memory.written)
    }

    /// Asks the mouse to do the own job of each control just pressed whose memory sends a
    /// key in its place, while the app in front leaves it unbound.
    fn own_jobs(&mut self, device: &str, mask: u16, host: &dyn Host) {
        let before = self.held.insert(device.to_owned(), mask).unwrap_or(0);
        let Some(info) = self.devices.get(device) else {
            return;
        };
        let bound = self
            .config
            .bindings_in(device, self.front.as_deref())
            .keys()
            .fold(0, |bound, bit| bound | bit);
        let own = mask & !before & info.memory.written & !bound;
        if self.options.dry_run {
            return;
        }
        for bit in (0..16)
            .map(|shift| 1u16 << shift)
            .filter(|bit| own & bit != 0)
        {
            host.change_settings(device, Change::OwnJob(bit));
        }
    }

    /// For a mouse read through the system, its controls as the system names them.
    fn through_system(&self, device: &str) -> Option<&[(u16, u16)]> {
        self.devices
            .get(device)
            .map(|info| info.through_system.as_slice())
            .filter(|map| !map.is_empty())
    }

    fn bind_all(&self, host: &dyn Host) {
        for device in self.engines.keys() {
            self.bind(device, host);
        }
    }

    /// Gives every engine the bindings for the app in front, cutting held controls short.
    fn rebind_engines(&mut self) -> Vec<Step> {
        let devices: Vec<String> = self.engines.keys().cloned().collect();
        let mut steps = Vec::new();
        for device in devices {
            let bindings = self.bindings(&device);
            if let Some(engine) = self.engines.get_mut(&device) {
                steps.extend(engine.set_bindings(bindings));
            }
            self.applied.insert(device, self.front.clone());
        }
        steps
    }

    /// Looks at the front app, and when another profile applies, takes the buttons it
    /// binds and gives it to every engine with nothing held.
    fn follow_front(&mut self, host: &dyn Host, on_event: &dyn Fn(Event)) {
        let front = host.front_app();
        self.follow(front, host, on_event);
    }

    /// Follows `front`, the app in front, or keeps the profile when it is unknown.
    fn follow(&mut self, front: Option<App>, host: &dyn Host, on_event: &dyn Fn(Event)) {
        self.watched = Instant::now();
        if let Some(app) = &front
            && self.last_app.as_ref() != Some(&app.path)
        {
            self.last_app = Some(app.path.clone());
            self.unlatch(on_event);
        }
        let front = if self.config.apps.is_empty() {
            None
        } else {
            match front {
                Some(app) => self
                    .config
                    .profile_for(&app)
                    .map(|profile| profile.path.clone()),
                None => self.front.clone(),
            }
        };
        if front != self.front {
            tracing::info!(
                app = front.as_deref().unwrap_or("every app"),
                "buttons follow the app in front"
            );
            self.front = front;
            self.bind_all(host);
            on_event(Event::ProfileInUse(self.front.clone()));
        }
        self.catch_up();
    }

    /// Turns off the gestures left on: a game's keys must not stay held in the next app.
    fn unlatch(&mut self, on_event: &dyn Fn(Event)) {
        for (device, engine) in &mut self.engines {
            if engine.latched() != 0 {
                self.ended.extend(engine.unlatch());
                let held = self.held.get(device).copied().unwrap_or(0);
                on_event(Event::Buttons(device.clone(), held));
            }
        }
    }

    fn catch_up(&mut self) {
        let stale: Vec<String> = self
            .engines
            .iter()
            .filter(|(device, engine)| {
                engine.idle() && self.applied.get(*device) != Some(&self.front)
            })
            .map(|(device, _)| device.clone())
            .collect();
        for device in stale {
            let bindings = self.bindings(&device);
            if let Some(engine) = self.engines.get_mut(&device) {
                engine.set_bindings(bindings);
            }
            self.applied.insert(device, self.front.clone());
        }
    }

    fn press(
        &mut self,
        device: String,
        mask: u16,
        host: &dyn Host,
        on_event: &dyn Fn(Event),
    ) -> Vec<Step> {
        let starting = mask != 0 && self.engines.get(&device).is_some_and(Engine::idle);
        if starting && !self.config.apps.is_empty() {
            self.follow_front(host, on_event);
        }
        self.own_jobs(&device, mask, host);
        let steps = match self.engines.get_mut(&device) {
            Some(engine) => engine.buttons(mask, Instant::now(), host.pointer()),
            _ => Vec::new(),
        };
        tracing::debug!(%device, mask = format_args!("{mask:#06x}"), steps = steps.len(), "held");
        // A gesture left on shows as held, so the window says it is on.
        let on = self.engines.get(&device).map_or(0, Engine::latched);
        on_event(Event::Buttons(device, mask | on));
        self.catch_up();
        steps
    }
}

fn run(
    config: Config,
    options: Options,
    inputs: &Receiver<Input>,
    host: &dyn Host,
    on_event: &dyn Fn(Event),
) {
    let mut state = State {
        config,
        options,
        engines: HashMap::new(),
        devices: HashMap::new(),
        front: None,
        applied: HashMap::new(),
        held: HashMap::new(),
        last_app: None,
        ended: Vec::new(),
        watched: Instant::now(),
        allowed: options.dry_run || host.allowed(),
        glides: host.glides(),
    };
    state.scrolling(host);
    state.follow_front(host, on_event);
    loop {
        let tracking = state.engines.values().any(Engine::tracking);
        let timeout = if tracking {
            POINTER_SAMPLE
        } else if state.config.apps.is_empty() {
            IDLE
        } else {
            APP_WATCH.saturating_sub(state.watched.elapsed())
        };
        let timeout = if state.allowed {
            timeout
        } else {
            timeout.min(ACCESS_WATCH)
        };
        let steps = match inputs.recv_timeout(timeout) {
            Ok(Input::Device(DeviceEvent::Connected(info))) => {
                let id = info.id.clone();
                // Back on its own protocol, it no longer takes buttons from the system.
                let was_system = state.through_system(&id).is_some();
                if was_system && info.through_system.is_empty() && !state.options.dry_run {
                    host.bind_system(&id, None);
                }
                state.devices.insert(id.clone(), info.clone());
                let bindings = state.bindings(&id);
                let steps = state
                    .engines
                    .entry(id.clone())
                    .or_default()
                    .set_bindings(bindings);
                state.applied.insert(id.clone(), state.front.clone());
                state.bind(&id, host);
                on_event(Event::Connected(info));
                steps
            }
            Ok(Input::Device(DeviceEvent::Buttons(device, mask))) => {
                state.press(device, mask, host, on_event)
            }
            Ok(Input::Any(mask)) => {
                // The system reads every such mouse as one: each mouse read through it takes
                // the controls it binds, and any mouse the rest.
                let system: Vec<(String, u16)> = state
                    .devices
                    .values()
                    .filter(|info| !info.through_system.is_empty())
                    .map(|info| (info.id.clone(), from_system(&info.through_system, mask)))
                    .collect();
                let taken = system.iter().fold(0, |taken, (device, _)| {
                    taken
                        | state
                            .through_system(device)
                            .map_or(0, |map| to_system(map, state.taken(device)))
                });
                let mut steps = Vec::new();
                for (device, own) in &system {
                    steps.extend(state.press(device.clone(), *own, host, on_event));
                }
                if system.is_empty() || state.engines.contains_key(ANY_MOUSE) {
                    steps.extend(state.press(ANY_MOUSE.to_owned(), mask & !taken, host, on_event));
                }
                steps
            }
            Ok(Input::Front(app)) => {
                state.follow(app, host, on_event);
                Vec::new()
            }
            Ok(Input::Device(DeviceEvent::Disconnected(device))) => {
                let steps = state
                    .engines
                    .remove(&device)
                    .map_or_else(Vec::new, |mut engine| engine.release_all());
                // Its controls would otherwise stay taken, with nothing to act on them.
                if !state.options.dry_run {
                    if state.through_system(&device).is_some() {
                        host.bind_system(&device, None);
                    } else {
                        host.bind(&device, None);
                    }
                }
                state.devices.remove(&device);
                state.applied.remove(&device);
                state.held.remove(&device);
                on_event(Event::Disconnected(device));
                steps
            }
            Ok(Input::Device(DeviceEvent::Settings(device, read))) => {
                on_event(Event::Settings(device, read));
                Vec::new()
            }
            Ok(Input::Device(DeviceEvent::OwnProtocol(products))) => {
                if !state.options.dry_run {
                    host.leave_to_own_protocol(&products);
                }
                Vec::new()
            }
            Ok(Input::Device(DeviceEvent::SettingsFailed(device, error))) => {
                on_event(Event::SettingsFailed(device, error.to_string()));
                Vec::new()
            }
            Ok(Input::Command(Command::ChangeDevice(device, change))) => {
                host.change_settings(&device, change);
                Vec::new()
            }
            Ok(Input::Command(Command::ReadDevice(device))) => {
                host.read_settings(&device);
                Vec::new()
            }
            Ok(Input::Command(Command::SetConfig(new))) => {
                state.config = new;
                if state
                    .front
                    .as_deref()
                    .is_some_and(|path| state.config.app(path).is_none())
                {
                    state.front = None;
                    on_event(Event::ProfileInUse(None));
                }
                state.follow_front(host, on_event);
                state.scrolling(host);
                state.bind_all(host);
                state.rebind_engines()
            }
            Ok(Input::Release(done)) => {
                for step in state.engines.values_mut().flat_map(Engine::release_all) {
                    if !state.options.dry_run {
                        host.execute(step);
                    }
                    on_event(Event::Step {
                        step,
                        carried_out: !state.options.dry_run,
                    });
                }
                let _ = done.send(());
                Vec::new()
            }
            Err(RecvTimeoutError::Timeout) => match host.pointer().filter(|_| tracking) {
                Some(pointer) => {
                    let now = Instant::now();
                    state
                        .engines
                        .values_mut()
                        .filter(|engine| engine.tracking())
                        .flat_map(|engine| engine.moved(pointer, now))
                        .collect()
                }
                None => Vec::new(),
            },
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if !state.allowed && host.allowed() {
            tracing::info!("allowed to press keys; taking the mice's controls");
            state.allowed = true;
            state.scrolling(host);
            state.bind_all(host);
        }
        if !state.config.apps.is_empty() && state.watched.elapsed() >= APP_WATCH {
            state.follow_front(host, on_event);
        }
        for step in std::mem::take(&mut state.ended).into_iter().chain(steps) {
            let carried_out = !state.options.dry_run;
            if carried_out {
                host.execute(step);
            }
            on_event(Event::Step { step, carried_out });
        }
    }
}

#[cfg(test)]
mod tests;
