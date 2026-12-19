//! ASUS mice that report every control on a collection of their own (usage page 0xffc1), also
//! while the control is disabled in the mouse. The report format and the control layout were
//! measured on an MD301.

pub mod actions;
#[cfg(any(target_os = "macos", target_os = "linux", test))]
pub mod bluetooth;
pub mod settings;

use hidapi::DeviceInfo as HidInfo;

use musubi_core::any_mouse;

use crate::{Control, DeviceInfo, Limits};
use settings::SettingsModel;

const VENDOR: u16 = 0x0b05;
const BUTTON_USAGE_PAGE: u16 = 0xffc1;
const BUTTON_USAGE: u16 = 0x0001;
/// The MD301 over Bluetooth shows only the standard mouse, keyboard and media collections (its
/// report map read on macOS 27.3): its buttons come through the system as any mouse's do, and
/// its settings through GATT (`bluetooth`), on macOS and Linux only.
const BLUETOOTH: u16 = 0x1cd4;
const GENERIC_DESKTOP: u16 = 0x01;
const MOUSE: u16 = 0x02;

pub struct Model {
    pub name: &'static str,
    controls: &'static [Control],
    pub settings: SettingsModel,
    /// The controls the system reports over Bluetooth (`musubi_core::any_mouse`), each
    /// with the control it is here.
    bluetooth: &'static [(u16, &'static str)],
    /// Over Bluetooth, the key a control turned off in the mouse is set to send instead,
    /// as a keyboard usage `any_mouse` has a bit for.
    spare_keys: &'static [(&'static str, u16)],
}

/// How the mouse is connected, which decides what its turned-off controls send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    /// The receiver or the cable, which report every control on a collection of their own.
    Wired,
    Bluetooth,
}

/// A control's bit is its binding slot, `group * 8 + slot`.
const fn control(name: &'static str, group: u16, slot: u16, step: bool) -> Control {
    Control {
        native: None,
        name,
        bit: 1 << (group * 8 + slot),
        step,
    }
}

pub(crate) static PROART_MD301: Model = Model {
    name: "ProArt Mouse MD301",
    controls: &[
        control("Left", 0, 0, false),
        control("Right", 0, 1, false),
        control("Middle", 0, 2, false),
        control("Back", 0, 3, false),
        control("Forward", 0, 4, false),
        control("DPI", 0, 5, false),
        control("Scroll up", 0, 6, true),
        control("Scroll down", 0, 7, true),
        control("Side wheel up", 1, 6, true),
        control("Side wheel down", 1, 7, true),
    ],
    // The side wheel scrolls sideways over Bluetooth, which the system reads as a tilt.
    bluetooth: &[
        (any_mouse::MIDDLE, "Middle"),
        (any_mouse::BACK, "Back"),
        (any_mouse::FORWARD, "Forward"),
        (any_mouse::WHEEL_RIGHT, "Side wheel up"),
        (any_mouse::WHEEL_LEFT, "Side wheel down"),
    ],
    // A turned-off control sends nothing over Bluetooth, and the DPI button never reaches
    // the computer at all; a key does.
    spare_keys: &[
        ("Middle", 0x68),
        ("Side wheel down", 0x6b),
        ("Side wheel up", 0x6c),
        ("Back", 0x6d),
        ("Forward", 0x6e),
        ("DPI", 0x6f),
    ],
    // Limits from other drivers' MD301 entries; codes read on a 0x1cd3 receiver. Left is left
    // out: remapped in the mouse by mistake, there would be no click left to undo it.
    settings: SettingsModel {
        presets: 3,
        slots: 4,
        dpi_min: 100,
        dpi_max: 8000,
        dpi_step: 50,
        profiles: 3,
        polling: &[125, 250, 500, 1000],
        debounce: true,
        debounce_zero_ms: 12,
        sleep: true,
        codes: &[
            ("Right", 0x01f1),
            ("Middle", 0x01f2),
            ("Back", 0x01e4),
            ("Forward", 0x01e5),
            ("DPI", 0x01e6),
            ("Scroll up", 0x01e8),
            ("Scroll down", 0x01e9),
            ("Side wheel up", 0x01ee),
            ("Side wheel down", 0x01ef),
        ],
    },
};

