//! What the mice plugged in say of themselves, and what their makers' own channels send, for
//! a person's report of a button Musubi misses. Nothing here writes to a mouse, names its
//! serial number, or opens a channel a keyboard shares.

use std::{
    collections::{BTreeMap, HashSet},
    ffi::CStr,
    fmt::Write as _,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use hidapi::{BusType, DeviceInfo, HidApi, HidDevice};

use crate::{APPLE, GENERIC_DESKTOP, MOUSE, asus, logitech};

const KEYBOARD: u16 = 0x06;
/// Usage pages from here up are each maker's own.
const VENDOR_PAGES: u16 = 0xff00;
/// How long one read waits: what it adds to stopping.
const READ_MS: i32 = 100;

/// Each mouse's products and channels, as Markdown. Blocks while the system lists them.
pub fn mice() -> String {
    let api = match HidApi::new() {
        Ok(api) => api,
        Err(error) => return format!("The system did not list the devices: {error}\n"),
    };
    let devices: Vec<&DeviceInfo> = api.device_list().collect();
    let mut text = String::new();
    for ((vendor, product), channels) in mice_of(&devices) {
        let first = channels[0];
        let name = first.product_string().unwrap_or("Mouse without a name");
        let maker = first.manufacturer_string().unwrap_or("not given");
        let bus = match first.bus_type() {
            BusType::Usb => "USB",
            BusType::Bluetooth => "Bluetooth",
            _ => "another kind",
        };
        let _ = writeln!(text, "### {name} ({vendor:04x}:{product:04x})\n");
        let _ = writeln!(
            text,
            "- Maker: {maker}. Connection: {bus}. Release: {:04x}. Read through: {}.",
            first.release_number(),
            if channels.iter().any(|info| served(info)) {
                "its own protocol"
            } else {
                "the system"
            }
        );
        for info in &channels {
            let _ = writeln!(
                text,
                "- Interface {}: page {:04x}, usage {:04x}{}{}",
                info.interface_number(),
                info.usage_page(),
                info.usage(),
                kind(info),
                heard_or_why_not(&api, info, &devices)
            );
        }
        let mut seen = HashSet::new();
        for info in channels.iter().filter(|info| seen.insert(info.path())) {
            if let Some(bytes) = descriptor(&api, info, &devices) {
                let _ = writeln!(
                    text,
                    "- Interface {} descriptor: `{}`",
                    info.interface_number(),
                    hex(&bytes)
                );
            }
        }
        text.push('\n');
    }
    if text.is_empty() {
        text.push_str("The system lists no mouse but this computer's own.\n");
    }
    text
}

/// Listens to the makers' own channels until dropped.
pub struct Listening(Arc<AtomicBool>);

impl Drop for Listening {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

/// Tells `heard` each report a mouse sends on its maker's own channels: where a button the
/// system knows nothing of may show.
pub fn listen_to_makers(heard: impl Fn(String) + Send + 'static) -> Listening {
    let on = Arc::new(AtomicBool::new(true));
    let until = Arc::clone(&on);
    let spawned = thread::Builder::new()
        .name("musubi-report".into())
        .spawn(move || listen(&heard, &until));
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not listen for the report");
    }
    Listening(on)
}

fn listen(heard: &dyn Fn(String), on: &AtomicBool) {
    let Ok(api) = HidApi::new() else {
        return;
    };
    let devices: Vec<&DeviceInfo> = api.device_list().collect();
    let mut open: Vec<(u16, String, HidDevice)> = Vec::new();
    for ((vendor, product), channels) in mice_of(&devices) {
        for info in channels {
            if info.usage_page() < VENDOR_PAGES || shared(info.path(), &devices) {
                continue;
            }
            let name = format!(
                "{vendor:04x}:{product:04x} page {:04x} usage {:04x}",
                info.usage_page(),
                info.usage()
            );
            // `mice` says which could not be opened, and why.
            if let Ok(device) = api.open_path(info.path()) {
                open.push((vendor, name, device));
            }
        }
    }
    if open.is_empty() {
        return;
    }
    let wait = READ_MS / i32::try_from(open.len()).unwrap_or(1).max(1);
    let mut buffer = [0; 1024];
    while on.load(Ordering::Relaxed) {
        open.retain(
            |(vendor, name, device)| match device.read_timeout(&mut buffer, wait) {
                Ok(0) => true,
                Ok(length) if !may_be_typed(*vendor, &buffer[..length]) => {
                    heard(format!("{name}: {}", hex(&buffer[..length])));
                    true
                }
                Ok(_) => true,
                Err(_) => false,
            },
        );
        if open.is_empty() {
            return;
        }
    }
}

/// The mice but Apple's and the system's own, by product, each with every channel it has.
fn mice_of<'a>(devices: &[&'a DeviceInfo]) -> BTreeMap<(u16, u16), Vec<&'a DeviceInfo>> {
    let is_mouse = |info: &DeviceInfo| {
        (info.usage_page(), info.usage()) == (GENERIC_DESKTOP, MOUSE) || served(info)
    };
    let mut products: BTreeMap<(u16, u16), Vec<&DeviceInfo>> = BTreeMap::new();
    for info in devices {
        if info.vendor_id() != 0 && info.vendor_id() != APPLE {
            let product = (info.vendor_id(), info.product_id());
            products.entry(product).or_default().push(info);
        }
    }
    products.retain(|_, channels| channels.iter().any(|info| is_mouse(info)));
    products
}

