//! The ASUS settings channel (usage page 0xff01): 64-byte requests and replies with no report
//! id (ACKNOWLEDGEMENTS.md). The offsets below hold for the MD301 replies read on a 0x1cd3
//! receiver.

use crate::{Battery, Change, DeviceError, Settings, Sleep};

pub const USAGE_PAGE: u16 = 0xff01;
pub const USAGE: u16 = 0x0001;
pub const REPORT_SIZE: usize = 64;

pub type Report = [u8; REPORT_SIZE];

/// The wire value is the index; 2000 Hz and up need ASUS's polling booster.
const POLLING_RATES: [u16; 7] = [125, 250, 500, 1000, 2000, 4000, 8000];
/// Button response choices, 4 ms apart; where their wire values start differs by model.
pub const DEBOUNCE_MS: [u8; 6] = [12, 16, 20, 24, 28, 32];
/// Auto power-off: minutes and their wire values, never is 0xff. The MD301 read 0x02 while
/// ASUS's app showed 3 minutes.
const SLEEP_MINUTES: [(u8, u8); 5] = [(1, 0x00), (2, 0x01), (3, 0x02), (5, 0x03), (10, 0x04)];
const SLEEP_NEVER: u8 = 0xff;
/// What the active-preset write addresses, after the DPI slots of every ASUS model.
const ACTIVE_PRESET_FIELD: u8 = 0x09;

/// A mouse's settings channel.
pub struct SettingsModel {
    pub presets: u8,
    /// The settings block keeps this many DPI slots before rate and debounce, also when
    /// the mouse uses fewer: the MD301 keeps four for its three presets.
    pub slots: u8,
    pub dpi_min: u16,
    pub dpi_max: u16,
    pub dpi_step: u16,
    pub profiles: u8,
    pub polling: &'static [u16],
    pub debounce: bool,
    /// The button response that wire value 0 means. The MD301 starts at 12 ms (ASUS's app
    /// labels its slider's marks 0 to 5 as 12 to 32); the models other
    /// drivers describe start at 4 ms, so 12 ms is 2 there.
    pub debounce_zero_ms: u8,
    pub sleep: bool,
    /// Each control's factory action code, which also names it in a binding write.
    pub codes: &'static [(&'static str, u16)],
}

/// One thing to send and how many leading bytes of the reply must echo it.
pub type Exchange = (Report, usize);

fn report(bytes: &[u8]) -> Report {
    let mut report = [0; REPORT_SIZE];
    report[..bytes.len()].copy_from_slice(bytes);
    report
}

pub fn read_settings() -> Exchange {
    (report(&[0x12, 0x04, 0x00]), 3)
}

pub fn read_profile() -> Exchange {
    (report(&[0x12, 0x00, 0x00]), 3)
}

pub fn read_battery() -> Exchange {
    (report(&[0x12, 0x07]), 2)
}

pub fn read_bindings(group: u8) -> Exchange {
    (report(&[0x12, 0x05, group]), 3)
}

/// Writes go to the mouse's memory only with this; until then they last until power-off.
pub fn save() -> Exchange {
    (report(&[0x50, 0x03]), 2)
}

/// `FF AA` is the firmware's refusal: the mouse is out of range, or will not do it. Asleep, it
/// answers nothing.
pub fn is_refusal(reply: &[u8]) -> bool {
    reply.starts_with(&[0xff, 0xaa])
}

fn expect(
    reply: &[u8],
    prefix: &[u8],
    length: usize,
    name: &'static str,
) -> Result<(), DeviceError> {
    if reply.len() < length {
        return Err(DeviceError::ShortReply(name));
    }
    if !reply.starts_with(prefix) {
        return Err(DeviceError::UnexpectedReply {
            name,
            start: reply[..prefix.len()].to_vec(),
        });
    }
    Ok(())
}

fn u16_at(reply: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([reply[offset], reply[offset + 1]])
}

fn field_offset(model: &SettingsModel, field: usize) -> usize {
    4 + (usize::from(model.slots) + field) * 2
}

