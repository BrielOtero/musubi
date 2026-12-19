use crate::i18n::msg;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{
    AnyElement, ClickEvent, Context, Entity, FocusHandle, FontWeight, Image, ImageFormat,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render, Rgba,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
    WindowAppearance, WindowTextSystem, div, prelude::FluentBuilder as _, px,
};
use musubi_core::{
    Action, App, Back, Binding, Command, Direction, Gesture, InApp, MouseButton, Swipe,
    SystemAction,
};

use crate::{
    assets::{Icon, icon},
    i18n::Lang,
    keys,
    layout::{self, Spot},
    model::Model,
    motion::{self, EASE_OUT, Motions, Timing},
    palette::{Palette, Tabs},
    prefs::{Look, Prefs, Setup, Theme},
};

mod all_mice;
mod buttons;
#[cfg(all(test, debug_assertions))]
mod clicks;
mod cycle;
mod frame;
mod gesture_pad;
mod home;
mod ideas;
mod onigiri;
mod plan;
mod profiles;
mod reporting;
#[cfg(debug_assertions)]
mod scene;
mod scroll;
mod settings;
mod settings_window;
mod setup;
mod shell;
mod shortcut;
mod teleport;
mod updates;

use frame::Choice;
pub(crate) use onigiri::{Expression, paint_expression};
pub(crate) use plan::{MIN_HEIGHT, MIN_WIDTH};
use scroll::Scroll;
use settings::Tab;
pub(crate) use settings_window::{SETTINGS_LEAST, SETTINGS_SIZE, Section};
pub(crate) use setup::{STEPS_ROUND, after_opening, first_step_due};
use shell::Menu;

/// Clicking and scrolling stay with the mouse: Musubi cannot switch off the mouse's own
/// action for these, so an assignment would double it, or take clicking away.
const LOCKED: [&str; 4] = ["Left", "Right", "Scroll up", "Scroll down"];
/// A wheel step reports no release, so a wheel's action fires once per flick: on its first
/// step, then not again until the wheel has been still this long.
const WHEEL_SETTLE: Duration = Duration::from_millis(300);
const DOT_GROW: Timing = Timing::new(180, EASE_OUT);
/// Selecting a control happens often, so the editor only settles in briefly.
const EDITOR_SETTLE: Duration = Duration::from_millis(140);
const PRESS_PULSE: Duration = Duration::from_millis(520);
const DIALOG: Timing = Timing::asymmetric(220, 140, EASE_OUT).fade();
const MEDIA: [Action; 6] = [
    Action::Media(0xcd),
    Action::Media(0xb5),
    Action::Media(0xb6),
    Action::Media(0xe9),
    Action::Media(0xea),
    Action::Media(0xe2),
];
const CLICKS: [Action; 3] = [
    Action::Click(MouseButton::Middle),
    Action::Click(MouseButton::Back),
    Action::Click(MouseButton::Forward),
];
const EDITING: [Action; 5] = [
    Action::Command(Command::Copy),
    Action::Command(Command::Cut),
    Action::Command(Command::Paste),
    Action::Command(Command::Undo),
    Action::Command(Command::Redo),
];
const BROWSING: [Action; 9] = [
    Action::Command(Command::PreviousTab),
    Action::Command(Command::NextTab),
    Action::Command(Command::NewTab),
    Action::Command(Command::CloseTab),
    Action::Command(Command::ReopenTab),
    Action::Command(Command::Reload),
    Action::Command(Command::ZoomIn),
    Action::Command(Command::ZoomOut),
    Action::Command(Command::ActualSize),
];
const SYSTEM: [Action; 9] = [
    Action::System(SystemAction::Overview),
    Action::System(SystemAction::AppWindows),
    Action::System(SystemAction::ShowDesktop),
    Action::System(SystemAction::Apps),
    Action::System(SystemAction::PreviousDesktop),
    Action::System(SystemAction::NextDesktop),
    Action::System(SystemAction::Search),
    Action::System(SystemAction::Screenshot),
    Action::System(SystemAction::LockScreen),
];

/// One of Musubi's own keyboard shortcuts: the system's command key (⌘ on macOS, Ctrl
/// elsewhere) with `key`, as GPUI names it. `key_down` acts on them; Settings lists them.
#[derive(Clone, Copy)]
struct Shortcut {
    name: crate::i18n::Msg,
    key: &'static str,
    /// Control with ⌘ as well; macOS only, since elsewhere Control is the command key.
    control: bool,
}

impl Shortcut {
    fn pressed(&self, keystroke: &gpui::Keystroke) -> bool {
        let held = &keystroke.modifiers;
        let command = if cfg!(target_os = "macos") {
            held.platform && held.control == self.control
        } else {
            held.control && !held.platform
        };
        command && !held.shift && !held.alt && keystroke.key == self.key
    }
}

const OPEN_SETTINGS: Shortcut = Shortcut {
    name: msg::SHORTCUT_OPEN_SETTINGS,
    key: ",",
    control: false,
};
const UNDO: Shortcut = Shortcut {
    name: msg::SHORTCUT_UNDO,
    key: "z",
    control: false,
};
/// ⌃⌘S is macOS's own Show Sidebar; elsewhere Ctrl+S means Save, so Ctrl+B, as code editors
/// have it.
const TOGGLE_SIDEBAR: Shortcut = Shortcut {
    name: msg::SHORTCUT_TOGGLE_SIDEBAR,
    key: if cfg!(target_os = "macos") { "s" } else { "b" },
    control: cfg!(target_os = "macos"),
};
/// In the order Settings lists them.
const SHORTCUTS: [Shortcut; 3] = [OPEN_SETTINGS, TOGGLE_SIDEBAR, UNDO];

/// The largest the window draws each kind of render, in points, smallest first: `renders`
/// keeps a copy for each, so a picture drawn larger never outgrows its copy.
pub(crate) const RENDER_POINTS: [f32; 3] = [shell::THUMBNAIL, home::PHOTO, buttons::PHOTO_LARGEST];

/// Which of Musubi's windows a view draws: both share the look, the kit and What's new.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Main,
    /// Opening at this section.
    Settings(Section),
}

/// A panel over the window, opened from the sidebar, a shortcut or a link.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Overlay {
    #[default]
    None,
    AddDevice,
    /// The Customize… sheet for the chosen control's gesture.
    Feel,
    /// What's new in a version: the one running, or one available.
    WhatsNew,
    /// Asks before a control is bound that needs the mouse's memory changed, then sets its
    /// mode.
    MouseMemory(Mode),
    /// Makes a report of a button Musubi misses (`report`).
    Report,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    /// Every mouse, app profile and recent change at a glance; Musubi opens on it.
    Home,
    /// The chosen device's page.
    Mouse,
    /// What applies to every mouse: scrolling.
    AllMice,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Mode {
    Default,
    Action,
    Gestures,
}

