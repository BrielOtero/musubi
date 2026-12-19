//! The menu-bar icon (a tray icon on Windows and Linux) with a native menu, so on macOS
//! it gets the system's own look, Liquid Glass included, and on Linux the desktop's. On
//! Windows Musubi draws the menu itself (`tray_menu`). Settings can hide the icon; Musubi
//! keeps running, and opening it again shows its window.

use crate::i18n::msg;
use std::{cell::RefCell, collections::HashMap, path::Path};

use futures::StreamExt as _;
use gpui::App;
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{Icon as MenuIcon, IconMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem},
};

use crate::{
    i18n::Lang,
    layout::Picture,
    model::{AppModel, Model},
};

thread_local! {
    /// The menu and its icon, on the one thread that may touch them: the app's on macOS
    /// and Windows, the tray's own on Linux, where GTK runs them.
    static HOST: RefCell<Option<MenuHost>> = const { RefCell::new(None) };
}

/// What the menu shows, worked out on the app's thread and applied on the menu's.
#[derive(Clone, PartialEq)]
struct Shown {
    visible: bool,
    labels: Labels,
    lines: Vec<Line>,
}

impl Shown {
    fn of(model: &Model) -> Self {
        Self {
            visible: model.prefs.menu_bar,
            labels: Labels::in_lang(model.prefs.language.resolve()),
            lines: lines(model),
        }
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct Labels {
    allow: String,
    pub open: String,
    pub settings: String,
    pub updates: String,
    pub quit: String,
}

impl Labels {
    pub fn in_lang(l: Lang) -> Self {
        Self {
            allow: l.t(msg::ALLOW_MUSUBI_TO_PRESS_KEYS).to_owned(),
            open: l.t(msg::OPEN_MUSUBI).to_owned(),
            settings: l.t(msg::SETTINGS_MENU_ITEM).to_owned(),
            updates: l.t(msg::CHECK_FOR_UPDATES_MENU_ITEM).to_owned(),
            quit: l.t(msg::QUIT_MUSUBI).to_owned(),
        }
    }
}

/// A menu item chosen, as the app acts on it.
pub(crate) enum Click {
    Device(usize),
    Allow,
    Open,
    Settings,
    Updates,
    Quit,
    /// The icon right-clicked, at this point on the screen.
    #[cfg(windows)]
    Menu(gpui::Point<gpui::Pixels>),
}

struct Items {
    allow: MenuItem,
    open: MenuItem,
    settings: MenuItem,
    updates: MenuItem,
    quit: MenuItem,
}

impl Items {
    fn new() -> Self {
        Self {
            allow: MenuItem::new("", true, None),
            open: MenuItem::new("", true, None),
            settings: MenuItem::new("", true, None),
            updates: MenuItem::new("", true, None),
            quit: MenuItem::new("", true, None),
        }
    }

    fn label(&self, labels: &Labels) {
        self.allow.set_text(&labels.allow);
        self.open.set_text(&labels.open);
        self.settings.set_text(&labels.settings);
        self.updates.set_text(&labels.updates);
        self.quit.set_text(&labels.quit);
    }
}

/// The icon and its menu. Dropping the icon takes it off the menu bar, so it is kept for
/// as long as the app runs.
struct MenuHost {
    icon: TrayIcon,
    menu: Menu,
    items: Items,
    /// Where the device lines start: below the permission line when there is one.
    first: usize,
    lines: DeviceLines,
    labels: Option<Labels>,
    visible: bool,
}

impl MenuHost {
    fn new(needs_access: bool, shown: &Shown) -> Option<Self> {
        let items = Items::new();
        let menu = Menu::new();
        if needs_access
            && let Err(error) = menu.append_items(&[&items.allow, &PredefinedMenuItem::separator()])
        {
            tracing::warn!(%error, "could not build the menu-bar menu");
        }
        // The device lines go in above this one.
        let devices_end = PredefinedMenuItem::separator();
        if let Err(error) = menu.append_items(&[
            &devices_end,
            &items.open,
            &items.settings,
            &items.updates,
            &PredefinedMenuItem::separator(),
            &items.quit,
        ]) {
            tracing::warn!(%error, "could not build the menu-bar menu");
        }
        // Only macOS tints a template to suit its bar; elsewhere a black mark vanishes on a
        // dark panel.
        let mac = cfg!(target_os = "macos");
        let (rgba, width, height) = if mac {
            crate::icon::menu_bar()
        } else {
            crate::icon::tray()
        };
        let mut builder = TrayIconBuilder::new()
            .with_tooltip("Musubi")
            .with_icon_as_template(mac);
        // Windows draws a tray icon's menu in older Windows' look, light whatever the theme.
        if !cfg!(windows) {
            builder = builder.with_menu(Box::new(menu.clone()));
        }
        match Icon::from_rgba(rgba, width, height) {
            Ok(icon) => builder = builder.with_icon(icon),
            Err(error) => {
                tracing::warn!(%error, "could not draw the menu-bar icon");
                builder = builder.with_title("Musubi");
            }
        }
        let icon = builder
            .build()
            .map_err(|error| tracing::warn!(%error, "could not add the menu-bar icon"))
            .ok()?;
        let mut host = Self {
            icon,
            menu,
            items,
            first: usize::from(needs_access) * 2,
            lines: DeviceLines::default(),
            labels: None,
            visible: true,
        };
        host.apply(shown);
        Some(host)
    }

    fn apply(&mut self, shown: &Shown) {
        if self.visible != shown.visible {
            match self.icon.set_visible(shown.visible) {
                Ok(()) => self.visible = shown.visible,
                Err(error) => tracing::warn!(%error, "could not show or hide the menu-bar icon"),
            }
        }
        if self.labels.as_ref() != Some(&shown.labels) {
            self.items.label(&shown.labels);
            self.labels = Some(shown.labels.clone());
        }
        self.lines.update(&self.menu, self.first, &shown.lines);
    }

    fn clicked(&self, id: &MenuId) -> Option<Click> {
        let items = &self.items;
        Some(match id {
            _ if self.lines.device(id).is_some() => Click::Device(self.lines.device(id)?),
            _ if id == items.allow.id() => Click::Allow,
            _ if id == items.open.id() => Click::Open,
            _ if id == items.settings.id() => Click::Settings,
            _ if id == items.updates.id() => Click::Updates,
            _ if id == items.quit.id() => Click::Quit,
            _ => return None,
        })
    }
}

/// Hands what the menu shows to the menu's thread.
enum Updater {
    #[cfg(not(target_os = "linux"))]
    Here,
    #[cfg(target_os = "linux")]
    Thread(std::sync::mpsc::Sender<Shown>),
}

impl Updater {
    fn send(&self, shown: Shown) {
        match self {
            #[cfg(not(target_os = "linux"))]
            Self::Here => HOST.with(|host| {
                if let Some(host) = host.borrow_mut().as_mut() {
                    host.apply(&shown);
                }
            }),
            #[cfg(target_os = "linux")]
            Self::Thread(sender) => {
                let _ = sender.send(shown);
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn start(needs_access: bool, shown: Shown) -> Option<Updater> {
    let host = MenuHost::new(needs_access, &shown)?;
    HOST.with(|slot| *slot.borrow_mut() = Some(host));
    Some(Updater::Here)
}

/// On Linux the tray is a GTK widget, which needs GTK running on its thread; the app's
/// window does not use GTK, so the tray gets a thread of its own.
#[cfg(target_os = "linux")]
fn start(needs_access: bool, shown: Shown) -> Option<Updater> {
    use std::time::Duration;

    /// How often the tray's thread takes in what the app sent; the menu changes rarely.
    const POLL: Duration = Duration::from_millis(200);
    let (sender, updates) = std::sync::mpsc::channel::<Shown>();
    let spawned = std::thread::Builder::new()
        .name("musubi-tray".into())
        .spawn(move || {
            if let Err(error) = gtk::init() {
                tracing::warn!(%error, "no tray icon: GTK could not start");
                return;
            }
            let Some(host) = MenuHost::new(needs_access, &shown) else {
                return;
            };
            HOST.with(|slot| *slot.borrow_mut() = Some(host));
            gtk::glib::timeout_add_local(POLL, move || {
                for shown in updates.try_iter() {
                    HOST.with(|host| {
                        if let Some(host) = host.borrow_mut().as_mut() {
                            host.apply(&shown);
                        }
                    });
                }
                gtk::glib::ControlFlow::Continue
            });
            gtk::main();
        });
    match spawned {
        Ok(_) => Some(Updater::Thread(sender)),
        Err(error) => {
            tracing::warn!(%error, "could not start the tray's thread");
            None
        }
    }
}

/// Whether Linux has the library the tray shows its icon through; the tray panics without
/// it, so Musubi then runs with its window alone.
#[cfg(target_os = "linux")]
fn tray_library() -> bool {
    [
        "libayatana-appindicator3.so.1",
        "libappindicator3.so.1",
        "libayatana-appindicator3.so",
        "libappindicator3.so",
    ]
    .iter()
    // SAFETY: loading runs the library's initialisers, as the tray's own loading would.
    .any(|name| unsafe { libloading::Library::new(name) }.is_ok())
}

pub fn install(cx: &mut App) {
    #[cfg(target_os = "linux")]
    if !tray_library() {
        tracing::warn!(
            "no tray icon: install libayatana-appindicator (the package that provides \
             libayatana-appindicator3.so.1) to have one"
        );
        return;
    }
    let model = cx.global::<AppModel>().0.clone();
    let (needs_access, shown) = {
        let model = model.read(cx);
        let needs_access = cfg!(target_os = "macos") && !model.allowed && !model.dry_run;
        (needs_access, Shown::of(model))
    };
    // Resolved where the menu lives, which knows its items, then acted on here.
    let (sender, mut clicks) = futures::channel::mpsc::unbounded();
    #[cfg(windows)]
    let icon_clicks = sender.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let click = HOST.with(|host| host.borrow().as_ref()?.clicked(&event.id));
        if let Some(click) = click {
            let _ = sender.unbounded_send(click);
        }
    }));
    #[cfg(windows)]
    {
        use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};
        let sender = icon_clicks;
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if let TrayIconEvent::Click {
                position,
                button,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let click = match button {
                    MouseButton::Left => Click::Open,
                    MouseButton::Right => Click::Menu(logical(position)),
                    MouseButton::Middle => return,
                };
                let _ = sender.unbounded_send(click);
            }
        }));
    }
    let Some(updater) = start(needs_access, shown.clone()) else {
        return;
    };
    let last = RefCell::new(shown);
    cx.observe(&model, move |model, cx| {
        let shown = Shown::of(model.read(cx));
        if *last.borrow() != shown {
            last.replace(shown.clone());
            updater.send(shown);
        }
    })
    .detach();

    cx.spawn(async move |cx| {
        while let Some(click) = clicks.next().await {
            cx.update(|cx| act(click, cx));
        }
    })
    .detach();
}

