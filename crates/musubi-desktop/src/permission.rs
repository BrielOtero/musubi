//! Shows how to let Musubi press keys on macOS: System Settings opens on the list, and a
//! panel docked beside it holds Musubi's icon to drag in and says what to do.

use std::{
    cell::Cell,
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use gpui::{App, AsyncApp};
use objc2::{
    AnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, NSObjectProtocol, ProtocolObject},
    sel,
};
use objc2_app_kit::{
    NSBackingStoreType, NSBox, NSBoxType, NSButton, NSColor, NSCursor, NSDragOperation,
    NSDraggingContext, NSDraggingItem, NSDraggingSession, NSDraggingSource, NSEvent, NSFont,
    NSGlassEffectView, NSImage, NSImageScaling, NSImageView, NSPanel, NSRunningApplication,
    NSScreen, NSStatusWindowLevel, NSTextAlignment, NSTextField, NSTitlePosition, NSView,
    NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView,
    NSWindowCollectionBehavior, NSWindowStyleMask, NSWorkspace,
};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{CGWindowListCopyWindowInfo, CGWindowListOption, kCGNullWindowID};
use objc2_foundation::{
    NSArray, NSBundle, NSDictionary, NSNumber, NSPoint, NSProcessInfo, NSRect, NSSize, NSString,
    NSURL, ns_string,
};

const SETTINGS_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility";
const SETTINGS_APP: &str = "com.apple.systempreferences";
const WIDTH: f64 = 288.0;
const PADDING: f64 = 18.0;
const TILE: NSSize = NSSize::new(132.0, 112.0);
const ICON: f64 = 64.0;
const GHOST: f64 = 72.0;
/// Points between System Settings and the panel.
const GAP: f64 = 14.0;
/// Points from the window's top edge to roughly where the list starts, so the panel lines
/// up with it.
const LIST_TOP: f64 = 56.0;
const TICK: Duration = Duration::from_millis(16);
/// System Settings can take a few seconds to open the first time; past this with no window
/// the guide gives up.
const LAUNCH_WAIT: Duration = Duration::from_secs(15);
/// Long enough to ride out System Settings swapping its window while it changes pane.
const GONE_WAIT: Duration = Duration::from_millis(1500);
/// Seconds the ghost waits before its first flight, so the text is read first.
const GHOST_DELAY: f64 = 0.8;

const ADD_STEP: &str = "Click + under the list and choose Musubi under Recently Requested. Not there? Choose App…, then drop Musubi into the window that opens.";
const LIST_STEP: &str = "Drag Musubi into the list in System Settings so it can carry out your mouse's shortcuts and media keys.";
const LIST_NOTE: &str = "If the list won't take it, click + under the list, then drop Musubi into the window that opens.";
const MENU_STEP: &str = "Choose Musubi under Recently Requested. Not listed? Choose Choose App…, then drop Musubi into the window that opens.";
const REFUSED_STEP: &str = "This list doesn't take drops. Click + under it, choose Choose App…, then drop Musubi into the window that opens.";
const PICKER_STEP: &str = "Drop Musubi into this window, then click Open.";
const PICKER_NOTE: &str =
    "If macOS asks what Musubi may control, switch on Control Your Entire Mac and All Apps.";
/// The processes that show the file picker over System Settings: the privacy pages' extension,
/// which is not sandboxed, and AppKit's picker service, which a sandboxed one would use.
/// `MENU_LAYER` and `PICKER_MIN_SIDE` tell the picker from the extension's menu and popovers.
const PICKER_EXECUTABLES: [&[u8]; 2] = [
    b"/SecurityPrivacyExtension",
    b"/com.apple.appkit.xpc.openAndSavePanelService",
];
/// Smaller windows over System Settings are its popovers, not the picker.
const PICKER_MIN_SIDE: f64 = 150.0;
/// NSPopUpMenuWindowLevel: the + menu opens at this level, as a window of the privacy
/// extension (291 by 243 points on 27.3); the picker sits below it.
const MENU_LAYER: f64 = 101.0;

static RUNNING: AtomicBool = AtomicBool::new(false);
static DISMISSED: AtomicBool = AtomicBool::new(false);
static DRAGGING: AtomicBool = AtomicBool::new(false);
static REFUSED: AtomicBool = AtomicBool::new(false);

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> u8;
}

/// Whether Musubi is allowed. The accessibility check turns true in the running process
/// as soon as the person allows it; the event-posting one may only after a restart.
pub fn allowed() -> bool {
    // SAFETY: takes no arguments and only reads the process's own trust.
    let trusted = unsafe { AXIsProcessTrusted() != 0 };
    trusted || musubi_platform::allowed()
}

