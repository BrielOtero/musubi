//! macOS: keys, clicks and notches through CoreGraphics, transport keys through
//! MediaRemote, views through Mission Control.

use std::{
    collections::BTreeMap,
    ffi::c_void,
    path::Path,
    process::Command,
    sync::{Mutex, OnceLock, PoisonError},
};

use crate::system_shortcuts::{self, Shortcut};
use musubi_core::{Action, MouseButton, Os, Point, ScrollDirection, Step, SystemAction};
use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};
use objc2_core_foundation::{CFRetained, CGPoint};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventTapLocation, CGEventType, CGMouseButton,
    CGPreflightPostEventAccess, CGRequestPostEventAccess,
};
use objc2_foundation::NSPoint;

use crate::keymap;

/// Keycodes held down, counted, so a modifier two held actions share goes up with the last.
static HELD: Mutex<BTreeMap<u16, u32>> = Mutex::new(BTreeMap::new());

pub fn allowed() -> bool {
    CGPreflightPostEventAccess()
}

pub fn prepare() -> bool {
    CGPreflightPostEventAccess() || CGRequestPostEventAccess()
}

pub fn pointer() -> Option<Point> {
    let event = CGEvent::new(None)?;
    let location = CGEvent::location(Some(&event));
    Some((location.x, location.y))
}

pub fn execute(step: Step) {
    let (action, down) = match step {
        Step::Press(action) => (action, true),
        Step::Release(action) => (action, false),
        Step::Glide(frame) => return crate::dock_swipe::post(frame),
    };
    match action {
        Action::Key { usage, modifiers } => key(usage, modifiers, down),
        Action::Media(usage) => media(usage, down),
        Action::Click(button) => click(button, down),
        Action::Scroll(direction) if down => notch(direction),
        Action::Command(command) => {
            let (usage, modifiers) = command.keys(Os::Mac);
            key(usage, modifiers, down);
        }
        Action::System(action) if down => system(action),
        Action::System(_) => {}
        Action::Scroll(_) => {}
    }
}

fn key(usage: u8, modifiers: u8, down: bool) {
    let Some(code) = keymap::key(usage) else {
        tracing::warn!(usage, "no Mac key for this usage");
        return;
    };
    let mut order: Vec<u16> = keymap::MODIFIERS
        .iter()
        .filter(|(bit, ..)| modifiers & bit != 0)
        .map(|&(_, code, _)| code)
        .collect();
    order.push(code);
    if !down {
        order.reverse();
    }
    let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
    for code in order {
        let count = held.entry(code).or_default();
        let changes = if down {
            *count += 1;
            *count == 1
        } else {
            *count = count.saturating_sub(1);
            *count == 0
        };
        if *count == 0 {
            held.remove(&code);
        }
        if !changes {
            continue;
        }
        let Some(event) = key_event(code, down) else {
            continue;
        };
        // Shortcut matchers (RegisterEventHotKey, the system's own) read the modifiers from
        // each event's flags, not from the modifier keys posted before it.
        let own = CGEvent::flags(Some(&event)).0 & !keymap::MODIFIER_FLAGS;
        let held_flags = keymap::MODIFIERS
            .iter()
            .filter(|(_, code, _)| held.contains_key(code))
            .fold(0, |flags, &(_, _, flag)| flags | flag);
        CGEvent::set_flags(Some(&event), CGEventFlags(own | held_flags));
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event));
    }
}

/// A key event marked as Musubi's, or a bare F13 or F16 to F20 pressed for an action would be
/// taken for a mouse's spare key.
fn key_event(code: u16, down: bool) -> Option<CFRetained<CGEvent>> {
    let event = CGEvent::new_keyboard_event(None, code, down);
    match &event {
        Some(event) => mark_ours(event),
        None => tracing::warn!("macOS did not create the key event"),
    }
    event
}

/// HID consumer usages: play/pause, scan next, scan previous, stop, volume up, volume
/// down, mute.
const PLAY_PAUSE: u16 = 0xcd;
const NEXT: u16 = 0xb5;
const PREVIOUS: u16 = 0xb6;
const STOP: u16 = 0xb7;
const VOLUME_UP: u16 = 0xe9;
const VOLUME_DOWN: u16 = 0xea;
const MUTE: u16 = 0xe2;

