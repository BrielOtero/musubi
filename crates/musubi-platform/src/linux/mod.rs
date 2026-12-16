//! Linux: keys and clicks through Musubi's own uinput device, the mice read through evdev,
//! and each desktop's own way of doing its actions.

mod apps;
mod input;
mod mice;

use std::{process::Command as Process, time::Duration};

use musubi_core::{
    Action, App, Command, MouseButton, Os, Point, ScrollDirection, Scrolling, Step, SystemAction,
};

use crate::{
    desktops::{Desktop, Way, way},
    keymaps::linux as codes,
};

pub use apps::{app_icon_png, front_app, installed_apps, running_apps};

/// How often the app in front is looked at (`watch_front_app`).
const FRONT_WATCH: Duration = Duration::from_millis(400);

fn chord(usage: u8, modifiers: u8) -> Option<Vec<u16>> {
    let Some(key) = codes::key(usage) else {
        tracing::warn!(usage, "no Linux key for this usage");
        return None;
    };
    let mut order: Vec<u16> = codes::MODIFIERS
        .iter()
        .filter(|(bit, _)| modifiers & bit != 0)
        .map(|&(_, key)| key)
        .collect();
    order.push(key);
    Some(order)
}

fn button(button: MouseButton) -> u16 {
    match button {
        MouseButton::Middle => codes::BUTTON_MIDDLE,
        MouseButton::Back => codes::BUTTON_SIDE,
        MouseButton::Forward => codes::BUTTON_EXTRA,
    }
}

fn notch(direction: ScrollDirection) {
    match direction {
        ScrollDirection::Up => input::wheel(true, 1),
        ScrollDirection::Down => input::wheel(true, -1),
        ScrollDirection::Left => input::wheel(false, -1),
        ScrollDirection::Right => input::wheel(false, 1),
    }
}

fn desktop() -> Desktop {
    Desktop::from_current(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default())
}

fn system(action: SystemAction) {
    match way(desktop(), action) {
        Way::Keys(keys) => input::tap(keys),
        Way::Run(command) => {
            let started = Process::new(command[0]).args(&command[1..]).spawn();
            match started {
                Ok(mut child) => {
                    std::thread::spawn(move || child.wait());
                }
                Err(error) => tracing::warn!(%error, program = command[0], "could not run it"),
            }
        }
        Way::Nothing => {
            tracing::info!(?action, desktop = ?desktop(), "this desktop has no way to do it")
        }
    }
}

pub fn execute(step: Step) {
    let (action, down) = match step {
        Step::Press(action) => (action, true),
        Step::Release(action) => (action, false),
        // Never made here: no Linux desktop animates a mouse's swipe (`glides`).
        Step::Glide(_) => return,
    };
    match action {
        Action::Key { usage, modifiers } => {
            if let Some(order) = chord(usage, modifiers) {
                input::keys(&order, down);
            }
        }
        Action::Command(command) => {
            let (usage, modifiers) = Command::keys(command, Os::Linux);
            if let Some(order) = chord(usage, modifiers) {
                input::keys(&order, down);
            }
        }
        Action::Media(usage) => match codes::media(usage) {
            Some(key) => input::keys(&[key], down),
            None => tracing::warn!(usage, "no Linux key for this media usage"),
        },
        Action::Click(which) => input::button(button(which), down),
        Action::Scroll(direction) if down => notch(direction),
        Action::System(action) if down => system(action),
        Action::Scroll(_) | Action::System(_) => {}
    }
}

/// Makes Musubi's input device and starts reading the mice; false when uinput is closed
/// to this user, which a udev rule or the input group opens.
pub fn prepare() -> bool {
    mice::start();
    input::ready()
}

pub fn allowed() -> bool {
    std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/uinput")
        .is_ok()
}

pub fn set_scrolling(scrolling: Scrolling) {
    if scrolling != Scrolling::default() {
        tracing::info!("scrolling stays as the system sets it: Musubi changes it on macOS only");
    }
}

pub fn watch_buttons(on_change: impl Fn(u16) + Send + Sync + 'static) {
    mice::watch(on_change);
}

pub fn bind_buttons(bound: u16) {
    mice::bind(bound);
}

pub fn leave_to_own_protocol(products: std::collections::BTreeSet<(u16, u16)>) {
    mice::leave_to_own_protocol(products);
}

pub fn any_mouse_controls() -> Option<u16> {
    mice::detected()
}

/// Where the mice's movement has taken a pointer, in their own counts: under Wayland no
/// program may ask where the real pointer is, and a gesture needs only the travel.
pub fn pointer() -> Option<Point> {
    Some(mice::position())
}

/// Looks at the app in front now and then, and reports each change: each desktop has its own
/// notice, or none, and asking works the same on all.
pub fn watch_front_app(changed: impl Fn(Option<App>) + Send + Sync + 'static) {
    let started = std::thread::Builder::new()
        .name("musubi-front-app".into())
        .spawn(move || {
            let mut last: Option<App> = None;
            loop {
                let front = front_app();
                if front != last {
                    changed(front.clone());
                    last = front;
                }
                std::thread::sleep(FRONT_WATCH);
            }
        });
    if let Err(error) = started {
        tracing::warn!(%error, "could not start watching the app in front");
    }
}