/// From macOS 27 the list (titled System & App Protection Override) refuses drops: six
/// refused on 27.3. Its + menu adds apps instead.
fn takes_drops() -> bool {
    NSProcessInfo::processInfo()
        .operatingSystemVersion()
        .majorVersion
        < 27
}

/// Opens System Settings on the list, with the guide beside it until Musubi is allowed,
/// the guide is closed, or System Settings is.
pub fn start(cx: &mut App) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    if !takes_drops() {
        // Lists Musubi under Recently Requested in the + menu.
        musubi_platform::prepare();
    }
    open_settings();
    if !is_bundled() {
        tracing::warn!("Musubi runs outside Musubi.app, so the list would name another app");
        return;
    }
    if allowed() || RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    DISMISSED.store(false, Ordering::SeqCst);
    DRAGGING.store(false, Ordering::SeqCst);
    REFUSED.store(false, Ordering::SeqCst);
    cx.spawn(async move |cx| {
        let outcome = run(mtm, cx).await;
        tracing::info!(?outcome, "the guide closed");
        RUNNING.store(false, Ordering::SeqCst);
        if outcome == Outcome::Allowed {
            cx.update(relaunch);
        }
    })
    .detach();
}

#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Allowed,
    Dismissed,
    SettingsClosed,
}

async fn run(mtm: MainThreadMarker, cx: &mut AsyncApp) -> Outcome {
    let guide = Guide::new(mtm);
    let started = Instant::now();
    let mut seen = false;
    let mut gone_since: Option<Instant> = None;
    let mut tick = 0u32;
    let outcome = loop {
        cx.background_executor().timer(TICK).await;
        tick = tick.wrapping_add(1);
        if DISMISSED.load(Ordering::SeqCst) {
            break Outcome::Dismissed;
        }
        if tick.is_multiple_of(15) && allowed() {
            break Outcome::Allowed;
        }
        match look(mtm) {
            Some(screen) => {
                if !seen && !takes_drops() {
                    // The pane drops a request that comes while it is not on screen ("cancelled
                    // adding a recent app" in its log), so ask again now that it is.
                    musubi_platform::prepare();
                }
                seen = true;
                gone_since = None;
                guide.follow(mtm, &screen, started.elapsed().as_secs_f64());
            }
            None => {
                guide.hide();
                let gone = *gone_since.get_or_insert_with(Instant::now);
                if (seen && gone.elapsed() > GONE_WAIT) || started.elapsed() > LAUNCH_WAIT {
                    break Outcome::SettingsClosed;
                }
            }
        }
    };
    guide.close();
    outcome
}

/// Opens `$0` with `$2` once process `$1` is gone, or after 10 s: asked sooner, macOS would
/// only bring the Musubi that is quitting forward, and none would start.
const OPEN_AFTER: &str = r#"
tries=0
while [ $tries -lt 100 ] && kill -0 "$1" 2>/dev/null; do
  sleep 0.1
  tries=$((tries + 1))
done
exec "$2" "$0"
"#;

/// Event posting can stay refused in the process that was running when access was granted, so
/// Musubi starts afresh.
fn relaunch(cx: &mut App) {
    match open_after_quitting(|_| {}) {
        Ok(()) => cx.quit(),
        Err(error) => tracing::warn!(%error, "could not restart Musubi; quit it and open it again"),
    }
}

/// Opens the app at this one's path once this process ends. `open` hands it this process's
/// environment, after `change`.
pub fn open_after_quitting(change: impl FnOnce(&mut Command)) -> std::io::Result<()> {
    let bundle = NSBundle::mainBundle().bundlePath().to_string();
    let mut opener = Command::new("/bin/sh");
    opener
        .args(["-c", OPEN_AFTER, &bundle])
        .arg(std::process::id().to_string())
        .arg("/usr/bin/open");
    change(&mut opener);
    opener.spawn().map(drop)
}

fn open_settings() {
    let Some(url) = NSURL::URLWithString(&NSString::from_str(SETTINGS_URL)) else {
        return;
    };
    if !NSWorkspace::sharedWorkspace().openURL(&url) {
        tracing::warn!("could not open System Settings");
    }
}

fn is_bundled() -> bool {
    NSBundle::mainBundle()
        .bundlePath()
        .to_string()
        .ends_with(".app")
}

fn bundle_icon() -> Retained<NSImage> {
    NSWorkspace::sharedWorkspace().iconForFile(&NSBundle::mainBundle().bundlePath())
}

/// What the guide follows on screen, in AppKit's screen coordinates.
#[derive(Debug, PartialEq)]
struct Seen {
    settings: NSRect,
    /// The file picker from the list's + menu, while it is open.
    picker: Option<NSRect>,
    /// Whether the list's + menu is open.
    menu: bool,
}

