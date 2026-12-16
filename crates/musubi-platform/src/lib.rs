//! Carries out `musubi-core`'s steps on the running operating system.

use musubi_core::{Point, Scrolling, Step};

#[cfg(target_os = "macos")]
mod apps;
#[cfg(target_os = "macos")]
mod buttons;
#[cfg(target_os = "macos")]
mod dock_swipe;
#[cfg(target_os = "macos")]
mod keymap;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
mod running;
#[cfg(target_os = "macos")]
mod scroll;
#[cfg(target_os = "macos")]
mod system_shortcuts;

#[cfg(any(windows, target_os = "linux", test))]
mod controls;
#[cfg(any(target_os = "linux", test))]
mod desktops;
#[cfg(any(windows, target_os = "linux", test))]
mod keymaps;
#[cfg(target_os = "linux")]
mod linux;
mod recording;
#[cfg(any(windows, test))]
mod shortcut;
#[cfg(windows)]
mod windows;

/// The module that carries out everything on a system other than macOS.
#[cfg(target_os = "linux")]
use linux as other;
#[cfg(windows)]
use windows as other;

/// Marks the events Musubi posts, so its own taps let them through.
#[cfg(target_os = "macos")]
pub(crate) const OURS: i64 = 0x6d75_7375_6269;
/// Marks a wheel notch Musubi posts for an action: the scrolling tap still adjusts it like
/// any notch, while the buttons tap passes it on, so it is never read back as a tilt.
#[cfg(target_os = "macos")]
pub(crate) const OURS_NOTCH: i64 = OURS + 1;

/// Tells `sink` each button but left and right, and each tilt, that a mouse presses, by the
/// system's own number, whether or not Musubi knows it; `None` stops. Of a keyboard's keys
/// only F13 up are told, since mice send those.
pub fn record(sink: Option<Box<dyn Fn(String) + Send>>) {
    #[cfg(target_os = "macos")]
    if sink.is_some() {
        buttons::start();
    }
    recording::set(sink);
}

/// Reports the controls held on any mouse (`musubi_core::any_mouse`), each time they
/// change, for those bound with [`bind_buttons`].
pub fn watch_buttons(on_change: impl Fn(u16) + Send + Sync + 'static) {
    #[cfg(target_os = "macos")]
    buttons::watch(on_change);
    #[cfg(not(target_os = "macos"))]
    other::watch_buttons(on_change);
}

/// The controls of any mouse Musubi acts on instead of the system: they are taken from
/// other apps and reported to [`watch_buttons`]. None leaves every mouse untouched.
pub fn bind_buttons(bound: u16) {
    #[cfg(target_os = "macos")]
    buttons::bind(bound);
    #[cfg(not(target_os = "macos"))]
    other::bind_buttons(bound);
}

/// The products (vendor, product) whose buttons Musubi reads through their own protocol:
/// their presses as the system reports them are left alone, so one press is not acted on
/// twice. Only Linux reads each mouse apart; macOS and Windows report every mouse as one.
pub fn leave_to_own_protocol(products: std::collections::BTreeSet<(u16, u16)>) {
    #[cfg(target_os = "linux")]
    other::leave_to_own_protocol(products);
    #[cfg(not(target_os = "linux"))]
    let _ = products;
}

/// The `musubi_core::any_mouse` controls the connected mice report having. `None` on macOS,
/// whose event tap reports a mouse's buttons only as they are pressed.
pub fn any_mouse_controls() -> Option<u16> {
    #[cfg(target_os = "macos")]
    return None;
    #[cfg(not(target_os = "macos"))]
    other::any_mouse_controls()
}

/// Whether views and desktops can follow the movement, as on a trackpad: the system
/// animates them only on macOS, and only on a release whose swipe events Musubi knows.
pub fn glides() -> bool {
    #[cfg(target_os = "macos")]
    return dock_swipe::available();
    #[cfg(not(target_os = "macos"))]
    false
}

