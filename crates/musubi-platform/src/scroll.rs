//! Changes mouse-wheel scrolling on macOS through an event tap, which needs the same
//! permission as posting keys. Only discrete scrolling is touched: trackpads and Magic
//! Mice scroll continuously and keep the system's behaviour.

use std::{
    collections::HashMap,
    ffi::c_void,
    ptr::NonNull,
    sync::{Arc, Condvar, Mutex, MutexGuard, atomic::Ordering},
    thread,
    time::{Duration, Instant},
};

use musubi_core::{Feel, Glide, Hold, Scrolling};

use crate::{
    OURS,
    running::{Running, Turn},
};
use objc2_core_foundation::{CFMachPort, CFRunLoop, kCFRunLoopCommonModes};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventTapLocation, CGEventTapOptions,
    CGEventTapPlacement, CGEventTapProxy, CGEventType, CGScrollEventUnit,
};

static SETTINGS: Mutex<Option<Arc<Scrolling>>> = Mutex::new(None);
/// The tap's port, for turning it back on: macOS turns off a tap that answers slowly.
static TAP: AtomicPtr = AtomicPtr::new();
static TAPPING: Running = Running::new();
static GLIDING: Running = Running::new();
static GLIDER: Glider = Glider::new();
/// Each process's executable by pid, so the tap asks the system once per app.
static PATHS: Mutex<Option<HashMap<i64, Option<Arc<str>>>>> = Mutex::new(None);
/// A notch's travel when the event gives no pixel distance, about one line of text.
const LINE_PIXELS: f64 = 10.0;
/// The glide posts a step this often, close to a 120 Hz display's frames.
const FRAME: Duration = Duration::from_millis(8);

/// Applies from the next wheel event. The tap starts the first time anything is to change,
/// and stays: settings that change nothing then let events through untouched.
pub fn set(scrolling: Scrolling) {
    let active = scrolling.changes_anything();
    *lock(&SETTINGS) = Some(Arc::new(scrolling));
    if !active {
        return;
    }
    if let Some(turn) = TAPPING.begin() {
        thread::Builder::new()
            .name("musubi-scroll".into())
            .spawn(move || run(&turn))
            .expect("the scrolling thread starts");
    }
    if let Some(turn) = GLIDING.begin() {
        thread::Builder::new()
            .name("musubi-glide".into())
            .spawn(move || {
                let _turn = turn;
                GLIDER.run();
            })
            .expect("the glide thread starts");
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Adjusts scrolling until the tap ends, which a refused one does at once.
fn run(_turn: &Turn) {
    let mask = 1u64 << CGEventType::ScrollWheel.0;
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
            "macOS refused the scrolling tap; Musubi needs permission to control the computer"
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
    TAP.set(&tap);
    tracing::info!("mouse-wheel scrolling is now adjusted");
    CFRunLoop::run();
}

unsafe extern "C-unwind" fn on_event(
    _proxy: CGEventTapProxy,
    kind: CGEventType,
    event: NonNull<CGEvent>,
    _user: *mut c_void,
) -> *mut CGEvent {
    if kind == CGEventType::TapDisabledByTimeout || kind == CGEventType::TapDisabledByUserInput {
        if let Some(tap) = TAP.get() {
            CGEvent::tap_enable(tap, true);
        }
        return event.as_ptr();
    }
    // SAFETY: the system passes a live event, ours to change until we return it.
    let event_ref = unsafe { event.as_ref() };
    if kind == CGEventType::ScrollWheel && adjust(event_ref) {
        // The glide posts this notch's distance in steps instead.
        return std::ptr::null_mut();
    }
    event.as_ptr()
}

/// The fields of one axis, vertical first.
const AXES: [(CGEventField, CGEventField, CGEventField); 2] = [
    (
        CGEventField::ScrollWheelEventDeltaAxis1,
        CGEventField::ScrollWheelEventFixedPtDeltaAxis1,
        CGEventField::ScrollWheelEventPointDeltaAxis1,
    ),
    (
        CGEventField::ScrollWheelEventDeltaAxis2,
        CGEventField::ScrollWheelEventFixedPtDeltaAxis2,
        CGEventField::ScrollWheelEventPointDeltaAxis2,
    ),
];

/// Changes a wheel event in place; true when it is to be dropped because the glide
/// carries all of its distance.
fn adjust(event: &CGEvent) -> bool {
    let event = Some(event);
    let Some(settings) = lock(&SETTINGS).clone() else {
        return false;
    };
    if !settings.changes_anything()
        || CGEvent::integer_value_field(event, CGEventField::ScrollWheelEventIsContinuous) != 0
        || CGEvent::integer_value_field(event, CGEventField::EventSourceUserData) == OURS
    {
        return false;
    }
    let pid = CGEvent::integer_value_field(event, CGEventField::EventTargetUnixProcessID);
    let feel = match path_of(pid) {
        Some(path) => settings.feel_for(&path).copied(),
        None => Some(settings.feel),
    };
    let Some(feel) = feel.filter(Feel::changes_anything) else {
        return false;
    };
    let deltas = AXES.map(|(lines, fixed, points)| Deltas {
        lines: CGEvent::integer_value_field(event, lines),
        fixed: CGEvent::double_value_field(event, fixed),
        points: CGEvent::integer_value_field(event, points),
    });
    let held = Held::from_flags(CGEvent::flags(event), &feel);
    let (kept, notch) = transform(deltas, &feel, held);
    for ((lines, fixed, points), deltas) in AXES.into_iter().zip(kept) {
        CGEvent::set_integer_value_field(event, lines, deltas.lines);
        CGEvent::set_double_value_field(event, fixed, deltas.fixed);
        CGEvent::set_integer_value_field(event, points, deltas.points);
    }
    if notch == [0.0, 0.0] {
        return false;
    }
    GLIDER.add(notch, feel.transition());
    kept == [Deltas::default(); 2]
}

/// The executable of process `pid`, as `musubi_core::AppScrolling::path` names it.
fn path_of(pid: i64) -> Option<Arc<str>> {
    let pid = i32::try_from(pid).ok().filter(|pid| *pid > 0)?;
    let mut paths = lock(&PATHS);
    let paths = paths.get_or_insert_with(HashMap::new);
    if let Some(known) = paths.get(&i64::from(pid)) {
        return known.clone();
    }
    let path = crate::apps::executable(pid).map(Arc::from);
    // Process ids are reused over a long session; a small cache is cheap to refill.
    if paths.len() > 512 {
        paths.clear();
    }
    paths.insert(i64::from(pid), path.clone());
    path
}

/// The scrolling keys held while a wheel event happened.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Held {
    dash: bool,
    toggle: bool,
    block: bool,
}

impl Held {
    fn from_flags(flags: CGEventFlags, feel: &Feel) -> Self {
        let held = |hold: Hold| {
            let mask = match hold {
                Hold::None => return false,
                Hold::Shift => CGEventFlags::MaskShift,
                Hold::Control => CGEventFlags::MaskControl,
                Hold::Option => CGEventFlags::MaskAlternate,
                Hold::Command => CGEventFlags::MaskCommand,
            };
            flags.contains(mask)
        };
        Self {
            dash: held(feel.dash),
            toggle: held(feel.toggle),
            block: held(feel.block),
        }
    }
}

/// One axis of a wheel event: whole lines, fractional lines and pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Deltas {
    lines: i64,
    fixed: f64,
    points: i64,
}