/// The DPI presets, polling rate and button response from a `12 04 00` reply; a button
/// response outside the model's choices is `None`.
pub fn decode_settings(
    model: &SettingsModel,
    reply: &[u8],
) -> Result<(Vec<u16>, u16, Option<u8>), DeviceError> {
    expect(
        reply,
        &[0x12, 0x04, 0x00],
        field_offset(model, 1) + 1,
        "settings",
    )?;
    let presets = (0..model.presets)
        .map(|preset| (u16_at(reply, 4 + usize::from(preset) * 2) + 1) * model.dpi_step)
        .collect();
    let rate = reply[field_offset(model, 0)] & 0x07;
    let polling = *POLLING_RATES
        .get(usize::from(rate))
        .ok_or(DeviceError::UnknownPolling(rate))?;
    let debounce = reply[field_offset(model, 1)]
        .checked_mul(4)
        .and_then(|ms| ms.checked_add(model.debounce_zero_ms))
        .filter(|ms| DEBOUNCE_MS.contains(ms));
    Ok((presets, polling, debounce))
}

/// The onboard profile (from 1) and active preset (from 0) from a `12 00 00` reply.
pub fn decode_profile(model: &SettingsModel, reply: &[u8]) -> Result<(u8, usize), DeviceError> {
    expect(reply, &[0x12, 0x00, 0x00], 12, "profile")?;
    let stage = reply[11];
    if !(1..=model.presets).contains(&stage) {
        return Err(DeviceError::UnknownPreset(stage));
    }
    Ok((reply[10].saturating_add(1), usize::from(stage - 1)))
}

/// What the power write carries besides the sleep timer, sent back as read: low-battery
/// level, battery type and full-charge effect. Neither ASUS's app nor the other drivers offer
/// them for the MD301.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PowerRest {
    pub low_battery: u8,
    pub battery_type: u8,
    pub full_charge_effect: u8,
}

/// Battery, auto power-off and the rest of the power settings from a `12 07` reply.
pub fn decode_battery(reply: &[u8]) -> Result<(Battery, Option<Sleep>, PowerRest), DeviceError> {
    expect(reply, &[0x12, 0x07], 12, "battery")?;
    let battery = Battery {
        percent: reply[4],
        charging: reply[9] > 0,
    };
    let sleep = match reply[5] {
        SLEEP_NEVER => Some(Sleep::Never),
        wire => SLEEP_MINUTES
            .iter()
            .find(|(_, value)| *value == wire)
            .map(|(minutes, _)| Sleep::Minutes(*minutes)),
    };
    let rest = PowerRest {
        low_battery: reply[6],
        battery_type: reply[10],
        full_charge_effect: reply[11],
    };
    Ok((battery, sleep, rest))
}

/// The eight action codes of a `12 05` binding group, in slot order.
pub fn decode_bindings(reply: &[u8], group: u8) -> Result<[u16; 8], DeviceError> {
    expect(reply, &[0x12, 0x05, group], 20, "bindings")?;
    Ok(std::array::from_fn(|slot| u16_at(reply, 4 + slot * 2)))
}

pub fn sleep_options() -> Vec<Sleep> {
    SLEEP_MINUTES
        .iter()
        .map(|(minutes, _)| Sleep::Minutes(*minutes))
        .chain([Sleep::Never])
        .collect()
}