#[derive(Clone, Copy)]
struct Window {
    pid: i32,
    layer: f64,
    frame: NSRect,
}

fn look(mtm: MainThreadMarker) -> Option<Seen> {
    let app = NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(
        SETTINGS_APP,
    ))
    .firstObject()?;
    // Window bounds and owners need no screen-recording access; only titles would.
    let list = CGWindowListCopyWindowInfo(
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements,
        kCGNullWindowID,
    )?;
    // SAFETY: CFArray and NSArray are toll-free bridged, and the window list holds
    // dictionaries; `list` outlives the borrow.
    let windows: &NSArray<NSDictionary> = unsafe {
        CFRetained::as_ptr(&list)
            .cast::<NSArray<NSDictionary>>()
            .as_ref()
    };
    let main_height = NSScreen::screens(mtm).firstObject()?.frame().size.height;
    let windows: Vec<Window> = windows
        .iter()
        .filter_map(|window| {
            let bounds = window
                .objectForKey(ns_string!("kCGWindowBounds"))?
                .downcast::<NSDictionary>()
                .ok()?;
            let (x, y) = (
                number(&bounds, ns_string!("X"))?,
                number(&bounds, ns_string!("Y"))?,
            );
            let size = NSSize::new(
                number(&bounds, ns_string!("Width"))?,
                number(&bounds, ns_string!("Height"))?,
            );
            Some(Window {
                pid: number(&window, ns_string!("kCGWindowOwnerPID"))? as i32,
                layer: number(&window, ns_string!("kCGWindowLayer"))?,
                // The window list measures from the top of the main screen, AppKit from
                // its bottom.
                frame: NSRect::new(NSPoint::new(x, main_height - y - size.height), size),
            })
        })
        .collect();
    pick(&windows, app.processIdentifier(), is_picker_service)
}

/// System Settings is its largest ordinary window; the picker is the frontmost big window
/// over it from a picker process.
fn pick(windows: &[Window], settings_pid: i32, is_picker: impl Fn(i32) -> bool) -> Option<Seen> {
    let (main, settings) = windows
        .iter()
        .enumerate()
        .filter(|(_, window)| window.pid == settings_pid && window.layer == 0.0)
        .max_by(|(_, a), (_, b)| area(a.frame).total_cmp(&area(b.frame)))
        .map(|(index, window)| (index, window.frame))?;
    let over = |index: usize, window: &Window| {
        index != main && overlaps(window.frame, settings) && is_picker(window.pid)
    };
    let picker = windows
        .iter()
        .enumerate()
        .find(|&(index, window)| {
            over(index, window)
                && window.layer < MENU_LAYER
                && window.frame.size.width.min(window.frame.size.height) >= PICKER_MIN_SIDE
        })
        .map(|(_, window)| window.frame);
    let menu = windows
        .iter()
        .enumerate()
        .any(|(index, window)| over(index, window) && window.layer >= MENU_LAYER);
    Some(Seen {
        settings,
        picker,
        menu,
    })
}

fn is_picker_service(pid: i32) -> bool {
    let mut path = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer is as long as the size passed, and the call writes no further.
    let length = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
    usize::try_from(length).is_ok_and(|length| {
        PICKER_EXECUTABLES
            .iter()
            .any(|executable| path[..length].ends_with(executable))
    })
}

fn area(frame: NSRect) -> f64 {
    frame.size.width * frame.size.height
}

fn overlaps(a: NSRect, b: NSRect) -> bool {
    a.origin.x < b.origin.x + b.size.width
        && b.origin.x < a.origin.x + a.size.width
        && a.origin.y < b.origin.y + b.size.height
        && b.origin.y < a.origin.y + a.size.height
}

fn center(frame: NSRect) -> NSPoint {
    NSPoint::new(
        frame.origin.x + frame.size.width / 2.0,
        frame.origin.y + frame.size.height / 2.0,
    )
}

fn number(dictionary: &NSDictionary, key: &NSString) -> Option<f64> {
    let value = dictionary.objectForKey(key)?.downcast::<NSNumber>().ok()?;
    Some(value.doubleValue())
}

/// Where the panel goes: beside System Settings on whichever side has room, level with
/// the top of its list, or over the window's right edge when neither side has room.
fn dock(settings: NSRect, screen: NSRect, panel: NSSize) -> NSPoint {
    let right = settings.origin.x + settings.size.width + GAP;
    let left = settings.origin.x - GAP - panel.width;
    let x = if right + panel.width <= screen.origin.x + screen.size.width {
        right
    } else if left >= screen.origin.x {
        left
    } else {
        settings.origin.x + settings.size.width - panel.width - GAP
    };
    let top = settings.origin.y + settings.size.height - LIST_TOP;
    let lowest = screen.origin.y;
    let highest = (screen.origin.y + screen.size.height - panel.height).max(lowest);
    NSPoint::new(x, (top - panel.height).clamp(lowest, highest))
}