/// A channel of a mouse a driver here reads.
fn served(info: &DeviceInfo) -> bool {
    asus::supports(info)
        || logitech::detect::collection(
            info.vendor_id(),
            info.product_id(),
            info.usage_page(),
            info.usage(),
        )
        .is_some()
}

/// Opening this channel would open a mouse's or keyboard's own too, as where one interface
/// carries them all: never done, for what a keyboard types and for macOS's permission.
fn shared(path: &CStr, devices: &[&DeviceInfo]) -> bool {
    devices
        .iter()
        .any(|info| info.path() == path && typed_or_moved(info.usage_page(), info.usage()))
}

/// A Logitech receiver's own channel also carries what a keyboard paired to it types, in
/// reports of other numbers than HID++'s (`frame`), which are all a mouse's buttons use.
fn may_be_typed(vendor: u16, report: &[u8]) -> bool {
    vendor == logitech::detect::VENDOR && !matches!(report.first(), Some(0x10..=0x12))
}

fn typed_or_moved(page: u16, usage: u16) -> bool {
    page == GENERIC_DESKTOP && matches!(usage, MOUSE | KEYBOARD)
}

fn kind(info: &DeviceInfo) -> &'static str {
    match (info.usage_page(), info.usage()) {
        (GENERIC_DESKTOP, MOUSE) => " (mouse)",
        (GENERIC_DESKTOP, KEYBOARD) => " (keyboard)",
        (VENDOR_PAGES.., _) => " (the maker's own)",
        _ => "",
    }
}

/// Whether `listen_to_makers` hears this channel, so a report with nothing heard says if it
/// could have been.
fn heard_or_why_not(api: &HidApi, info: &DeviceInfo, devices: &[&DeviceInfo]) -> String {
    if info.usage_page() < VENDOR_PAGES {
        return String::new();
    }
    if shared(info.path(), devices) {
        return ", not listened to: it shares the mouse's or keyboard's own".into();
    }
    match api.open_path(info.path()) {
        Ok(_) if info.vendor_id() == logitech::detect::VENDOR => {
            ", listened to for HID++ only".into()
        }
        Ok(_) => ", listened to".into(),
        Err(error) => format!(", not listened to: {error}"),
    }
}

/// What the interface's reports hold. Linux shows it without opening the device; elsewhere
/// only a channel of the maker's alone is opened for it.
fn descriptor(api: &HidApi, info: &DeviceInfo, devices: &[&DeviceInfo]) -> Option<Vec<u8>> {
    #[cfg(target_os = "linux")]
    {
        let _ = (api, devices);
        let node = info.path().to_str().ok()?.strip_prefix("/dev/")?;
        std::fs::read(format!("/sys/class/hidraw/{node}/device/report_descriptor")).ok()
    }
    #[cfg(not(target_os = "linux"))]
    {
        if info.usage_page() < VENDOR_PAGES || shared(info.path(), devices) {
            return None;
        }
        let mut bytes = vec![0; hidapi::MAX_REPORT_DESCRIPTOR_SIZE];
        let device = api.open_path(info.path()).ok()?;
        let length = device.get_report_descriptor(&mut bytes).ok()?;
        bytes.truncate(length);
        Some(bytes)
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(2 * bytes.len());
    for byte in bytes {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_keyboards_or_mouses_own_channel_is_never_one_to_open() {
        assert!(typed_or_moved(GENERIC_DESKTOP, KEYBOARD));
        assert!(typed_or_moved(GENERIC_DESKTOP, MOUSE));
        assert!(!typed_or_moved(0xff00, 0x01));
        assert!(!typed_or_moved(0x0c, 0x01), "media keys carry no typing");
    }

    #[test]
    fn what_a_keyboard_types_through_a_logitech_receiver_is_left_out() {
        // The receiver's short report for paired device 2, type 1 (keyboard): the key A.
        let typed = [0x20, 0x02, 0x01, 0x00, 0x04, 0x00, 0x00, 0x00];
        assert!(may_be_typed(logitech::detect::VENDOR, &typed));
        assert!(may_be_typed(logitech::detect::VENDOR, &[]));
        // HID++ short and long: a diverted button.
        assert!(!may_be_typed(
            logitech::detect::VENDOR,
            &[0x10, 0x01, 0x05, 0x00, 0x00, 0x53]
        ));
        assert!(!may_be_typed(
            logitech::detect::VENDOR,
            &[0x11, 0x01, 0x05, 0x00, 0x00, 0x53]
        ));
        assert!(
            !may_be_typed(0x0b05, &typed),
            "another maker's numbers mean nothing here"
        );
    }

    #[test]
    #[ignore = "lists the mice plugged into this computer"]
    fn describe_the_mice_on_this_computer() {
        eprintln!("{}", mice());
    }
}