impl Mode {
    fn of(binding: Option<Binding>) -> Self {
        match binding {
            None => Self::Default,
            Some(Binding::Hold(_) | Binding::Settle { .. }) => Self::Action,
            Some(Binding::Gesture(_)) => Self::Gestures,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Tap,
    Swipe(Direction),
    /// What coming back to the middle does after a swipe this way.
    Back(Direction),
}

pub struct MusubiWindow {
    model: Entity<Model>,
    kind: Kind,
    section: Section,
    selected: usize,
    /// The side the mouse is shown from, when it has several.
    view: layout::View,
    /// A mode picked but not filled in yet; the binding changes once an action is chosen.
    pending_mode: Option<Mode>,
    slot: Slot,
    recording: bool,
    /// A shortcut being written instead of pressed.
    composer: Option<shortcut::Composer>,
    /// The action palette is open for the chosen control's slot, or its one action.
    palette_open: bool,
    /// On a page too narrow for both, the editor shown in place of the mouse
    /// (`buttons::ONE_PANE`): a control was chosen, until the way back is taken.
    editor_alone: bool,
    /// Whether the page is too narrow for the mouse and the editor side by side.
    one_pane: bool,
    /// The sidebar over the page, in a window too narrow for it beside the page, and the page
    /// it was asked for on: going to another closes it.
    peek: Option<(Page, Tab)>,
    /// Whether the window is too narrow for the sidebar beside the page.
    narrow: bool,
    palette_query: String,
    /// The palette's highlighted row, counted across its groups.
    palette_row: usize,
    /// Each control's own directions as they were before a preset or Clear replaced them,
    /// for Custom to bring back.
    kept_custom: HashMap<buttons::ControlKey, Gesture>,
    /// Each control's binding in each mode it left, restored on switching back.
    kept_by_mode: HashMap<(buttons::ControlKey, Mode), Binding>,
    menu: Option<Menu>,
    /// When a preset last filled the pie, for its quarters to flash in turn.
    preset_at: Option<Instant>,
    /// Controls pressed at the last frame, by their bits: a new press selects.
    pressed_seen: u16,
    /// The chosen control's binding as of the last frame, for keys between frames.
    current_binding: Option<Binding>,
    focus: FocusHandle,
    palette: Palette,
    lang: Lang,
    /// The app icon, drawn once for the dialogs' headers.
    icon: Arc<Image>,
    /// The rice for the sidebar's mark, or Settings' larger one.
    marks: Marks,
    /// The rice for What's new's larger mark.
    popup_marks: Marks,
    /// The light and the card after an update, while they show.
    opening: Option<updates::Opening>,
    /// The version an update came from, and when the window will have settled enough to show
    /// it.
    opening_due: Option<(String, Instant)>,
    /// What What's new shows, kept while it fades out.
    whats_new: Option<updates::WhatsNew>,
    first: setup::FirstSteps,
    trip: teleport::Trip,
    places: std::rc::Rc<Cell<teleport::Places>>,
    /// Holds every animation timed by `since` this far in, for a test to look at.
    #[cfg(test)]
    held_at: Option<Duration>,
    /// The newer version offered here, once the window had been in front for a while.
    offer_shown: Option<crate::update::Version>,
    in_front_since: Option<Instant>,
    /// When the card offering a newer version was closed, while it fades.
    offer_closed: Option<Instant>,
    /// When a redraw already asked for is due.
    redraw_at: Cell<Option<Instant>>,
    /// The window's height at the last frame, for panels over it to fit.
    window_height: f32,
    home_scroll: Scroll,
    feel_scroll: Scroll,
    reporting: Option<reporting::Reporting>,
    /// A control's gesture as it was before one sensitivity was given to every direction, to
    /// bring each one's back.
    kept_steps: Option<(buttons::ControlKey, Gesture)>,
    sidebar_face: Option<onigiri::Play>,
    /// The menu a press outside it just closed: landing on the menu's own button, the same
    /// press must not open it again.
    menu_closed: Option<(Menu, Instant)>,
    /// The change the toast has a wake-up set for, to fade out on time.
    toast_wake: Cell<Option<Instant>>,
    /// The expression a wake-up is set to end, with reduced motion, when nothing moves.
    face_wake: Cell<Option<Instant>>,
    /// Where the device switcher was drawn last frame, for its menu to drop from it.
    switcher_at: std::rc::Rc<Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    /// The page shown last frame: arriving at Home says hello.
    last_page: Option<Page>,
    /// When hovering the sidebar's mark last made the Cat face, to space them by
    /// `onigiri::CAT_EVERY`.
    cat_at: Option<Instant>,
    /// The system's accent colour, read again whenever the system appearance changes.
    accent: Option<Rgba>,
    /// The UI font found for a look, if any of its fonts is installed.
    font: Option<(Look, Option<SharedString>)>,
    /// What was last asked of the window itself, so it is asked only on a change: whether
    /// macOS's own buttons show, and the theme forced on the window.
    #[cfg_attr(
        not(target_os = "macos"),
        allow(dead_code, reason = "macOS asks the window")
    )]
    window_buttons: Option<bool>,
    #[cfg_attr(
        not(target_os = "macos"),
        allow(dead_code, reason = "macOS asks the window")
    )]
    forced_theme: Option<Theme>,
    /// Whether the opening was playing over this window last frame.
    under_opening: bool,
    /// The theme Mica was tinted with, and the system's then.
    #[cfg(windows)]
    tinted: Option<(bool, bool)>,
    /// The system draws the window's frame and buttons, so the look's own stay out.
    framed_by_system: bool,
    /// The chosen control's name, which keeps it chosen when the controls shown change.
    selected_name: Option<&'static str>,
    #[cfg(debug_assertions)]
    scene_played: bool,
    /// Every eased value in the window, read once per frame.
    motions: RefCell<Motions<MotionKey>>,
    editor_scroll: Scroll,
    settings_scroll: Scroll,
    /// For measuring labels, so a tab's highlight can take exactly a tab's width.
    text_system: Option<Arc<WindowTextSystem>>,
    default_font: SharedString,
    overlay: Overlay,
    /// The panel on screen, kept while it fades out after it was closed.
    shown_overlay: Overlay,
    /// Where each of Settings' menu buttons was drawn last frame, for its menu to drop from.
    menu_anchors: std::rc::Rc<RefCell<HashMap<&'static str, gpui::Bounds<gpui::Pixels>>>>,
    page: Page,
    tab: Tab,
    /// The app whose buttons are being set on the Buttons tab; `None` for every app.
    app: Option<App>,
    /// The list of apps to add, while it is open.
    app_picker: Option<profiles::AppPicker>,
    /// The profile's name as typed, while renaming it.
    renaming: Option<String>,
    /// Remove was clicked once for the app being set; a second click removes it.
    removing: bool,
    /// The mouse's own choices for the selected control are shown, not folded away.
    mouse_choices: bool,
    pad: RefCell<gesture_pad::Pad>,
    /// The device, its connection and the controls shown, as last seen: a change re-picks
    /// the selected control.
    connection_seen: Option<Connection>,
    /// Each app's icon by executable, read once; `None` when it has none.
    /// `None` while an app's icon loads, and for an app without one.
    app_icons: RefCell<HashMap<String, Option<Arc<Image>>>>,
    /// The apps drawn without their icon yet, by executable, to load after this frame.
    wanted_icons: RefCell<Vec<String>>,
    all_mice: all_mice::AllMice,
    /// DPI values shown while a run of + and − clicks settles, by preset.
    pending_dpi: HashMap<(String, usize), settings::PendingDpi>,
    /// Counts DPI clicks, so only the last of a run is sent.
    dpi_generation: u64,
    _subscriptions: Vec<Subscription>,
}