/// Somewhere over System Settings' list: the right part of the window, past the sidebar.
fn list_point(settings: NSRect) -> NSPoint {
    NSPoint::new(
        settings.origin.x + settings.size.width * 0.64,
        settings.origin.y + settings.size.height * 0.55,
    )
}

/// Seconds each part of a flight takes.
const APPEAR: f64 = 0.35;
const FLY: f64 = 1.1;
const FADE: f64 = 0.4;
const REST: f64 = 1.35;
const CYCLE: f64 = APPEAR + FLY + FADE + REST;
const GHOST_OPACITY: f64 = 0.85;
/// How far the flight bows upward, in points, so it reads as a lift and drop.
const ARC: f64 = 60.0;

/// The ghost's centre and opacity `t` seconds into one flight, or `None` while it rests.
fn flight(from: NSPoint, to: NSPoint, t: f64) -> Option<(NSPoint, f64)> {
    if t < 0.0 {
        return None;
    }
    if t < APPEAR {
        return Some((from, GHOST_OPACITY * t / APPEAR));
    }
    let t = t - APPEAR;
    if t < FLY {
        let p = t / FLY;
        let p = p * p * (3.0 - 2.0 * p);
        let control = NSPoint::new((from.x + to.x) / 2.0, from.y.max(to.y) + ARC);
        let along =
            |a: f64, b: f64, c: f64| (1.0 - p).powi(2) * a + 2.0 * (1.0 - p) * p * b + p * p * c;
        let at = NSPoint::new(
            along(from.x, control.x, to.x),
            along(from.y, control.y, to.y),
        );
        return Some((at, GHOST_OPACITY));
    }
    let t = t - FLY;
    if t < FADE {
        return Some((to, GHOST_OPACITY * (1.0 - t / FADE)));
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// Add Musubi from the list's + menu.
    Add,
    /// Drag Musubi into the list.
    List,
    /// The list's + menu is open: pick Musubi, or Choose App… for the picker.
    Menu,
    /// The + menu opened a file picker: drop Musubi there and click Open.
    Picker,
}

impl Step {
    fn texts(self) -> (&'static str, &'static str) {
        match self {
            Step::Add => (ADD_STEP, PICKER_NOTE),
            Step::List => (LIST_STEP, LIST_NOTE),
            Step::Menu => (MENU_STEP, PICKER_NOTE),
            Step::Picker => (PICKER_STEP, PICKER_NOTE),
        }
    }
}

struct Guide {
    sidecar: Retained<NSPanel>,
    ghost: Option<Retained<NSPanel>>,
    /// The step while no file picker is open.
    first: Step,
    step: std::cell::Cell<Step>,
    body: Retained<NSTextField>,
    note: Retained<NSTextField>,
    /// The tile's centre, from the panel's bottom-left corner.
    tile_center: NSPoint,
    /// The dismiss button keeps only a weak reference to its target.
    _actions: Retained<GuideActions>,
}

impl Guide {
    fn new(mtm: MainThreadMarker) -> Self {
        // SAFETY: GuideActions adds no ivars, so NSObject's `init` sets it up fully.
        let actions: Retained<GuideActions> = unsafe { msg_send![GuideActions::alloc(mtm), init] };
        let Card {
            view: content,
            height,
            tile_top,
            body,
            note,
        } = card(mtm, &actions);
        let sidecar = panel(mtm, NSSize::new(WIDTH, height));
        sidecar.setFloatingPanel(true);
        sidecar.setHasShadow(true);
        sidecar.setContentView(Some(&content));
        let ghost = (!NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion())
            .then(|| ghost(mtm));
        let step = if takes_drops() { Step::List } else { Step::Add };
        let (text, footnote) = step.texts();
        body.setStringValue(&NSString::from_str(text));
        note.setStringValue(&NSString::from_str(footnote));
        Self {
            sidecar,
            ghost,
            first: step,
            step: std::cell::Cell::new(step),
            body,
            note,
            tile_center: NSPoint::new(WIDTH / 2.0, height - tile_top - TILE.height / 2.0),
            _actions: actions,
        }
    }

    fn follow(&self, mtm: MainThreadMarker, seen: &Seen, elapsed: f64) {
        let step = if seen.picker.is_some() {
            Step::Picker
        } else if seen.menu {
            Step::Menu
        } else {
            self.first
        };
        if self.step.replace(step) != step {
            tracing::info!(?step, "the guide moves to another step");
            let (body, note) = step.texts();
            self.body.setStringValue(&NSString::from_str(body));
            self.body
                .setTextColor(Some(&NSColor::secondaryLabelColor()));
            self.note.setStringValue(&NSString::from_str(note));
        }
        if REFUSED.swap(false, Ordering::SeqCst) && step == Step::Add {
            self.body.setStringValue(&NSString::from_str(REFUSED_STEP));
            self.body.setTextColor(Some(&NSColor::systemOrangeColor()));
        }
        let settings = seen.settings;
        let screen = screen_for(mtm, settings);
        let origin = dock(settings, screen, self.sidecar.frame().size);
        self.sidecar.setFrameOrigin(origin);
        if !self.sidecar.isVisible() {
            self.sidecar.orderFrontRegardless();
        }
        let Some(ghost) = &self.ghost else {
            return;
        };
        let from = NSPoint::new(origin.x + self.tile_center.x, origin.y + self.tile_center.y);
        let t = elapsed - GHOST_DELAY;
        let at = (matches!(step, Step::List | Step::Picker)
            && !DRAGGING.load(Ordering::SeqCst)
            && t >= 0.0)
            .then(|| {
                let to = seen.picker.map_or_else(|| list_point(settings), center);
                flight(from, to, t.rem_euclid(CYCLE))
            })
            .flatten();
        match at {
            Some((center, opacity)) => {
                ghost.setFrameOrigin(NSPoint::new(center.x - GHOST / 2.0, center.y - GHOST / 2.0));
                ghost.setAlphaValue(opacity);
                if !ghost.isVisible() {
                    ghost.orderFrontRegardless();
                }
            }
            None => ghost.orderOut(None),
        }
    }

    fn hide(&self) {
        self.sidecar.orderOut(None);
        if let Some(ghost) = &self.ghost {
            ghost.orderOut(None);
        }
    }

    fn close(&self) {
        self.sidecar.close();
        if let Some(ghost) = &self.ghost {
            ghost.close();
        }
    }
}

fn screen_for(mtm: MainThreadMarker, frame: NSRect) -> NSRect {
    let center = NSPoint::new(
        frame.origin.x + frame.size.width / 2.0,
        frame.origin.y + frame.size.height / 2.0,
    );
    let screens = NSScreen::screens(mtm);
    screens
        .iter()
        .find(|screen| {
            let f = screen.frame();
            (f.origin.x..f.origin.x + f.size.width).contains(&center.x)
                && (f.origin.y..f.origin.y + f.size.height).contains(&center.y)
        })
        .or_else(|| screens.firstObject())
        .map_or(frame, |screen| screen.visibleFrame())
}

/// A borderless panel that never takes focus, so System Settings stays the window being
/// used and the drop lands there.
fn panel(mtm: MainThreadMarker, size: NSSize) -> Retained<NSPanel> {
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), size),
        NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
        NSBackingStoreType::Buffered,
        false,
    );
    // SAFETY: the guide owns the panel through `Retained`; AppKit must not free it on close.
    unsafe { panel.setReleasedWhenClosed(false) };
    // Musubi is a menu-bar app, inactive while System Settings is in front; a panel that
    // hid on deactivation would vanish as soon as the person clicked the list.
    panel.setHidesOnDeactivate(false);
    panel.setBecomesKeyOnlyIfNeeded(true);
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::Transient,
    );
    panel
}

