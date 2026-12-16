//! The mice themselves, read through evdev: their movement, for gestures where Wayland gives
//! no pointer position, and their extra buttons. While a button is bound the mouse is held
//! exclusively, and everything else it sends goes on through a mirror device, so the bound
//! buttons reach Musubi alone.

use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    sync::{
        Mutex, Once, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use evdev::{
    AttributeSet, Device, EventType, InputEvent, KeyCode, RelativeAxisCode, uinput::VirtualDevice,
};
use musubi_core::{Point, any_mouse};

use super::input;
use crate::{controls::Controls, keymaps::linux as codes};

/// How often new mice are looked for; a mouse plugged in later joins within this.
const RESCAN: Duration = Duration::from_secs(2);
/// How long a reader waits for events before looking at what is bound again.
const WAKE_MS: i32 = 200;
/// A mirror is left this long before the mouse is held, so the desktop has taken it up:
/// events sent sooner are lost.
const MIRROR_SETTLE: Duration = Duration::from_millis(300);
/// libinput's normalised resolution: movement is counted as a 1000 DPI mouse would count
/// it, from the mouse's own resolution when udev's hardware database knows it.
const BASE_DPI: f64 = 1000.0;
/// `SYN_REPORT`, which ends each frame of events.
const SYN_REPORT: u16 = 0;

static CONTROLS: Controls = Controls::new();
static CHANGED: OnceLock<Box<dyn Fn(u16) + Send + Sync>> = OnceLock::new();
/// Every mouse's movement added up, as a 1000 DPI mouse would count it.
static POSITION: Mutex<(f64, f64)> = Mutex::new((0.0, 0.0));
static WATCHED: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);
static STARTED: Once = Once::new();
static DENIED: AtomicBool = AtomicBool::new(false);
/// Whether the last scan listed /dev/input and opened every mouse in it: until then the
/// mice's controls are unknown, not none.
static SCANNED: AtomicBool = AtomicBool::new(false);
/// The mirrors made now, by their kernel names (`input12`), so the scan passes over them:
/// a mirror carries its mouse's own name and ids, so the desktop's settings for that mouse
/// still apply to it, and nothing else tells it apart. Held while one is made and named.
static MIRRORS: Mutex<Option<HashSet<String>>> = Mutex::new(None);
/// The products (vendor, product) Musubi reads through their own protocol: their buttons
/// are left to it, and only their movement is counted here.
static OWN_PROTOCOL: Mutex<BTreeSet<(u16, u16)>> = Mutex::new(BTreeSet::new());
/// The HID devices (`0005:0B05:1CD4.0004`) of the mice being read, whose other collections
/// or interfaces (`same_mouse`), such as a keyboard one, may send a mouse's spare keys.
static MOUSE_DEVICES: Mutex<Option<HashSet<String>>> = Mutex::new(None);
/// Each mouse read now, by its node.
static DETECTED: Mutex<BTreeMap<PathBuf, Detected>> = Mutex::new(BTreeMap::new());

struct Detected {
    /// Its controls are left out of `detected` once its maker's protocol reads it.
    product: (u16, u16),
    controls: u16,
}

pub fn start() {
    STARTED.call_once(|| {
        let started = std::thread::Builder::new()
            .name("musubi-mice".into())
            .spawn(|| {
                loop {
                    scan();
                    std::thread::sleep(RESCAN);
                }
            });
        if let Err(error) = started {
            tracing::warn!(%error, "could not start reading the mice");
        }
    });
}

fn is_mouse(device: &Device) -> bool {
    if device.name() == Some(input::NAME) {
        return false;
    }
    let clicks = device
        .supported_keys()
        .is_some_and(|keys| keys.contains(KeyCode(codes::BUTTON_LEFT)));
    let moves = device.supported_relative_axes().is_some_and(|axes| {
        axes.contains(RelativeAxisCode(codes::REL_X))
            && axes.contains(RelativeAxisCode(codes::REL_Y))
    });
    clicks && moves
}

/// The kernel's name for the input device an event node belongs to, such as `input12`.
fn input_name(node: &str) -> Option<String> {
    let device = std::fs::canonicalize(format!("/sys/class/input/{node}/device")).ok()?;
    Some(device.file_name()?.to_string_lossy().into_owned())
}

/// The HID device an event node belongs to, such as `0005:0B05:1CD4.0004`.
fn hid_device(node: &str) -> Option<String> {
    let device = std::fs::canonicalize(format!("/sys/class/input/{node}/device/device")).ok()?;
    Some(device.file_name()?.to_string_lossy().into_owned())
}

