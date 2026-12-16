//! Swipes the system animates as they go, the way a trackpad's swipes drive Mission Control,
//! App Exposé and the desktops: a private IOKit event of the dock swipe type, carried to the
//! Dock by a CGEvent through SkyLight. The layout is macOS 27's; on other versions the
//! actions keep their shortcuts, since the layout changes between major releases.

use std::{
    ffi::{CStr, c_void},
    sync::{
        OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use musubi_core::{GlideAxis, GlideFrame, GlidePhase};
use objc2_core_graphics::{CGEvent, CGEventField, CGEventTapLocation, CGEventType};
use objc2_foundation::{NSProcessInfo, NSString, NSUserDefaults};

/// The macOS release whose dock swipe layout this is.
const MACOS: isize = 27;
/// IOKit event types (IOHIDEventTypes.h): a dock swipe, and the velocity it ends with.
const DOCK_SWIPE: u32 = 23;
const VELOCITY: u32 = 9;
/// The CGEvent type that carries it, as the Dock reads a trackpad's.
const CARRIER: u32 = 30;
/// The Dock's own flavour of swipe.
const FLAVOR_DOCK: isize = 3;
/// The window server sometimes misses a lone last frame, so it is sent again after these.
const ENDS_AGAIN: [Duration; 2] = [Duration::from_millis(200), Duration::from_millis(300)];

type Create = unsafe extern "C" fn(*const c_void, u32, u64, u32) -> *mut c_void;
type SetInteger = unsafe extern "C" fn(*mut c_void, u32, isize);
type SetDouble = unsafe extern "C" fn(*mut c_void, u32, f64);
type Append = unsafe extern "C" fn(*mut c_void, *mut c_void, u32);
type Attach = unsafe extern "C" fn(*mut c_void, *mut c_void);

unsafe extern "C" {
    fn CFRelease(object: *mut c_void);
}

struct Api {
    create: Create,
    set_integer: SetInteger,
    set_double: SetDouble,
    append: Append,
    attach: Attach,
}

/// A field id: the event type in the high half, the field's index in the low.
const fn field(event_type: u32, index: u32) -> u32 {
    event_type << 16 | index
}

/// The phase rides in the event's options, in the top byte.
fn options(phase: GlidePhase) -> u32 {
    let bits: u32 = match phase {
        GlidePhase::Began => 1,
        GlidePhase::Changed => 2,
        GlidePhase::Ended => 4,
        GlidePhase::Cancelled => 8,
    };
    bits << 24
}

/// The progress as the Dock reads it: it turns a trackpad's progress by the natural
/// scrolling setting itself, so a natural setting's turn is undone here.
fn wire(progress: f64, natural: bool) -> f64 {
    if natural { -progress } else { progress }
}

fn symbol<T>(library: *mut c_void, name: &CStr) -> Option<T> {
    // SAFETY: looks a name up in a library this process opened.
    let found = unsafe { libc::dlsym(library, name.as_ptr()) };
    // SAFETY: the caller names the C function type the symbol has.
    (!found.is_null()).then(|| unsafe { std::mem::transmute_copy(&found) })
}

fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(|| {
        if NSProcessInfo::processInfo()
            .operatingSystemVersion()
            .majorVersion
            != MACOS
        {
            return None;
        }
        let open = |path: &CStr| {
            // SAFETY: opens a system framework and keeps it for the life of the process.
            let library = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_LAZY) };
            (!library.is_null()).then_some(library)
        };
        let iokit = open(c"/System/Library/Frameworks/IOKit.framework/IOKit")?;
        let skylight = open(c"/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight")?;
        Some(Api {
            create: symbol(iokit, c"IOHIDEventCreate")?,
            set_integer: symbol(iokit, c"IOHIDEventSetIntegerValue")?,
            set_double: symbol(iokit, c"IOHIDEventSetDoubleValue")?,
            append: symbol(iokit, c"IOHIDEventAppendEvent")?,
            attach: symbol(skylight, c"SLEventSetIOHIDEvent")?,
        })
    })
    .as_ref()
}

pub fn available() -> bool {
    api().is_some()
}

