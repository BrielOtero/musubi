//! The client against a simulated Bolt receiver (`fake`), in the exchanges the ported
//! driver's tests script, plus diversion and its events, which that driver never uses.

use std::time::{Duration, Instant};

use super::{
    Transport,
    client::{Client, Event, Paired, Timing},
    controls::{Diversion, cid},
    detect::{BOLT_RECEIVER, VENDOR, collection},
    fake::{BATTERY_INDEX, CONTROLS_INDEX, DPI_INDEX, FakeBolt, NAME_INDEX, SLOT, long},
    features::{Battery, Charge, Identity, Link, feature},
    frame::{Error, Message},
};

const FAST: Timing = Timing {
    reply: Duration::from_millis(30),
    probe: Duration::from_millis(10),
};

fn client(fake: &FakeBolt) -> Client<FakeBolt> {
    Client::with_timing(fake.clone(), FAST)
}

/// The first `length` bytes of every request sent.
fn heads(fake: &FakeBolt, length: usize) -> Vec<Vec<u8>> {
    fake.state()
        .requests
        .iter()
        .map(|request| request[..length].to_vec())
        .collect()
}

/// The requests sent to one function of a feature index on the mouse.
fn sent_to(fake: &FakeBolt, feature: u8, function: u8) -> Vec<Vec<u8>> {
    fake.state()
        .requests
        .iter()
        .filter(|request| {
            request[1] == SLOT && request[2] == feature && request[3] >> 4 == function
        })
        .cloned()
        .collect()
}

#[test]
fn a_request_goes_out_as_a_long_report_padded_to_twenty_bytes() {
    let fake = FakeBolt::default();
    assert_eq!(
        client(&fake).feature(SLOT, feature::REPROG_CONTROLS),
        Ok(Some(CONTROLS_INDEX))
    );
    let mut expected = vec![0; 20];
    expected[..6].copy_from_slice(&[0x11, 0x02, 0x00, 0x05, 0x1b, 0x04]);
    assert_eq!(fake.state().requests, [expected]);
}

#[test]
fn each_feature_is_asked_for_once_per_device() {
    let fake = FakeBolt::default();
    let mut client = client(&fake);
    for _ in 0..2 {
        assert_eq!(
            client.feature(SLOT, feature::ADJUSTABLE_DPI),
            Ok(Some(DPI_INDEX))
        );
        assert_eq!(
            client.feature(SLOT, 0x1814),
            Ok(None),
            "a missing feature is remembered too"
        );
    }
    assert_eq!(fake.state().requests.len(), 2);
    client.forget(SLOT);
    assert_eq!(
        client.feature(SLOT, feature::ADJUSTABLE_DPI),
        Ok(Some(DPI_INDEX))
    );
    assert_eq!(
        fake.state().requests.len(),
        3,
        "asked again for whatever took the slot"
    );
}

#[test]
fn the_mouse_is_found_on_its_bolt_slot_with_its_wireless_pid() {
    let fake = FakeBolt::default();
    let receiver = collection(VENDOR, BOLT_RECEIVER, 0xff00, 0x0002).expect("a HID++ collection");
    let found = client(&fake).find_devices(receiver.connection.device_indexes());
    assert_eq!(
        found,
        Ok(vec![Paired {
            index: SLOT,
            wireless_pid: Some(0xb034)
        }])
    );
    // Every slot is asked for 0x0003, and the one that answers for its identity.
    let probe = |slot| vec![0x11, slot, 0x00, 0x05, 0x00, 0x03];
    let identity = vec![0x11, SLOT, 0x02, 0x05, 0x00, 0x00];
    assert_eq!(
        heads(&fake, 6),
        [
            probe(1),
            probe(2),
            identity,
            probe(3),
            probe(4),
            probe(5),
            probe(6)
        ]
    );
}

#[test]
fn an_empty_slot_answers_with_a_receiver_error() {
    let fake = FakeBolt::default();
    let error = client(&fake).feature(0x01, feature::DEVICE_NAME);
    assert_eq!(error, Err(Error::Receiver { code: 0x08 }));
    assert!(error.is_err_and(|error| error.to_string().contains("HID++ 1.0: unknown device")));
}

#[test]
fn a_failed_write_is_a_transport_error_not_an_empty_receiver() {
    let fake = FakeBolt::with(|state| state.broken = true);
    let found = client(&fake).find_devices(&[1, 2]);
    assert!(matches!(found, Err(Error::Transport(_))), "{found:?}");
}

