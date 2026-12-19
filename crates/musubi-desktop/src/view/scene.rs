//! A state to open the window in, so each view can be checked by its screenshot without
//! touching the saved preferences. Debug builds only: `MUSUBI_SCENE` holds `key=value`
//! pairs joined by commas, such as `control=Back,open=palette:down,look=kde,theme=light`.
//!
//! `mouse=G203` picks the first mouse so named, once it connects (`just hardware` connects them
//! all), and `open=memory` asks to change its memory.
//!
//! `setup=opening` plays the opening of the first time, held `at=<ms>` for a still, and
//! `setup=<0 to 5>` starts at that one of the first steps, with `control=DPI` given a gesture
//! already.
//!
//! Settings: `open=settings` opens its window as well, at `section=general|appearance|
//! shortcuts|permissions|about`, with `menu=language` dropped open. `access=allowed|denied|
//! dry-run` sets what the sidebar's foot and Permissions say about pressing keys. `tray=menu`
//! opens Windows' tray menu mid-screen.
//!
//! Updates: `update=idle|checking|uptodate|failed` sets the check's state in About and updates,
//! and `downloading|ready|installing|by-hand|not-installed` that of a newer version, which the
//! sidebar's card offers once downloaded; `press=install` installs a real one as soon as it is
//! ready; `updated=<version>`
//! plays the opening after an update from that version; `open=whatsnew` opens What's new for
//! the version running, rolling from `updated` when given, and `open=whatsnew-available` for
//! one on offer; `at=<ms>` holds those moments that far in, for a still.
//!
//! `size=960x620` opens the window at that size. `close=main` closes it after a second and
//! opens it again two seconds later, once per run. `cycle=N` closes and reopens it N times, in
//! release builds too (`cycle`).

use std::sync::atomic::{AtomicBool, Ordering};

use musubi_core::Direction;

use super::{Mode, Slot};
use crate::{
    install::Staged,
    model::{Delivery, UpdateState},
    prefs::{Look, Prefs, Theme},
    update::{self, Release, Version},
};

pub(super) fn get(key: &str) -> Option<String> {
    let scene = std::env::var("MUSUBI_SCENE").ok()?;
    scene.split(',').find_map(|pair| {
        let (name, value) = pair.split_once('=')?;
        (name.trim() == key).then(|| value.trim().to_owned())
    })
}

/// The button `control=` names, given a gesture already for the last of the first steps.
pub(super) fn first_button() -> Option<&'static str> {
    let late = matches!(get("setup").as_deref(), Some("4" | "5"));
    let name = get("control").filter(|_| late)?;
    ["DPI", "Back", "Forward", "Middle", "Gesture"]
        .into_iter()
        .find(|known| *known == name)
}

/// Set once the first steps have moved on, so `setup=` stops holding them.
static STEPPED: AtomicBool = AtomicBool::new(false);

pub(super) fn stepped(to: u8) {
    if get("setup").is_some_and(|step| step.parse() != Ok(to)) {
        STEPPED.store(true, Ordering::Relaxed);
    }
}

/// Set once the sidebar is shown or hidden by hand, so `sidebar=` stops holding it.
static SIDEBAR_BY_HAND: AtomicBool = AtomicBool::new(false);

pub(super) fn sidebar_by_hand() {
    SIDEBAR_BY_HAND.store(true, Ordering::Relaxed);
}

/// Another system's look a scene's `look=mac|windows|kde|gnome` asks for.
pub(crate) fn look() -> Option<Look> {
    match get("look").as_deref()? {
        "mac" => Some(Look::Mac),
        "windows" => Some(Look::Windows),
        "kde" => Some(Look::Kde),
        "gnome" => Some(Look::Gnome),
        _ => None,
    }
}

/// The saved preferences with the scene's theme and `sidebar=hidden|shown` over them.
pub(super) fn prefs(mut prefs: Prefs) -> Prefs {
    match get("theme").as_deref() {
        Some("light") => prefs.theme = Theme::Light,
        Some("dark") => prefs.theme = Theme::Dark,
        _ => {}
    }
    // Only where the steps start: they go on from there by themselves.
    if let Some(step) = get("setup").and_then(|step| step.parse().ok())
        && !STEPPED.load(Ordering::Relaxed)
    {
        prefs.setup = crate::prefs::Setup::Step(step);
        prefs.steps_round = 0;
    }
    match get("sidebar").as_deref() {
        _ if SIDEBAR_BY_HAND.load(Ordering::Relaxed) => {}
        Some("hidden") => prefs.sidebar = false,
        Some("shown") => prefs.sidebar = true,
        _ => {}
    }
    prefs
}

/// True the first time only: a window opened again must not close again.
pub(super) fn first_close() -> bool {
    static CLOSED: AtomicBool = AtomicBool::new(false);
    !CLOSED.swap(true, Ordering::Relaxed)
}

/// Whether Musubi may press keys and whether this is a dry run, as `access=` sets them.
pub(super) fn access() -> Option<(bool, bool)> {
    match get("access").as_deref()? {
        "allowed" => Some((true, false)),
        "denied" => Some((false, false)),
        "dry-run" => Some((true, true)),
        _ => None,
    }
}

/// The mode `modes=gestures` shows the chosen control in; of several joined by `+`, the last.
pub(super) fn mode(name: &str) -> Option<Mode> {
    match name {
        "default" => Some(Mode::Default),
        "action" => Some(Mode::Action),
        "gestures" => Some(Mode::Gestures),
        _ => None,
    }
}

/// The slot `palette:<slot>` or `feel:<slot>` names, or `None` for the control's one action.
pub(super) fn slot(open: &str) -> Option<Slot> {
    match open.split_once(':')?.1 {
        "tap" => Some(Slot::Tap),
        "up" => Some(Slot::Swipe(Direction::Up)),
        "down" => Some(Slot::Swipe(Direction::Down)),
        "left" => Some(Slot::Swipe(Direction::Left)),
        "right" => Some(Slot::Swipe(Direction::Right)),
        _ => None,
    }
}

/// A release to offer, with the release notes' highlights as its feed's.
pub(super) fn release() -> Release {
    Release {
        version: Version::parse("0.2.0").expect("a version"),
        notes_url: "https://github.com/BrielOtero/musubi/releases/tag/v0.2.0".into(),
        highlights: update::running_highlights()
            .into_iter()
            .map(|highlight| highlight.title.to_string())
            .collect(),
        assets: Default::default(),
    }
}

pub(super) fn update_state(name: &str) -> Option<UpdateState> {
    Some(match name {
        "idle" => UpdateState::Idle,
        "checking" => UpdateState::Checking,
        "uptodate" => UpdateState::UpToDate,
        "downloading" => UpdateState::Available(release(), Delivery::Downloading),
        "ready" => UpdateState::Available(release(), Delivery::Ready(Staged::default())),
        "installing" => UpdateState::Available(release(), Delivery::Installing),
        "by-hand" => UpdateState::Available(release(), Delivery::ByHand),
        "not-installed" => UpdateState::Available(release(), Delivery::Failed),
        "failed" => UpdateState::Failed,
        _ => return None,
    })
}