/// A name for an eased value, and which of its kind.
type MotionKey = (&'static str, usize);

#[derive(Clone, PartialEq)]
struct Connection {
    device: String,
    own_protocol: bool,
    shown: Option<u16>,
}

/// One control as the window draws it, read from the model at the start of a frame.
#[derive(Clone, Copy)]
struct ControlState {
    spot: Spot,
    /// `None` where the mouse does not report the control on this connection, as some over
    /// Bluetooth.
    bit: Option<u16>,
    binding: Option<Binding>,
    /// While setting one app: whether that app changes this control.
    changed: Option<bool>,
    pressed: bool,
    step: bool,
}

impl ControlState {
    fn reported(&self) -> bool {
        self.bit.is_some()
    }

    /// Bindable on the mouse, but not over this connection. Clicking and scrolling stay
    /// with the mouse on every connection.
    fn unavailable(&self) -> bool {
        !self.reported() && !LOCKED.contains(&self.spot.name)
    }
}

/// How a listed device reaches Musubi now.
#[derive(Clone, Copy)]
enum Link {
    ThroughSystem,
    Asleep,
    Bluetooth,
    Connected,
}

impl Link {
    fn of(entry: &crate::model::DeviceEntry) -> Self {
        if entry.info.id == musubi_devices::ANY_MOUSE {
            Self::ThroughSystem
        } else if !entry.connected {
            Self::Asleep
        } else if entry.info.bluetooth {
            Self::Bluetooth
        } else {
            Self::Connected
        }
    }

    /// In full, for Home: "Connected over Bluetooth".
    fn detail(self, l: Lang) -> SharedString {
        match self {
            Self::ThroughSystem => Self::through_system(l),
            Self::Asleep => l.t(msg::ASLEEP_OR_NOT_CONNECTED).into(),
            Self::Bluetooth => l.t(msg::CONNECTED_OVER_BLUETOOTH).into(),
            Self::Connected => l.t(msg::CONNECTED).into(),
        }
    }

    /// In a word, for the device switcher: "Bluetooth".
    fn short(self, l: Lang) -> SharedString {
        match self {
            Self::ThroughSystem => Self::through_system(l),
            Self::Asleep => l.t(msg::ASLEEP).into(),
            Self::Bluetooth => l.t(msg::BLUETOOTH).into(),
            Self::Connected => l.t(msg::CONNECTED).into(),
        }
    }

    fn through_system(l: Lang) -> SharedString {
        l.fill(msg::THROUGH_SYSTEM, &[&crate::i18n::system_name()])
            .into()
    }
}

impl MusubiWindow {
    pub fn new(
        model: Entity<Model>,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut subscriptions = vec![
            cx.observe(&model, |_, _, cx| cx.notify()),
            cx.observe_window_appearance(window, |this, _, cx| {
                this.accent = system_accent();
                motion::refresh_reduced();
                cx.notify();
            }),
        ];
        if matches!(kind, Kind::Settings(_)) {
            // Its onigiri goes with it, back to the main window.
            cx.on_release(|this: &mut Self, cx| {
                this.model
                    .update(cx, |model, cx| model.hold_onigiri_in_settings(false, cx));
            })
            .detach();
            // Back from System Settings, where opening at login may have been allowed.
            subscriptions.push(cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.model
                        .update(cx, |model, cx| model.read_open_at_login(cx));
                }
            }));
        }
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let section = match kind {
            Kind::Main => Section::default(),
            Kind::Settings(section) => section,
        };
        if kind == Kind::Main {
            // Decoded photos stay in the app's image cache after the window goes, with nothing
            // left to show them in.
            cx.on_release(|this: &mut Self, cx| {
                this.end_report();
                for path in crate::renders::read_so_far() {
                    gpui::ImageSource::from(path).remove_asset(cx);
                }
            })
            .detach();
            cx.spawn_in(window, async move |this, cx| {
                loop {
                    cx.background_executor().timer(next_blink()).await;
                    let blinked = this.update_in(cx, |this, window, cx| {
                        if window.is_window_active() {
                            this.blink(cx);
                        }
                    });
                    if blinked.is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        Self {
            model,
            kind,
            section,
            selected: 0,
            pending_mode: None,
            slot: Slot::Tap,
            recording: false,
            composer: None,
            palette_open: false,
            editor_alone: false,
            one_pane: false,
            peek: None,
            narrow: false,
            palette_query: String::new(),
            palette_row: 0,
            menu: None,
            kept_custom: HashMap::new(),
            kept_by_mode: HashMap::new(),
            preset_at: None,
            pressed_seen: 0,
            current_binding: None,
            focus,
            palette: Palette::new(Look::Mac, false, None),
            lang: Lang::ENGLISH,
            // Shown at 32 points, drawn at 2x for Retina.
            icon: Arc::new(Image::from_bytes(
                ImageFormat::Png,
                crate::icon::app_icon_png(64, 32.0).unwrap_or_else(|error| {
                    tracing::warn!(%error, "could not draw the app icon");
                    Vec::new()
                }),
            )),
            marks: Marks::at(match kind {
                Kind::Main => Marks::SIDEBAR_POINTS,
                Kind::Settings(_) => Marks::ABOUT_POINTS,
            }),
            popup_marks: Marks::at(Marks::POPUP_POINTS),
            opening: None,
            opening_due: None,
            whats_new: None,
            first: setup::FirstSteps::new(),
            trip: teleport::Trip::resting(match kind {
                Kind::Main => teleport::Seat::Home,
                Kind::Settings(_) => teleport::Seat::Away,
            }),
            places: std::rc::Rc::default(),
            #[cfg(test)]
            held_at: None,
            offer_shown: None,
            in_front_since: None,
            offer_closed: None,
            redraw_at: Cell::new(None),
            window_height: plan::MIN_HEIGHT,
            home_scroll: Scroll::default(),
            feel_scroll: Scroll::default(),
            reporting: None,
            kept_steps: None,
            sidebar_face: None,
            switcher_at: std::rc::Rc::default(),
            menu_closed: None,
            toast_wake: Cell::new(None),
            face_wake: Cell::new(None),
            last_page: None,
            cat_at: None,
            accent: system_accent(),
            font: None,
            window_buttons: None,
            framed_by_system: false,
            selected_name: Some("DPI"),
            #[cfg(debug_assertions)]
            scene_played: false,
            forced_theme: None,
            under_opening: false,
            #[cfg(windows)]
            tinted: None,
            motions: RefCell::new(Motions::new()),
            view: layout::View::Angled,
            editor_scroll: Scroll::default(),
            settings_scroll: Scroll::default(),
            text_system: None,
            default_font: ".SystemUIFont".into(),
            overlay: Overlay::None,
            shown_overlay: Overlay::None,
            menu_anchors: std::rc::Rc::default(),
            page: Page::Home,
            tab: Tab::Buttons,
            app: None,
            app_picker: None,
            renaming: None,
            removing: false,
            mouse_choices: false,
            pad: RefCell::default(),
            connection_seen: None,
            app_icons: RefCell::default(),
            wanted_icons: RefCell::default(),
            all_mice: all_mice::AllMice::default(),
            pending_dpi: HashMap::new(),
            dpi_generation: 0,
            _subscriptions: subscriptions,
        }
    }

    /// The controls the window lists, the same from every side: every lookup by `selected` goes
    /// through here, so an index always means one control.
    fn spots(&self, cx: &gpui::App) -> Vec<Spot> {
        let model = self.model.read(cx);
        let shown = model.shown();
        let info = model.current();
        let reported: Vec<&'static str> =
            info.controls.iter().map(|control| control.name).collect();
        layout::controls(&info.id, &reported)
            .into_iter()
            .filter(|spot| {
                shown.is_none_or(|mask| model.bit(spot.name).is_some_and(|bit| mask & bit != 0))
            })
            .collect()
    }

    fn controls(&self, cx: &Context<Self>) -> Vec<ControlState> {
        let model = self.model.read(cx);
        let bindings = model.bindings_in(self.app.as_ref().map(|app| app.path.as_str()));
        self.spots(cx)
            .into_iter()
            .map(|spot| {
                let bit = model.bit(spot.name);
                ControlState {
                    spot,
                    bit,
                    binding: bit.and_then(|bit| bindings.get(&bit).copied()),
                    changed: self
                        .app
                        .as_ref()
                        .map(|app| model.in_app(&app.path, spot.name) != InApp::Same),
                    pressed: bit.is_some_and(|bit| model.pressed(bit)),
                    step: model.is_step(spot.name),
                }
            })
            .collect()
    }

    /// Chooses a control, and turns the mouse to a side that shows it.
    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(name) = self.spots(cx).get(index).map(|spot| spot.name) {
            let device = self.model.read(cx).current().id.clone();
            self.view = layout::showing(&device, self.view, name);
        }
        self.palette_open = false;
        self.selected = index;
        self.editor_alone = true;
        self.reset_editing();
        cx.notify();
    }

    /// Back from the editor to the mouse, on a page too narrow for both.
    fn back_to_the_mouse(&mut self, cx: &mut Context<Self>) {
        self.editor_alone = false;
        self.palette_open = false;
        cx.notify();
    }

    /// Whether the toolbar leads back to the mouse: the editor is shown alone.
    fn editor_shown_alone(&self) -> bool {
        self.page == Page::Mouse && self.tab == Tab::Buttons && self.editor_alone && self.one_pane
    }

    /// Forgets a choice half made for the control that was chosen.
    fn reset_editing(&mut self) {
        self.mouse_choices = false;
        self.pending_mode = None;
        self.slot = Slot::Tap;
        self.recording = false;
        self.composer = None;
    }

    fn mode(&self, binding: Option<Binding>) -> Mode {
        self.pending_mode.unwrap_or(Mode::of(binding))
    }

    fn save(&mut self, binding: Option<Binding>, cx: &mut Context<Self>) {
        let spots = self.spots(cx);
        let Some(name) = spots.get(self.selected).map(|spot| spot.name) else {
            return;
        };
        match self.app.clone() {
            Some(app) => {
                let every = self.model.read(cx).every_app(name);
                let what = match binding {
                    _ if binding == every => InApp::Same,
                    None => InApp::Own,
                    Some(binding) => InApp::Bound(binding),
                };
                self.model
                    .update(cx, |model, cx| model.set_in_app(&app, name, what, cx));
            }
            None => self
                .model
                .update(cx, |model, cx| model.set_binding(name, binding, cx)),
        }
    }

    fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if mode != Mode::Default && self.needs_leave(cx) {
            self.set_overlay(Overlay::MouseMemory(mode), cx);
            return;
        }
        self.recording = false;
        self.composer = None;
        self.slot = Slot::Tap;
        let Some(name) = self.spots(cx).get(self.selected).map(|spot| spot.name) else {
            return;
        };
        let current = self.selected_binding(cx);
        let had = Mode::of(current);
        let key = self.control_key(name, cx);
        if let Some(binding) = current {
            self.kept_by_mode.insert((key.clone(), had), binding);
        }
        let kept = self.kept_by_mode.get(&(key, mode)).copied();
        self.pending_mode = None;
        match mode {
            Mode::Default => self.save(None, cx),
            _ if mode == had => cx.notify(),
            _ => match kept {
                Some(binding) => self.save(Some(binding), cx),
                None => {
                    self.pending_mode = Some(mode);
                    cx.notify();
                }
            },
        }
    }

    /// Whether the selected control needs the mouse's memory changed, and the person has not
    /// agreed to it for this mouse yet.
    fn needs_leave(&self, cx: &Context<Self>) -> bool {
        let Some(control) = self.controls(cx).get(self.selected).copied() else {
            return false;
        };
        let model = self.model.read(cx);
        let info = model.current();
        control.bit.is_some_and(|bit| info.memory.needs & bit != 0)
            && !model.memory_allowed(&info.id)
    }

    fn allow_mouse_memory(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.model.update(cx, |model, _| {
            let id = model.current().id.clone();
            model.allow_mouse_memory(&id);
        });
        self.set_overlay(Overlay::None, cx);
        self.set_mode(mode, cx);
    }

    fn assign(&mut self, action: Action, cx: &mut Context<Self>) {
        let Some(control) = self.controls(cx).get(self.selected).copied() else {
            return;
        };
        let binding = match self.mode(control.binding) {
            Mode::Default | Mode::Action if control.step => Binding::Settle {
                action,
                settle: WHEEL_SETTLE,
            },
            Mode::Default | Mode::Action => Binding::Hold(action),
            Mode::Gestures => {
                let gesture = match control.binding {
                    Some(Binding::Gesture(gesture)) => gesture,
                    // A quick press keeps the button's own job until set otherwise.
                    _ => Gesture::new(ideas::own_job(control.spot.name)),
                };
                Binding::Gesture(match self.slot {
                    Slot::Tap => gesture.with_tap(Some(action)),
                    Slot::Back(direction) => match gesture.swipe(direction) {
                        Some(swipe) => gesture.with_swipe(
                            direction,
                            Swipe {
                                back: Some(Back::Action(action)),
                                ..swipe
                            },
                        ),
                        None => gesture,
                    },
                    Slot::Swipe(direction) => {
                        let repeat = action.repeats()
                            && gesture
                                .swipe(direction)
                                .map_or(matches!(action, Action::Media(0xe9 | 0xea)), |swipe| {
                                    swipe.repeating()
                                });
                        // A direction added to a joystick goes on as its others do.
                        let hold = match gesture.swipe(direction) {
                            Some(swipe) => swipe.hold,
                            None => action.flows() && gesture.steers(),
                        };
                        gesture.with_swipe(
                            direction,
                            Swipe {
                                action,
                                repeat,
                                hold,
                                back: None,
                            },
                        )
                    }
                })
            }
        };
        self.pending_mode = None;
        self.recording = false;
        self.composer = None;
        self.save(Some(binding), cx);
        if let Binding::Gesture(gesture) = binding {
            self.play_slot(gesture);
        }
    }

    fn selected_binding(&self, cx: &Context<Self>) -> Option<Binding> {
        self.controls(cx)
            .get(self.selected)
            .and_then(|control| control.binding)
    }

    fn set_coming_back(&mut self, back: Option<Back>, cx: &mut Context<Self>) {
        let (Slot::Swipe(direction) | Slot::Back(direction)) = self.slot else {
            return;
        };
        self.slot = Slot::Swipe(direction);
        self.edit_gesture(
            |gesture| match gesture.swipe(direction) {
                Some(swipe) => gesture.with_swipe(direction, Swipe { back, ..swipe }),
                None => gesture,
            },
            cx,
        );
        if let Some(Binding::Gesture(gesture)) = self.selected_binding(cx) {
            self.play_slot(gesture);
        }
    }

    fn edit_gesture(&mut self, edit: impl FnOnce(Gesture) -> Gesture, cx: &mut Context<Self>) {
        let Some(Binding::Gesture(gesture)) = self
            .controls(cx)
            .get(self.selected)
            .and_then(|control| control.binding)
        else {
            return;
        };
        let gesture = edit(gesture);
        if gesture.is_empty() {
            self.pending_mode = Some(Mode::Gestures);
            self.save(None, cx);
        } else {
            self.save(Some(Binding::Gesture(gesture)), cx);
        }
    }

    fn clear_slot(&mut self, cx: &mut Context<Self>) {
        let slot = self.slot;
        self.edit_gesture(
            |gesture| match slot {
                Slot::Tap => gesture.with_tap(None),
                Slot::Swipe(direction) => gesture.without_swipe(direction),
                Slot::Back(direction) => match gesture.swipe(direction) {
                    Some(swipe) => gesture.with_swipe(
                        direction,
                        Swipe {
                            back: None,
                            ..swipe
                        },
                    ),
                    None => gesture,
                },
            },
            cx,
        );
    }

    fn toggle_repeat(&mut self, cx: &mut Context<Self>) {
        let Slot::Swipe(direction) = self.slot else {
            return;
        };
        self.edit_gesture(
            |gesture| match gesture.swipe(direction) {
                Some(swipe) => gesture.with_swipe(
                    direction,
                    Swipe {
                        repeat: !swipe.repeat,
                        ..swipe
                    },
                ),
                None => gesture,
            },
            cx,
        );
    }

    /// Repeat is kept as set: `Swipe::repeating` ignores it while held.
    fn toggle_hold(&mut self, cx: &mut Context<Self>) {
        let Slot::Swipe(direction) = self.slot else {
            return;
        };
        self.edit_gesture(
            |gesture| match gesture.swipe(direction) {
                Some(swipe) => gesture.with_swipe(
                    direction,
                    // In a stick, one set to repeat goes on too: off turns off both.
                    if gesture.steers() && swipe.goes_on() {
                        Swipe {
                            hold: false,
                            repeat: false,
                            ..swipe
                        }
                    } else {
                        Swipe {
                            hold: !swipe.hold,
                            ..swipe
                        }
                    },
                ),
                None => gesture,
            },
            cx,
        );
    }

    fn set_overlay(&mut self, overlay: Overlay, cx: &mut Context<Self>) {
        self.overlay = overlay;
        if overlay != Overlay::Report {
            self.end_report();
        }
        cx.notify();
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        if OPEN_SETTINGS.pressed(keystroke) {
            cx.stop_propagation();
            // Pressed in Settings itself, it is already in front.
            if self.kind == Kind::Main {
                crate::open_settings(cx, None);
            }
            return;
        }
        if keystroke.key == "escape" && (self.overlay != Overlay::None || self.menu.is_some()) {
            cx.stop_propagation();
            self.menu = None;
            self.set_overlay(Overlay::None, cx);
            return;
        }
        if self.kind != Kind::Main {
            return;
        }
        let typing = self.recording
            || self.composer.is_some()
            || self.renaming.is_some()
            || self.palette_open
            || self.app_picker.is_some();
        if UNDO.pressed(keystroke) && !typing {
            cx.stop_propagation();
            self.undo(cx);
            return;
        }
        if TOGGLE_SIDEBAR.pressed(keystroke) && !typing && self.overlay == Overlay::None {
            cx.stop_propagation();
            self.toggle_sidebar(cx);
            return;
        }
        if self.palette_key(keystroke, window, cx)
            || self.picker_key(keystroke, cx)
            || self.rename_key(keystroke, cx)
        {
            cx.stop_propagation();
            return;
        }
        if self.compose_key(keystroke, cx) {
            cx.stop_propagation();
            return;
        }
        if !self.recording {
            return;
        }
        cx.stop_propagation();
        let modifiers = keys::modifiers(&keystroke.modifiers);
        if keystroke.key == "escape" && modifiers == 0 {
            self.recording = false;
            cx.notify();
            return;
        }
        if let Some((usage, modifiers)) = keys::pressed(&keystroke.key, modifiers) {
            self.assign(Action::Key { usage, modifiers }, cx);
        }
    }

    /// Where this window shows its onigiri, in the window, for the opening to land its mark
    /// on: the first steps' while they last, else its seat at home.
    pub(crate) fn onigiri_place(&self, cx: &gpui::App) -> Option<gpui::Bounds<gpui::Pixels>> {
        let seats = self.places.get();
        let seat = if matches!(self.prefs(cx).setup, Setup::Step(_)) {
            teleport::Seat::Steps
        } else {
            teleport::Seat::Home
        };
        seats[seat as usize].or(seats[teleport::Seat::Toolbar as usize])
    }

    /// The saved preferences, with a scene's over them in debug builds.
    fn prefs(&self, cx: &gpui::App) -> Prefs {
        let prefs = self.model.read(cx).prefs;
        #[cfg(debug_assertions)]
        let prefs = scene::prefs(prefs);
        prefs
    }

    fn follow(&self, key: MotionKey, target: f32, timing: &Timing) -> f32 {
        self.motions.borrow_mut().follow(key, target, timing)
    }

    /// A plain mouse from above, with its side buttons only where one is shown; an outline
    /// until its render is in the cache.
    fn generic_mouse(&self, g: &plan::Geometry, controls: &[ControlState]) -> AnyElement {
        let p = self.palette;
        let s = g.size;
        let sided = controls
            .iter()
            .any(|control| ["Back", "Forward"].contains(&control.spot.name));
        let picture = if sided {
            layout::Picture::GenericSided
        } else {
            layout::Picture::Generic
        };
        if let Some(render) = crate::renders::load(picture, picture.first_view()) {
            return gpui::img(render.sized(s).to_path_buf())
                .absolute()
                .left_0()
                .top_0()
                .size(px(s))
                .into_any_element();
        }
        let part = |left: f32, top: f32, width: f32, height: f32| {
            div()
                .absolute()
                .left(px(left * s))
                .top(px(top * s))
                .w(px(width * s))
                .h(px(height * s))
        };
        let side_buttons = controls
            .iter()
            .filter(|control| SIDE_BUTTONS.contains(&control.spot.name))
            .map(|control| {
                part(control.spot.x - 0.015, control.spot.y - 0.0375, 0.03, 0.075)
                    .rounded(px(0.015 * s))
                    .bg(p.control)
                    .border_1()
                    .border_color(p.control_border)
            });
        div()
            .absolute()
            .left_0()
            .top_0()
            .size(px(s))
            .children(side_buttons)
            .child(
                part(0.25, 0.06, 0.5, 0.88)
                    .rounded_tl(px(0.25 * s))
                    .rounded_tr(px(0.25 * s))
                    .rounded_bl(px(0.19 * s))
                    .rounded_br(px(0.19 * s))
                    .bg(p.card)
                    .border_1()
                    .border_color(p.border),
            )
            .child(part(0.25, 0.4, 0.5, 0.0).h(px(1.0)).bg(p.border))
            .child(part(0.5, 0.06, 0.0, 0.095).w(px(1.0)).bg(p.border))
            .child(part(0.5, 0.285, 0.0, 0.115).w(px(1.0)).bg(p.border))
            .child(
                part(0.477, 0.155, 0.046, 0.13)
                    .rounded(px(0.023 * s))
                    .bg(p.control)
                    .border_1()
                    .border_color(p.control_border),
            )
            .into_any_element()
    }

    /// Opens the state `MUSUBI_SCENE` names, once the device's controls have arrived.
    #[cfg(debug_assertions)]
    fn play_scene(&mut self, controls: &[ControlState], cx: &mut Context<Self>) {
        if self.scene_played || controls.is_empty() {
            return;
        }
        if let Some(wanted) = scene::get("mouse").map(|name| name.to_lowercase()) {
            let model = self.model.read(cx);
            let named =
                |info: &musubi_devices::DeviceInfo| info.name.to_lowercase().contains(&wanted);
            if !named(model.current()) || !model.entry().connected {
                let found = model
                    .devices
                    .iter()
                    .position(|entry| entry.connected && named(&entry.info));
                if let Some(index) = found {
                    self.model.update(cx, |model, cx| model.select(index, cx));
                }
                // Played once that mouse is the one shown, or has connected.
                return;
            }
        }
        self.scene_played = true;
        if scene::get("close").as_deref() == Some("main") && scene::first_close() {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if let Ok(Some(handle)) = this.update(cx, |this, cx| this.model.read(cx).window) {
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                }
                cx.background_executor().timer(Duration::from_secs(2)).await;
                cx.update(crate::open_window);
            })
            .detach();
        }
        if let Some(index) = scene::get("control").and_then(|name| {
            controls
                .iter()
                .position(|control| control.spot.name == name)
        }) {
            self.select(index, cx);
            // Already the one shown, so the next frame keeps what `open` chooses in it.
            self.selected_name = controls.get(index).map(|control| control.spot.name);
        }
        if let Some(mode) = scene::get("modes")
            .and_then(|modes| modes.split('+').filter_map(scene::mode).next_back())
        {
            self.pending_mode = Some(mode);
        }
        let mouse_page = |this: &mut Self, tab: Tab| {
            this.page = Page::Mouse;
            this.tab = tab;
        };
        match scene::get("page").as_deref() {
            Some("buttons") => mouse_page(self, Tab::Buttons),
            Some("pointer") => mouse_page(self, Tab::Performance),
            Some("wheel") => mouse_page(self, Tab::Wheel),
            Some("battery") => mouse_page(self, Tab::Power),
            Some("scrolling") => {
                self.open_all_mice(cx);
                self.page = Page::AllMice;
            }
            _ => {}
        }
        match scene::get("open").as_deref() {
            Some("palette") => self.open_palette(None, cx),
            Some(open) if open.starts_with("feel:") => {
                self.slot = scene::slot(open).unwrap_or(Slot::Tap);
                self.set_overlay(Overlay::Feel, cx);
            }
            Some(open) if open.starts_with("palette:") => self.open_palette(scene::slot(open), cx),
            Some("feel") => self.set_overlay(Overlay::Feel, cx),
            Some("memory") => self.set_overlay(Overlay::MouseMemory(Mode::Gestures), cx),
            Some("report") => self.open_report(cx),
            Some("devices") => self.menu = Some(Menu::Devices),
            Some("profiles") => self.menu = Some(Menu::Profiles),
            Some("preset") => self.preset_at = Some(Instant::now()),
            Some("whatsnew") => self.open_whats_new_running(scene::get("updated"), cx),
            Some("whatsnew-available") => self.open_whats_new_available(&scene::release(), cx),
            _ => {}
        }
        if let Some(state) = scene::get("update")
            .as_deref()
            .and_then(scene::update_state)
        {
            self.model
                .update(cx, |model, cx| model.show_update_state(state, cx));
        }
        if let Some(from) = scene::get("updated").filter(|_| scene::get("open").is_none()) {
            self.start_opening(from);
            cx.notify();
        }
    }

    fn keep_selection(&mut self, controls: &[ControlState], cx: &Context<Self>) {
        let model = self.model.read(cx);
        let current = model.current();
        let seen = Connection {
            device: current.id.clone(),
            own_protocol: current.through_system.is_empty(),
            shown: model.shown(),
        };
        if self.connection_seen.as_ref() == Some(&seen) {
            return;
        }
        self.connection_seen = Some(seen);
        if let Some(same) = self.selected_name.and_then(|name| {
            controls
                .iter()
                .position(|control| control.spot.name == name)
        }) {
            self.selected = same;
        }
        if controls
            .get(self.selected)
            .is_none_or(ControlState::unavailable)
        {
            self.selected = controls
                .iter()
                .position(|control| control.reported() && !LOCKED.contains(&control.spot.name))
                .unwrap_or(0);
        }
    }

    fn show_from(&mut self, view: layout::View, cx: &mut Context<Self>) {
        self.view = view;
        cx.notify();
    }

    fn mode_switch(
        &self,
        current: Mode,
        step: bool,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let l = self.lang;
        let mut modes = vec![
            (Mode::Default, l.t(msg::MOUSE_DEFAULT)),
            (
                Mode::Action,
                if step {
                    l.t(msg::ONCE_PER_FLICK)
                } else {
                    l.t(msg::ACTION)
                },
            ),
        ];
        if !step {
            modes.push((Mode::Gestures, l.t(msg::GESTURES)));
        }
        let choices = modes
            .into_iter()
            .map(|(mode, label)| Choice {
                label: label.into(),
                value: mode,
                selected: mode == current,
            })
            .collect();
        self.tabs(
            "mode",
            Tabs::Capsule,
            Some(width),
            choices,
            cx,
            |this, mode, cx| this.set_mode(mode, cx),
        )
    }

    fn slot_tools(&self, gesture: Gesture, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let (assigned, repeat, hold) = match self.slot {
            Slot::Tap => (gesture.tap.is_some(), None, None),
            Slot::Swipe(direction) | Slot::Back(direction) => {
                let swipe = gesture.swipe(direction);
                (
                    swipe.is_some(),
                    swipe
                        .filter(|swipe| swipe.action.repeats() && !gesture.steers())
                        .map(|swipe| swipe.repeat),
                    swipe.filter(Swipe::can_hold).map(|swipe| {
                        if gesture.steers() {
                            swipe.goes_on()
                        } else {
                            swipe.hold
                        }
                    }),
                )
            }
        };
        // Coming back is offered for a swipe that fires once; a repeating one steps back, and
        // a stick (`Gesture::steers`) lets go.
        let coming_back = match self.slot {
            Slot::Swipe(direction) | Slot::Back(direction) => gesture
                .swipe(direction)
                .filter(|swipe| !swipe.repeating() && !gesture.steers())
                .map(|swipe| (swipe.back, self.slot == Slot::Back(direction))),
            Slot::Tap => None,
        };
        let back_row = coming_back.map(|(back, picking)| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(p.muted)
                        .child(l.t(msg::COMING_BACK)),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .child(
                            chip(p, "back-nothing", l.t(msg::BACK_NOTHING), back.is_none())
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.set_coming_back(None, cx)
                                })),
                        )
                        .child(
                            chip(
                                p,
                                "back-again",
                                l.t(msg::BACK_AGAIN),
                                back == Some(Back::Again),
                            )
                            .on_click(cx.listener(
                                |this, _: &ClickEvent, _, cx| {
                                    this.set_coming_back(Some(Back::Again), cx)
                                },
                            )),
                        )
                        .child(
                            chip(
                                p,
                                "back-another",
                                match back {
                                    Some(Back::Action(action)) => {
                                        l.fill(msg::BACK_ANOTHER_IS, &[&l.action(action)])
                                    }
                                    _ => l.t(msg::BACK_ANOTHER).to_owned(),
                                },
                                matches!(back, Some(Back::Action(_))) || picking,
                            )
                            .on_click(cx.listener(
                                |this, _: &ClickEvent, _, cx| {
                                    if let Slot::Swipe(direction) = this.slot {
                                        this.slot = Slot::Back(direction);
                                    }
                                    cx.notify();
                                },
                            )),
                        ),
                )
                .when(picking, |column| {
                    column.child(note(p, l.t(msg::COMING_BACK_PICK)))
                })
        });
        let title = match self.slot {
            Slot::Tap => l.t(msg::TAP),
            Slot::Swipe(direction) | Slot::Back(direction) => hold_and_move(l, direction),
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .child(title),
            )
            .children(back_row)
            .when(hold == Some(true), |column| {
                let key = match self.slot {
                    Slot::Swipe(towards) => gesture.swipe(towards),
                    _ => None,
                }
                .is_some_and(|swipe| swipe.action.holds());
                column.child(note(
                    p,
                    l.t(if key {
                        msg::HELD_DOWN_WHILE_YOU_KEEP_MOVING_D7F4
                    } else {
                        msg::HOLD_REPEATS
                    }),
                ))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .when_some(hold, |row, hold| {
                        row.child(
                            chip(
                                p,
                                "hold",
                                if hold {
                                    l.t(msg::KEEP_HELD_ON)
                                } else {
                                    l.t(msg::KEEP_HELD_OFF)
                                },
                                hold,
                            )
                            .on_click(
                                cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_hold(cx)),
                            ),
                        )
                    })
                    .when_some(repeat, |row, repeat| {
                        row.child(
                            chip(
                                p,
                                "repeat",
                                if repeat {
                                    self.lang.t(msg::REPEAT_WHILE_MOVING_ON)
                                } else {
                                    self.lang.t(msg::REPEAT_WHILE_MOVING_OFF)
                                },
                                repeat,
                            )
                            .on_click(
                                cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_repeat(cx)),
                            ),
                        )
                    })
                    .when(assigned, |row| {
                        row.child(chip(p, "clear", self.lang.t(msg::CLEAR), false).on_click(
                            cx.listener(|this, _: &ClickEvent, _, cx| this.clear_slot(cx)),
                        ))
                    }),
            )
            .into_any_element()
    }
}