/// A spare key's bit by its Linux key code, through its keyboard usage.
fn spare_key(code: u16) -> Option<u16> {
    (0x68..=0x73)
        .find(|usage| codes::key(*usage) == Some(code))
        .and_then(any_mouse::spare_key)
}

/// Whether `hid` is the HID device of a mouse being read, or the keyboard interface of a
/// mouse that sends its spare key there (`SPARE_KEY_INTERFACES`).
fn of_a_mouse(hid: Option<&str>) -> bool {
    hid.is_some_and(|hid| {
        MOUSE_DEVICES
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_some_and(|mice| mice.iter().any(|mouse| same_mouse(mouse, hid)))
    })
}

/// Mice whose keyboard interface is a HID device of its own, by bus, vendor and product: the
/// G102 and G203, whose DPI button sends its spare key there. Kept to these so the keyboard of
/// a receiver that also carries a mouse is never read; the udev rule lists the same ones.
const SPARE_KEY_INTERFACES: [&str; 3] = ["0003:046D:C084", "0003:046D:C092", "0003:046D:C09D"];

/// Whether two HID devices (`0003:046D:C084.0004`) are the same, or two interfaces of one of
/// `SPARE_KEY_INTERFACES`, whatever number the kernel gave each.
fn same_mouse(one: &str, other: &str) -> bool {
    fn product(hid: &str) -> &str {
        hid.rsplit_once('.').map_or(hid, |(product, _)| product)
    }
    one == other
        || (product(one) == product(other)
            && SPARE_KEY_INTERFACES
                .iter()
                .any(|known| product(one).eq_ignore_ascii_case(known)))
}

/// Whether the device has a spare key, which Musubi sets on controls the system would never
/// see.
fn sends_spare_keys(device: &Device) -> bool {
    device
        .supported_keys()
        .is_some_and(|keys| keys.iter().any(|key| spare_key(key.0).is_some()))
}

/// Whether udev took the node for a mouse, from its database; `None` without one.
fn udev_mouse(node: &str) -> Option<bool> {
    let numbers = std::fs::read_to_string(format!("/sys/class/input/{node}/dev")).ok()?;
    let data = std::fs::read_to_string(format!("/run/udev/data/c{}", numbers.trim())).ok()?;
    Some(data.lines().any(|line| line == "E:ID_INPUT_MOUSE=1"))
}

fn scan() {
    let Ok(entries) = std::fs::read_dir("/dev/input") else {
        SCANNED.store(false, Ordering::Relaxed);
        return;
    };
    let mut refused = false;
    for path in entries.flatten().map(|entry| entry.path()) {
        let Some(node) = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| name.starts_with("event"))
        else {
            continue;
        };
        {
            let mut watched = WATCHED.lock().unwrap_or_else(PoisonError::into_inner);
            if watched.get_or_insert_with(HashSet::new).contains(&path) {
                continue;
            }
        }
        // Keyboards and the rest are not opened, but for a mouse's own keyboard collection:
        // the rule opens mice, and that collection only on mice that send spare keys.
        let mouse = udev_mouse(&node);
        let parent = hid_device(&node);
        if mouse == Some(false) && !of_a_mouse(parent.as_deref()) {
            continue;
        }
        let mirrors = MIRRORS.lock().unwrap_or_else(PoisonError::into_inner);
        let mirror = input_name(&node)
            .is_some_and(|name| mirrors.as_ref().is_some_and(|made| made.contains(&name)));
        drop(mirrors);
        if mirror {
            continue;
        }
        let device = match Device::open(&path) {
            Ok(device) => device,
            Err(error) => {
                refused |= mouse == Some(true);
                if mouse == Some(true) && !DENIED.swap(true, Ordering::Relaxed) {
                    tracing::warn!(
                        %error,
                        "cannot read the mice: install packaging/linux/70-musubi.rules"
                    );
                }
                continue;
            }
        };
        let is_a_mouse = is_mouse(&device);
        if !is_a_mouse && !(of_a_mouse(parent.as_deref()) && sends_spare_keys(&device)) {
            continue;
        }
        WATCHED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert_with(HashSet::new)
            .insert(path.clone());
        let own_device = parent.filter(|_| is_a_mouse);
        if let Some(hid) = &own_device {
            MOUSE_DEVICES
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get_or_insert_with(HashSet::new)
                .insert(hid.clone());
        }
        if is_a_mouse {
            let product = (device.input_id().vendor(), device.input_id().product());
            DETECTED
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(
                    path.clone(),
                    Detected {
                        product,
                        controls: controls_of(&device),
                    },
                );
        }
        let name = device.name().unwrap_or_default().to_owned();
        let reading = path.clone();
        let read = std::thread::Builder::new()
            .name(format!("musubi-mouse {name}"))
            .spawn(move || {
                read(&path, device);
                DETECTED
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(&path);
                WATCHED
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .get_or_insert_with(HashSet::new)
                    .remove(&path);
                if let Some(hid) = own_device
                    && let Some(mice) = MOUSE_DEVICES
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .as_mut()
                {
                    mice.remove(&hid);
                }
            });
        if let Err(error) = read {
            tracing::warn!(%error, "could not start reading a mouse");
            DETECTED
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&reading);
        }
    }
    SCANNED.store(!refused, Ordering::Relaxed);
}

