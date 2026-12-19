//! Every mouse Musubi supports, simulated and connected at once, to see the window with each
//! of them (`just hardware`). The mice are the tests' own, behind the same readers as real
//! ones, so their settings change, read back and ask as theirs do. Debug builds only.

use std::{
    collections::HashSet,
    ffi::CString,
    sync::{Arc, Mutex, atomic::AtomicBool, mpsc::Sender},
    thread,
    time::Duration,
};

use crate::{
    Channel, DeviceEvent, LogitechReader, SettingsHandle, SettingsInput, Timing, any_mouse, asus,
    fake::FakeMd301,
    logitech::{
        controls::cid,
        detect::Connection,
        fake::{self, FakeBolt, State},
        features::feature,
    },
};

/// Apart enough for each mouse to connect before the next, so they always list in order.
const APART: Duration = Duration::from_millis(150);
/// Set by `just hardware`, which also gives Musubi a home folder of its own.
const SWITCH: &str = "MUSUBI_SIMULATE";

pub fn asked() -> bool {
    std::env::var_os(SWITCH).is_some()
}

struct Logitech {
    connection: Connection,
    percent: u8,
    set_up: fn(&mut State),
}

/// One of each mouse the window pictures or treats differently. Their features and controls
/// are those of `fake`'s captures, less what each model is known to lack.
const LOGITECH: [Logitech; 9] = [
    Logitech {
        connection: Connection::Bolt,
        percent: 82,
        set_up: |state| {
            state.name = "MX Master 4";
            state.product = 0xb042;
        },
    },
    Logitech {
        connection: Connection::Bolt,
        percent: 68,
        set_up: |state| mx_master(state, "MX Master 3S", 0xb034),
    },
    Logitech {
        connection: Connection::Bluetooth,
        percent: 45,
        set_up: |state| mx_master(state, "MX Master 3", 0xb023),
    },
    Logitech {
        connection: Connection::Bolt,
        percent: 31,
        set_up: |state| mx_master(state, "MX Master 2S", 0xb019),
    },
    Logitech {
        connection: Connection::Bolt,
        percent: 12,
        set_up: |state| mx_master(state, "Wireless Mouse MX Master", 0xb012),
    },
    Logitech {
        connection: Connection::Bolt,
        percent: 90,
        set_up: |state| {
            state.name = "Signature M650";
            state.product = 0xb02a;
            state.features.remove(&feature::SMART_SHIFT_TUNABLE);
            state.features.remove(&feature::THUMB_WHEEL);
            state.keep_controls(&[cid::LEFT, cid::RIGHT, cid::MIDDLE, cid::BACK, cid::FORWARD]);
        },
    },
    // Their DPI button needs the mouse's own memory changed.
    Logitech {
        connection: Connection::Wired,
        percent: 0,
        set_up: |state| gaming(state, "G203 Prodigy Gaming Mouse", 0xc084, 256),
    },
    Logitech {
        connection: Connection::Wired,
        percent: 0,
        set_up: |state| gaming(state, "G203 LIGHTSYNC Gaming Mouse", 0xc092, 255),
    },
    // Its name alone would be taken for the older PRO: only its product id tells.
    Logitech {
        connection: Connection::Wired,
        percent: 0,
        set_up: |state| gaming(state, "PRO X", 0x4093, 256),
    },
];

fn mx_master(state: &mut State, name: &'static str, product: u16) {
    state.name = name;
    state.product = product;
    state.features.remove(&feature::SMART_SHIFT_TUNABLE);
    state
        .features
        .insert(feature::SMART_SHIFT, fake::SMART_SHIFT_V1_INDEX);
    state.keep_controls(&[
        cid::LEFT,
        cid::RIGHT,
        cid::MIDDLE,
        cid::BACK,
        cid::FORWARD,
        cid::GESTURE,
        cid::SMART_SHIFT,
        cid::VIRTUAL_GESTURE,
    ]);
}