#[test]
fn a_silent_device_times_out_and_a_silent_receiver_holds_nothing() {
    let fake = FakeBolt::with(|state| state.silent = true);
    let mut client = client(&fake);
    let started = Instant::now();
    assert_eq!(
        client.feature(SLOT, feature::DEVICE_NAME),
        Err(Error::Timeout)
    );
    assert_eq!(client.find_devices(&[1, 2, 3]), Ok(Vec::new()));
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(
        fake.state().requests.len(),
        4,
        "a timed out request is not sent again"
    );
}

#[test]
fn the_ping_answers_with_the_protocol_version() {
    let fake = FakeBolt::default();
    assert_eq!(client(&fake).ping(SLOT), Ok((4, 5)));
    assert_eq!(heads(&fake, 8), [vec![0x11, SLOT, 0x00, 0x15, 0, 0, 0, 0]]);
}

#[test]
fn the_default_timing_holds_and_a_boxed_transport_serves() {
    assert_eq!(Timing::DEVICE.reply, Duration::from_millis(2000));
    assert_eq!(Timing::DEVICE.probe, Duration::from_millis(800));
    let boxed: Box<dyn Transport> = Box::new(FakeBolt::default());
    assert_eq!(Client::new(boxed).ping(SLOT), Ok((4, 5)));
}

#[test]
fn the_identity_names_the_product_id_per_link() {
    let fake = FakeBolt::default();
    assert_eq!(
        client(&fake).identity(SLOT),
        Ok(Some(Identity {
            links: vec![(Link::BluetoothLe, 0xb034)]
        }))
    );
}

#[test]
fn the_name_is_read_sixteen_bytes_at_a_time() {
    let fake = FakeBolt::with(|state| state.name = "MX Master 3S for Business");
    assert_eq!(
        client(&fake).name(SLOT),
        Ok("MX Master 3S for Business".to_owned())
    );
    assert_eq!(
        heads(&fake, 5)[1..],
        [
            vec![0x11, SLOT, NAME_INDEX, 0x05, 0],
            vec![0x11, SLOT, NAME_INDEX, 0x15, 0],
            vec![0x11, SLOT, NAME_INDEX, 0x15, 16],
        ]
    );
}

#[test]
fn the_battery_comes_from_0x1004() {
    let fake = FakeBolt::default();
    let battery = client(&fake).battery(SLOT);
    assert_eq!(
        battery,
        Ok(Battery {
            percent: Some(68),
            charge: Charge::Discharging
        })
    );
    assert_eq!(
        heads(&fake, 4)[1],
        [0x11, SLOT, BATTERY_INDEX, 0x15],
        "getStatus"
    );
}

#[test]
fn a_mouse_without_0x1004_reports_its_battery_through_0x1000() {
    let fake = FakeBolt::with(|state| {
        state.features.remove(&feature::UNIFIED_BATTERY);
        state
            .features
            .insert(feature::BATTERY_STATUS, BATTERY_INDEX);
        state.battery = [100, 0, 3];
    });
    let battery = client(&fake).battery(SLOT);
    assert_eq!(
        battery.map(|found| (found.percent, found.charging())),
        Ok((Some(100), false))
    );
    assert_eq!(
        heads(&fake, 4)[2],
        [0x11, SLOT, BATTERY_INDEX, 0x05],
        "getBatteryLevelStatus"
    );

    let without = FakeBolt::with(|state| {
        state.features.remove(&feature::UNIFIED_BATTERY);
    });
    assert_eq!(
        client(&without).battery(SLOT),
        Err(Error::Unsupported(feature::UNIFIED_BATTERY))
    );
}

#[test]
fn the_dpi_reads_its_options_and_current_value() {
    let fake = FakeBolt::default();
    let mut client = client(&fake);
    let options = client.dpi_options(SLOT).expect("the list decodes");
    assert_eq!(
        (options.first(), options.last(), options.len()),
        (Some(&200), Some(&8000), 157)
    );
    assert_eq!(client.dpi(SLOT), Ok(1000));
}

#[test]
fn a_dpi_change_is_written_and_read_back() {
    let fake = FakeBolt::default();
    assert_eq!(client(&fake).set_dpi(SLOT, 1600), Ok(1600));
    assert_eq!(fake.state().dpi, 1600);
    let writes = sent_to(&fake, DPI_INDEX, 3);
    assert_eq!(writes.len(), 1);
    assert_eq!(
        writes[0][..8],
        [0x11, SLOT, DPI_INDEX, 0x35, 0x00, 0x06, 0x40, 0x00]
    );
}