/// The mouse again, through which its other events go on while it is held: the same name,
/// ids, buttons, axes and properties, so the desktop treats it as the same mouse.
struct Mirror {
    device: VirtualDevice,
    name: String,
}

/// BTN_LEFT to BTN_TASK (input-event-codes.h): all a mouse's mirror must pass on.
const MOUSE_BUTTONS: std::ops::RangeInclusive<u16> = 0x110..=0x117;

/// How much of the mouse its mirror copies.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Coverage {
    Whole,
    /// Its mouse buttons and axes only, for a kernel that refuses the whole copy, as one
    /// did for a 2.4 GHz receiver mouse and a laptop touchpad (Nobara, kernel 7.2).
    Pointer,
}

impl Mirror {
    fn of(mouse: &Device) -> std::io::Result<Self> {
        let mut mirrors = MIRRORS.lock().unwrap_or_else(PoisonError::into_inner);
        let made = Self::copy(mouse, Coverage::Whole).or_else(|error| {
            tracing::warn!(%error, "the kernel refused a whole copy of this mouse; mirroring its buttons and axes only");
            Self::copy(mouse, Coverage::Pointer)
        })?;
        mirrors
            .get_or_insert_with(HashSet::new)
            .insert(made.name.clone());
        Ok(made)
    }

    // No physical path: the evdev crate's UI_SET_PHYS has the wrong size (a char
    // where the kernel defines a char pointer), so the kernel refuses it as unknown.
    fn copy(mouse: &Device, coverage: Coverage) -> std::io::Result<Self> {
        let keys: AttributeSet<KeyCode> =
            mouse
                .supported_keys()
                .map_or_else(AttributeSet::new, |keys| {
                    keys.iter()
                        .filter(|key| {
                            coverage == Coverage::Whole || MOUSE_BUTTONS.contains(&key.code())
                        })
                        .collect()
                });
        let axes: AttributeSet<RelativeAxisCode> = mouse
            .supported_relative_axes()
            .map_or_else(AttributeSet::new, |axes| axes.iter().collect());
        let mut builder = VirtualDevice::builder()
            .map_err(failed("opening uinput"))?
            .name(mouse.name().unwrap_or("Mouse"))
            .input_id(mouse.input_id())
            .with_keys(&keys)
            .map_err(failed("setting its keys"))?
            .with_relative_axes(&axes)
            .map_err(failed("setting its axes"))?;
        if coverage == Coverage::Whole {
            builder = builder
                .with_properties(mouse.properties())
                .map_err(failed("setting its properties"))?;
        }
        let mut device = builder.build().map_err(failed("creating it"))?;
        let name = device
            .get_syspath()
            .map_err(failed("finding its name"))?
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok(Self { device, name })
    }
}

/// An error that says which step of making a mirror the kernel refused.
fn failed(step: &'static str) -> impl FnOnce(std::io::Error) -> std::io::Error {
    move |error| std::io::Error::new(error.kind(), format!("{step}: {error}"))
}

impl Drop for Mirror {
    fn drop(&mut self) {
        if let Some(made) = MIRRORS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
        {
            made.remove(&self.name);
        }
    }
}

/// The mouse's resolution from udev's `MOUSE_DPI`, such as `400@125 *800@125 1600@125`:
/// the starred setting is the one in use, else the first.
fn parse_dpi(value: &str) -> Option<f64> {
    let settings: Vec<&str> = value.split_whitespace().collect();
    let setting = settings
        .iter()
        .find_map(|setting| setting.strip_prefix('*'))
        .or_else(|| settings.first().copied())?;
    setting
        .split('@')
        .next()?
        .parse()
        .ok()
        .filter(|dpi| *dpi > 0.0)
}