fn ghost(mtm: MainThreadMarker) -> Retained<NSPanel> {
    let ghost = panel(mtm, NSSize::new(GHOST, GHOST));
    ghost.setIgnoresMouseEvents(true);
    ghost.setHasShadow(false);
    ghost.setLevel(NSStatusWindowLevel);
    let image = NSImageView::imageViewWithImage(&bundle_icon(), mtm);
    image.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
    image.setFrame(NSRect::new(
        NSPoint::new(0.0, 0.0),
        NSSize::new(GHOST, GHOST),
    ));
    ghost.setContentView(Some(&image));
    ghost
}

/// The panel's content on glass: what to do, the tile to drag, the fallback, and a way out.
struct Card {
    view: Retained<NSView>,
    height: f64,
    /// The tile's distance from the top.
    tile_top: f64,
    body: Retained<NSTextField>,
    note: Retained<NSTextField>,
}

fn card(mtm: MainThreadMarker, actions: &GuideActions) -> Card {
    // SAFETY: FlippedView adds no ivars, so NSView's `initWithFrame:` sets it up fully.
    let column: Retained<FlippedView> = unsafe {
        msg_send![FlippedView::alloc(mtm), initWithFrame: NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(WIDTH, 600.0))]
    };
    let inner = WIDTH - 2.0 * PADDING;
    let y = Cell::new(PADDING);
    let add = |view: &NSView, x: f64, width: f64, height: f64, gap: f64| {
        view.setFrame(NSRect::new(
            NSPoint::new(x, y.get()),
            NSSize::new(width, height),
        ));
        column.addSubview(view);
        y.set(y.get() + height + gap);
    };

    let title = text(
        mtm,
        "Let Musubi press keys",
        &NSFont::boldSystemFontOfSize(15.0),
        &NSColor::labelColor(),
    );
    add(&title, PADDING, inner, fitted(&title, inner), 6.0);
    let body = text(
        mtm,
        PICKER_STEP,
        &NSFont::systemFontOfSize(13.0),
        &NSColor::secondaryLabelColor(),
    );
    add(
        &body,
        PADDING,
        inner,
        tallest(
            &body,
            inner,
            [PICKER_STEP, LIST_STEP, ADD_STEP, REFUSED_STEP, MENU_STEP],
        ),
        14.0,
    );

    let tile_top = y.get();
    let tile_x = (WIDTH - TILE.width) / 2.0;
    let background = NSBox::initWithFrame(NSBox::alloc(mtm), NSRect::ZERO);
    background.setBoxType(NSBoxType::Custom);
    background.setTitlePosition(NSTitlePosition::NoTitle);
    background.setCornerRadius(16.0);
    background.setBorderWidth(1.0);
    background.setBorderColor(&NSColor::separatorColor());
    background.setFillColor(&NSColor::labelColor().colorWithAlphaComponent(0.06));
    background.setFrame(NSRect::new(NSPoint::new(tile_x, tile_top), TILE));
    column.addSubview(&background);
    let icon = NSImageView::imageViewWithImage(&bundle_icon(), mtm);
    icon.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
    icon.setFrame(NSRect::new(
        NSPoint::new((WIDTH - ICON) / 2.0, tile_top + 14.0),
        NSSize::new(ICON, ICON),
    ));
    column.addSubview(&icon);
    let name = text(
        mtm,
        "Musubi",
        &NSFont::systemFontOfSize(13.0),
        &NSColor::labelColor(),
    );
    name.setAlignment(NSTextAlignment::Center);
    name.setFrame(NSRect::new(
        NSPoint::new(tile_x, tile_top + 14.0 + ICON + 6.0),
        NSSize::new(TILE.width, 18.0),
    ));
    column.addSubview(&name);
    // Last, so it sits over the icon and name and every press on the tile reaches it.
    // SAFETY: AppTile adds no ivars, so NSView's `initWithFrame:` sets it up fully.
    let tile: Retained<AppTile> = unsafe {
        msg_send![AppTile::alloc(mtm), initWithFrame: NSRect::new(NSPoint::new(tile_x, tile_top), TILE)]
    };
    column.addSubview(&tile);
    y.set(tile_top + TILE.height + 14.0);

    let note = text(
        mtm,
        PICKER_NOTE,
        &NSFont::systemFontOfSize(11.0),
        &NSColor::tertiaryLabelColor(),
    );
    add(
        &note,
        PADDING,
        inner,
        tallest(&note, inner, [PICKER_NOTE, LIST_NOTE]),
        12.0,
    );
    // SAFETY: `dismiss:` is defined on GuideActions below, and the guide keeps the target
    // alive for as long as the button exists.
    let close = unsafe {
        NSButton::buttonWithTitle_target_action(
            ns_string!("Not now"),
            Some(actions),
            Some(sel!(dismiss:)),
            mtm,
        )
    };
    close.sizeToFit();
    let size = close.frame().size;
    add(
        &close,
        WIDTH - PADDING - size.width,
        size.width,
        size.height,
        0.0,
    );

    let height = (y.get() + PADDING).ceil();
    column.setFrameSize(NSSize::new(WIDTH, height));
    Card {
        view: backdrop(mtm, &column, height),
        height,
        tile_top,
        body,
        note,
    }
}