#[test]
fn a_dpi_the_sensor_does_not_offer_is_refused_before_writing() {
    let fake = FakeBolt::default();
    assert!(matches!(
        client(&fake).set_dpi(SLOT, 1234),
        Err(Error::Refused(_))
    ));
    assert_eq!(sent_to(&fake, DPI_INDEX, 3).len(), 0);
}

#[test]
fn a_dpi_the_mouse_does_not_keep_is_reported() {
    let fake = FakeBolt::with(|state| state.sticky = true);
    let kept = client(&fake).set_dpi(SLOT, 1600);
    assert_eq!(
        kept,
        Err(Error::NotKept(
            "the mouse kept 1000 DPI instead of 1600".to_owned()
        ))
    );
}

#[test]
fn a_rejection_names_its_reason_feature_and_function() {
    // The ported tests' rejection: [device, 0xff, feature, address, 0x02].
    let fake = FakeBolt::with(|state| state.reject = Some((DPI_INDEX, 3, 0x02)));
    let error = client(&fake).set_dpi(SLOT, 1600);
    assert_eq!(
        error,
        Err(Error::Device {
            feature: DPI_INDEX,
            function: 3,
            code: 0x02
        })
    );
    assert!(error.is_err_and(|error| {
        let text = error.to_string();
        text.contains("invalid argument") && text.contains("feature index 0x14, function 3")
    }));
}

#[test]
fn the_control_table_is_read_once_per_device() {
    let fake = FakeBolt::default();
    let mut client = client(&fake);
    let controls = client.controls(SLOT).expect("the table reads");
    assert_eq!(controls.len(), 9);
    let gesture = controls
        .iter()
        .find(|control| control.cid == cid::GESTURE)
        .expect("the gesture button");
    assert!(gesture.divertable() && gesture.diverts_movement());
    let sent = fake.state().requests.len();
    assert_eq!(client.controls(SLOT).map(|again| again.len()), Ok(9));
    assert_eq!(
        fake.state().requests.len(),
        sent,
        "the table was read again"
    );
    assert_eq!(sent_to(&fake, CONTROLS_INDEX, 1).len(), 9);
}

#[test]
fn a_control_is_diverted_and_handed_back() {
    let fake = FakeBolt::default();
    let mut client = client(&fake);
    let diverted = client.set_diversion(SLOT, cid::GESTURE, Diversion::Buttons);
    assert_eq!(
        diverted.map(|reporting| reporting.diversion()),
        Ok(Diversion::Buttons)
    );
    assert_eq!(fake.state().reporting[&cid::GESTURE], 0x0001);
    let writes = sent_to(&fake, CONTROLS_INDEX, 3);
    assert_eq!(writes.len(), 1);
    assert_eq!(
        writes[0][..9],
        [
            0x11,
            SLOT,
            CONTROLS_INDEX,
            0x35,
            0x00,
            0xc3,
            0x23,
            0x00,
            0x00
        ]
    );

    let moving = client.set_diversion(SLOT, cid::GESTURE, Diversion::ButtonsAndMovement);
    assert_eq!(moving.map(|reporting| reporting.flags), Ok(0x0011));
    let off = client.set_diversion(SLOT, cid::GESTURE, Diversion::Off);
    assert_eq!(
        off.map(|reporting| (reporting.flags, reporting.remap)),
        Ok((0, cid::GESTURE))
    );
    assert_eq!(fake.state().reporting[&cid::GESTURE], 0);
}

#[test]
fn handing_back_leaves_another_apps_persistent_diversion() {
    let fake = FakeBolt::with(|state| {
        state.reporting.insert(cid::BACK, 0x0004);
    });
    let off = client(&fake).set_diversion(SLOT, cid::BACK, Diversion::Off);
    assert_eq!(off.map(|reporting| reporting.diverted()), Ok(true));
    assert_eq!(fake.state().reporting[&cid::BACK], 0x0004);
}