fn media(usage: u16, down: bool) {
    // Transport keys go to the Now Playing app through MediaRemote, so they reach the
    // player even when another app is focused.
    let command = match usage {
        PLAY_PAUSE => Some(MR_TOGGLE_PLAY_PAUSE),
        NEXT => Some(MR_NEXT_TRACK),
        PREVIOUS => Some(MR_PREVIOUS_TRACK),
        STOP => Some(MR_STOP),
        _ => None,
    };
    if let Some(command) = command {
        if down {
            match media_remote() {
                Some(send) => {
                    // SAFETY: MRMediaRemoteSendCommand takes a command and an optional
                    // options dictionary; null is no options.
                    unsafe { send(command, std::ptr::null()) };
                }
                None => tracing::warn!("MediaRemote is missing; the media key was not sent"),
            }
        }
        return;
    }
    let key = match usage {
        VOLUME_UP => NX_KEYTYPE_SOUND_UP,
        VOLUME_DOWN => NX_KEYTYPE_SOUND_DOWN,
        MUTE => NX_KEYTYPE_MUTE,
        _ => {
            tracing::warn!(usage, "Musubi cannot press this media key on macOS");
            return;
        }
    };
    system_key(key, down);
}

/// `NX_KEYTYPE_*` (IOKit's ev_keymap.h): volume keys posted this way show the system's
/// volume HUD, which a plain key event does not.
const NX_KEYTYPE_SOUND_UP: i64 = 0;
const NX_KEYTYPE_SOUND_DOWN: i64 = 1;
const NX_KEYTYPE_MUTE: i64 = 7;
/// `NX_SUBTYPE_AUX_CONTROL_BUTTONS` (IOKit's IOLLEvent.h).
const AUX_CONTROL_SUBTYPE: i16 = 8;

fn system_key(key: i64, down: bool) {
    let state: i64 = if down { 0x0a } else { 0x0b };
    autoreleasepool(|_| {
        let event = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
            NSEventType::SystemDefined,
            NSPoint::new(0.0, 0.0),
            NSEventModifierFlags((state << 8) as usize),
            0.0,
            0,
            None,
            AUX_CONTROL_SUBTYPE,
            ((key << 16) | (state << 8)) as isize,
            -1,
        );
        match event.as_deref().and_then(NSEvent::CGEvent) {
            Some(event) => CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event)),
            None => tracing::warn!("macOS did not create the media key event"),
        }
    });
}

/// MediaRemote's command numbers (`kMRTogglePlayPause`, `kMRStop`, `kMRNextTrack`,
/// `kMRPreviousTrack`): a private framework, so they come from its public reverse
/// engineering rather than a header.
const MR_TOGGLE_PLAY_PAUSE: u32 = 2;
const MR_STOP: u32 = 3;
const MR_NEXT_TRACK: u32 = 4;
const MR_PREVIOUS_TRACK: u32 = 5;

type SendCommand = unsafe extern "C" fn(command: u32, options: *const c_void) -> bool;

fn media_remote() -> Option<SendCommand> {
    static SEND: OnceLock<Option<SendCommand>> = OnceLock::new();
    *SEND.get_or_init(|| {
        let path = c"/System/Library/PrivateFrameworks/MediaRemote.framework/MediaRemote";
        // SAFETY: the path is a NUL-terminated literal; the handle is kept for the process.
        let handle = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_LAZY) };
        if handle.is_null() {
            return None;
        }
        // SAFETY: the handle was just opened and is never closed.
        let symbol = unsafe { libc::dlsym(handle, c"MRMediaRemoteSendCommand".as_ptr()) };
        // SAFETY: MediaRemote exports this C function with `SendCommand`'s signature, and a
        // function pointer is pointer-sized.
        (!symbol.is_null())
            .then(|| unsafe { std::mem::transmute::<*mut c_void, SendCommand>(symbol) })
    })
}

/// Mission Control's own app opens each of its views: no argument for all windows, `2` for
/// the front app's and `1` for the desktop, whatever shortcuts are set. It goes through
/// `open`: started directly, macOS kills it (SIGKILL, measured on macOS 27.3).
fn mission_control(view: Option<&str>) {
    let mut command = Command::new("/usr/bin/open");
    command.args(["-a", "Mission Control"]);
    if let Some(view) = view {
        command.args(["--args", view]);
    }
    launch(&mut command);
}

const APPS: &str = "/System/Applications/Apps.app";

/// What shows every app: Apps from macOS 26, at `apps`, and Launchpad before it.
fn all_apps(apps: &Path) -> &'static str {
    if apps.exists() { "Apps" } else { "Launchpad" }
}