pub(crate) fn act(click: Click, cx: &mut App) {
    let model = cx.global::<AppModel>().0.clone();
    match click {
        Click::Device(index) => {
            model.update(cx, |model, cx| model.show_device(index, cx));
            crate::open_window(cx);
        }
        Click::Allow => crate::allow_keys(cx),
        Click::Open => crate::open_window(cx),
        Click::Settings => crate::open_settings(cx, None),
        Click::Updates => crate::check_for_updates(cx),
        Click::Quit => cx.quit(),
        #[cfg(windows)]
        Click::Menu(at) => crate::tray_menu::open(at, cx),
    }
}

/// A point the tray gave in pixels, in GPUI's points: pixels over the scale of the screen
/// it is on, as GPUI places windows on Windows.
#[cfg(windows)]
fn logical(position: tray_icon::dpi::PhysicalPosition<f64>) -> gpui::Point<gpui::Pixels> {
    use windows_sys::Win32::{
        Foundation::POINT,
        Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint},
        UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
    };
    let at = POINT {
        x: position.x as i32,
        y: position.y as i32,
    };
    let (mut dpi, mut unused) = (96_u32, 0_u32);
    // SAFETY: plain calls on a point; if they fail, the 96 dpi of an unscaled screen stays.
    unsafe {
        let screen = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
        GetDpiForMonitor(screen, MDT_EFFECTIVE_DPI, &mut dpi, &mut unused);
    }
    let scale = dpi as f32 / 96.0;
    gpui::point(
        gpui::px(position.x as f32 / scale),
        gpui::px(position.y as f32 / scale),
    )
}