impl MusubiWindow {
    /// Works out the palette, language and font from the saved choice and the system,
    /// and asks the window for what the look needs of it.
    fn restyle(&mut self, prefs: &Prefs, window: &mut Window, cx: &mut Context<Self>) {
        let look = look();
        #[cfg(target_os = "macos")]
        {
            // Forced before reading the appearance: the sidebar material follows the
            // window's appearance, so a light theme over a dark system needs the window light.
            if self.forced_theme != Some(prefs.theme) {
                crate::glass::force_theme(window, prefs.theme);
                self.forced_theme = Some(prefs.theme);
            }
            let mac = look == Look::Mac;
            if self.window_buttons != Some(mac) {
                crate::glass::set_window_buttons(window, mac);
                self.window_buttons = Some(mac);
            }
        }
        let system_dark = is_dark(window.appearance());
        let dark = prefs.theme.is_dark(system_dark);
        // Again when the system's theme changes too: GPUI tints the window with it then.
        #[cfg(windows)]
        if self.tinted != Some((dark, system_dark)) {
            crate::mica::set_dark(window, dark);
            self.tinted = Some((dark, system_dark));
        }
        self.palette = Palette::new(look, dark, self.accent);
        self.lang = prefs.language.resolve();
        if self
            .font
            .as_ref()
            .is_none_or(|(for_look, _)| *for_look != look)
        {
            let installed = cx.text_system().all_font_names();
            let font = self
                .palette
                .fonts
                .iter()
                .find(|font| installed.iter().any(|name| name == *font))
                .map(|font| SharedString::from(*font));
            self.font = Some((look, font));
        }
    }
}

