//! Musubi: a menu-bar app with the agent inside it, and a window showing the mouse, its
//! controls and their assignments. Closing the window, or Settings, leaves Musubi working
//! until Quit Musubi; `--background` starts it without opening the window, as at login.
//!
//! Set `MUSUBI_DRY_RUN` (any value) to report the actions instead of carrying them out,
//! to run beside another app that still acts on the same mouse.

// A console program gets a console window of its own when it starts from Explorer or at login,
// and closing that window would kill Musubi. Debug builds keep it, for the log.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod assets;
mod curl;
#[cfg(target_os = "macos")]
mod glass;
mod i18n;
mod icon;
mod install;
#[cfg(any(not(target_os = "macos"), test))]
mod instance;
mod keys;
mod layout;
mod login;
#[cfg(windows)]
mod mica;
mod model;
mod motion;
mod opening;
mod palette;
#[cfg(target_os = "macos")]
mod permission;
mod prefs;
mod renders;
mod report;
mod rice;
mod sound;
mod tray;
#[cfg(any(windows, debug_assertions))]
mod tray_menu;
mod update;
mod view;

use futures::StreamExt as _;
use gpui::{
    ActivationPolicy, App, AppContext as _, Bounds, QuitMode, TitlebarOptions,
    WindowBackgroundAppearance, WindowBounds, WindowOptions, point, px, size,
};
use musubi_core::store;
use std::{fs::OpenOptions, io::IsTerminal as _, sync::Mutex};

use tracing_subscriber::EnvFilter;

use crate::model::{AppModel, Model};

/// Polled so a mouse plugged in shows its buttons within seconds. macOS cannot say, so it
/// is never asked there.
#[cfg(not(target_os = "macos"))]
const DETECT_EVERY: std::time::Duration = std::time::Duration::from_secs(3);

fn main() {
    init_logging();
    update::read_stand_ins();
    let background = std::env::args().skip(1).any(|arg| arg == login::BACKGROUND);
    let simulated = musubi_devices::simulating();
    let scene = std::env::var_os("MUSUBI_SCENE").is_some();
    let dry_run = simulated || scene || std::env::var_os("MUSUBI_DRY_RUN").is_some();
    let path = store::default_path().expect("a home folder for the settings");
    // Dry runs and scenes act on nothing, so they may run beside the Musubi that does.
    #[cfg(not(target_os = "macos"))]
    let later_launches = if dry_run {
        None
    } else {
        let place = instance::place(path.parent().unwrap_or(&path));
        let request = (!background).then_some(instance::Request::Open);
        #[cfg(windows)]
        if std::env::args()
            .skip(1)
            .any(|arg| arg == install::AFTER_UPDATE)
        {
            instance::wait_for_the_last(&place);
        }
        match instance::claim(&place, request) {
            instance::Claim::Alone(listener) => listener,
            instance::Claim::Running => {
                tracing::info!(asked = ?request, "another Musubi is running; this one exits");
                return;
            }
        }
    };
    let (config, config_unreadable) = match store::load(&path) {
        Ok((config, origin)) => {
            tracing::info!(origin, path = %path.display(), "settings loaded");
            (config, false)
        }
        Err(error) => {
            tracing::warn!("could not read the settings; starting with none: {error:#}");
            let config = musubi_core::Config {
                version: 1,
                ..musubi_core::Config::default()
            };
            (config, true)
        }
    };

    motion::refresh_reduced();
    let app = gpui_platform::application()
        .with_assets(assets::Assets)
        .with_quit_mode(QuitMode::Explicit);
    // Opening Musubi again while it runs, from Finder or the Dock on macOS.
    app.on_reopen(open_window);
    app.run(move |cx: &mut App| {
        #[cfg(target_os = "macos")]
        let background = background || login::launched_at_login();
        cx.set_activation_policy(ActivationPolicy::Accessory);
        if !dry_run {
            login::refresh();
        }
        // On macOS no request yet: its alert would come before the window says what it is
        // for, so the guide asks when the person chooses to allow it. Elsewhere getting
        // ready asks nothing, and makes Linux's input device before the first action.
        #[cfg(not(target_os = "macos"))]
        musubi_platform::prepare();
        let allowed = musubi_platform::allowed();
        if !dry_run && !allowed {
            tracing::warn!(
                "Musubi is not allowed to press keys yet; actions do nothing until it is"
            );
        }
        let (sender, mut events) = futures::channel::mpsc::unbounded();
        let options = musubi_agent::Options { dry_run, simulated };
        let agent = musubi_agent::spawn(config.clone(), options, move |event| {
            let _ = sender.unbounded_send(event);
        });
        #[cfg(unix)]
        musubi_agent::terminate::release_on_signal({
            let agent = agent.clone();
            move || agent.release()
        });
        let releasing = agent.clone();
        cx.on_app_quit(move |_| {
            releasing.release();
            async {}
        })
        .detach();
        let model = cx.new(move |_| Model::new(config, path, agent, dry_run, allowed));
        model.update(cx, |model, cx| {
            model.config_unreadable = config_unreadable;
            model.watch_for_updates(cx);
        });
        renders::serve(model.clone(), cx);
        cx.set_global(AppModel(model.clone()));
        #[cfg(not(target_os = "macos"))]
        let watched = model.clone();
        cx.spawn(async move |cx| {
            while let Some(event) = events.next().await {
                model.update(cx, |model, cx| model.apply(event, cx));
            }
        })
        .detach();
        #[cfg(not(target_os = "macos"))]
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(DETECT_EVERY).await;
                // Listing devices can take a while: not on the thread that draws.
                let now = cx
                    .background_executor()
                    .spawn(async { musubi_platform::any_mouse_controls() })
                    .await;
                watched.update(cx, |model, cx| model.set_detected(now, cx));
            }
        })
        .detach();
        #[cfg(not(target_os = "macos"))]
        if let Some(listener) = later_launches {
            let (sender, mut requests) = futures::channel::mpsc::unbounded();
            listener.serve(move |request| {
                let _ = sender.unbounded_send(request);
            });
            cx.spawn(async move |cx| {
                while let Some(instance::Request::Open) = requests.next().await {
                    cx.update(open_window);
                }
            })
            .detach();
        }
        tray::install(cx);
        if background {
            tracing::info!("started in the background");
        } else {
            open_window(cx);
        }
        // A scene's `tray=menu` shows Windows' tray menu in the middle of the screen.
        #[cfg(debug_assertions)]
        if view::scene_tray_menu()
            && let Some(screen) = cx.primary_display()
        {
            tray_menu::open(screen.visible_bounds().center(), cx);
        }
        #[cfg(debug_assertions)]
        if let Some(section) = view::scene_settings() {
            open_settings(cx, Some(section));
        }
    });
}