/// The receiver (0x1cd3) and the cable (0x1cd5) report the same way.
fn known(info: &HidInfo) -> Option<&'static Model> {
    match (info.vendor_id(), info.product_id()) {
        (VENDOR, 0x1cd3 | 0x1cd5) => Some(&PROART_MD301),
        _ => None,
    }
}

/// Whether Musubi reads this mouse itself, through any of its collections or the system.
pub fn supports(info: &HidInfo) -> bool {
    known(info).is_some() || (info.vendor_id(), info.product_id()) == (VENDOR, BLUETOOTH)
}

/// The mouse on Bluetooth, by its mouse collection.
pub fn bluetooth(info: &HidInfo) -> Option<&'static Model> {
    let ids = (info.vendor_id(), info.product_id());
    let collection = (info.usage_page(), info.usage());
    (ids == (VENDOR, BLUETOOTH) && collection == (GENERIC_DESKTOP, MOUSE)).then_some(&PROART_MD301)
}

/// The collection that reports the controls.
pub fn model(info: &HidInfo) -> Option<&'static Model> {
    known(info).filter(|_| info.usage_page() == BUTTON_USAGE_PAGE && info.usage() == BUTTON_USAGE)
}

/// Whether `info` is the settings collection of the same mouse as `buttons`.
pub fn is_settings_of(info: &HidInfo, buttons: &HidInfo) -> bool {
    known(info).is_some()
        && info.vendor_id() == buttons.vendor_id()
        && info.product_id() == buttons.product_id()
        && info.usage_page() == settings::USAGE_PAGE
        && info.usage() == settings::USAGE
}

pub fn catalog() -> Vec<DeviceInfo> {
    vec![PROART_MD301.info()]
}

impl Model {
    pub fn info(&self) -> DeviceInfo {
        DeviceInfo {
            models: Vec::new(),
            id: format!("ASUS:{}", self.name),
            name: self.name.into(),
            controls: self.controls.to_vec(),
            limits: Some(self.limits()),
            through_system: Vec::new(),
            bluetooth: false,
            memory: Default::default(),
        }
    }

