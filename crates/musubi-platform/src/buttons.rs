//! Any mouse's buttons, tilt and spare keys on macOS through an event tap: bound ones are
//! taken and reported, the rest and Musubi's own events pass. Needs the key-posting
//! permission.

use std::{
    ffi::c_void,
    ptr::NonNull,
    sync::{
        OnceLock,
        atomic::{AtomicPtr, AtomicU16, Ordering},
    },
    thread,
};

use musubi_core::any_mouse;
use objc2_core_foundation::{CFMachPort, CFRunLoop, kCFRunLoopCommonModes};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventTapLocation, CGEventTapOptions,
    CGEventTapPlacement, CGEventTapProxy, CGEventType,
};

use crate::{
    OURS, OURS_NOTCH,
    running::{Running, Turn},
};

/// The controls Musubi acts on, read by the tap without waiting on a lock.
static BOUND: AtomicU16 = AtomicU16::new(0);
/// The controls whose press the tap took and whose release it still takes, bound or not:
/// the engine is told only of those bound now.
static HELD: AtomicU16 = AtomicU16::new(0);
static SINK: OnceLock<Box<dyn Fn(u16) + Send + Sync>> = OnceLock::new();
/// The tap's port, for turning it back on: macOS turns off a tap that answers slowly. Set
/// once from a port that lives as long as the process.
static TAP: AtomicPtr<CFMachPort> = AtomicPtr::new(std::ptr::null_mut());
static TAPPING: Running = Running::new();

pub fn watch(on_change: impl Fn(u16) + Send + Sync + 'static) {
    let _ = SINK.set(Box::new(on_change));
}

/// Applies from the next event. The tap starts the first time a control is bound, and
/// stays: with nothing bound it lets every event through.
pub fn bind(bound: u16) {
    let before = BOUND.swap(bound, Ordering::Relaxed);
    // A control unbound while held is let go for the engine, so its action does not stay
    // held; its release is still taken, since the system never saw it go down.
    let held = HELD.load(Ordering::Relaxed);
    if held & before != held & bound {
        report(held & bound);
    }
    if bound != 0 {
        start();
    }
}

/// Starts the tap unless it runs; with nothing bound it only lets events through.
pub fn start() {
    if let Some(turn) = TAPPING.begin() {
        thread::Builder::new()
            .name("musubi-buttons".into())
            .spawn(move || run(&turn))
            .expect("the buttons thread starts");
    }
}

/// What a report of a missed button says of an event, and nothing of what is typed.
fn told(kind: CGEventType, event: &CGEvent) -> Option<String> {
    let field = |field| CGEvent::integer_value_field(Some(event), field);
    match kind {
        CGEventType::OtherMouseDown => {
            let number = field(CGEventField::MouseEventButtonNumber);
            Some(format!("the system: mouse button {number} down"))
        }
        CGEventType::KeyDown => {
            let code = field(CGEventField::KeyboardEventKeycode);
            spare_key(code)?;
            Some(format!("the system: spare key, macOS code {code:#04x}"))
        }
        CGEventType::ScrollWheel => tilt(
            field(CGEventField::ScrollWheelEventIsContinuous) != 0,
            field(CGEventField::ScrollWheelEventDeltaAxis1),
            field(CGEventField::ScrollWheelEventDeltaAxis2),
        )
        .map(|_| "the system: wheel tilted".to_owned()),
        _ => None,
    }
}

fn report(held: u16) {
    if let Some(sink) = SINK.get() {
        sink(held);
    }
}