/// What to send for a change, before the save. `power` is what the mouse last reported
/// besides its sleep timer, since the same write carries it.
pub fn encode(
    model: &SettingsModel,
    change: &Change,
    power: PowerRest,
) -> Result<Vec<Exchange>, DeviceError> {
    // Below ACTIVE_PRESET_FIELD on every model, so the sum stays a byte.
    let setting = |field: u8, value: u8| -> Exchange {
        (report(&[0x51, 0x31, model.slots + field, 0x00, value]), 3)
    };
    Ok(match *change {
        Change::DpiPreset { preset, dpi } => {
            let slot = preset_byte(model, preset)?;
            if !(model.dpi_min..=model.dpi_max).contains(&dpi) || dpi % model.dpi_step != 0 {
                return Err(DeviceError::Dpi {
                    min: model.dpi_min,
                    max: model.dpi_max,
                    step: model.dpi_step,
                });
            }
            let [low, high] = (dpi / model.dpi_step - 1).to_le_bytes();
            vec![(report(&[0x51, 0x31, slot, 0x00, low, high]), 3)]
        }
        Change::ActivePreset(preset) => {
            let stage = preset_byte(model, preset)? + 1;
            vec![(report(&[0x51, 0x31, ACTIVE_PRESET_FIELD, 0x00, stage]), 3)]
        }
        Change::PollingRate(hz) => {
            let index = POLLING_RATES
                .iter()
                .position(|rate| *rate == hz)
                .filter(|_| model.polling.contains(&hz))
                .and_then(|index| u8::try_from(index).ok())
                .ok_or(DeviceError::PollingRate(hz))?;
            vec![setting(0, index)]
        }
        Change::Debounce(ms) => {
            if !model.debounce || !DEBOUNCE_MS.contains(&ms) || ms < model.debounce_zero_ms {
                return Err(DeviceError::Debounce(ms));
            }
            vec![setting(1, (ms - model.debounce_zero_ms) / 4)]
        }
        Change::Profile(profile) => {
            if !(1..=model.profiles).contains(&profile) {
                return Err(DeviceError::NoProfile(profile));
            }
            vec![(report(&[0x50, 0x02, profile - 1]), 3)]
        }
        Change::Sleep(sleep) => {
            if !model.sleep {
                return Err(DeviceError::NoSleepTimer);
            }
            let wire = match sleep {
                Sleep::Never => SLEEP_NEVER,
                Sleep::Minutes(minutes) => SLEEP_MINUTES
                    .iter()
                    .find(|(value, _)| *value == minutes)
                    .map(|(_, wire)| *wire)
                    .ok_or(DeviceError::SleepTime(minutes))?,
            };
            let rest = [
                power.low_battery,
                power.battery_type,
                power.full_charge_effect,
            ];
            let [low_battery, battery_type, full_charge_effect] = rest;
            vec![(
                report(&[
                    0x51,
                    0x37,
                    0x00,
                    0x00,
                    wire,
                    0x00,
                    low_battery,
                    battery_type,
                    full_charge_effect,
                ]),
                2,
            )]
        }
        Change::Binding { control, action } => vec![binding(model, control, action)?],
        Change::ResetBindings | Change::RestoreMemory => model
            .codes
            .iter()
            .map(|(control, code)| binding(model, control, *code))
            .collect::<Result<_, _>>()?,
        Change::Ratchet(_)
        | Change::SmartShift(_)
        | Change::ThumbReversed(_)
        | Change::OwnJob(_) => {
            return Err(DeviceError::Unsupported);
        }
    })
}

/// A preset the model has, as the byte that addresses it: `presets` is a byte, so every
/// preset below it is one too.
fn preset_byte(model: &SettingsModel, preset: usize) -> Result<u8, DeviceError> {
    u8::try_from(preset)
        .ok()
        .filter(|slot| *slot < model.presets)
        .ok_or(DeviceError::NoPreset(preset))
}

/// The firmware names the control by its factory action code, not by its slot; the reply
/// echoes the first six bytes.
fn binding(
    model: &SettingsModel,
    control: &'static str,
    action: u16,
) -> Result<Exchange, DeviceError> {
    let code = model
        .codes
        .iter()
        .find(|(name, _)| *name == control)
        .map(|(_, code)| *code)
        .ok_or(DeviceError::NotRemappable(control))?;
    let [code_low, code_high] = code.to_le_bytes();
    let [low, high] = action.to_le_bytes();
    Ok((
        report(&[0x51, 0x21, 0x00, 0x00, code_low, code_high, low, high]),
        6,
    ))
}