/// One menu line per device, picture first, rebuilt when what they say changes.
#[derive(Default)]
struct DeviceLines {
    shown: Vec<Line>,
    items: Vec<(IconMenuItem, usize)>,
    /// Each picture's icon by the renders' generation it was made in.
    pictures: HashMap<(Picture, u64), Option<MenuIcon>>,
}

#[derive(Clone, PartialEq)]
pub(crate) struct Line {
    pub index: usize,
    pub name: String,
    /// How it is now: connected, its battery, or asleep.
    pub state: String,
    pub picture: Picture,
    /// `renders::generation`: a picture that arrives changes it, so the icon is drawn again.
    generation: u64,
}

impl DeviceLines {
    fn device(&self, id: &MenuId) -> Option<usize> {
        self.items
            .iter()
            .find(|(item, _)| item.id() == id)
            .map(|(_, index)| *index)
    }

    fn update(&mut self, menu: &Menu, first: usize, lines: &[Line]) {
        if lines == self.shown {
            return;
        }
        for (item, _) in self.items.drain(..) {
            let _ = menu.remove(&item);
        }
        if let Some(line) = lines.first() {
            self.pictures
                .retain(|(_, generation), _| *generation == line.generation);
        }
        for (offset, line) in lines.iter().enumerate() {
            let icon = self
                .pictures
                .entry((line.picture, line.generation))
                .or_insert_with(|| picture(line.picture))
                .clone();
            let text = format!("{}  ·  {}", line.name, line.state);
            let item = IconMenuItem::new(&text, true, icon, None);
            if let Err(error) = menu.insert(&item, first + offset) {
                tracing::warn!(%error, "could not list a device in the menu-bar menu");
            }
            self.items.push((item, line.index));
        }
        self.shown = lines.to_vec();
    }
}