fn system(action: SystemAction) {
    match action {
        SystemAction::Overview => mission_control(None),
        SystemAction::AppWindows => mission_control(Some("2")),
        SystemAction::ShowDesktop => mission_control(Some("1")),
        SystemAction::Apps => {
            launch(Command::new("/usr/bin/open").args(["-a", all_apps(APPS.as_ref())]))
        }
        SystemAction::Screenshot => {
            launch(Command::new("/usr/bin/open").args(["-a", "Screenshot"]));
        }
        SystemAction::PreviousDesktop => press_system(Shortcut::PreviousDesktop),
        SystemAction::NextDesktop => press_system(Shortcut::NextDesktop),
        SystemAction::Search => press_system(Shortcut::Spotlight),
        // Lock Screen in the Apple menu: a menu's own key, so no setting turns it off.
        SystemAction::LockScreen => tap_mac_key(12, (1 << 18) | (1 << 20)),
    }
}

/// Starts a system tool and waits for it apart, so the press is not held up and the
/// finished process does not linger.
fn launch(command: &mut Command) {
    match command.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || {
                if let Ok(status) = child.wait()
                    && !status.success()
                {
                    tracing::warn!(%status, "the system's view did not open");
                }
            });
        }
        Err(error) => tracing::warn!(%error, "could not open the system's view"),
    }
}

fn press_system(shortcut: Shortcut) {
    match system_shortcuts::keys(shortcut) {
        Some(keys) => tap_mac_key(keys.code, keys.flags),
        None => tracing::info!(?shortcut, "this shortcut is off in Keyboard Shortcuts"),
    }
}

/// A key pressed and let go with `flags` on both events, which is all a system shortcut
/// reads; no modifier keys go down, so none can be left held.
fn tap_mac_key(code: u16, flags: u64) {
    for down in [true, false] {
        let Some(event) = key_event(code, down) else {
            return;
        };
        CGEvent::set_flags(Some(&event), CGEventFlags(flags));
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event));
    }
}

/// One wheel notch, posted as the wheel's own: Musubi's scrolling tap reverses and smooths
/// it like any other.
fn notch(direction: ScrollDirection) {
    let (vertical, horizontal) = match direction {
        ScrollDirection::Up => (1, 0),
        ScrollDirection::Down => (-1, 0),
        ScrollDirection::Left => (0, 1),
        ScrollDirection::Right => (0, -1),
    };
    let event = CGEvent::new_scroll_wheel_event2(
        None,
        objc2_core_graphics::CGScrollEventUnit::Line,
        2,
        vertical,
        horizontal,
        0,
    );
    match event {
        Some(event) => {
            CGEvent::set_integer_value_field(
                Some(&event),
                CGEventField::EventSourceUserData,
                crate::OURS_NOTCH,
            );
            CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event));
        }
        None => tracing::warn!("macOS did not create the scroll"),
    }
}

/// Posts an event marked as Musubi's, so its taps let it through: a button Musubi presses
/// for a binding is not taken back as a press to act on.
fn post_ours(event: &CGEvent) {
    mark_ours(event);
    CGEvent::post(CGEventTapLocation::HIDEventTap, Some(event));
}

fn mark_ours(event: &CGEvent) {
    CGEvent::set_integer_value_field(Some(event), CGEventField::EventSourceUserData, crate::OURS);
}

/// CoreGraphics numbers mouse buttons from 0 (left): 2 is the middle, 3 and 4 Back and
/// Forward.
fn click(button: MouseButton, down: bool) {
    let number = match button {
        MouseButton::Middle => 2,
        MouseButton::Back => 3,
        MouseButton::Forward => 4,
    };
    let location =
        CGEvent::new(None).map_or(CGPoint::ZERO, |event| CGEvent::location(Some(&event)));
    let kind = if down {
        CGEventType::OtherMouseDown
    } else {
        CGEventType::OtherMouseUp
    };
    match CGEvent::new_mouse_event(None, kind, location, CGMouseButton::Center) {
        Some(event) => {
            CGEvent::set_integer_value_field(
                Some(&event),
                CGEventField::MouseEventButtonNumber,
                number,
            );
            post_ours(&event);
        }
        None => tracing::warn!("macOS did not create the side-button event"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_musubi_presses_is_marked_as_its_own() {
        const F16: u16 = 0x6a;
        let event = key_event(F16, true).expect("an event");
        assert_eq!(
            CGEvent::integer_value_field(Some(&event), CGEventField::EventSourceUserData),
            crate::OURS
        );
    }

    #[test]
    fn launchpad_stands_in_where_there_is_no_apps() {
        assert_eq!(all_apps("/nowhere/Apps.app".as_ref()), "Launchpad");
        assert_eq!(all_apps("/".as_ref()), "Apps");
    }
}