impl Deltas {
    fn pixels(self) -> f64 {
        if self.points != 0 {
            self.points as f64
        } else if self.fixed != 0.0 {
            self.fixed * LINE_PIXELS
        } else {
            self.lines as f64 * LINE_PIXELS
        }
    }

    /// Apps read whichever of the three suits them, so all three turn together.
    fn turned(self, sign: f64) -> Self {
        Self {
            lines: (self.lines as f64 * sign) as i64,
            fixed: self.fixed * sign,
            points: (self.points as f64 * sign) as i64,
        }
    }
}

/// What stays in a wheel event, per axis, and the pixels each axis glides instead.
fn transform(mut deltas: [Deltas; 2], feel: &Feel, held: Held) -> ([Deltas; 2], [f64; 2]) {
    if held.toggle && deltas[0] != Deltas::default() && deltas[1] == Deltas::default() {
        deltas.swap(0, 1);
    }
    let smooth = [
        feel.smooth_vertical && !held.block,
        feel.smooth_horizontal && !held.block,
    ];
    let mut notch = [0.0, 0.0];
    for axis in 0..2 {
        let turned = deltas[axis].turned(feel.sign(axis == 1));
        if smooth[axis] && turned != Deltas::default() {
            notch[axis] = feel.notch(turned.pixels(), held.dash);
            deltas[axis] = Deltas::default();
        } else {
            deltas[axis] = turned;
        }
    }
    (deltas, notch)
}

/// The glide, posted a little each frame as continuous pixel events, the kind a trackpad
/// sends.
struct Glider {
    glide: Mutex<Glide>,
    wake: Condvar,
}

impl Glider {
    const fn new() -> Self {
        Self {
            glide: Mutex::new(Glide::new()),
            wake: Condvar::new(),
        }
    }

    fn add(&self, notch: [f64; 2], transition: f64) {
        lock(&self.glide).add(notch, transition);
        self.wake.notify_one();
    }