    /// The mouse as it is on Bluetooth: the same id, so its assignments carry over. With
    /// each control's action in the mouse (`codes`), the controls whose press reaches the
    /// system or will once bound, and the settings; without, the controls the system
    /// reports by default.
    pub fn bluetooth_info(&self, codes: Option<&[(&'static str, u16)]>) -> DeviceInfo {
        let through_system: Vec<(u16, u16)> = self
            .controls
            .iter()
            .flat_map(|control| {
                let native = self
                    .bluetooth
                    .iter()
                    .find(|(_, name)| *name == control.name)
                    .map(|(system, _)| *system);
                let spare_code = self
                    .spare_keys
                    .iter()
                    .find(|(name, _)| *name == control.name)
                    .map(|(_, key)| *key);
                let spare =
                    spare_code.and_then(|key| any_mouse::spare_key(u8::try_from(key).ok()?));
                let systems: Vec<u16> = match codes {
                    // Either may come, from a mouse set up elsewhere; DPI, with no event of
                    // its own, waits for the settings to say it sends its key.
                    None => native
                        .into_iter()
                        .chain(spare.filter(|_| native.is_some()))
                        .collect(),
                    Some(codes) => {
                        let code = codes
                            .iter()
                            .find(|(name, _)| *name == control.name)
                            .map(|(_, code)| *code);
                        // Its own button or the side wheel's scrolling, only while it does
                        // its job; turned off, its spare key, which `switches` sets once
                        // Musubi binds it.
                        let own =
                            native.filter(|_| code.is_some() && self.factory(control.name) == code);
                        let sends_spare = code.is_some()
                            && (spare_code == code || code == Some(actions::DISABLED));
                        spare.filter(|_| sends_spare).or(own).into_iter().collect()
                    }
                };
                systems
                    .into_iter()
                    .map(|system| (system, control.bit))
                    .collect::<Vec<_>>()
            })
            .collect();
        DeviceInfo {
            models: Vec::new(),
            controls: self
                .controls
                .iter()
                .filter(|control| through_system.iter().any(|(_, own)| *own == control.bit))
                .copied()
                .collect(),
            limits: codes.is_some().then(|| self.limits()),
            through_system,
            bluetooth: true,
            ..self.info()
        }
    }

    fn factory(&self, name: &str) -> Option<u16> {
        self.settings
            .codes
            .iter()
            .find(|(control, _)| *control == name)
            .map(|(_, code)| *code)
    }

    /// The changes that suit `link`, from each control's action in the mouse and the
    /// controls Musubi binds (`bound`): on Bluetooth a turned-off control Musubi binds sends
    /// its spare key, so Musubi still sees it. Every other spare key is turned off again,
    /// since the mouse keeps it after Musubi quits and on other computers, where it would
    /// reach apps (Linux maps F20 to the microphone's mute). The receiver and cable report
    /// every control anyway.
    pub fn switches(
        &self,
        link: Link,
        codes: &[(&'static str, u16)],
        bound: u16,
    ) -> Vec<(&'static str, u16)> {
        self.spare_keys
            .iter()
            .filter_map(|&(name, key)| {
                let code = codes.iter().find(|(control, _)| *control == name)?.1;
                let bit = self
                    .controls
                    .iter()
                    .find(|control| control.name == name)?
                    .bit;
                let wanted = link == Link::Bluetooth && bound & bit != 0;
                if wanted && code == actions::DISABLED {
                    Some((name, key))
                } else if !wanted && code == key {
                    Some((name, actions::DISABLED))
                } else {
                    None
                }
            })
            .collect()
    }

    fn limits(&self) -> Limits {
        let settings = &self.settings;
        Limits {
            presets: usize::from(settings.presets),
            dpi_min: settings.dpi_min,
            dpi_max: settings.dpi_max,
            dpi_step: settings.dpi_step,
            polling: settings.polling,
            debounce: if settings.debounce {
                &settings::DEBOUNCE_MS
            } else {
                &[]
            },
            profiles: settings.profiles,
            sleep: if settings.sleep {
                settings::sleep_options()
            } else {
                Vec::new()
            },
            remappable: settings.codes.iter().map(|(name, _)| *name).collect(),
            actions: actions::ACTIONS,
            spare_keys: self.spare_keys,
            // ASUS's own app offers no wheel setting for the MD301.
            wheel_shifts_itself: true,
        }
    }

    /// The binding groups the remappable controls sit in, from their bits.
    pub fn binding_groups(&self) -> Vec<u8> {
        let mut groups: Vec<u8> = self
            .settings
            .codes
            .iter()
            .filter_map(|(name, _)| self.bit_index(name))
            .map(|index| index / 8)
            .collect();
        groups.sort_unstable();
        groups.dedup();
        groups
    }

    /// A control's binding slot, `group * 8 + slot`, which is also its bit.
    pub fn bit_index(&self, name: &str) -> Option<u8> {
        self.controls
            .iter()
            .find(|control| control.name == name)
            .map(|control| control.bit.trailing_zeros() as u8)
    }

    fn step_bits(&self) -> u16 {
        self.controls
            .iter()
            .filter(|control| control.step)
            .fold(0, |bits, control| bits | control.bit)
    }
}

pub struct Decoder {
    step_bits: u16,
    held: u16,
}

impl Decoder {
    pub fn new(model: &Model) -> Self {
        Self {
            step_bits: model.step_bits(),
            held: 0,
        }
    }

    /// The masks a report means: a change of held controls, then each wheel step as a
    /// press and a release, since a wheel never reports letting go.
    pub fn report(&mut self, data: &[u8]) -> Vec<u16> {
        let Some(bitmap) = bitmap(data) else {
            return Vec::new();
        };
        let mut masks = Vec::new();
        let held = bitmap & !self.step_bits;
        if held != self.held {
            self.held = held;
            masks.push(held);
        }
        let steps = bitmap & self.step_bits;
        if steps != 0 {
            masks.extend([self.held | steps, self.held]);
        }
        masks
    }
}

/// The 16-bit control bitmap of a `12 01 00 00` report. The collection has no report
/// id, so 0x12 is the first byte of the payload, not a number to strip.
fn bitmap(data: &[u8]) -> Option<u16> {
    match data {
        [0x12, 0x01, 0x00, 0x00, low, high, ..] => Some(u16::from_le_bytes([*low, *high])),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_linux_rules_open_the_receiver_and_cable_and_no_other_asus_device() {
        let rules = include_str!("../../../../packaging/linux/70-musubi.rules");
        for product in ["1CD3", "1CD5"] {
            assert!(rules.contains(&format!("KERNELS==\"0003:0B05:{product}.*\"")));
        }
        assert!(
            !rules.contains(":0B05:*"),
            "a laptop's own keyboard would open too"
        );
    }

    #[test]
    fn on_bluetooth_the_md301_keeps_its_id_and_has_only_what_the_system_reports() {
        let wired = PROART_MD301.info();
        let bluetooth = PROART_MD301.bluetooth_info(None);
        assert_eq!(bluetooth.id, wired.id, "its assignments carry over");
        assert!(bluetooth.limits.is_none(), "no settings to read");
        let names: Vec<&str> = bluetooth
            .controls
            .iter()
            .map(|control| control.name)
            .collect();
        assert_eq!(
            names,
            [
                "Middle",
                "Back",
                "Forward",
                "Side wheel up",
                "Side wheel down"
            ]
        );
        let back = wired
            .controls
            .iter()
            .find(|control| control.name == "Back")
            .unwrap()
            .bit;
        assert!(bluetooth.through_system.contains(&(any_mouse::BACK, back)));
        assert!(
            bluetooth
                .through_system
                .contains(&(any_mouse::KEY_F18, back)),
            "or its spare key, from a mouse set up on another computer"
        );
        assert!(
            !bluetooth.through_system.iter().any(|(_, own)| *own == DPI),
            "DPI only once the settings say it sends its key"
        );
    }

    /// Each control's action in the mouse as read over Bluetooth: Forward,
    /// DPI and the side wheel turned off.
    fn as_read_over_bluetooth() -> Vec<(&'static str, u16)> {
        vec![
            ("Right", 0x01f1),
            ("Middle", 0x01f2),
            ("Back", 0x01e4),
            ("Forward", actions::DISABLED),
            ("DPI", actions::DISABLED),
            ("Scroll up", 0x01e8),
            ("Scroll down", 0x01e9),
            ("Side wheel up", actions::DISABLED),
            ("Side wheel down", actions::DISABLED),
        ]
    }

    fn named(info: &DeviceInfo) -> Vec<&'static str> {
        info.controls.iter().map(|control| control.name).collect()
    }

    fn bits(names: &[&str]) -> u16 {
        PROART_MD301
            .controls
            .iter()
            .filter(|control| names.contains(&control.name))
            .fold(0, |bits, control| bits | control.bit)
    }

    #[test]
    fn on_bluetooth_a_turned_off_control_sends_its_spare_key_only_while_bound() {
        let codes = as_read_over_bluetooth();
        assert!(
            PROART_MD301.switches(Link::Bluetooth, &codes, 0).is_empty(),
            "unbound, it stays off: a spare key would reach apps"
        );
        assert_eq!(
            PROART_MD301.switches(Link::Bluetooth, &codes, bits(&["DPI", "Middle"])),
            [("DPI", 0x6f)],
            "Middle does its own job already"
        );
        let mut switched = codes.clone();
        switched
            .iter_mut()
            .find(|(control, _)| *control == "DPI")
            .unwrap()
            .1 = 0x6f;
        assert_eq!(
            PROART_MD301.switches(Link::Bluetooth, &switched, 0),
            [("DPI", actions::DISABLED)],
            "no longer bound: off again"
        );
    }

    #[test]
    fn on_bluetooth_turned_off_controls_send_spare_keys_and_go_off_again_when_wired() {
        let codes = as_read_over_bluetooth();
        let every = u16::MAX;
        let switches = PROART_MD301.switches(Link::Bluetooth, &codes, every);
        assert_eq!(
            switches,
            [
                ("Side wheel down", 0x6b),
                ("Side wheel up", 0x6c),
                ("Forward", 0x6e),
                ("DPI", 0x6f),
            ]
        );
        assert!(
            PROART_MD301.switches(Link::Wired, &codes, every).is_empty(),
            "already off"
        );
        let mut switched = codes.clone();
        for (name, key) in &switches {
            switched
                .iter_mut()
                .find(|(control, _)| control == name)
                .unwrap()
                .1 = *key;
        }
        assert!(
            PROART_MD301
                .switches(Link::Bluetooth, &switched, every)
                .is_empty()
        );
        let back: Vec<_> = PROART_MD301.switches(Link::Wired, &switched, every);
        assert_eq!(back.len(), 4);
        assert!(back.iter().all(|(_, code)| *code == actions::DISABLED));
    }

    #[test]
    fn on_bluetooth_turned_off_controls_are_offered_through_their_spare_keys() {
        let codes = as_read_over_bluetooth();
        let before = PROART_MD301.bluetooth_info(Some(&codes));
        assert_eq!(
            named(&before),
            [
                "Middle",
                "Back",
                "Forward",
                "DPI",
                "Side wheel up",
                "Side wheel down"
            ],
            "turned off, each can still be bound, and sends its key once it is"
        );
        assert!(before.through_system.contains(&(any_mouse::KEY_F20, DPI)));
        assert!(before.limits.is_some(), "its settings were read");

        let mut switched = codes.clone();
        for (name, key) in PROART_MD301.switches(Link::Bluetooth, &codes, u16::MAX) {
            switched
                .iter_mut()
                .find(|(control, _)| *control == name)
                .unwrap()
                .1 = key;
        }
        let after = PROART_MD301.bluetooth_info(Some(&switched));
        assert_eq!(
            named(&after),
            [
                "Middle",
                "Back",
                "Forward",
                "DPI",
                "Side wheel up",
                "Side wheel down"
            ]
        );
        assert!(after.through_system.contains(&(any_mouse::KEY_F20, DPI)));

        let mut cycling = codes;
        cycling
            .iter_mut()
            .find(|(name, _)| *name == "DPI")
            .unwrap()
            .1 = 0x01e6;
        assert!(
            !named(&PROART_MD301.bluetooth_info(Some(&cycling))).contains(&"DPI"),
            "changing DPI inside the mouse, it tells the computer nothing"
        );
    }

    const DPI: u16 = 1 << 5;
    const SIDE_WHEEL_UP: u16 = 1 << 14;

    #[test]
    fn a_press_and_release_become_two_masks() {
        let mut decoder = Decoder::new(&PROART_MD301);
        // A DPI press and release, as recorded on a 0x1cd3 receiver.
        assert_eq!(decoder.report(&[0x12, 0x01, 0x00, 0x00, 0x20, 0x00]), [DPI]);
        assert_eq!(
            decoder.report(&[0x12, 0x01, 0x00, 0x00, 0x20, 0x00]),
            Vec::<u16>::new(),
            "still held"
        );
        assert_eq!(decoder.report(&[0x12, 0x01, 0x00, 0x00, 0x00, 0x00]), [0]);
    }

    #[test]
    fn a_wheel_step_is_pressed_and_released_alongside_held_controls() {
        let mut decoder = Decoder::new(&PROART_MD301);
        decoder.report(&[0x12, 0x01, 0x00, 0x00, 0x20, 0x00]);
        assert_eq!(
            decoder.report(&[0x12, 0x01, 0x00, 0x00, 0x20, 0x40]),
            [DPI | SIDE_WHEEL_UP, DPI]
        );
    }

    #[test]
    fn other_reports_are_ignored() {
        let mut decoder = Decoder::new(&PROART_MD301);
        assert!(
            decoder
                .report(&[0x12, 0x05, 0x00, 0x00, 0x20, 0x00])
                .is_empty(),
            "a settings reply"
        );
        assert!(decoder.report(&[0x12, 0x01]).is_empty(), "too short");
    }

    #[test]
    fn the_layout_bits_match_the_assignment_keys() {
        let info = PROART_MD301.info();
        assert_eq!(info.id, "ASUS:ProArt Mouse MD301");
        let bit = |name: &str| {
            info.controls
                .iter()
                .find(|control| control.name == name)
                .map(|control| control.bit)
        };
        assert_eq!(bit("Back"), Some(8));
        assert_eq!(bit("Forward"), Some(16));
        assert_eq!(bit("DPI"), Some(32));
        assert_eq!(bit("Side wheel up"), Some(16384));
        assert_eq!(bit("Side wheel down"), Some(32768));
    }
}