impl Render for MusubiWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.motions.borrow_mut().frame(Instant::now());
        self.framed_by_system = frame::framed_by_system(window);
        let root = match self.kind {
            Kind::Settings(_) => self.settings_window(window, cx),
            Kind::Main => {
                cycle::after_first_frame(cx);
                self.main_window(window, cx)
            }
        };
        if self.motions.borrow().is_busy() {
            window.request_animation_frame();
        }
        self.load_wanted_icons(cx);
        root
    }
}

impl MusubiWindow {
    fn main_window(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.page == Page::Home && self.last_page != Some(Page::Home) {
            self.sidebar_face = Some(onigiri::Play::now(onigiri::Expression::Happy));
        }
        self.last_page = Some(self.page);
        if self.opening.is_none()
            && self.opening_due.is_none()
            && let Some(from) = self.model.read(cx).updated_from.take()
        {
            self.opening_due = Some((from, Instant::now() + updates::OPENING_SETTLE));
            self.redraw_in(updates::OPENING_SETTLE, cx);
        }
        if let Some((_, due)) = &self.opening_due
            && Instant::now() >= *due
            && let Some((from, _)) = self.opening_due.take()
        {
            self.start_opening(from);
        }
        if let Some(play) = self
            .sidebar_face
            .filter(|play| onigiri::Play::playing(Some(*play)))
        {
            if !motion::reduced() {
                self.motions.borrow_mut().keep_busy();
            } else if self.face_wake.get() != Some(play.started()) {
                // Nothing moves with reduced motion: one wake-up to come back to rest.
                self.face_wake.set(Some(play.started()));
                let left = play.ends_in();
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(left).await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                })
                .detach();
            }
        }
        if self.model.read(cx).shown_from_menu.take().is_some() {
            self.page = Page::Mouse;
            self.selected = 0;
            self.selected_name = None;
            self.reset_editing();
            self.view = layout::View::Angled;
            self.close_palette(cx);
        }
        let prefs = self.prefs(cx);
        self.restyle(&prefs, window, cx);
        self.text_system = Some(window.text_system().clone());
        self.default_font = window.text_style().font_family;
        if let Setup::Step(step) = prefs.setup {
            return self.first_steps(step, window, cx);
        }
        let p = self.palette;
        let l = self.lang;
        let controls = self.controls(cx);
        self.keep_selection(&controls, cx);
        let chosen = controls.get(self.selected).map(|control| control.spot.name);
        if chosen != self.selected_name {
            self.reset_editing();
        }
        self.selected_name = chosen;
        let pressed = controls
            .iter()
            .filter(|control| control.pressed)
            .filter_map(|control| control.bit)
            .fold(0, |mask, bit| mask | bit);
        // Not clicks or scrolls (`LOCKED`): every click in this window would choose Left.
        let new_press = controls.iter().position(|control| {
            control.pressed
                && control.bit.is_some_and(|bit| self.pressed_seen & bit == 0)
                && !LOCKED.contains(&control.spot.name)
        });
        self.pressed_seen = pressed;
        if let Some(index) = new_press.filter(|index| *index != self.selected) {
            self.select(index, cx);
        }
        #[cfg(debug_assertions)]
        self.play_scene(&controls, cx);
        self.current_binding = controls
            .get(self.selected)
            .and_then(|control| control.binding);
        let (name, any, last_action, problem) = {
            let model = self.model.read(cx);
            (
                model.current().name.clone(),
                model.current().id == musubi_devices::ANY_MOUSE,
                model.last_action.clone(),
                match (
                    &model.save_error,
                    model.config_unreadable,
                    &model.config_kept,
                ) {
                    (Some(error), _, _) => Some(l.fill(msg::NOT_SAVED, &[error])),
                    (None, true, _) => Some(l.t(msg::SETTINGS_UNREADABLE).to_owned()),
                    (None, false, Some(file)) => Some(l.fill(msg::SETTINGS_KEPT, &[file])),
                    (None, false, None) => None,
                },
            )
        };
        let (allowed, dry_run) = self.access(cx);
        let viewport = window.viewport_size();
        self.window_height = viewport.height.as_f32();
        self.fit_sidebar(viewport.width.as_f32());
        let shown = self.follow(
            ("sidebar", 0),
            if prefs.sidebar && !self.narrow {
                1.0
            } else {
                0.0
            },
            &frame::SLIDE,
        );
        let plan = plan::plan(plan::Sizes {
            width: viewport.width.as_f32(),
            height: viewport.height.as_f32(),
            chrome: if self.framed_by_system {
                0.0
            } else {
                frame::chrome_height(p.look)
            },
            buttons_end: self.window_buttons_end(window),
            sidebar: shown * plan::SIDEBAR,
        });
        self.keep_opening(plan.shows_sidebar(), cx);
        self.keep_offer(window, cx);
        self.place_onigiri(prefs.sidebar, window, cx);
        #[cfg(debug_assertions)]
        if scene::get("press").as_deref() == Some("install") {
            let model = self.model.clone();
            cx.defer(move |cx| model.update(cx, |model, cx| model.install_update(cx)));
        }
        let status = {
            let model = self.model.read(cx);
            let devices = model
                .devices
                .iter()
                .enumerate()
                .filter(|(_, entry)| model.listed(entry))
                .map(|(index, entry)| {
                    let link = Link::of(entry);
                    let battery = entry
                        .mouse
                        .settings
                        .as_ref()
                        .and_then(|settings| settings.battery)
                        .filter(|_| entry.connected);
                    let (detail, short) = match battery {
                        Some(battery) => (
                            format!("{} · {}%", link.detail(l), battery.percent).into(),
                            l.fill(msg::WITH_BATTERY, &[&link.short(l), &battery.percent])
                                .into(),
                        ),
                        None => (link.detail(l), link.short(l)),
                    };
                    frame::DeviceRow {
                        index,
                        name: if matches!(link, Link::ThroughSystem) {
                            l.t(msg::ANY_MOUSE).to_owned()
                        } else {
                            entry.info.name.clone()
                        },
                        detail,
                        short,
                        live: entry.connected,
                        art: layout::Picture::of(&entry.info.id),
                    }
                })
                .collect();
            frame::Status {
                devices,
                selected: model.selected,
                allowed,
                dry_run,
                update_waiting: model.update_waiting(),
                card_waiting: self
                    .opening
                    .as_ref()
                    .is_some_and(updates::Opening::card_waiting),
            }
        };
        let subtitle = match (problem, last_action) {
            (Some(problem), _) => Some((problem, true)),
            (None, Some(action)) => Some((l.fill(msg::LAST_ACTION, &[&action]), false)),
            (None, None) => None,
        };
        self.one_pane = plan.content_width < buttons::ONE_PANE;
        let title = match self.page {
            Page::Home => l.t(msg::HOME).to_owned(),
            Page::AllMice => l.t(msg::SCROLLING).to_owned(),
            Page::Mouse => match controls
                .get(self.selected)
                .filter(|_| self.editor_shown_alone())
            {
                Some(control) => l.name(control.spot.name),
                None => l.name(self.tab.label()),
            },
        };
        let window_title = if any {
            l.t(msg::ANY_MOUSE).to_owned()
        } else {
            short_name(&name)
        };
        let page_body = match self.page {
            Page::Home => Some(self.home_page(&status, plan.content_width, cx)),
            Page::AllMice => Some(self.panel_column(1, self.all_mice_page(cx))),
            Page::Mouse => None,
        };
        let body = match page_body.or_else(|| self.settings_panel(cx)) {
            Some(panel) => panel,
            None => self.buttons_page(&controls, plan.content_width, plan.body_height, cx),
        };
        let font = self.font.as_ref().and_then(|(_, font)| font.clone());
        // On Windows the button sits in the title bar, beside the mark.
        let windows = p.look == Look::Windows;
        let sidebar_button = Some(frame::SidebarButton {
            start: plan.toolbar_start,
            dot: status
                .dot(p)
                .filter(|_| !plan.shows_sidebar() && self.peek.is_none()),
            onigiri: self.onigiri_room(teleport::Seat::Toolbar),
        });
        let main = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(p.content)
            .when(p.look == Look::Windows && plan.shows_sidebar(), |main| {
                main.rounded_tl(px(p.radius_card))
                    .border_l_1()
                    .border_t_1()
                    .border_color(p.border)
            })
            .child(self.toolbar(&title, subtitle, sidebar_button.filter(|_| !windows), cx))
            .child(div().flex_1().min_h_0().child(body));
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.window)
            .text_color(p.text)
            .when_some(font, |root, font| root.font_family(font))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .children(self.chrome(&window_title, sidebar_button.filter(|_| windows), cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .relative()
                    .when(plan.shows_sidebar(), |row| {
                        row.child(self.sidebar(&status, plan.sidebar, cx))
                    })
                    .child(main)
                    .children(self.peeking_sidebar(&status, cx)),
            )
            .children(self.corner_lights(cx))
            .when_some(self.menu, |root, menu| {
                root.children(self.menu_layer(menu, &status, cx))
            })
            .children(self.toast(cx))
            .children(self.overlay_layer(cx))
            .children(self.onigiri_trip())
            .children(self.opening_light())
            .into_any_element()
    }

    /// Whether a window `width` wide has room for the sidebar beside the page; without it, the
    /// sidebar over the page closes on going to another page.
    fn fit_sidebar(&mut self, width: f32) {
        self.narrow = width < plan::SIDEBAR_FITS;
        if self.narrow {
            self.peek = self.peek.filter(|on| *on == (self.page, self.tab));
        } else {
            self.peek = None;
        }
    }

    /// Sends the main window's onigiri where it belongs: nowhere while Settings or the opening
    /// shows it, else by where the sidebar is going (`sidebar` is the saved choice).
    fn place_onigiri(&mut self, sidebar: bool, window: &Window, cx: &mut Context<Self>) {
        let opening = self.model.read(cx).opening_playing;
        let seat = if self.model.read(cx).onigiri_in_settings || opening {
            teleport::Seat::Away
        } else {
            // Where the sidebar is going, not where it is: the onigiri leaves as it starts to go.
            let docked = sidebar && !self.narrow;
            self.seat(docked || self.peek.is_some(), cx)
        };
        // The opening's mark ends exactly where this one rests: it is there, not landing.
        if std::mem::replace(&mut self.under_opening, opening) && !opening {
            self.trip = teleport::Trip::resting(seat);
        }
        self.send_onigiri(seat, window);
    }

    /// The sidebar over the page, in a window too narrow for it beside the page.
    fn peeking_sidebar(
        &self,
        status: &frame::Status,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.over_the_page(plan::SIDEBAR, cx, |this, cx| {
            this.sidebar(status, plan::SIDEBAR, cx)
        })
    }

    /// `panel`, `width` wide, sliding in from the edge over the page while `peek` is set, with
    /// the page dimmed behind it; a click on the page puts it away.
    pub(super) fn over_the_page(
        &self,
        width: f32,
        cx: &mut Context<Self>,
        panel: impl FnOnce(&Self, &mut Context<Self>) -> AnyElement,
    ) -> Option<AnyElement> {
        let shown = self.follow(
            ("peek", 0),
            if self.peek.is_some() { 1.0 } else { 0.0 },
            &frame::SLIDE,
        );
        if shown <= 0.0 {
            return None;
        }
        let p = self.palette;
        Some(
            div()
                .absolute()
                .inset_0()
                .child(
                    div()
                        .tagged("peek-scrim")
                        .absolute()
                        .inset_0()
                        .bg(gpui::rgba(0x0000_0048))
                        .opacity(shown)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.peek = None;
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(-width * (1.0 - shown)))
                        .bg(p.solid(p.sidebar))
                        .shadow_lg()
                        .occlude()
                        .child(panel(self, cx)),
                )
                .into_any_element(),
        )
    }

    /// The panel over the window, fading in or out, while any of it shows.
    fn overlay_layer(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.overlay != Overlay::None {
            self.shown_overlay = self.overlay;
        }
        let target = if self.overlay == Overlay::None {
            0.0
        } else {
            1.0
        };
        let shown = self.follow(("overlay", 0), target, &DIALOG);
        (shown > 0.001).then(|| self.overlay(self.shown_overlay, shown, cx))
    }

    /// Whether Musubi may press keys, and whether this is a dry run, as the sidebar and
    /// Settings tell them; a scene's `access=` stands in for both.
    fn access(&self, cx: &Context<Self>) -> (bool, bool) {
        let model = self.model.read(cx);
        let real = (model.allowed, model.dry_run);
        #[cfg(debug_assertions)]
        let real = scene::access().unwrap_or(real);
        real
    }
}