fn run(_turn: &Turn) {
    let mask = [
        CGEventType::OtherMouseDown,
        CGEventType::OtherMouseUp,
        CGEventType::OtherMouseDragged,
        CGEventType::ScrollWheel,
        CGEventType::KeyDown,
        CGEventType::KeyUp,
    ]
    .iter()
    .fold(0u64, |mask, kind| mask | 1 << kind.0);
    // SAFETY: the callback matches CGEventTapCallBack and uses no user data.
    let tap = unsafe {
        CGEvent::tap_create(
            CGEventTapLocation::SessionEventTap,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::Default,
            mask,
            Some(on_event),
            std::ptr::null_mut(),
        )
    };
    let Some(tap) = tap else {
        tracing::warn!(
            "macOS refused the buttons tap; Musubi needs permission to control the computer"
        );
        return;
    };
    let Some(source) = CFMachPort::new_run_loop_source(None, Some(&tap), 0) else {
        return;
    };
    let Some(run_loop) = CFRunLoop::current() else {
        return;
    };
    // SAFETY: a static the framework defines for the life of the process.
    run_loop.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
    CGEvent::tap_enable(&tap, true);
    TAP.store(
        std::ptr::from_ref::<CFMachPort>(&tap).cast_mut(),
        Ordering::Release,
    );
    tracing::info!("the buttons of any mouse are now read");
    CFRunLoop::run();
}

unsafe extern "C-unwind" fn on_event(
    _proxy: CGEventTapProxy,
    kind: CGEventType,
    event: NonNull<CGEvent>,
    _user: *mut c_void,
) -> *mut CGEvent {
    if kind == CGEventType::TapDisabledByTimeout || kind == CGEventType::TapDisabledByUserInput {
        // SAFETY: set once from a port that lives as long as the process.
        if let Some(tap) = unsafe { TAP.load(Ordering::Acquire).as_ref() } {
            CGEvent::tap_enable(tap, true);
        }
        return event.as_ptr();
    }
    // SAFETY: the system passes a live event, ours to change until we return it.
    let event_ref = unsafe { event.as_ref() };
    let mark = CGEvent::integer_value_field(Some(event_ref), CGEventField::EventSourceUserData);
    if mark == OURS || mark == OURS_NOTCH {
        return event.as_ptr();
    }
    if let Some(line) = told(kind, event_ref) {
        crate::recording::note(|| line);
    }
    let bound = BOUND.load(Ordering::Relaxed);
    let taken = match kind {
        CGEventType::OtherMouseDown | CGEventType::OtherMouseUp => {
            let number =
                CGEvent::integer_value_field(Some(event_ref), CGEventField::MouseEventButtonNumber);
            any_mouse::button(number)
                .is_some_and(|bit| held(bit, kind == CGEventType::OtherMouseDown, bound))
        }
        CGEventType::KeyDown | CGEventType::KeyUp => {
            let code =
                CGEvent::integer_value_field(Some(event_ref), CGEventField::KeyboardEventKeycode);
            let repeat = CGEvent::integer_value_field(
                Some(event_ref),
                CGEventField::KeyboardEventAutorepeat,
            );
            let down = kind == CGEventType::KeyDown;
            let shortcut = down && is_shortcut(CGEvent::flags(Some(event_ref)));
            spare_key(code).filter(|_| !shortcut).is_some_and(|bit| {
                if repeat != 0 {
                    HELD.load(Ordering::Relaxed) & bit != 0
                } else {
                    held(bit, down, bound)
                }
            })
        }
        CGEventType::OtherMouseDragged => {
            // Moving with a taken button held: other apps see a plain move, not a drag
            // of a button they never saw go down.
            let number =
                CGEvent::integer_value_field(Some(event_ref), CGEventField::MouseEventButtonNumber);
            if any_mouse::button(number).is_some_and(|bit| HELD.load(Ordering::Relaxed) & bit != 0)
            {
                CGEvent::set_type(Some(event_ref), CGEventType::MouseMoved);
            }
            false
        }
        CGEventType::ScrollWheel => {
            let continuous = CGEvent::integer_value_field(
                Some(event_ref),
                CGEventField::ScrollWheelEventIsContinuous,
            );
            let vertical = CGEvent::integer_value_field(
                Some(event_ref),
                CGEventField::ScrollWheelEventDeltaAxis1,
            );
            let horizontal = CGEvent::integer_value_field(
                Some(event_ref),
                CGEventField::ScrollWheelEventDeltaAxis2,
            );
            match tilt(continuous != 0, vertical, horizontal).filter(|bit| bound & bit != 0) {
                Some(bit) => {
                    // A notch is a press and its release at once.
                    let held = HELD.load(Ordering::Relaxed) & bound;
                    report(held | bit);
                    report(held);
                    true
                }
                None => false,
            }
        }
        _ => false,
    };
    if taken {
        std::ptr::null_mut()
    } else {
        event.as_ptr()
    }
}