/// Whether the system lets Musubi post input; asks the first time. Without it macOS
/// drops posted events silently, so the caller should tell the person.
pub fn prepare() -> bool {
    #[cfg(target_os = "macos")]
    return macos::prepare();
    #[cfg(not(target_os = "macos"))]
    other::prepare()
}

/// Whether the system lets Musubi post input, without asking.
pub fn allowed() -> bool {
    #[cfg(target_os = "macos")]
    return macos::allowed();
    #[cfg(not(target_os = "macos"))]
    other::allowed()
}

/// How mouse wheels scroll from the next notch on; the default leaves them alone.
pub fn set_scrolling(scrolling: Scrolling) {
    #[cfg(target_os = "macos")]
    scroll::set(scrolling);
    #[cfg(not(target_os = "macos"))]
    other::set_scrolling(scrolling);
}

pub use musubi_core::App;

/// The app in front, to follow it with that app's profile.
pub fn front_app() -> Option<App> {
    #[cfg(target_os = "macos")]
    return apps::front();
    #[cfg(not(target_os = "macos"))]
    other::front_app()
}

/// Calls `changed` with the app in front whenever another comes forward. Some systems never say
/// (macOS without a main run loop, GNOME and KDE under Wayland), so callers keep looking now
/// and then.
pub fn watch_front_app(changed: impl Fn(Option<App>) + Send + Sync + 'static) {
    #[cfg(target_os = "macos")]
    apps::watch_front(changed);
    #[cfg(not(target_os = "macos"))]
    other::watch_front_app(changed);
}

/// Every app installed, to add one that is not running for a profile.
pub fn installed_apps() -> Vec<App> {
    #[cfg(target_os = "macos")]
    return apps::installed();
    #[cfg(not(target_os = "macos"))]
    other::installed_apps()
}

/// An app's icon as a PNG, `pixels` wide, by the app's executable.
pub fn app_icon_png(executable: &str, pixels: f64) -> Option<Vec<u8>> {
    #[cfg(target_os = "macos")]
    return apps::icon_png(executable, pixels);
    #[cfg(not(target_os = "macos"))]
    other::app_icon_png(executable, pixels)
}

/// The apps running now with a place in the Dock, to pick one for a profile or to scroll
/// its own way.
pub fn running_apps() -> Vec<App> {
    #[cfg(target_os = "macos")]
    return apps::regular();
    #[cfg(not(target_os = "macos"))]
    other::running_apps()
}

/// The scrolling app whose settings Musubi imports: its executable, as the end of a path, and
/// its preferences file in the home folder.
#[cfg(target_os = "macos")]
const OTHER_SCROLLER_EXECUTABLE: &str = "/Mos.app/Contents/MacOS/Mos";
#[cfg(target_os = "macos")]
const OTHER_SCROLLER_PREFERENCES: &str = "Library/Preferences/com.caldis.Mos.plist";

/// Whether the other scrolling app is running: it changes the wheel too, so with both, a
/// reversed wheel is turned twice and smoothing is smoothed again.
pub fn other_scroller_running() -> bool {
    #[cfg(target_os = "macos")]
    return apps::running()
        .iter()
        .any(|app| app.path.ends_with(OTHER_SCROLLER_EXECUTABLE));
    #[cfg(not(target_os = "macos"))]
    false
}

/// The other scrolling app's settings on this computer, when it has saved any.
pub fn imported_scrolling() -> Option<Scrolling> {
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME")?;
        let file = std::path::Path::new(&home).join(OTHER_SCROLLER_PREFERENCES);
        if !file.exists() {
            return None;
        }
        musubi_core::scroll_import::import(|key| apps::preference(&file, key))
    }
    #[cfg(not(target_os = "macos"))]
    None
}

pub fn pointer() -> Option<Point> {
    #[cfg(target_os = "macos")]
    return macos::pointer();
    #[cfg(not(target_os = "macos"))]
    other::pointer()
}

pub fn execute(step: Step) {
    #[cfg(target_os = "macos")]
    macos::execute(step);
    #[cfg(not(target_os = "macos"))]
    other::execute(step);
}
