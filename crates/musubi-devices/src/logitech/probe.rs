use hidapi::HidApi;

use super::{client::Client, detect};

#[test]
#[ignore = "reads the Logitech receiver plugged into this computer"]
fn probe_the_receiver_on_this_computer() {
    let api = HidApi::new().unwrap();
    for info in api.device_list() {
        if info.vendor_id() == detect::VENDOR {
            eprintln!(
                "{:04x}:{:04x} page {:04x} usage {:04x} interface {} {:?}",
                info.vendor_id(),
                info.product_id(),
                info.usage_page(),
                info.usage(),
                info.interface_number(),
                info.product_string()
            );
        }
    }
    let info = api
        .device_list()
        .find(|info| {
            detect::collection(
                info.vendor_id(),
                info.product_id(),
                info.usage_page(),
                info.usage(),
            )
            .is_some_and(|collection| collection.carries_requests())
        })
        .expect("a Logitech HID++ collection");
    let collection = detect::collection(
        info.vendor_id(),
        info.product_id(),
        info.usage_page(),
        info.usage(),
    )
    .unwrap();
    eprintln!("using {collection:?}");
    let device = api.open_path(info.path()).unwrap();
    let mut client = Client::new(device);
    eprintln!(
        "notifications register: {:?}",
        client.register(super::receiver::register::NOTIFICATIONS)
    );
    for slot in collection.connection.device_indexes() {
        eprintln!("slot {slot} ping: {:?}", client.ping(*slot));
    }
    while let Ok(Some(message)) = client.next_notification(300) {
        eprintln!("notification {message:?}");
    }
    let paired = client
        .find_devices(collection.connection.device_indexes())
        .unwrap();
    eprintln!("paired: {paired:?}");
    for slot in paired {
        let index = slot.index;
        eprintln!("slot {index}: name {:?}", client.name(index));
        eprintln!("  ping {:?}", client.ping(index));
        eprintln!("  battery {:?}", client.battery(index));
        for id in [0x2110, 0x2111, 0x2121, 0x2150, 0x1814, 0x0020] {
            eprintln!("  feature {id:#06x} at {:?}", client.feature(index, id));
        }
        // Read only: the hi-res wheel's capabilities and mode, the thumb wheel's info and status.
        for (feature, functions) in [(0x2121u16, [0u8, 1]), (0x2150, [0, 1])] {
            if let Ok(Some(at)) = client.feature(index, feature) {
                for function in functions {
                    let reply = client.request(index, at, function, &[]);
                    eprintln!(
                        "  {feature:#06x} fn {function}: {:02x?}",
                        reply.map(|message| message.params[..8].to_vec())
                    );
                }
            }
        }
        eprintln!(
            "  dpi {:?} of {:?}",
            client.dpi(index),
            client.dpi_options(index)
        );
        match client.controls(index) {
            Ok(controls) => {
                for control in controls {
                    eprintln!(
                        "  control {:#06x} task {:#06x} flags {:#04x} more {:#04x} divertable {} raw {} reporting {:?}",
                        control.cid,
                        control.task,
                        control.flags,
                        control.more_flags,
                        control.divertable(),
                        control.diverts_movement(),
                        client.reporting(index, control.cid)
                    );
                }
            }
            Err(error) => eprintln!("  controls: {error}"),
        }
    }
}

#[test]
#[ignore = "listens to the Logitech receiver's ordinary mouse reports on this computer"]
fn listen_to_the_receivers_mouse_reports() {
    let api = HidApi::new().unwrap();
    for info in api.device_list() {
        if info.vendor_id() == detect::VENDOR && info.product_id() == detect::BOLT_RECEIVER {
            eprintln!(
                "page {:04x} usage {:04x} interface {} path {:?}",
                info.usage_page(),
                info.usage(),
                info.interface_number(),
                info.path()
            );
        }
    }
    let info = api
        .device_list()
        .find(|info| {
            info.vendor_id() == detect::VENDOR
                && info.product_id() == detect::BOLT_RECEIVER
                && (info.usage_page(), info.usage()) == (0x01, 0x02)
        })
        .expect("the receiver's mouse collection");
    let device = match api.open_path(info.path()) {
        Ok(device) => device,
        Err(error) => panic!("could not open the mouse collection: {error}"),
    };
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut buffer = [0u8; 64];
    let mut last_buttons = None;
    let mut reports = 0;
    while std::time::Instant::now() < until {
        let length = device.read_timeout(&mut buffer, 200).unwrap_or(0);
        if length == 0 {
            continue;
        }
        reports += 1;
        // Logitech's mouse report: id 2, then the buttons as 16 bits, little-endian.
        let buttons = (length >= 3).then(|| u16::from_le_bytes([buffer[1], buffer[2]]));
        if buttons != last_buttons {
            eprintln!(
                "{:?} report {:02x?}",
                buttons.map(|b| format!("{b:016b}")),
                &buffer[..length.min(12)]
            );
            last_buttons = buttons;
        }
    }
    eprintln!("{reports} reports in 20 s");
}