/// The natural scrolling setting, read at each glide's start so a change applies to the next.
static NATURAL: AtomicBool = AtomicBool::new(true);
/// Counts glides, so a last frame sent again late never lands inside the next one.
static GLIDES: AtomicU64 = AtomicU64::new(0);

fn natural_scrolling() -> bool {
    let defaults = NSUserDefaults::standardUserDefaults();
    let key = NSString::from_str("com.apple.swipescrolldirection");
    defaults.objectForKey(&key).is_none() || defaults.boolForKey(&key)
}

pub fn post(frame: GlideFrame) {
    let Some(api) = api() else {
        return;
    };
    if frame.phase == GlidePhase::Began {
        NATURAL.store(natural_scrolling(), Ordering::Relaxed);
        GLIDES.fetch_add(1, Ordering::SeqCst);
    }
    send(api, frame);
    if matches!(frame.phase, GlidePhase::Ended | GlidePhase::Cancelled) {
        let glide = GLIDES.load(Ordering::SeqCst);
        std::thread::spawn(move || {
            for pause in ENDS_AGAIN {
                std::thread::sleep(pause);
                if GLIDES.load(Ordering::SeqCst) != glide {
                    return;
                }
                send(api, frame);
            }
        });
    }
}

fn send(api: &Api, frame: GlideFrame) {
    let motion = match frame.axis {
        GlideAxis::Desktops => 1,
        GlideAxis::Views => 2,
    };
    // SAFETY: the IOKit and SkyLight functions take the arguments their types give; every
    // event created here is released after the carrier has taken its own reference.
    unsafe {
        let event = (api.create)(std::ptr::null(), DOCK_SWIPE, 0, options(frame.phase));
        if event.is_null() {
            tracing::warn!("macOS did not create the swipe");
            return;
        }
        (api.set_integer)(event, field(DOCK_SWIPE, 1), motion);
        (api.set_double)(
            event,
            field(DOCK_SWIPE, 2),
            wire(frame.progress, NATURAL.load(Ordering::Relaxed)),
        );
        (api.set_integer)(event, field(DOCK_SWIPE, 5), FLAVOR_DOCK);
        if matches!(frame.phase, GlidePhase::Ended | GlidePhase::Cancelled) {
            let velocity = (api.create)(std::ptr::null(), VELOCITY, 0, 0);
            if !velocity.is_null() {
                (api.set_double)(velocity, field(VELOCITY, 0), frame.speed);
                (api.set_double)(velocity, field(VELOCITY, 1), frame.speed);
                (api.set_double)(velocity, field(VELOCITY, 2), 0.0);
                (api.append)(event, velocity, 0);
                CFRelease(velocity);
            }
        }
        if let Some(carrier) = CGEvent::new(None) {
            CGEvent::set_type(Some(&carrier), CGEventType(CARRIER));
            CGEvent::set_integer_value_field(
                Some(&carrier),
                CGEventField::EventSourceUserData,
                crate::OURS,
            );
            (api.attach)(std::ptr::from_ref(&*carrier).cast_mut().cast(), event);
            CGEvent::post(CGEventTapLocation::SessionEventTap, Some(&carrier));
        }
        CFRelease(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phase_rides_in_the_top_byte_of_the_options() {
        assert_eq!(options(GlidePhase::Began), 0x0100_0000);
        assert_eq!(options(GlidePhase::Changed), 0x0200_0000);
        assert_eq!(options(GlidePhase::Ended), 0x0400_0000);
        assert_eq!(options(GlidePhase::Cancelled), 0x0800_0000);
    }

    #[test]
    fn fields_name_the_event_type_and_the_field() {
        assert_eq!(field(DOCK_SWIPE, 1), 0x0017_0001, "the motion");
        assert_eq!(field(DOCK_SWIPE, 2), 0x0017_0002, "the progress");
        assert_eq!(field(VELOCITY, 1), 0x0009_0001, "the vertical speed");
    }

    #[test]
    fn natural_scrolling_is_undone_for_the_dock() {
        assert_eq!(wire(-0.5, false), -0.5, "up opens the overview as is");
        assert_eq!(wire(-0.5, true), 0.5, "the Dock turns it back itself");
    }
}