fn text(
    mtm: MainThreadMarker,
    value: &str,
    font: &NSFont,
    color: &NSColor,
) -> Retained<NSTextField> {
    let field = NSTextField::wrappingLabelWithString(&NSString::from_str(value), mtm);
    field.setFont(Some(font));
    field.setTextColor(Some(color));
    field
}

/// The height that fits each text in turn; leaves the field showing the last.
fn tallest<const N: usize>(field: &NSTextField, width: f64, texts: [&str; N]) -> f64 {
    texts
        .into_iter()
        .map(|value| {
            field.setStringValue(&NSString::from_str(value));
            fitted(field, width)
        })
        .fold(0.0, f64::max)
}

fn fitted(field: &NSTextField, width: f64) -> f64 {
    field
        .sizeThatFits(NSSize::new(width, f64::MAX))
        .height
        .ceil()
}

/// `NSGlassEffectView` from macOS 26, a popover blur before it.
fn backdrop(mtm: MainThreadMarker, content: &NSView, height: f64) -> Retained<NSView> {
    let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(WIDTH, height));
    if AnyClass::get(c"NSGlassEffectView").is_some() {
        let glass = NSGlassEffectView::initWithFrame(NSGlassEffectView::alloc(mtm), frame);
        glass.setCornerRadius(20.0);
        glass.setContentView(Some(content));
        return Retained::into_super(glass);
    }
    let blur = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), frame);
    blur.setMaterial(NSVisualEffectMaterial::Popover);
    blur.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
    blur.setState(NSVisualEffectState::Active);
    blur.addSubview(content);
    Retained::into_super(blur)
}