/// A little while before the next blink: 6 to 10 seconds, never in a steady beat.
fn next_blink() -> Duration {
    let jitter = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| (since.as_millis() % 4000) as u64);
    Duration::from_millis(6000 + jitter)
}

/// The rice at twice its points for Retina, without a face (the window paints one that
/// moves): plain for dark pages, rimmed for light ones.
struct Marks {
    plain: Arc<Image>,
    rimmed: Arc<Image>,
}

impl Marks {
    /// Big enough for Happy and the blink to read (DESIGN.md, The mark).
    const SIDEBAR_POINTS: f32 = 24.0;
    /// Beside Musubi's name and version in Settings (DESIGN.md, The mark).
    const ABOUT_POINTS: f32 = 48.0;
    const POPUP_POINTS: f32 = 64.0;

    fn at(points: f32) -> Self {
        let draw = |rim: bool| {
            let bytes = crate::icon::mark_png((points * 2.0) as u32, rim).unwrap_or_else(|error| {
                tracing::warn!(%error, "could not draw the mark");
                Vec::new()
            });
            Arc::new(Image::from_bytes(ImageFormat::Png, bytes))
        };
        Self {
            plain: draw(false),
            rimmed: draw(true),
        }
    }

    fn for_page(&self, dark: bool) -> Arc<Image> {
        if dark {
            self.plain.clone()
        } else {
            self.rimmed.clone()
        }
    }
}

