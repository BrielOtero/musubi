//! The settings channel and thread against a simulated MD301 (`fake`), including the
//! failures seen on the real mouse: a receiver that stays silent while the mouse
//! sleeps, replies lost right after waking, and other apps' reports in between.

use std::{
    collections::HashSet,
    ffi::CStr,
    sync::{
        Arc, Mutex,
        atomic::AtomicBool,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use crate::{
    Battery, Change, Channel, Collection, DEVICE_ACTION_DISABLED, DeviceError, DeviceEvent,
    DeviceInfo, LinkError, Open, Place, Reader, Settings, SettingsHandle, SettingsInput, Sleep,
    Timing, Transport, asus,
    fake::{FakeMd301, Report},
    other_mice, run_settings, unserved_mice,
};

const FAST: Timing = Timing {
    reply: Duration::from_millis(30),
    pause: Duration::from_millis(1),
};

fn channel(fake: &FakeMd301) -> Channel {
    Channel::new(
        Box::new(fake.clone()),
        &asus::PROART_MD301,
        asus::Link::Wired,
        FAST,
    )
}

/// The simulated mouse as it is on Bluetooth: requests without a report id, and only the
/// last reply, cut to 20 bytes, readable until the next request.
struct FakeService {
    mouse: FakeMd301,
    reply: Mutex<Vec<u8>>,
}

impl asus::bluetooth::Service for FakeService {
    fn request(&self, bytes: &[u8]) -> Result<(), LinkError> {
        assert_eq!(bytes.len(), 64, "sent without the report id");
        let framed: Vec<u8> = std::iter::once(0).chain(bytes.iter().copied()).collect();
        crate::Transport::write(&self.mouse, &framed)?;
        if let Some(last) = self.mouse.lock().take_waiting().last() {
            *self.reply.lock().expect("no test panicked holding it") = last[..20].to_vec();
        }
        Ok(())
    }

    fn reply(&self) -> Result<Vec<u8>, LinkError> {
        Ok(self
            .reply
            .lock()
            .expect("no test panicked holding it")
            .clone())
    }
}

fn over_bluetooth(fake: &FakeMd301) -> Channel {
    let service = FakeService {
        mouse: fake.clone(),
        reply: Mutex::default(),
    };
    Channel::new(
        Box::new(asus::bluetooth::OverBluetooth(service)),
        &asus::PROART_MD301,
        asus::Link::Bluetooth,
        FAST,
    )
}

#[test]
fn over_bluetooth_the_settings_read_and_change_as_on_the_receiver() {
    let fake = FakeMd301::default();
    let mut channel = over_bluetooth(&fake);
    assert_eq!(channel.read(), Ok(as_read()));
    let changed = channel
        .apply(Change::PollingRate(500))
        .expect("the change sticks");
    assert_eq!(changed.polling_hz, 500);
    assert_eq!(fake.state().saves, 1);
}

#[test]
fn over_bluetooth_the_last_requests_reply_is_not_taken_for_the_next() {
    let fake = FakeMd301::default();
    let mut channel = over_bluetooth(&fake);
    channel.read().expect("a first read");
    let before = fake.state().requests.len();
    fake.lock().lose_replies = 1;
    assert_eq!(channel.read(), Ok(as_read()));
    let asked = &fake.state().requests[before..];
    assert_eq!(
        asked[0][..3],
        asked[1][..3],
        "the lost reply's request was asked again, not answered by the stale reply"
    );
}

/// The settings the simulated mouse starts with: the real one's.
fn as_read() -> Settings {
    Settings {
        dpi_presets: vec![1200, 1600, 2400],
        active_preset: 1,
        polling_hz: 1000,
        debounce_ms: Some(12),
        profile: 1,
        battery: Some(Battery {
            percent: 52,
            charging: false,
        }),
        sleep: Some(Sleep::Minutes(3)),
        bindings: vec![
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
        wheel: None,
    }
}

fn heads(requests: &[Report]) -> Vec<[u8; 3]> {
    requests
        .iter()
        .map(|request| [request[0], request[1], request[2]])
        .collect()
}

#[test]
fn settings_read_back_as_the_mouse_reports_them() {
    let fake = FakeMd301::default();
    assert_eq!(channel(&fake).read(), Ok(as_read()));
    assert_eq!(
        heads(&fake.state().requests),
        [
            [0x12, 0x04, 0x00],
            [0x12, 0x00, 0x00],
            [0x12, 0x07, 0x00],
            [0x12, 0x05, 0x00],
            [0x12, 0x05, 0x01]
        ],
        "settings, profile, power, then both binding groups"
    );
}

#[test]
fn every_change_is_written_saved_and_confirmed() {
    let changes = [
        Change::DpiPreset {
            preset: 0,
            dpi: 800,
        },
        Change::DpiPreset {
            preset: 2,
            dpi: 8000,
        },
        Change::ActivePreset(0),
        Change::PollingRate(125),
        Change::PollingRate(500),
        Change::Debounce(12),
        Change::Debounce(32),
        Change::Profile(3),
        Change::Sleep(Sleep::Minutes(1)),
        Change::Sleep(Sleep::Never),
        Change::Binding {
            control: "Back",
            action: DEVICE_ACTION_DISABLED,
        },
        Change::Binding {
            control: "DPI",
            action: 0x00f0,
        },
        Change::ResetBindings,
    ];
    for change in changes {
        let fake = FakeMd301::default();
        let settings = channel(&fake)
            .apply(change)
            .unwrap_or_else(|error| panic!("{change:?}: {error}"));
        assert!(
            asus::settings::confirms(&change, &settings, &asus::PROART_MD301.settings),
            "{change:?} shows in the settings read back"
        );
        assert_eq!(fake.state().saves, 1, "{change:?} is saved once");
    }
}

#[test]
fn a_change_lands_in_the_right_field() {
    let fake = FakeMd301::default();
    let mut channel = channel(&fake);
    channel
        .apply(Change::DpiPreset {
            preset: 2,
            dpi: 2450,
        })
        .unwrap();
    channel.apply(Change::PollingRate(250)).unwrap();
    channel.apply(Change::Debounce(16)).unwrap();
    let state = fake.state();
    assert_eq!(
        state.dpi[..3],
        [0x17, 0x1f, 0x30],
        "only preset 3 moved, to 2450 / 50 - 1"
    );
    assert_eq!(state.polling, 1, "250 Hz is index 1");
    assert_eq!(state.debounce, 1, "16 ms is raw 1 on the MD301");
}

#[test]
fn the_side_wheel_is_remapped_in_its_own_group() {
    let fake = FakeMd301::default();
    channel(&fake)
        .apply(Change::Binding {
            control: "Side wheel up",
            action: 0x00f6,
        })
        .unwrap();
    let state = fake.state();
    assert_eq!(state.bindings[1][6], 0x00f6);
    assert_eq!(
        state.bindings[1][7], 0x01ef,
        "the other direction is untouched"
    );
    assert_eq!(state.bindings[0], FakeMd301::default().state().bindings[0]);
}

#[test]
fn the_sleep_write_keeps_the_other_power_settings() {
    let fake = FakeMd301::with(|mouse| {
        mouse.low_battery = 0x1e;
        mouse.battery_type = 0x01;
        mouse.full_charge_effect = 0x02;
    });
    channel(&fake).apply(Change::Sleep(Sleep::Never)).unwrap();
    let state = fake.state();
    assert_eq!(state.sleep, 0xff);
    assert_eq!(
        (
            state.low_battery,
            state.battery_type,
            state.full_charge_effect
        ),
        (0x1e, 0x01, 0x02)
    );
}

#[test]
fn the_sleep_write_reads_the_power_settings_fresh() {
    let fake = FakeMd301::default();
    let mut channel = channel(&fake);
    channel.read().unwrap();
    // Changed meanwhile by the mouse itself or another app.
    fake.lock().battery_type = 0x02;
    channel.apply(Change::Sleep(Sleep::Minutes(5))).unwrap();
    assert_eq!(
        fake.state().battery_type,
        0x02,
        "not the value read earlier"
    );
}

#[test]
fn a_lost_reply_is_asked_for_again() {
    let fake = FakeMd301::with(|mouse| mouse.lose_replies = 2);
    assert_eq!(channel(&fake).read(), Ok(as_read()));
    let requests = heads(&fake.state().requests);
    assert_eq!(
        requests[..3],
        [[0x12, 0x04, 0x00]; 3],
        "asked three times, answered the third"
    );
}

#[test]
fn a_silent_mouse_is_asked_three_times_and_then_reported() {
    let fake = FakeMd301::with(|mouse| mouse.asleep = true);
    assert_eq!(channel(&fake).read(), Err(DeviceError::NoAnswer));
    assert_eq!(fake.state().requests.len(), 3);
}

#[test]
fn a_refusing_mouse_is_reported_as_asleep() {
    let fake = FakeMd301::with(|mouse| mouse.refuses = true);
    assert_eq!(channel(&fake).read(), Err(DeviceError::Refused));
    assert_eq!(
        fake.state().requests.len(),
        3,
        "a refusal is asked again too"
    );
}

#[test]
fn a_change_whose_confirmation_is_lost_is_never_called_unchanged() {
    let fake = FakeMd301::with(|mouse| mouse.silent_after_write = true);
    let error = channel(&fake).apply(Change::Debounce(16)).unwrap_err();
    assert!(matches!(error, DeviceError::Unconfirmed(_)), "{error}");
    assert_eq!(fake.state().debounce, 1, "the mouse did take it");
}

#[test]
fn a_change_that_never_left_says_nothing_about_being_sent() {
    let fake = FakeMd301::with(|mouse| mouse.asleep = true);
    assert_eq!(
        channel(&fake).apply(Change::PollingRate(500)),
        Err(DeviceError::NoAnswer)
    );
}

#[test]
fn a_mouse_that_ignores_a_write_is_caught_by_the_read_back() {
    let fake = FakeMd301::with(|mouse| mouse.ignores_writes = true);
    assert_eq!(
        channel(&fake).apply(Change::PollingRate(500)),
        Err(DeviceError::NotKept)
    );
}

#[test]
fn a_stale_reply_is_not_taken_for_the_answer() {
    let fake = FakeMd301::default();
    let mut old = fake
        .state()
        .reply_to(&request(&[0x12, 0x04, 0x00]))
        .unwrap();
    old[12] = 0x00;
    fake.lock().queue(old);
    assert_eq!(
        channel(&fake).read().unwrap().polling_hz,
        1000,
        "not the queued 125 Hz"
    );
}

#[test]
fn reports_arriving_in_between_are_skipped() {
    let fake = FakeMd301::with(|mouse| mouse.noise = true);
    assert_eq!(channel(&fake).read(), Ok(as_read()));
}

#[test]
fn values_the_mouse_does_not_offer_are_never_sent() {
    for change in [
        Change::DpiPreset {
            preset: 0,
            dpi: 8050,
        },
        Change::DpiPreset {
            preset: 0,
            dpi: 1225,
        },
        Change::PollingRate(2000),
        Change::Debounce(8),
        Change::Profile(0),
        Change::Sleep(Sleep::Minutes(4)),
        Change::Binding {
            control: "Left",
            action: DEVICE_ACTION_DISABLED,
        },
    ] {
        let fake = FakeMd301::default();
        assert!(channel(&fake).apply(change).is_err(), "{change:?}");
        let writes = fake
            .state()
            .requests
            .iter()
            .filter(|request| request[0] != 0x12)
            .count();
        assert_eq!(writes, 0, "{change:?} wrote nothing");
    }
}

#[test]
fn restoring_the_buttons_never_touches_left_click() {
    let fake = FakeMd301::with(|mouse| {
        mouse.bindings = [[DEVICE_ACTION_DISABLED; 8], [DEVICE_ACTION_DISABLED; 8]];
    });
    channel(&fake).apply(Change::ResetBindings).unwrap();
    let state = fake.state();
    assert_eq!(
        state.bindings[0][0], DEVICE_ACTION_DISABLED,
        "Left is never written"
    );
    assert_eq!(
        state.bindings[0][1..],
        [0x01f1, 0x01f2, 0x01e4, 0x01e5, 0x01e6, 0x01e8, 0x01e9]
    );
    assert_eq!(state.bindings[1][6..], [0x01ee, 0x01ef]);
}

fn request(bytes: &[u8]) -> Report {
    let mut report = [0; 64];
    report[..bytes.len()].copy_from_slice(bytes);
    report
}

/// The settings thread, driven through its inputs as the devices thread drives it.
struct Thread {
    inputs: Sender<SettingsInput>,
    events: Receiver<DeviceEvent>,
}

/// The device the settings tests attach.
const ID: &str = "ASUS:ProArt Mouse MD301";

impl Thread {
    fn start() -> Self {
        Self::reading_every(crate::REFRESH)
    }

    fn reading_every(refresh: Duration) -> Self {
        let (inputs, receiver) = mpsc::channel();
        let (sender, events) = mpsc::channel();
        thread::spawn(move || run_settings(&receiver, &sender, refresh));
        Self { inputs, events }
    }

    fn send(&self, input: SettingsInput) {
        self.inputs.send(input).unwrap();
    }

    fn attach(&self, fake: &FakeMd301) {
        self.send(SettingsInput::Attach(
            ID.to_owned(),
            Box::new(Channel::new(
                Box::new(fake.clone()),
                &asus::PROART_MD301,
                asus::Link::Wired,
                FAST,
            )),
        ));
    }

    fn next(&self) -> Option<DeviceEvent> {
        self.events.recv_timeout(Duration::from_secs(2)).ok()
    }

    fn quiet(&self) -> bool {
        self.events
            .recv_timeout(Duration::from_millis(300))
            .is_err()
    }
}

/// The simulated mouse with the controls turned off as on the real one:
/// Forward, DPI and the side wheel.
fn turned_off(mouse: &mut crate::fake::State) {
    mouse.bindings[0][4] = DEVICE_ACTION_DISABLED;
    mouse.bindings[0][5] = DEVICE_ACTION_DISABLED;
    mouse.bindings[1][6] = DEVICE_ACTION_DISABLED;
    mouse.bindings[1][7] = DEVICE_ACTION_DISABLED;
}

/// The MD301's controls by name, one bit each.
fn bits(names: &[&str]) -> u16 {
    asus::PROART_MD301
        .info()
        .controls
        .iter()
        .filter(|control| names.contains(&control.name))
        .fold(0, |bits, control| bits | control.bit)
}

/// Attaches the simulated mouse as on Bluetooth and takes its description and settings.
fn attached_over_bluetooth(thread: &Thread, fake: &FakeMd301) -> DeviceInfo {
    thread.send(SettingsInput::Attach(
        ID.to_owned(),
        Box::new(over_bluetooth(fake)),
    ));
    let Some(DeviceEvent::Connected(info)) = thread.next() else {
        panic!("described before its settings are reported");
    };
    assert!(matches!(thread.next(), Some(DeviceEvent::Settings(..))));
    info
}

#[test]
fn on_bluetooth_turned_off_controls_get_spare_keys_only_once_bound() {
    let thread = Thread::start();
    let fake = FakeMd301::with(turned_off);
    let info = attached_over_bluetooth(&thread, &fake);
    let names: Vec<&str> = info.controls.iter().map(|control| control.name).collect();
    assert!(
        names.contains(&"DPI") && names.contains(&"Forward"),
        "offered to bind"
    );
    assert_eq!(
        fake.state().saves,
        0,
        "nothing written before Musubi says what it binds"
    );

    thread.send(SettingsInput::Bind(ID.to_owned(), 0));
    assert!(thread.quiet(), "nothing bound: nothing to switch");
    assert_eq!(fake.state().saves, 0);

    thread.send(SettingsInput::Bind(
        ID.to_owned(),
        bits(&["DPI", "Forward"]),
    ));
    let Some(DeviceEvent::Settings(_, settings)) = thread.next() else {
        panic!("read again to adapt");
    };
    assert!(settings.bindings.contains(&("DPI", 0x6f)));
    assert_eq!(fake.state().bindings[0][5], 0x6f, "kept in the mouse");
    assert_eq!(
        fake.state().bindings[1][6],
        DEVICE_ACTION_DISABLED,
        "the side wheel is not bound"
    );
    assert_eq!(fake.state().saves, 1, "both switches saved at once");

    thread.send(SettingsInput::Bind(ID.to_owned(), 0));
    assert!(matches!(thread.next(), Some(DeviceEvent::Settings(..))));
    assert_eq!(
        fake.state().bindings[0][5],
        DEVICE_ACTION_DISABLED,
        "unbound: off again"
    );
}

#[test]
fn a_control_turned_off_again_after_a_switch_is_switched_again() {
    let thread = Thread::start();
    let fake = FakeMd301::with(turned_off);
    attached_over_bluetooth(&thread, &fake);
    thread.send(SettingsInput::Bind(ID.to_owned(), bits(&["DPI"])));
    assert!(matches!(thread.next(), Some(DeviceEvent::Settings(..))));
    assert_eq!(fake.state().bindings[0][5], 0x6f);
    fake.lock().bindings[0][5] = DEVICE_ACTION_DISABLED;
    thread.send(SettingsInput::Read(ID.to_owned()));
    assert!(matches!(thread.next(), Some(DeviceEvent::Settings(..))));
    assert_eq!(
        fake.state().bindings[0][5],
        0x6f,
        "the same switch, made again"
    );
}

#[test]
fn quitting_turns_the_spare_keys_off_again() {
    let thread = Thread::start();
    let fake = FakeMd301::with(turned_off);
    attached_over_bluetooth(&thread, &fake);
    thread.send(SettingsInput::Bind(ID.to_owned(), bits(&["DPI"])));
    assert!(matches!(thread.next(), Some(DeviceEvent::Settings(..))));
    let (done, released) = mpsc::channel();
    thread.send(SettingsInput::Release(done));
    released
        .recv_timeout(Duration::from_secs(2))
        .expect("released");
    assert_eq!(fake.state().bindings[0][5], DEVICE_ACTION_DISABLED);
    assert_eq!(fake.state().saves, 2, "saved, so it lasts past power-off");
}

#[test]
fn back_on_the_receiver_the_spare_keys_are_turned_off_again() {
    let thread = Thread::start();
    let fake = FakeMd301::with(|mouse| {
        turned_off(mouse);
        mouse.bindings[0][5] = 0x6f;
        mouse.bindings[0][4] = 0x6e;
    });
    thread.attach(&fake);
    let Some(DeviceEvent::Settings(_, settings)) = thread.next() else {
        panic!("its settings, with no new description: the wired one never changes");
    };
    assert!(settings.bindings.contains(&("DPI", DEVICE_ACTION_DISABLED)));
    assert!(
        settings
            .bindings
            .contains(&("Forward", DEVICE_ACTION_DISABLED))
    );
    assert_eq!(fake.state().bindings[0][5], DEVICE_ACTION_DISABLED);
}

#[test]
fn a_switch_the_mouse_does_not_keep_is_not_written_on_every_read() {
    let thread = Thread::start();
    let fake = FakeMd301::with(|mouse| {
        turned_off(mouse);
        mouse.ignores_writes = true;
    });
    attached_over_bluetooth(&thread, &fake);
    thread.send(SettingsInput::Bind(ID.to_owned(), bits(&["DPI"])));
    assert!(matches!(thread.next(), Some(DeviceEvent::Settings(..))));
    assert_eq!(
        fake.state().bindings[0][5],
        DEVICE_ACTION_DISABLED,
        "not kept"
    );
    let sent = fake.state().requests.len();
    thread.send(SettingsInput::Read(ID.to_owned()));
    assert!(matches!(thread.next(), Some(DeviceEvent::Settings(..))));
    let reads = fake.state().requests[sent..]
        .iter()
        .all(|request| request[0] == 0x12);
    assert!(reads, "only read again, never written");
}

#[test]
fn attaching_reads_the_mouse_at_once() {
    let thread = Thread::start();
    thread.attach(&FakeMd301::default());
    assert_eq!(
        thread.next(),
        Some(DeviceEvent::Settings(ID.to_owned(), as_read()))
    );
}

#[test]
fn a_mouse_asleep_at_attach_is_read_once_it_wakes() {
    let thread = Thread::start();
    let fake = FakeMd301::with(|mouse| mouse.asleep = true);
    thread.attach(&fake);
    assert!(matches!(
        thread.next(),
        Some(DeviceEvent::SettingsFailed(_, _))
    ));
    fake.lock().asleep = false;
    thread.send(SettingsInput::Awake(ID.to_owned()));
    assert_eq!(
        thread.next(),
        Some(DeviceEvent::Settings(ID.to_owned(), as_read()))
    );
}

#[test]
fn waking_while_still_asleep_fails_quietly() {
    let thread = Thread::start();
    let fake = FakeMd301::with(|mouse| mouse.asleep = true);
    thread.attach(&fake);
    thread.next();
    thread.send(SettingsInput::Awake(ID.to_owned()));
    assert!(
        thread.quiet(),
        "a read nobody asked for does not report its failure"
    );
}

#[test]
fn an_awake_hint_does_nothing_when_the_settings_are_current() {
    let thread = Thread::start();
    let fake = FakeMd301::default();
    thread.attach(&fake);
    thread.next();
    let before = fake.state().requests.len();
    thread.send(SettingsInput::Awake(ID.to_owned()));
    assert!(thread.quiet());
    assert_eq!(fake.state().requests.len(), before, "nothing was asked");
}

#[test]
fn a_change_comes_back_as_the_new_settings() {
    let thread = Thread::start();
    thread.attach(&FakeMd301::default());
    thread.next();
    thread.send(SettingsInput::Apply(
        ID.to_owned(),
        Change::PollingRate(500),
    ));
    match thread.next() {
        Some(DeviceEvent::Settings(_, settings)) => assert_eq!(settings.polling_hz, 500),
        other => panic!("expected the new settings, got {other:?}"),
    }
}

#[test]
fn without_a_mouse_a_change_is_refused_and_a_read_is_ignored() {
    let thread = Thread::start();
    thread.send(SettingsInput::Read(ID.to_owned()));
    assert!(thread.quiet());
    thread.send(SettingsInput::Apply(
        ID.to_owned(),
        Change::PollingRate(500),
    ));
    assert_eq!(
        thread.next(),
        Some(DeviceEvent::SettingsFailed(
            ID.to_owned(),
            DeviceError::NotConnected
        ))
    );
}

#[test]
fn after_detaching_the_mouse_is_forgotten() {
    let thread = Thread::start();
    let fake = FakeMd301::default();
    thread.attach(&fake);
    thread.next();
    thread.send(SettingsInput::Detach(ID.to_owned()));
    thread.send(SettingsInput::Apply(
        ID.to_owned(),
        Change::PollingRate(500),
    ));
    assert!(matches!(
        thread.next(),
        Some(DeviceEvent::SettingsFailed(_, _))
    ));
    assert_eq!(
        fake.state().polling,
        3,
        "the detached mouse was not written"
    );
}

fn collection(
    vendor: u16,
    product: u16,
    usage_page: u16,
    usage: u16,
    served: bool,
    name: &str,
) -> Collection {
    Collection {
        vendor,
        product,
        usage_page,
        usage,
        served,
        name: name.to_owned(),
    }
}

#[test]
fn any_mouse_is_for_mice_no_driver_here_reads() {
    let seen = [
        // The ProArt's receiver: its mouse collection is served through its sibling.
        collection(0x0b05, 0x1cd3, 0x01, 0x02, false, "ProArt Mouse MD301"),
        collection(0x0b05, 0x1cd3, 0xff01, 0x01, true, "ProArt Mouse MD301"),
        // The trackpad, and a sensor with no vendor.
        collection(
            0x05ac,
            0x0343,
            0x01,
            0x02,
            false,
            "Apple Internal Keyboard / Trackpad",
        ),
        collection(0x0000, 0x0000, 0x01, 0x02, false, "SPU"),
        // A keyboard of a mouse-less brand.
        collection(0x1234, 0x0001, 0x01, 0x06, false, "Keyboard"),
    ];
    assert!(unserved_mice(&seen).is_empty());
    let mut plugged = seen.into_iter().collect::<Vec<_>>();
    plugged.push(collection(
        0x1532,
        0x0099,
        0x01,
        0x02,
        false,
        "Razer Basilisk",
    ));
    assert_eq!(
        unserved_mice(&plugged).into_iter().collect::<Vec<_>>(),
        ["Razer Basilisk"]
    );
}

#[test]
#[ignore = "lists the mice plugged into this computer"]
fn list_the_mice_any_mouse_would_read_here() {
    let api = hidapi::HidApi::new().expect("HID");
    eprintln!("{:?}", other_mice(api.device_list()));
}

/// A mouse's buttons collection that says what it is given, then goes away.
struct Unplugged(Mutex<Vec<Vec<u8>>>);

impl Transport for Unplugged {
    fn write(&self, data: &[u8]) -> Result<usize, LinkError> {
        Ok(data.len())
    }

    fn read_timeout(&self, buffer: &mut [u8], _timeout_ms: i32) -> Result<usize, LinkError> {
        let report = self
            .0
            .lock()
            .unwrap()
            .pop()
            .ok_or_else(|| LinkError::new("gone"))?;
        buffer[..report.len()].copy_from_slice(&report);
        Ok(report.len())
    }
}

/// The MD301 read on its receiver and its cable at once, as while it charges.
struct TwoWays {
    open: Arc<Mutex<Open>>,
    left_on_another: Arc<Mutex<HashSet<String>>>,
    on_bluetooth: Arc<Mutex<HashSet<String>>>,
    said: Receiver<DeviceEvent>,
    events: Sender<DeviceEvent>,
}

impl TwoWays {
    fn new() -> Self {
        let (events, said) = mpsc::channel();
        Self {
            open: Arc::default(),
            left_on_another: Arc::default(),
            on_bluetooth: Arc::default(),
            said,
            events,
        }
    }

    fn reader(&self, path: &CStr) -> Reader {
        Reader {
            id: ID.to_owned(),
            on_bluetooth: Arc::clone(&self.on_bluetooth),
            events: self.events.clone(),
            settings: SettingsHandle {
                inputs: mpsc::channel().0,
                routes: Arc::default(),
            },
            place: Place::take(&self.open, path, ID).expect("a free path"),
            left_on_another: Arc::clone(&self.left_on_another),
            listening: Arc::new(AtomicBool::new(true)),
        }
    }
}

fn unplug(reader: Reader) {
    reader.serve(&Unplugged(Mutex::default()), &asus::PROART_MD301);
}

#[test]
fn a_cable_unplugged_leaves_the_mouse_on_its_receiver() {
    let ways = TwoWays::new();
    let receiver = ways.reader(c"receiver");
    let cable = ways.reader(c"cable");
    unplug(cable);
    assert_eq!(
        ways.said.try_iter().collect::<Vec<_>>(),
        [DeviceEvent::Buttons(ID.to_owned(), 0)],
        "what it held is let go, and the mouse is not gone"
    );
    assert!(ways.left_on_another.lock().unwrap().contains(ID));
    assert!(
        Place::take(&ways.open, c"cable", ID).is_some(),
        "free to be plugged in again"
    );

    unplug(receiver);
    assert_eq!(
        ways.said.try_iter().collect::<Vec<_>>(),
        [DeviceEvent::Disconnected(ID.to_owned())]
    );
}

#[test]
fn a_reader_that_never_starts_frees_its_path() {
    let ways = TwoWays::new();
    drop(ways.reader(c"receiver"));
    assert!(ways.open.lock().unwrap().is_empty());
}

#[test]
fn a_mouse_in_use_is_still_read_again_in_time() {
    let fake = FakeMd301::default();
    let thread = Thread::reading_every(Duration::from_millis(200));
    thread.attach(&fake);
    assert!(matches!(thread.next(), Some(DeviceEvent::Settings(..))));
    let started = Instant::now();
    let mut read = 0;
    while started.elapsed() < Duration::from_secs(1) {
        // Presses, each sooner than the next reading is due.
        thread.send(SettingsInput::Awake(ID.to_owned()));
        if let Ok(DeviceEvent::Settings(..)) = thread.events.recv_timeout(Duration::from_millis(20))
        {
            read += 1;
        }
    }
    assert!(read >= 2, "read again {read} times");
}