fn gaming(state: &mut State, name: &'static str, product: u16, sector_size: u16) {
    state.product = product;
    for lacked in [
        feature::SMART_SHIFT_TUNABLE,
        feature::HIRES_WHEEL,
        feature::THUMB_WHEEL,
        feature::UNIFIED_BATTERY,
    ] {
        state.features.remove(&lacked);
    }
    state.g203(name, sector_size);
}

/// Connects them all, each on a thread of its own, as `run` does the real ones.
pub fn run(events: &Sender<DeviceEvent>, settings: &SettingsHandle) {
    tracing::info!("simulating every supported mouse; the real ones are left alone");
    let md301 = &asus::PROART_MD301;
    let _ = events.send(DeviceEvent::Connected(md301.info()));
    let _ = settings.inputs.send(SettingsInput::Attach(
        md301.info().id,
        Box::new(Channel::new(
            Box::new(FakeMd301::default()),
            md301,
            asus::Link::Wired,
            Timing::DEVICE,
        )),
    ));
    let _ = events.send(DeviceEvent::Connected(any_mouse()));
    let to_system: Arc<Mutex<HashSet<CString>>> = Arc::default();
    let listening = Arc::new(AtomicBool::new(true));
    for (number, mouse) in LOGITECH.iter().enumerate() {
        let path = CString::new(format!("simulated-{number}")).unwrap_or_default();
        let Some(place) = crate::Place::take(&Arc::default(), &path, "simulated") else {
            continue;
        };
        let reader = LogitechReader {
            events: events.clone(),
            settings: settings.clone(),
            to_system: Arc::clone(&to_system),
            listening: Arc::clone(&listening),
            place,
            connection: mouse.connection,
            backups: crate::logitech::mice::Backups::Simulated,
        };
        let spawned = thread::Builder::new()
            .name("musubi-simulated".into())
            .spawn(move || reader.serve(simulated(mouse)));
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not start a simulated mouse");
        }
        thread::sleep(APART);
    }
}

fn simulated(mouse: &Logitech) -> FakeBolt {
    FakeBolt::with(|state| {
        state.corded = !mouse.connection.is_receiver();
        state.battery[0] = mouse.percent;
        (mouse.set_up)(state);
    })
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, sync::mpsc};

    use super::*;
    use crate::{DeviceInfo, run_settings};

    #[test]
    fn every_simulated_mouse_connects_and_its_settings_read() {
        let (events, said) = mpsc::channel();
        let (inputs, inbox) = mpsc::channel();
        let settings = SettingsHandle {
            inputs,
            routes: Arc::default(),
        };
        let answers = events.clone();
        thread::spawn(move || run_settings(&inbox, &answers, crate::REFRESH));
        run(&events, &settings);
        let expected = LOGITECH.len() + 2;
        let mut mice: BTreeMap<String, DeviceInfo> = BTreeMap::new();
        let mut read = HashSet::new();
        // Any mouse keeps no settings.
        while mice.len() < expected || read.len() < expected - 1 {
            match said.recv_timeout(Duration::from_secs(10)) {
                Ok(DeviceEvent::Connected(info)) => {
                    mice.insert(info.id.clone(), info);
                }
                Ok(DeviceEvent::Settings(id, _)) => {
                    read.insert(id);
                }
                Ok(_) => {}
                Err(_) => panic!("only {:?} connected and {read:?} read", mice.keys()),
            }
        }
        let names = |id: &str| -> Vec<&str> {
            mice[id]
                .controls
                .iter()
                .map(|control| control.name)
                .collect()
        };
        assert!(names("Logitech:MX Master 4").contains(&"Haptic panel"));
        assert!(!names("Logitech:MX Master 3S").contains(&"Haptic panel"));
        for id in [
            "Logitech:G203 Prodigy Gaming Mouse",
            "Logitech:G203 LIGHTSYNC Gaming Mouse",
        ] {
            assert!(names(id).contains(&"DPI"), "{id}");
            assert_ne!(mice[id].memory.needs, 0, "{id}");
        }
    }
}