/// A press or release of `bit`, reported when taken: a press is taken when bound, a
/// release only when its press was.
fn held(bit: u16, down: bool, bound: u16) -> bool {
    if down && bound & bit != 0 {
        report((HELD.fetch_or(bit, Ordering::Relaxed) | bit) & bound);
        true
    } else if !down && HELD.load(Ordering::Relaxed) & bit != 0 {
        report(HELD.fetch_and(!bit, Ordering::Relaxed) & !bit & bound);
        true
    } else {
        false
    }
}

/// A key pressed with a modifier: someone's shortcut, since the mouse sends its spare keys
/// bare. The system does not say which keyboard a key came from, and Apple's full-size
/// keyboards have F13 to F19, so a bare one is taken from them too while bound.
fn is_shortcut(flags: CGEventFlags) -> bool {
    flags.intersects(
        CGEventFlags::MaskCommand
            | CGEventFlags::MaskControl
            | CGEventFlags::MaskAlternate
            | CGEventFlags::MaskShift,
    )
}

/// A spare key's bit by macOS's key code for it (`kVK_F13` and the rest, in Carbon's
/// `Events.h`), through its keyboard usage.
fn spare_key(code: i64) -> Option<u16> {
    let usage = match code {
        0x69 => 0x68,
        0x6a => 0x6b,
        0x40 => 0x6c,
        0x4f => 0x6d,
        0x50 => 0x6e,
        0x5a => 0x6f,
        _ => return None,
    };
    any_mouse::spare_key(usage)
}

/// The wheel's tilt, from a scroll event: a notch of a wheel's own sideways step, never a
/// trackpad's or Magic Mouse's continuous scrolling, nor a diagonal one.
fn tilt(continuous: bool, vertical: i64, horizontal: i64) -> Option<u16> {
    if continuous || vertical != 0 {
        return None;
    }
    match horizontal.signum() {
        1 => Some(any_mouse::WHEEL_LEFT),
        -1 => Some(any_mouse::WHEEL_RIGHT),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wheel_tilt_is_a_step_left_or_right() {
        assert_eq!(tilt(false, 0, 1), Some(any_mouse::WHEEL_LEFT));
        assert_eq!(tilt(false, 0, -2), Some(any_mouse::WHEEL_RIGHT));
    }

    #[test]
    fn a_spare_key_with_a_modifier_is_a_shortcut_not_the_mouse() {
        assert!(is_shortcut(CGEventFlags::MaskCommand));
        assert!(is_shortcut(
            CGEventFlags::MaskShift | CGEventFlags::MaskSecondaryFn
        ));
        assert!(
            !is_shortcut(CGEventFlags::MaskSecondaryFn),
            "macOS marks every function key with Fn, the mouse's too"
        );
    }

    #[test]
    fn spare_keys_are_known_by_their_macos_key_codes() {
        assert_eq!(spare_key(0x5a), Some(any_mouse::KEY_F20));
        assert_eq!(spare_key(0x69), Some(any_mouse::KEY_F13));
        assert_eq!(spare_key(0x40), Some(any_mouse::KEY_F17));
        assert_eq!(spare_key(0x6b), None, "F14");
        assert_eq!(spare_key(0x00), None, "A");
    }

    #[test]
    fn trackpads_and_ordinary_scrolling_are_not_tilts() {
        assert_eq!(
            tilt(true, 0, 3),
            None,
            "continuous: a trackpad or Magic Mouse"
        );
        assert_eq!(tilt(false, 1, 0), None, "the wheel turning");
        assert_eq!(tilt(false, 1, 1), None, "diagonal");
        assert_eq!(tilt(false, 0, 0), None);
    }
}
