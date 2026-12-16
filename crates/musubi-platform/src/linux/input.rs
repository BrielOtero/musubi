//! Musubi's own virtual keyboard and mouse, made through uinput: the kernel delivers its keys
//! and clicks like any device's, under X11 and Wayland alike.

use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};

use evdev::{
    AttributeSet, EventType, InputEvent, KeyCode, RelativeAxisCode, uinput::VirtualDevice,
};

use crate::keymaps::linux as codes;

/// The name the virtual device shows, so Musubi's own mouse reader passes over it.
pub const NAME: &str = "Musubi";

static DEVICE: Mutex<Option<VirtualDevice>> = Mutex::new(None);
/// Each key held down, by how many actions hold it, as on the other systems.
static HELD: Mutex<Option<HashMap<u16, u32>>> = Mutex::new(None);

fn make() -> std::io::Result<VirtualDevice> {
    let mut keys = AttributeSet::<KeyCode>::new();
    for key in codes::all() {
        keys.insert(KeyCode(key));
    }
    for button in [
        codes::BUTTON_LEFT,
        codes::BUTTON_RIGHT,
        codes::BUTTON_MIDDLE,
        codes::BUTTON_SIDE,
        codes::BUTTON_EXTRA,
    ] {
        keys.insert(KeyCode(button));
    }
    let mut axes = AttributeSet::<RelativeAxisCode>::new();
    for axis in [
        codes::REL_X,
        codes::REL_Y,
        codes::REL_WHEEL,
        codes::REL_HWHEEL,
        codes::REL_WHEEL_HI_RES,
        codes::REL_HWHEEL_HI_RES,
    ] {
        axes.insert(RelativeAxisCode(axis));
    }
    VirtualDevice::builder()?
        .name(NAME)
        .with_keys(&keys)?
        .with_relative_axes(&axes)?
        .build()
}

/// Makes the device now: the desktop takes a moment to adopt a new one, so an action sent
/// straight after making it would be lost. False when uinput is closed to this user.
pub fn ready() -> bool {
    let mut device = DEVICE.lock().unwrap_or_else(PoisonError::into_inner);
    if device.is_none() {
        match make() {
            Ok(made) => *device = Some(made),
            Err(error) => {
                tracing::warn!(
                    %error,
                    "cannot make Musubi's input device: /dev/uinput needs to be writable for this user"
                );
                return false;
            }
        }
    }
    true
}

pub fn emit(events: &[(EventType, u16, i32)]) {
    if !ready() {
        return;
    }
    let events: Vec<InputEvent> = events
        .iter()
        .map(|&(kind, code, value)| InputEvent::new(kind.0, code, value))
        .collect();
    let mut device = DEVICE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(device) = device.as_mut()
        && let Err(error) = device.emit(&events)
    {
        tracing::warn!(%error, "Musubi's input device refused events");
    }
}

/// Presses or lets go of keys, counting holds so shared modifiers stay down while needed.
pub fn keys(order: &[u16], down: bool) {
    // Sent before the counts are let go, so another thread's key-up cannot overtake them.
    let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
    let held = held.get_or_insert_with(HashMap::new);
    let keys: Vec<u16> = if down {
        order.to_vec()
    } else {
        order.iter().rev().copied().collect()
    };
    let mut events = Vec::new();
    for key in keys {
        let count = held.entry(key).or_default();
        let changes = if down {
            *count += 1;
            *count == 1
        } else {
            *count = count.saturating_sub(1);
            *count == 0
        };
        if *count == 0 {
            held.remove(&key);
        }
        if changes {
            events.push((EventType::KEY, key, i32::from(down)));
        }
    }
    emit(&events);
}

pub fn tap(order: &[u16]) {
    keys(order, true);
    keys(order, false);
}

/// One notch, with the high-resolution count newer apps read: 120 to a notch.
pub fn wheel(vertical: bool, notches: i32) {
    let (axis, fine) = if vertical {
        (codes::REL_WHEEL, codes::REL_WHEEL_HI_RES)
    } else {
        (codes::REL_HWHEEL, codes::REL_HWHEEL_HI_RES)
    };
    emit(&[
        (EventType::RELATIVE, fine, notches * 120),
        (EventType::RELATIVE, axis, notches),
    ]);
}

pub fn button(code: u16, down: bool) {
    emit(&[(EventType::KEY, code, i32::from(down))]);
}