fn dpi(device: &Device) -> Option<f64> {
    // SAFETY: a plain stat of an open descriptor into a zeroed struct.
    let rdev = unsafe {
        let mut stat: libc::stat = std::mem::zeroed();
        if libc::fstat(device.as_raw_fd(), &mut stat) != 0 {
            return None;
        }
        stat.st_rdev
    };
    let (major, minor) = (libc::major(rdev), libc::minor(rdev));
    let data = std::fs::read_to_string(format!("/run/udev/data/c{major}:{minor}")).ok()?;
    data.lines()
        .find_map(|line| line.strip_prefix("E:MOUSE_DPI="))
        .and_then(parse_dpi)
}

fn wait(device: &Device) {
    let mut poll = libc::pollfd {
        fd: device.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one pollfd that lives across the call.
    unsafe { libc::poll(&mut poll, 1, WAKE_MS) };
}

/// No key or button is down on the mouse: only then is it held or let go, so a press and
/// its release always reach the system through the same device.
fn at_rest(device: &Device) -> bool {
    device
        .get_key_state()
        .is_ok_and(|keys| keys.iter().next().is_none())
}

/// Reads one mouse until it goes away.
fn read(path: &Path, mut device: Device) {
    if let Err(error) = device.set_nonblocking(true) {
        tracing::warn!(%error, path = %path.display(), "cannot read this mouse without blocking");
        return;
    }
    let scale = BASE_DPI / dpi(&device).unwrap_or(BASE_DPI);
    let product = (device.input_id().vendor(), device.input_id().product());
    // Made once, the first time the mouse is to be held, and kept: the desktop takes a
    // moment to adopt a new device each time one appears.
    let mut mirror_made: Option<(Mirror, Instant)> = None;
    let mut held = false;
    // Set when holding failed, so it is not tried again until nothing is bound.
    let mut refused = false;
    // The controls down on this mouse whose press was taken.
    let mut down = 0;
    loop {
        wait(&device);
        let own_protocol = OWN_PROTOCOL
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&product);
        let wanted = !own_protocol && (CONTROLS.bound() != 0 || CONTROLS.held() != 0);
        if !wanted {
            refused = false;
        }
        if wanted && !held && !refused && at_rest(&device) {
            if mirror_made.is_none() {
                match Mirror::of(&device) {
                    Ok(made) => mirror_made = Some((made, Instant::now())),
                    Err(error) => {
                        refused = true;
                        tracing::warn!(%error, "cannot mirror this mouse; its bound buttons also do their own job");
                    }
                }
            }
            if mirror_made
                .as_ref()
                .is_some_and(|(_, made)| made.elapsed() >= MIRROR_SETTLE)
            {
                match device.grab() {
                    Ok(()) => held = true,
                    Err(error) => {
                        refused = true;
                        tracing::warn!(%error, "cannot hold this mouse; its bound buttons also do their own job");
                    }
                }
            }
        } else if !wanted && held && at_rest(&device) {
            let _ = device.ungrab();
            held = false;
        }
        let events: Vec<InputEvent> = match device.fetch_events() {
            Ok(events) => events.collect(),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => continue,
            Err(_) => {
                if let (Some(held), Some(changed)) = (CONTROLS.gone(down), CHANGED.get()) {
                    changed(held);
                }
                return;
            }
        };
        for line in events.iter().filter_map(told) {
            crate::recording::note(|| line);
        }
        // Unheld while wanted, it still reaches the system: its bound controls then do
        // their own job and Musubi's.
        let frames = take(&events, wanted || held, scale, &mut down);
        if let Some((mirror, _)) = mirror_made.as_mut().filter(|_| held) {
            for frame in frames.iter().filter(|frame| !frame.is_empty()) {
                if let Err(error) = mirror.device.emit(frame) {
                    tracing::warn!(%error, "the mirror mouse refused events");
                }
            }
        }
    }
}

/// `KEY_F13` to `KEY_F24` in `linux/input-event-codes.h`.
const F13_TO_F24: std::ops::RangeInclusive<u16> = 183..=194;