/// What the menu says of each device: its name and how it is now.
pub(crate) fn lines(model: &Model) -> Vec<Line> {
    let l = model.prefs.language.resolve();
    model
        .devices
        .iter()
        .enumerate()
        .filter(|(_, entry)| model.listed(entry))
        .map(|(index, entry)| {
            let any = entry.info.id == musubi_devices::ANY_MOUSE;
            let battery = entry
                .mouse
                .settings
                .as_ref()
                .and_then(|settings| settings.battery)
                .filter(|_| entry.connected);
            let state = match battery {
                _ if any => l.fill(msg::THROUGH_SYSTEM, &[&crate::i18n::system_name()]),
                Some(level) if level.charging => l.fill(msg::BATTERY_CHARGING, &[&level.percent]),
                Some(level) => format!("{}%", level.percent),
                None if entry.connected => l.t(msg::CONNECTED).to_owned(),
                None => l.t(msg::ASLEEP_OR_NOT_CONNECTED).to_owned(),
            };
            let name = if any {
                l.t(msg::ANY_MOUSE).to_owned()
            } else {
                entry.info.name.clone()
            };
            Line {
                index,
                name,
                state,
                picture: Picture::of(&entry.info.id),
                generation: crate::renders::generation(),
            }
        })
        .collect()
}

/// A device's render shrunk to a menu icon, 18 points square at twice the pixels.
fn picture(picture: Picture) -> Option<MenuIcon> {
    let render = crate::renders::load(picture, picture.first_view())?;
    icon_from(render.sized(18.0))
}

fn icon_from(path: &Path) -> Option<MenuIcon> {
    const SIDE: u32 = 36;
    let fitted = crate::renders::smaller(&image::open(path).ok()?.into_rgba8(), SIDE);
    let mut square = image::RgbaImage::new(SIDE, SIDE);
    image::imageops::overlay(
        &mut square,
        &fitted,
        i64::from((SIDE - fitted.width()) / 2),
        i64::from((SIDE - fitted.height()) / 2),
    );
    MenuIcon::from_rgba(square.into_raw(), SIDE, SIDE).ok()
}