/// Where the window opens, on the screen.
pub fn window_bounds(cx: &App) -> Bounds<gpui::Pixels> {
    let (width, height) = (1360.0, 800.0);
    #[cfg(debug_assertions)]
    let (width, height) = view::scene_size().unwrap_or((width, height));
    Bounds::centered(None, size(px(width), px(height)), cx)
}

/// Brings the window forward, opening it again if it was closed; the first time it is shown
/// where the opening has never played, the opening plays before it.
pub fn open_window(cx: &mut App) {
    let model = cx.global::<AppModel>().0.clone();
    model.update(cx, |model, cx| model.take_first_opening(cx));
    let due = !model.read(cx).prefs.opening_seen;
    // A scene shows the opening only when it names it.
    #[cfg(debug_assertions)]
    let due = match view::scene_opening() {
        Some(_) => model.read(cx).window.is_none(),
        None => due && std::env::var_os("MUSUBI_SCENE").is_none(),
    };
    let plays = due && !motion::reduced();
    model.update(cx, |model, cx| model.take_steps_due(plays, cx));
    if plays {
        opening::play(model, cx);
    } else {
        show_window(cx);
    }
}

pub fn show_window(cx: &mut App) {
    let model = cx.global::<AppModel>().0.clone();
    if let Some(handle) = model.read(cx).window
        && handle
            .update(cx, |_, window, _| {
                set_seen(window, true);
                window.activate_window();
            })
            .is_ok()
    {
        cx.activate(true);
        return;
    }
    open_main_window(true, cx);
}

/// Opens Musubi's window unseen, for `show_window` to show at once later: its first frames take
/// a fifth of a second on an M3 Pro and 46 ms on a Windows desktop (both measured), too long a
/// wait in the middle of an animation. Linux offers no window drawn but unseen.
#[cfg(any(target_os = "macos", windows))]
pub fn prepare_window(cx: &mut App) {
    let model = cx.global::<AppModel>().0.clone();
    if model.read(cx).window.is_none() {
        open_main_window(false, cx);
    }
}