/// What a report of a missed button says of an event: any button but left and right, and
/// the function keys mice send, never another key.
fn told(event: &InputEvent) -> Option<String> {
    let code = event.code();
    match event.event_type() {
        EventType::KEY if event.value() == 1 => {
            let a_button = code >= codes::BUTTON_MIDDLE;
            let a_function_key = F13_TO_F24.contains(&code);
            (a_button || a_function_key).then(|| format!("the system: Linux code {code:#05x} down"))
        }
        EventType::RELATIVE if code == codes::REL_HWHEEL => {
            Some("the system: wheel tilted".to_owned())
        }
        _ => None,
    }
}

/// The control a button or a tilt is, numbered as `any_mouse` numbers them: the kernel
/// gives a mouse's buttons 4 to 8 as SIDE, EXTRA, FORWARD, BACK and TASK.
fn control(event: &InputEvent) -> Option<(u16, Option<bool>)> {
    match event.event_type() {
        EventType::KEY => {
            let bit = button(event.code()).or_else(|| spare_key(event.code()))?;
            Some((bit, Some(event.value() != 0)))
        }
        EventType::RELATIVE if event.code() == codes::REL_HWHEEL => {
            Some((tilt(event.value())?, None))
        }
        _ => None,
    }
}

/// A mouse button's control: the kernel numbers a mouse's buttons 4 to 8 as SIDE, EXTRA,
/// FORWARD, BACK and TASK.
fn button(code: u16) -> Option<u16> {
    Some(match code {
        codes::BUTTON_MIDDLE => any_mouse::MIDDLE,
        codes::BUTTON_SIDE => any_mouse::BACK,
        codes::BUTTON_EXTRA => any_mouse::FORWARD,
        codes::BUTTON_FORWARD => any_mouse::BUTTON_6,
        codes::BUTTON_BACK => any_mouse::BUTTON_7,
        codes::BUTTON_TASK => any_mouse::BUTTON_8,
        _ => return None,
    })
}

fn controls_from(keys: impl IntoIterator<Item = u16>, tilts: bool) -> u16 {
    let buttons = keys
        .into_iter()
        .filter_map(button)
        .fold(0, |bits, bit| bits | bit);
    if tilts {
        buttons | any_mouse::WHEEL_LEFT | any_mouse::WHEEL_RIGHT
    } else {
        buttons
    }
}

fn controls_of(device: &Device) -> u16 {
    let keys = device
        .supported_keys()
        .map(|keys| keys.iter().map(|key| key.code()).collect::<Vec<_>>())
        .unwrap_or_default();
    let tilts = device
        .supported_relative_axes()
        .is_some_and(|axes| axes.contains(RelativeAxisCode(codes::REL_HWHEEL)));
    controls_from(keys, tilts)
}

/// The controls the mice read now have, but those read through their own protocol.
pub fn detected() -> Option<u16> {
    if !SCANNED.load(Ordering::Relaxed) {
        return None;
    }
    let own = OWN_PROTOCOL
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let mice = DETECTED.lock().unwrap_or_else(PoisonError::into_inner);
    Some(
        mice.values()
            .filter(|mouse| !own.contains(&mouse.product))
            .fold(0, |all, mouse| all | mouse.controls),
    )
}

fn tilt(value: i32) -> Option<u16> {
    match value.signum() {
        -1 => Some(any_mouse::WHEEL_LEFT),
        1 => Some(any_mouse::WHEEL_RIGHT),
        _ => None,
    }
}

/// Adds up movement, reports bound controls when `report`, and returns what goes on to the
/// system, a frame at a time as the mouse framed it. `down` keeps the controls taken and held
/// on this mouse.
fn take(events: &[InputEvent], report: bool, scale: f64, down: &mut u16) -> Vec<Vec<InputEvent>> {
    let bound = CONTROLS.bound();
    let mut frames = vec![Vec::new()];
    for event in events {
        let kind = event.event_type();
        if kind == EventType::RELATIVE {
            let mut position = POSITION.lock().unwrap_or_else(PoisonError::into_inner);
            match event.code() {
                codes::REL_X => position.0 += f64::from(event.value()) * scale,
                codes::REL_Y => position.1 += f64::from(event.value()) * scale,
                _ => {}
            }
        }
        if kind == EventType::SYNCHRONIZATION {
            if event.code() == SYN_REPORT {
                frames.push(Vec::new());
            }
            continue;
        }
        if !report {
            continue;
        }
        // A bound tilt's fine count goes with it; the other side's scrolls on.
        let fine_tilt = kind == EventType::RELATIVE && event.code() == codes::REL_HWHEEL_HI_RES;
        if fine_tilt && tilt(event.value()).is_some_and(|bit| bound & bit != 0) {
            continue;
        }
        // A held spare key repeats; the repeat goes with the press it repeats.
        let repeat = kind == EventType::KEY && event.value() == 2;
        if repeat && control(event).is_some_and(|(bit, _)| CONTROLS.held() & bit != 0) {
            continue;
        }
        let taken = control(event)
            .filter(|_| !repeat)
            .and_then(|(bit, pressed)| {
                let reports = CONTROLS.event(bit, pressed)?;
                match pressed {
                    Some(true) => *down |= bit,
                    Some(false) => *down &= !bit,
                    None => {}
                }
                Some(reports)
            });
        match taken {
            Some(reports) => {
                if let Some(changed) = CHANGED.get() {
                    reports.into_iter().for_each(changed);
                }
            }
            None => frames.last_mut().expect("one frame at least").push(*event),
        }
    }
    frames
}