const TOAST_FOR: Duration = Duration::from_secs(5);
const TOAST_FADE: Timing = Timing::new(180, EASE_OUT);
/// Any mouse's controls drawn on the body's edge in its outline.
const SIDE_BUTTONS: [&str; 5] = ["Forward", "Back", "Button 6", "Button 7", "Button 8"];

impl MusubiWindow {
    /// Takes the last change back, and the onigiri winks.
    fn undo(&mut self, cx: &mut Context<Self>) {
        self.model.update(cx, |model, cx| model.undo(cx));
        // Undoing a new app profile takes it away: the window must not stay on it, or the
        // next change would quietly make it again.
        let model = self.model.read(cx);
        let gone = |path: &str| !model.apps().iter().any(|profile| profile.path == path);
        let app_gone = self.app.as_ref().is_some_and(|app| gone(&app.path));
        let scrolling = model.scrolling();
        let scope_gone = self
            .all_mice
            .scope
            .as_ref()
            .is_some_and(|path| !scrolling.apps.iter().any(|app| &app.path == path));
        if app_gone {
            self.pick_app(None, cx);
        }
        if scope_gone {
            self.all_mice.scope = None;
        }
        self.pending_mode = None;
        self.sidebar_face = Some(onigiri::Play::now(onigiri::Expression::Wink));
        cx.notify();
    }

    /// Blinks the sidebar's onigiri, unless it is making a face.
    fn blink(&mut self, cx: &mut Context<Self>) {
        if !motion::reduced() && !onigiri::Play::playing(self.sidebar_face) {
            self.sidebar_face = Some(onigiri::Play::now(onigiri::Expression::Blink));
            cx.notify();
        }
    }

    /// One change in words: "Back changed".
    fn change_text(&self, what: &crate::model::Changed) -> SharedString {
        let l = self.lang;
        match what {
            crate::model::Changed::Control { control, .. } => {
                l.fill(msg::CHANGED_TOAST, &[&l.name(control)]).into()
            }
            crate::model::Changed::Apps => l.t(msg::APPS_CHANGED).into(),
            crate::model::Changed::Scrolling => {
                l.fill(msg::CHANGED_TOAST, &[&l.t(msg::SCROLLING)]).into()
            }
            crate::model::Changed::MouseMemory => l.t(msg::MOUSE_MEMORY_RESTORED).into(),
        }
    }

    fn toast(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette;
        let l = self.lang;
        let model = self.model.read(cx);
        let (what, at) = model.changes().last().cloned()?;
        let live = at.elapsed() < TOAST_FOR && model.can_undo();
        let shown = self.follow(("toast", 0), if live { 1.0 } else { 0.0 }, &TOAST_FADE);
        if live && self.toast_wake.get() != Some(at) {
            // One wake-up when it is time to fade out, rather than a frame every frame.
            self.toast_wake.set(Some(at));
            let left = TOAST_FOR.saturating_sub(at.elapsed());
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(left).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
        if shown < 0.01 {
            return None;
        }
        let text = self.change_text(&what);
        let rise = if motion::reduced() {
            0.0
        } else {
            8.0 * (1.0 - shown)
        };
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(22.0 - rise))
                .flex()
                .justify_center()
                .child(
                    div()
                        .id("toast")
                        .occlude()
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .pl(px(16.0))
                        .pr(px(6.0))
                        .py(px(6.0))
                        .rounded_full()
                        .bg(buttons::float(p))
                        .border_1()
                        .border_color(p.control_border)
                        .shadow_lg()
                        .opacity(shown)
                        .text_size(px(13.0))
                        .child(text)
                        .child(
                            div()
                                .id("toast-undo")
                                .px(px(12.0))
                                .py(px(4.0))
                                .rounded_full()
                                .bg(p.control)
                                .text_color(p.accent)
                                .font_weight(FontWeight::MEDIUM)
                                .cursor_pointer()
                                .hover(move |style| style.bg(p.card_hover))
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.undo(cx);
                                }))
                                .child(l.name("Undo")),
                        ),
                )
                .into_any_element(),
        )
    }

    /// Where macOS's window buttons end from the window's left edge, when the look shows
    /// them; 0 otherwise. Full screen hides macOS's with the title bar.
    fn window_buttons_end(&self, window: &Window) -> f32 {
        let full_screen = cfg!(target_os = "macos") && window.is_fullscreen();
        if self.palette.look != Look::Mac || self.framed_by_system || full_screen {
            return 0.0;
        }
        #[cfg(target_os = "macos")]
        let end = crate::glass::window_buttons_end(window);
        #[cfg(not(target_os = "macos"))]
        let end = {
            let _ = window;
            None
        };
        end.unwrap_or(frame::DRAWN_BUTTONS_END)
    }
}