    fn run(&self) {
        let mut carry = [0.0f64; 2];
        let mut last: Option<Instant> = None;
        loop {
            let guard = lock(&self.glide);
            let Ok(guard) = self.wake.wait_while(guard, |glide| !glide.moving()) else {
                return;
            };
            drop(guard);
            thread::sleep(FRAME);
            let now = Instant::now();
            // A glide that starts after a pause takes one frame's share, not the pause's.
            let elapsed = last
                .map(|last| now.saturating_duration_since(last))
                .filter(|elapsed| *elapsed < FRAME * 4)
                .unwrap_or(FRAME);
            last = Some(now);
            let step = lock(&self.glide).frame(elapsed);
            let whole = whole_pixels(step, &mut carry);
            if whole != [0, 0] {
                post(whole[0], whole[1]);
            }
        }
    }
}

/// Whole pixels to post; the fractions carry over to the next frame, so no distance is
/// lost.
fn whole_pixels(step: [f64; 2], carry: &mut [f64; 2]) -> [i32; 2] {
    [0, 1].map(|axis| {
        carry[axis] += step[axis];
        let pixels = carry[axis].trunc();
        carry[axis] -= pixels;
        pixels as i32
    })
}

fn post(vertical: i32, horizontal: i32) {
    let Some(event) = CGEvent::new_scroll_wheel_event2(
        None,
        CGScrollEventUnit::Pixel,
        2,
        vertical,
        horizontal,
        0,
    ) else {
        return;
    };
    CGEvent::set_integer_value_field(Some(&event), CGEventField::ScrollWheelEventIsContinuous, 1);
    CGEvent::set_integer_value_field(Some(&event), CGEventField::EventSourceUserData, OURS);
    CGEvent::post(CGEventTapLocation::SessionEventTap, Some(&event));
}

/// The tap's port, kept as a raw pointer: the port lives for the rest of the process,
/// since the run loop that owns it never stops.
struct AtomicPtr(std::sync::atomic::AtomicPtr<CFMachPort>);

impl AtomicPtr {
    const fn new() -> Self {
        Self(std::sync::atomic::AtomicPtr::new(std::ptr::null_mut()))
    }

    fn set(&self, tap: &CFMachPort) {
        self.0
            .store(std::ptr::from_ref(tap).cast_mut(), Ordering::Release);
    }

    fn get(&self) -> Option<&CFMachPort> {
        // SAFETY: set once from a port that is never released (see the type's note).
        unsafe { self.0.load(Ordering::Acquire).as_ref() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTCH: Deltas = Deltas {
        lines: 1,
        fixed: 1.0,
        points: 10,
    };
    const NONE: Deltas = Deltas {
        lines: 0,
        fixed: 0.0,
        points: 0,
    };

    fn feel(change: impl FnOnce(&mut Feel)) -> Feel {
        let mut feel = Feel::default();
        change(&mut feel);
        feel
    }

    #[test]
    fn reversing_turns_all_three_deltas_of_one_axis() {
        let reversed = feel(|feel| feel.reverse_vertical = true);
        let (kept, notch) = transform([NOTCH, NOTCH], &reversed, Held::default());
        assert_eq!(
            kept,
            [
                Deltas {
                    lines: -1,
                    fixed: -1.0,
                    points: -10
                },
                NOTCH
            ]
        );
        assert_eq!(notch, [0.0, 0.0]);
    }

    #[test]
    fn a_smoothed_axis_leaves_the_event_and_glides_at_least_a_step() {
        let smooth = feel(|feel| feel.smooth_vertical = true);
        let (kept, notch) = transform([NOTCH, NONE], &smooth, Held::default());
        assert_eq!(kept, [NONE, NONE]);
        assert_eq!(notch, [smooth.step * smooth.gain, 0.0]);
    }

    #[test]
    fn the_held_keys_dash_turn_sideways_and_block_smoothing() {
        let smooth = feel(|feel| feel.smooth_vertical = true);
        let dash = Held {
            dash: true,
            ..Held::default()
        };
        assert_eq!(
            transform([NOTCH, NONE], &smooth, dash).1[0],
            smooth.step * smooth.gain * Feel::DASH
        );
        let toggle = Held {
            toggle: true,
            ..Held::default()
        };
        assert_eq!(
            transform([NOTCH, NONE], &Feel::default(), toggle).0,
            [NONE, NOTCH]
        );
        let block = Held {
            block: true,
            ..Held::default()
        };
        assert_eq!(
            transform([NOTCH, NONE], &smooth, block),
            ([NOTCH, NONE], [0.0, 0.0])
        );
    }

    #[test]
    fn the_glide_posts_whole_pixels_and_carries_the_rest() {
        let mut carry = [0.0, 0.0];
        let posted: i32 = [0.4, 0.4, 0.4]
            .iter()
            .map(|step| whole_pixels([*step, 0.0], &mut carry)[0])
            .sum();
        assert_eq!(posted, 1);
        assert!((carry[0] - 0.2).abs() < 1e-9);
    }
}