define_class!(
    /// Lays out top-down, so the card's rows stack from its top edge.
    // SAFETY: NSView has no subclassing requirements, and this class adds no Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MusubiGuideColumn"]
    struct FlippedView;

    impl FlippedView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

define_class!(
    /// Musubi's icon as a file being dragged: System Settings reads the app from the drop.
    // SAFETY: NSView has no subclassing requirements, and this class adds no Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MusubiGuideTile"]
    struct AppTile;

    impl AppTile {
        /// Musubi is not the active app, and the drag must start on the first press.
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(mouseDownCanMoveWindow))]
        fn mouse_down_can_move_window(&self) -> bool {
            false
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {}

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            if DRAGGING.swap(true, Ordering::SeqCst) {
                return;
            }
            let url = NSBundle::mainBundle().bundleURL();
            let item = NSDraggingItem::initWithPasteboardWriter(
                NSDraggingItem::alloc(),
                ProtocolObject::from_ref(&*url),
            );
            let at = self.convertPoint_fromView(event.locationInWindow(), None);
            let frame = NSRect::new(
                NSPoint::new(at.x - ICON / 2.0, at.y - ICON / 2.0),
                NSSize::new(ICON, ICON),
            );
            // SAFETY: an NSImage is what a dragging item's contents may be.
            unsafe { item.setDraggingFrame_contents(frame, Some(&bundle_icon())) };
            let items = NSArray::from_retained_slice(&[item]);
            self.beginDraggingSessionWithItems_event_source(&items, event, ProtocolObject::from_ref(self));
        }

        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            self.addCursorRect_cursor(self.bounds(), &NSCursor::openHandCursor());
        }
    }

    // SAFETY: every NSView conforms to NSObjectProtocol.
    unsafe impl NSObjectProtocol for AppTile {}

    // SAFETY: the one method below has the protocol's signature; the others are optional.
    unsafe impl NSDraggingSource for AppTile {
        /// No move: Finder takes a move literally, and a slip onto the Desktop would carry
        /// Musubi.app out of Applications. The list accepts copy, link or generic.
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn operation_mask(&self, _session: &NSDraggingSession, context: NSDraggingContext) -> NSDragOperation {
            if context == NSDraggingContext::OutsideApplication {
                NSDragOperation::Copy | NSDragOperation::Link | NSDragOperation::Generic
            } else {
                NSDragOperation::None
            }
        }

        #[unsafe(method(draggingSession:endedAtPoint:operation:))]
        fn ended(&self, _session: &NSDraggingSession, point: NSPoint, operation: NSDragOperation) {
            DRAGGING.store(false, Ordering::SeqCst);
            if operation == NSDragOperation::None {
                tracing::info!(x = point.x, y = point.y, "the drop was refused where it landed");
                REFUSED.store(true, Ordering::SeqCst);
            } else {
                tracing::info!(operation = operation.0, "the drop was taken");
            }
        }
    }
);

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and this class adds no Drop.
    #[unsafe(super(objc2_foundation::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MusubiGuideActions"]
    struct GuideActions;

    impl GuideActions {
        #[unsafe(method(dismiss:))]
        fn dismiss(&self, _sender: Option<&AnyObject>) {
            DISMISSED.store(true, Ordering::SeqCst);
        }
    }

    // SAFETY: every NSObject subclass conforms to NSObjectProtocol.
    unsafe impl NSObjectProtocol for GuideActions {}
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn musubi_is_opened_again_only_once_it_is_gone() {
        let opened = std::env::temp_dir().join(format!("musubi-opened-{}", std::process::id()));
        let mut quitting = Command::new("/bin/sleep").arg("0.7").spawn().unwrap();
        let mut opener = Command::new("/bin/sh")
            .args(["-c", OPEN_AFTER])
            .arg(&opened)
            .arg(quitting.id().to_string())
            .arg("/usr/bin/touch")
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(!opened.exists(), "it is still quitting");
        quitting.wait().unwrap();
        assert!(opener.wait().unwrap().success());
        assert!(opened.exists());
        let _ = std::fs::remove_file(opened);
    }

    fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
        NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
    }

    const SCREEN: NSRect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1600.0, 1000.0));
    const PANEL: NSSize = NSSize::new(288.0, 320.0);

    #[test]
    fn the_panel_docks_right_of_system_settings_level_with_its_list() {
        let at = dock(rect(200.0, 200.0, 700.0, 600.0), SCREEN, PANEL);
        assert_eq!(at, NSPoint::new(914.0, 800.0 - LIST_TOP - 320.0));
    }

    #[test]
    fn with_no_room_on_the_right_it_docks_left() {
        let at = dock(rect(1000.0, 200.0, 590.0, 600.0), SCREEN, PANEL);
        assert_eq!(at.x, 1000.0 - GAP - 288.0);
    }

    #[test]
    fn with_no_room_either_side_it_sits_over_the_right_edge_and_on_screen() {
        let at = dock(rect(0.0, 0.0, 1600.0, 300.0), SCREEN, PANEL);
        assert_eq!(at, NSPoint::new(1600.0 - 288.0 - GAP, 0.0));
    }

    const SETTINGS: i32 = 10;

    fn window(pid: i32, layer: f64, frame: NSRect) -> Window {
        Window { pid, layer, frame }
    }

    #[test]
    fn system_settings_is_its_largest_ordinary_window() {
        let main = rect(200.0, 200.0, 700.0, 600.0);
        let windows = [
            window(SETTINGS, 101.0, rect(300.0, 300.0, 900.0, 900.0)),
            window(SETTINGS, 0.0, rect(250.0, 250.0, 300.0, 200.0)),
            window(SETTINGS, 0.0, main),
        ];
        let seen = pick(&windows, SETTINGS, |_| false).unwrap();
        assert_eq!(seen.settings, main);
    }

    #[test]
    fn the_picker_service_window_over_system_settings_is_the_picker() {
        let main = rect(200.0, 200.0, 700.0, 600.0);
        let sheet = rect(260.0, 300.0, 580.0, 420.0);
        let windows = [
            window(77, 0.0, rect(1000.0, 0.0, 400.0, 400.0)),
            window(42, 0.0, sheet),
            window(SETTINGS, 0.0, main),
        ];
        let seen = pick(&windows, SETTINGS, |pid| pid == 42 || pid == 77).unwrap();
        assert_eq!(seen.picker, Some(sheet));
    }

    #[test]
    fn the_plus_menu_is_the_menu_and_not_the_picker() {
        let main = rect(772.0, 30.0, 740.0, 949.0);
        let windows = [
            window(42, MENU_LAYER, rect(951.0, 610.0, 291.0, 243.0)),
            window(SETTINGS, 0.0, main),
        ];
        let seen = pick(&windows, SETTINGS, |pid| pid == 42).unwrap();
        assert_eq!((seen.picker, seen.menu), (None, true));
    }

    #[test]
    fn a_sheet_of_system_settings_itself_is_not_the_picker() {
        let main = rect(200.0, 200.0, 700.0, 600.0);
        let windows = [
            window(SETTINGS, 0.0, rect(260.0, 300.0, 580.0, 420.0)),
            window(SETTINGS, 0.0, main),
        ];
        assert_eq!(pick(&windows, SETTINGS, |_| false).unwrap().picker, None);
    }

    #[test]
    fn menus_and_other_apps_windows_are_not_the_picker() {
        let main = rect(200.0, 200.0, 700.0, 600.0);
        let windows = [
            window(SETTINGS, 101.0, rect(300.0, 300.0, 220.0, 300.0)),
            window(SETTINGS, 0.0, rect(300.0, 300.0, 120.0, 90.0)),
            window(99, 0.0, rect(250.0, 250.0, 600.0, 500.0)),
            window(SETTINGS, 0.0, main),
        ];
        assert_eq!(pick(&windows, SETTINGS, |_| false).unwrap().picker, None);
    }

    #[test]
    fn the_ghost_fades_in_at_the_tile_flies_over_and_fades_at_the_list() {
        let (from, to) = (NSPoint::new(100.0, 100.0), NSPoint::new(500.0, 200.0));
        assert_eq!(flight(from, to, 0.0), Some((from, 0.0)));
        let (middle, opacity) = flight(from, to, APPEAR + FLY / 2.0).unwrap();
        assert!(middle.y > 150.0, "bows upward, at {middle:?}");
        assert_eq!(opacity, GHOST_OPACITY);
        assert_eq!(flight(from, to, APPEAR + FLY).map(|(at, _)| at), Some(to));
        assert_eq!(flight(from, to, APPEAR + FLY + FADE + 0.1), None);
    }
}