#[test]
fn a_control_that_cannot_divert_is_refused_before_writing() {
    let fake = FakeBolt::default();
    let mut client = client(&fake);
    for wanted in [cid::LEFT, cid::RIGHT, 0x00e5] {
        let refused = client.set_diversion(SLOT, wanted, Diversion::Buttons);
        assert!(
            matches!(refused, Err(Error::Refused(_))),
            "0x{wanted:04X}: {refused:?}"
        );
    }
    assert_eq!(sent_to(&fake, CONTROLS_INDEX, 3).len(), 0);
}

#[test]
fn a_diversion_the_mouse_does_not_keep_is_reported() {
    let fake = FakeBolt::with(|state| state.sticky = true);
    let kept = client(&fake).set_diversion(SLOT, cid::SMART_SHIFT, Diversion::Buttons);
    assert!(matches!(kept, Err(Error::NotKept(_))), "{kept:?}");
}

#[test]
fn diverted_presses_and_movement_arrive_as_events() {
    let fake = FakeBolt::default();
    let mut client = client(&fake);
    client
        .set_diversion(SLOT, cid::GESTURE, Diversion::ButtonsAndMovement)
        .expect("diverted");
    {
        let mut state = fake.state();
        state.queue(long(SLOT, CONTROLS_INDEX, 0x00, &[0x00, 0xc3, 0x00, 0x53]));
        state.queue(long(SLOT, CONTROLS_INDEX, 0x10, &[0xff, 0xfe, 0x00, 0x05]));
        state.queue(long(SLOT, CONTROLS_INDEX, 0x00, &[]));
    }
    let mut events = Vec::new();
    while let Ok(Some(message)) = client.next_notification(0) {
        events.extend(client.event(&message));
    }
    assert_eq!(
        events,
        [
            Event::Buttons(vec![cid::GESTURE, cid::BACK]),
            Event::Movement { dx: -2, dy: 5 },
            Event::Buttons(Vec::new()),
        ]
    );
}

#[test]
fn only_the_mouses_own_events_decode() {
    let fake = FakeBolt::default();
    let mut client = client(&fake);
    let event = |client: &Client<FakeBolt>, report: Vec<u8>| {
        Message::parse(&report).and_then(|message| client.event(&message))
    };
    let press = long(SLOT, CONTROLS_INDEX, 0x00, &[0x00, 0xc3]);
    assert_eq!(
        event(&client, press.clone()),
        None,
        "the controls feature is not known yet"
    );
    client.controls(SLOT).expect("the table reads");
    assert_eq!(
        event(&client, press),
        Some(Event::Buttons(vec![cid::GESTURE]))
    );
    assert_eq!(
        event(&client, long(SLOT, CONTROLS_INDEX, 0x05, &[0x09])),
        None,
        "a reply"
    );
    assert_eq!(
        event(&client, long(0x03, CONTROLS_INDEX, 0x00, &[0x00, 0xc3])),
        None
    );
    assert_eq!(
        event(&client, long(SLOT, DPI_INDEX, 0x00, &[0x00, 0xc3])),
        None
    );
}

#[test]
fn reports_that_arrive_while_waiting_are_kept_and_not_taken_for_the_reply() {
    let fake = FakeBolt::default();
    let mut client = client(&fake);
    client
        .feature(SLOT, feature::REPROG_CONTROLS)
        .expect("the feature index");
    // A press shares function 0 with getCount, and only its software id tells them apart.
    let press = long(SLOT, CONTROLS_INDEX, 0x00, &[0x00, 0xc3]);
    let receiver = vec![0x10, SLOT, 0x41, 0x04, 0x61, 0x34, 0xb0];
    let other_device = long(0x03, CONTROLS_INDEX, 0x05, &[0x09]);
    let pointer = vec![0x02, 0x00, 0x01, 0x00, 0x00];
    fake.state().noise = vec![press, receiver, pointer, other_device];

    assert_eq!(client.controls(SLOT).map(|table| table.len()), Ok(9));

    let mut kept = Vec::new();
    while let Ok(Some(message)) = client.next_notification(0) {
        kept.push(message);
    }
    assert_eq!(
        kept.len(),
        3 * 10,
        "three HID++ reports ahead of each of ten replies"
    );
    let first: Vec<_> = kept[..3].iter().map(|message| message.device).collect();
    assert_eq!(first, [SLOT, SLOT, 0x03]);
    assert_eq!(kept[0].feature, CONTROLS_INDEX);
    assert_eq!(kept[1].feature, 0x41);
    assert_eq!(
        client.event(&kept[0]),
        Some(Event::Buttons(vec![cid::GESTURE]))
    );
}