pub fn watch(on_change: impl Fn(u16) + Send + Sync + 'static) {
    let _ = CHANGED.set(Box::new(on_change));
    start();
}

pub fn leave_to_own_protocol(products: BTreeSet<(u16, u16)>) {
    *OWN_PROTOCOL.lock().unwrap_or_else(PoisonError::into_inner) = products;
}

pub fn bind(bound: u16) {
    if let (Some(held), Some(changed)) = (CONTROLS.bind(bound), CHANGED.get()) {
        changed(held);
    }
}

pub fn position() -> Point {
    start();
    *POSITION.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_mice_bring_their_other_interfaces() {
        assert!(same_mouse("0003:046D:C084.0004", "0003:046D:C084.0005"));
        assert!(!same_mouse("0003:046D:C084.0004", "0003:046D:C092.0004"));
        assert!(same_mouse("0005:0B05:1CD4.0004", "0005:0B05:1CD4.0004"));
        assert!(
            !same_mouse("0003:1A2C:0E24.0007", "0003:1A2C:0E24.0008"),
            "a combo receiver's keyboard stays closed"
        );
    }

    #[test]
    fn the_resolution_in_use_is_the_starred_one() {
        assert_eq!(parse_dpi("400@125 *800@125 1600@125"), Some(800.0));
        assert_eq!(parse_dpi("1600@1000"), Some(1600.0));
        assert_eq!(parse_dpi(""), None);
    }

    #[test]
    fn spare_keys_are_known_by_their_linux_codes() {
        assert_eq!(spare_key(190), Some(any_mouse::KEY_F20));
        assert_eq!(spare_key(183), Some(any_mouse::KEY_F13));
        assert_eq!(spare_key(184), None, "F14");
        let press = |code| InputEvent::new(EventType::KEY.0, code, 1);
        assert_eq!(control(&press(189)).map(|c| c.0), Some(any_mouse::KEY_F19));
        assert_eq!(control(&press(30)), None, "A");
    }

    #[test]
    fn a_mouse_has_the_controls_its_buttons_and_wheel_report() {
        let plain = [
            codes::BUTTON_LEFT,
            codes::BUTTON_RIGHT,
            codes::BUTTON_MIDDLE,
        ];
        assert_eq!(controls_from(plain, false), any_mouse::MIDDLE);
        let side = [
            codes::BUTTON_MIDDLE,
            codes::BUTTON_SIDE,
            codes::BUTTON_EXTRA,
        ];
        assert_eq!(
            controls_from(side, true),
            any_mouse::MIDDLE
                | any_mouse::BACK
                | any_mouse::FORWARD
                | any_mouse::WHEEL_LEFT
                | any_mouse::WHEEL_RIGHT
        );
        assert_eq!(
            controls_from([30, 48], false),
            0,
            "keyboard keys are no controls"
        );
    }

    #[test]
    fn buttons_six_to_eight_have_their_own_controls() {
        let press = |code| InputEvent::new(EventType::KEY.0, code, 1);
        assert_eq!(
            control(&press(codes::BUTTON_SIDE)).map(|c| c.0),
            Some(any_mouse::BACK)
        );
        assert_eq!(
            control(&press(codes::BUTTON_BACK)).map(|c| c.0),
            Some(any_mouse::BUTTON_7)
        );
        assert_eq!(
            control(&press(codes::BUTTON_TASK)).map(|c| c.0),
            Some(any_mouse::BUTTON_8)
        );
    }
}