/// Whether settings read back after a change show it stored.
pub fn confirms(change: &Change, settings: &Settings, model: &SettingsModel) -> bool {
    match *change {
        Change::DpiPreset { preset, dpi } => settings.dpi_presets.get(preset) == Some(&dpi),
        Change::ActivePreset(preset) => settings.active_preset == preset,
        Change::PollingRate(hz) => settings.polling_hz == hz,
        Change::Debounce(ms) => settings.debounce_ms == Some(ms),
        Change::Profile(profile) => settings.profile == profile,
        Change::Sleep(sleep) => settings.sleep == Some(sleep),
        Change::Binding { control, action } => settings.binding(control) == Some(action),
        Change::ResetBindings | Change::RestoreMemory => model
            .codes
            .iter()
            .all(|(control, code)| settings.binding(control) == Some(*code)),
        Change::Ratchet(_)
        | Change::SmartShift(_)
        | Change::ThumbReversed(_)
        | Change::OwnJob(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_models_fields_stay_below_the_active_preset_field() {
        for model in [&MD301, &crate::asus::PROART_MD301.settings] {
            assert!(model.slots + 1 < ACTIVE_PRESET_FIELD);
        }
    }

    const MD301: SettingsModel = SettingsModel {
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
        codes: &[("DPI", 0x01e6), ("Side wheel up", 0x01ee)],
    };

    /// A reply as read from the MD301: the bytes given, then zeros.
    fn reply(bytes: &[u8]) -> Report {
        report(bytes)
    }

    #[test]
    fn the_settings_read_on_the_md301_decode() {
        let settings = reply(&[
            0x12, 0x04, 0x00, 0x00, 0x17, 0x00, 0x1f, 0x00, 0x2f, 0x00, 0x00, 0x00, 0x03, 0x00,
            0x00,
        ]);
        // Raw 0 is 12 ms on the MD301: ASUS's app shows 12 ms for this same reply.
        assert_eq!(
            decode_settings(&MD301, &settings),
            Ok((vec![1200, 1600, 2400], 1000, Some(12)))
        );
        let mut slowest = settings;
        slowest[14] = 0x05;
        assert_eq!(decode_settings(&MD301, &slowest).unwrap().2, Some(32));
        let mut beyond = settings;
        beyond[14] = 0x06;
        assert_eq!(decode_settings(&MD301, &beyond).unwrap().2, None);
    }

    #[test]
    fn the_profile_read_on_the_md301_decodes() {
        let profile = reply(&[
            0x12, 0x00, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x01, 0x17,
        ]);
        assert_eq!(decode_profile(&MD301, &profile), Ok((1, 0)));
    }

    #[test]
    fn the_battery_read_on_the_md301_decodes() {
        let battery = reply(&[
            0x12, 0x07, 0x00, 0x00, 0x3d, 0x02, 0x14, 0x27, 0x36, 0x00, 0x01,
        ]);
        assert_eq!(
            decode_battery(&battery),
            Ok((
                Battery {
                    percent: 61,
                    charging: false
                },
                Some(Sleep::Minutes(3)),
                PowerRest {
                    low_battery: 0x14,
                    battery_type: 0x01,
                    full_charge_effect: 0x00,
                }
            ))
        );
    }

    #[test]
    fn the_factory_bindings_read_on_the_md301_decode() {
        let bindings = reply(&[
            0x12, 0x05, 0x00, 0x00, 0xf0, 0x01, 0xf1, 0x01, 0xf2, 0x01, 0xe4, 0x01, 0xe5, 0x01,
            0xe6, 0x01, 0xe8, 0x01, 0xe9, 0x01,
        ]);
        assert_eq!(
            decode_bindings(&bindings, 0),
            Ok([0x1f0, 0x1f1, 0x1f2, 0x1e4, 0x1e5, 0x1e6, 0x1e8, 0x1e9])
        );
        assert!(
            decode_bindings(&bindings, 1).is_err(),
            "another group's reply"
        );
    }

    #[test]
    fn replies_over_bluetooth_are_shorter_and_decode_the_same() {
        // Read from an MD301 on Bluetooth, firmware 0x24: 20 bytes each.
        let settings = [
            0x12, 0x04, 0x00, 0x00, 0x17, 0x00, 0x1f, 0x00, 0x2f, 0x00, 0x00, 0x00, 0x03, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        let profile = [
            0x12, 0x00, 0x00, 0x00, 0x26, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x02, 0x1f, 0x00,
            0x26, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        let battery = [
            0x12, 0x07, 0x00, 0x00, 0x2a, 0x02, 0x14, 0x26, 0x4a, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        let bindings = [
            0x12, 0x05, 0x00, 0x00, 0xf0, 0x01, 0xf1, 0x01, 0xf2, 0x01, 0xe4, 0x01, 0xff, 0x01,
            0xff, 0x01, 0xe8, 0x01, 0xe9, 0x01,
        ];
        assert_eq!(
            decode_settings(&MD301, &settings),
            decode_settings(&MD301, &reply(&settings))
        );
        assert!(decode_settings(&MD301, &settings).is_ok());
        assert_eq!(decode_profile(&MD301, &profile), Ok((1, 1)));
        assert_eq!(
            decode_battery(&battery).map(|(battery, ..)| battery.percent),
            Ok(42)
        );
        assert_eq!(
            decode_bindings(&bindings, 0),
            Ok([0x1f0, 0x1f1, 0x1f2, 0x1e4, 0x1ff, 0x1ff, 0x1e8, 0x1e9])
        );
    }

    #[test]
    fn writes_match_the_bytes_the_mouse_takes() {
        let power = PowerRest {
            low_battery: 0x14,
            battery_type: 0x01,
            full_charge_effect: 0x00,
        };
        let first = |change: Change| encode(&MD301, &change, power).unwrap()[0];
        let starts = |(report, echo): Exchange, bytes: &[u8], length: usize| {
            assert_eq!(&report[..bytes.len()], bytes);
            assert!(report[bytes.len()..].iter().all(|byte| *byte == 0));
            assert_eq!(echo, length);
        };
        starts(
            first(Change::DpiPreset {
                preset: 1,
                dpi: 1600,
            }),
            &[0x51, 0x31, 0x01, 0x00, 0x1f, 0x00],
            3,
        );
        starts(
            first(Change::ActivePreset(2)),
            &[0x51, 0x31, 0x09, 0x00, 0x03],
            3,
        );
        starts(
            first(Change::PollingRate(500)),
            &[0x51, 0x31, 0x04, 0x00, 0x02],
            3,
        );
        // As ASUS's app writes them: 12 ms is raw 0 on the MD301, 32 ms raw 5.
        starts(first(Change::Debounce(12)), &[0x51, 0x31, 0x05, 0x00], 3);
        starts(
            first(Change::Debounce(32)),
            &[0x51, 0x31, 0x05, 0x00, 0x05],
            3,
        );
        starts(first(Change::Profile(2)), &[0x50, 0x02, 0x01], 3);
        // The rest of the power settings go back as read, as ASUS's app sends them.
        starts(
            first(Change::Sleep(Sleep::Never)),
            &[0x51, 0x37, 0x00, 0x00, 0xff, 0x00, 0x14, 0x01],
            2,
        );
        // The write measured on the MD301: the DPI button to F18.
        starts(
            first(Change::Binding {
                control: "DPI",
                action: 0x006d,
            }),
            &[0x51, 0x21, 0x00, 0x00, 0xe6, 0x01, 0x6d, 0x00],
            6,
        );
    }

    #[test]
    fn values_the_mouse_does_not_offer_are_refused() {
        let refused = |change: Change| encode(&MD301, &change, PowerRest::default()).is_err();
        assert!(refused(Change::DpiPreset {
            preset: 0,
            dpi: 8050
        }));
        assert!(refused(Change::DpiPreset {
            preset: 0,
            dpi: 1225
        }));
        assert!(refused(Change::DpiPreset {
            preset: 3,
            dpi: 800
        }));
        assert!(refused(Change::PollingRate(2000)), "needs the booster");
        assert!(refused(Change::Debounce(14)));
        assert!(refused(Change::Profile(4)));
        assert!(refused(Change::Sleep(Sleep::Minutes(4))));
        assert!(
            refused(Change::Binding {
                control: "Left",
                action: 0x01ff
            }),
            "not in the code table"
        );
    }

    #[test]
    fn a_refusal_is_recognised() {
        assert!(is_refusal(&[0xff, 0xaa, 0x00]));
        assert!(!is_refusal(&[0x12, 0x04, 0x00]));
    }
}