fn open_main_window(seen: bool, cx: &mut App) {
    debug_assert!(
        seen || cfg!(any(target_os = "macos", windows)),
        "not unseen here"
    );
    let model = cx.global::<AppModel>().0.clone();
    let bounds = window_bounds(cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("Musubi".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(18.0), px(18.0))),
        }),
        window_background: backdrop(),
        window_min_size: Some(size(px(view::MIN_WIDTH), px(view::MIN_HEIGHT))),
        // Linux desktops find the window's name and icon through the `.desktop` file so named.
        app_id: Some("io.github.BrielOtero.Musubi".into()),
        ..Default::default()
    };
    let opened = cx.open_window(options, |window, cx| {
        #[cfg(target_os = "macos")]
        glass::attach(window);
        set_seen(window, seen);
        let model = model.clone();
        cx.new(|cx| view::MusubiWindow::new(model, view::Kind::Main, window, cx))
    });
    match opened {
        Ok(handle) => model.update(cx, |model, _| model.window = Some(handle)),
        Err(error) => tracing::warn!(%error, "could not open the window"),
    }
    // Brought forward even unseen: becoming the active window redraws it all, a hitch later on.
    cx.activate(true);
}

fn set_seen(window: &gpui::Window, seen: bool) {
    #[cfg(target_os = "macos")]
    glass::set_seen(window, seen);
    #[cfg(windows)]
    mica::set_seen(window, seen);
    #[cfg(not(any(target_os = "macos", windows)))]
    let _ = (window, seen);
}

/// Brings the Settings window forward, opening it if it is closed, at `section` when one is
/// named. It leaves the main window as it is, closed or not.
pub fn open_settings(cx: &mut App, section: Option<view::Section>) {
    let model = cx.global::<AppModel>().0.clone();
    model.update(cx, |model, cx| model.read_open_at_login(cx));
    if let Some(handle) = model.read(cx).settings_window
        && handle
            .update(cx, |this, window, cx| {
                if let Some(section) = section {
                    this.show_section(section, cx);
                }
                window.activate_window();
            })
            .is_ok()
    {
        cx.activate(true);
        return;
    }
    let (width, height) = view::SETTINGS_SIZE;
    let (least_width, least_height) = view::SETTINGS_LEAST;
    let title = model
        .read(cx)
        .prefs
        .language
        .resolve()
        .t(i18n::msg::SETTINGS);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(width), px(height)),
            cx,
        ))),
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(18.0), px(18.0))),
        }),
        window_background: backdrop(),
        window_min_size: Some(size(px(least_width), px(least_height))),
        app_id: Some("io.github.BrielOtero.Musubi".into()),
        ..Default::default()
    };
    let opened = cx.open_window(options, |window, cx| {
        #[cfg(target_os = "macos")]
        glass::attach(window);
        let model = model.clone();
        let kind = view::Kind::Settings(section.unwrap_or_default());
        cx.new(|cx| view::MusubiWindow::new(model, kind, window, cx))
    });
    match opened {
        Ok(handle) => model.update(cx, |model, _| model.settings_window = Some(handle)),
        Err(error) => tracing::warn!(%error, "could not open Settings"),
    }
    cx.activate(true);
}

/// Opens Settings at About and updates, where the check shows, and checks.
pub fn check_for_updates(cx: &mut App) {
    open_settings(cx, Some(view::Section::About));
    let model = cx.global::<AppModel>().0.clone();
    model.update(cx, |model, cx| model.check_for_updates(cx));
}

/// Opens System Settings where Musubi is allowed to press keys, with the drag-in guide.
pub fn allow_keys(cx: &mut App) {
    #[cfg(target_os = "macos")]
    permission::start(cx);
    #[cfg(not(target_os = "macos"))]
    let _ = cx;
}

/// Transparent on macOS, for the sidebar material `glass::attach` puts under the window.
fn backdrop() -> WindowBackgroundAppearance {
    #[cfg(windows)]
    return if mica::available() {
        WindowBackgroundAppearance::MicaBackdrop
    } else {
        WindowBackgroundAppearance::Opaque
    };
    #[cfg(not(windows))]
    if cfg!(target_os = "macos") {
        WindowBackgroundAppearance::Transparent
    } else {
        WindowBackgroundAppearance::Blurred
    }
}

/// Started from Finder or at login there is no terminal, so the log goes beside the
/// settings, to `musubi.log`.
fn init_logging() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let file = (!std::io::stderr().is_terminal())
        .then(|| {
            store::default_path()
                .ok()?
                .parent()
                .map(|dir| dir.join("musubi.log"))
        })
        .flatten()
        .and_then(|path| OpenOptions::new().create(true).append(true).open(path).ok());
    match file {
        Some(file) => tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_ansi(false)
            .with_writer(Mutex::new(file))
            .init(),
        None => tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_writer(std::io::stderr)
            .init(),
    }
}