/// The device's name without its kind, short enough for a window title: "ProArt MD301".
fn short_name(name: &str) -> String {
    let short: Vec<&str> = name
        .split_whitespace()
        .filter(|word| !matches!(*word, "Mouse" | "Keyboard" | "Wireless"))
        .collect();
    if short.is_empty() {
        name.to_owned()
    } else {
        short.join(" ")
    }
}

/// The section of Settings a scene's `open=settings` opens at, from `section=`.
#[cfg(debug_assertions)]
pub(crate) fn scene_settings() -> Option<Section> {
    (scene::get("open").as_deref() == Some("settings"))
        .then(|| scene::get("section").and_then(|name| Section::named(&name)))
        .map(Option::unwrap_or_default)
}

pub(crate) fn is_dark(appearance: WindowAppearance) -> bool {
    matches!(
        appearance,
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

/// This system's look, or in debug builds another a scene asks for.
pub(crate) fn look() -> Look {
    #[cfg(debug_assertions)]
    if let Some(look) = scene::look() {
        return look;
    }
    Look::of_this_system()
}

/// Whether a scene asks for the opening, and the moment it holds it at, in seconds.
#[cfg(debug_assertions)]
pub(crate) fn scene_opening() -> Option<Option<f32>> {
    (scene::get("setup").as_deref() == Some("opening")).then(|| {
        scene::get("at")
            .and_then(|ms| ms.parse().ok())
            .map(|ms: f32| ms / 1000.0)
    })
}

#[cfg(debug_assertions)]
pub(crate) fn scene_tray_menu() -> bool {
    scene::get("tray").as_deref() == Some("menu")
}

/// The window size a scene's `size=<width>x<height>` asks for.
#[cfg(debug_assertions)]
pub(crate) fn scene_size() -> Option<(f32, f32)> {
    let size = scene::get("size")?;
    let (width, height) = size.split_once('x')?;
    Some((width.parse().ok()?, height.parse().ok()?))
}

/// Musubi smooths the wheel on macOS only: other systems' apps smooth it themselves.
fn smooths_scrolling() -> bool {
    cfg!(target_os = "macos")
}

#[cfg(target_os = "macos")]
fn system_accent() -> Option<Rgba> {
    crate::glass::system_accent()
}

#[cfg(not(target_os = "macos"))]
fn system_accent() -> Option<Rgba> {
    None
}

fn mix(from: Rgba, to: Rgba, t: f32) -> Rgba {
    let lerp = |a: f32, b: f32| a + (b - a) * t;
    Rgba {
        r: lerp(from.r, to.r),
        g: lerp(from.g, to.g),
        b: lerp(from.b, to.b),
        a: lerp(from.a, to.a),
    }
}

/// An element's id, also the name the window's tests find and click it by (`clicks`).
trait Tagged: gpui::InteractiveElement + Sized {
    fn tagged(self, id: impl Into<gpui::ElementId>) -> gpui::Stateful<Self> {
        let id = id.into();
        let name = id.clone();
        self.debug_selector(move || name.to_string()).id(id)
    }
}

impl Tagged for gpui::Div {}

fn chip(
    p: Palette,
    id: impl Into<gpui::ElementId>,
    label: impl Into<gpui::SharedString>,
    selected: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .tagged(id)
        .px(px(10.0))
        .py(px(5.0))
        .rounded(px(p.radius_control))
        .border_1()
        .text_size(px(12.0))
        .cursor_pointer()
        .map(|chip| {
            if selected {
                chip.bg(p.accent)
                    .border_color(p.accent)
                    .text_color(p.on_accent)
            } else {
                chip.bg(p.control)
                    .border_color(p.control_border)
                    .hover(move |style| style.bg(p.card_hover))
            }
        })
        .active(|style| style.opacity(0.8))
        .child(label.into())
}

/// A chip led by an icon, for actions rather than choices.
pub(super) fn icon_chip(
    p: Palette,
    id: impl Into<gpui::ElementId>,
    glyph: Icon,
    label: impl Into<gpui::SharedString>,
) -> gpui::Stateful<gpui::Div> {
    div()
        .tagged(id)
        .flex()
        .items_center()
        .gap(px(6.0))
        .px(px(10.0))
        .py(px(5.0))
        .rounded(px(p.radius_control))
        .border_1()
        .border_color(p.control_border)
        .bg(p.control)
        .text_size(px(12.0))
        .cursor_pointer()
        .hover(move |style| style.bg(p.card_hover))
        .active(|style| style.opacity(0.8))
        .child(icon(glyph, 13.0, p.text))
        .child(label.into())
}

fn note(p: Palette, text: impl Into<SharedString>) -> AnyElement {
    div()
        .text_xs()
        .text_color(p.muted)
        .child(text.into())
        .into_any_element()
}

fn arrow(direction: Direction) -> Icon {
    match direction {
        Direction::Up => Icon::ArrowUp,
        Direction::Down => Icon::ArrowDown,
        Direction::Left => Icon::ArrowLeft,
        Direction::Right => Icon::ArrowRight,
    }
}

fn direction_name(l: Lang, direction: Direction) -> &'static str {
    match direction {
        Direction::Up => l.t(msg::DIRECTION_UP),
        Direction::Down => l.t(msg::DIRECTION_DOWN),
        Direction::Left => l.t(msg::DIRECTION_LEFT),
        Direction::Right => l.t(msg::DIRECTION_RIGHT),
    }
}

fn hold_and_move(l: Lang, direction: Direction) -> &'static str {
    match direction {
        Direction::Up => l.t(msg::HOLD_AND_MOVE_UP),
        Direction::Down => l.t(msg::HOLD_AND_MOVE_DOWN),
        Direction::Left => l.t(msg::HOLD_AND_MOVE_LEFT),
        Direction::Right => l.t(msg::HOLD_AND_MOVE_RIGHT),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Names from tables are looked up by their English at run time, so the compiler does not
    /// catch a missing one as it does for `msg` constants.
    #[test]
    fn every_name_from_a_table_has_an_english_message() {
        let mut names: Vec<String> = layout::names().into_iter().map(str::to_owned).collect();
        names.push(musubi_devices::any_mouse().name);
        names.extend(Tab::ALL.iter().map(|tab| tab.label().to_owned()));
        names.extend(
            musubi_core::Hold::ALL
                .iter()
                .map(|hold| hold.label().to_owned()),
        );
        names.extend(layout::View::ALL.iter().map(|view| view.label().to_owned()));
        names.extend(Theme::ALL.iter().map(|theme| theme.label().to_owned()));
        names.extend(
            MEDIA
                .iter()
                .chain(&CLICKS)
                .chain(&SYSTEM)
                .chain(&EDITING)
                .chain(&BROWSING)
                .map(|action| action.label()),
        );
        names.push(Action::Media(0xb7).label());
        names.extend(
            (0x00f0..=0x01ff)
                .map(musubi_devices::device_action_label)
                .filter(|label| !label.starts_with("Code ")),
        );
        let missing: Vec<&String> = names
            .iter()
            .filter(|name| !crate::i18n::has_english(name))
            .collect();
        assert!(missing.is_empty(), "no English message for {missing:?}");
    }

    #[test]
    fn a_title_drops_the_kind_of_device() {
        assert_eq!(short_name("ProArt Mouse MD301"), "ProArt MD301");
        assert_eq!(short_name("Mouse"), "Mouse");
    }

    #[test]
    fn each_shortcut_answers_its_own_keys_only() {
        let pressed = |shortcut: Shortcut, keys: &str| {
            shortcut.pressed(&gpui::Keystroke::parse(keys).expect("keys"))
        };
        // The command key is ⌘ on macOS and Control elsewhere.
        let (command, other) = if cfg!(target_os = "macos") {
            ("cmd", "ctrl")
        } else {
            ("ctrl", "cmd")
        };
        assert!(pressed(OPEN_SETTINGS, &format!("{command}-,")));
        assert!(pressed(UNDO, &format!("{command}-z")));
        assert!(!pressed(UNDO, &format!("{command}-shift-z")), "Redo's keys");
        assert!(!pressed(UNDO, &format!("{command}-alt-z")));
        assert!(!pressed(UNDO, &format!("{other}-z")));
        assert!(!pressed(UNDO, "z"));
        if cfg!(target_os = "macos") {
            assert!(pressed(TOGGLE_SIDEBAR, "cmd-ctrl-s"));
            assert!(!pressed(TOGGLE_SIDEBAR, "cmd-s"), "Save's keys");
            assert!(!pressed(OPEN_SETTINGS, "cmd-ctrl-,"));
        } else {
            assert!(pressed(TOGGLE_SIDEBAR, "ctrl-b"));
            assert!(!pressed(TOGGLE_SIDEBAR, "ctrl-cmd-b"), "with Super held");
            assert!(!pressed(TOGGLE_SIDEBAR, "ctrl-s"), "Save's keys");
        }
    }
}
