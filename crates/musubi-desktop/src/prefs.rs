//! The choices only the app uses, such as the look, the language and updates. Kept in
//! `appearance.json`, beside the settings the agent reads.

use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    i18n::Language,
    update::{self, Channel},
};

/// Which system's manners the window follows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Style {
    /// The system Musubi runs on.
    #[default]
    Automatic,
    Mac,
    Windows,
    Kde,
    Gnome,
}

/// A style with Automatic worked out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Mac,
    Windows,
    Kde,
    Gnome,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Theme {
    /// Light or dark as the system is.
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub style: Style,
    pub theme: Theme,
    pub language: Language,
    /// Any mouse's controls pressed so far, one bit each: where the system does not say which
    /// a mouse has, the window shows these.
    pub any_mouse_seen: u16,
    pub updates: Updates,
    /// The icon in the menu bar, or in the system tray on Windows and Linux.
    pub menu_bar: bool,
    /// Downloads the vendor pictures of the mice shown (`renders`).
    pub download_pictures: bool,
    /// Shows the main window's sidebar.
    pub sidebar: bool,
    pub setup: Setup,
}

/// How far the first steps have come. A file from before them has none, and whoever wrote it
/// needs none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Setup {
    #[default]
    Done,
    /// Musubi has never opened here.
    New,
    /// At this step: macOS has Musubi start again once it is allowed, and it carries on.
    Step(u8),
}

/// What `appearance.json` holds: the choices, and the version that last opened.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    #[serde(flatten)]
    pub prefs: Prefs,
    /// Empty on a fresh install.
    pub last_version: String,
}

/// Written out rather than derived: a derived default would hide the menu-bar icon and the
/// sidebar, and stop the pictures, for anyone whose file predates the field.
impl Default for Prefs {
    fn default() -> Self {
        Self {
            style: Style::default(),
            theme: Theme::default(),
            language: Language::default(),
            any_mouse_seen: 0,
            updates: Updates::default(),
            menu_bar: true,
            download_pictures: true,
            sidebar: true,
            setup: Setup::Done,
        }
    }
}

/// How Musubi learns of a newer version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Updates {
    pub channel: Channel,
    /// The first start after an update lights the window and says what changed.
    pub show_after_update: bool,
}

/// Written out rather than derived: a derived default would turn What's new off for anyone
/// whose file predates the field.
impl Default for Updates {
    fn default() -> Self {
        Self {
            channel: Channel::Stable,
            show_after_update: true,
        }
    }
}

impl Saved {
    /// Keeps `running` as the version that last opened. Returns the one it was updated from,
    /// when the window should say so.
    pub fn note_opening(&mut self, running: &str) -> Option<String> {
        let from = update::updated_from(&self.last_version, running)
            .filter(|_| self.prefs.updates.show_after_update);
        running.clone_into(&mut self.last_version);
        from
    }
}

impl Style {
    pub const ALL: [Style; 5] = [
        Style::Automatic,
        Style::Mac,
        Style::Windows,
        Style::Kde,
        Style::Gnome,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Style::Automatic => "Automatic",
            Style::Mac => "macOS",
            Style::Windows => "Windows 11",
            Style::Kde => "KDE Plasma",
            Style::Gnome => "GNOME",
        }
    }

    pub fn look(self) -> Look {
        match self {
            Style::Automatic => system_look(std::env::var("XDG_CURRENT_DESKTOP").ok().as_deref()),
            Style::Mac => Look::Mac,
            Style::Windows => Look::Windows,
            Style::Kde => Look::Kde,
            Style::Gnome => Look::Gnome,
        }
    }
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::System, Theme::Light, Theme::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Theme::System => "System",
            Theme::Light => "Light",
            Theme::Dark => "Dark",
        }
    }

    pub fn is_dark(self, system_dark: bool) -> bool {
        match self {
            Theme::System => system_dark,
            Theme::Light => false,
            Theme::Dark => true,
        }
    }
}

/// The look of the system Musubi runs on. Linux desktops name themselves in
/// `XDG_CURRENT_DESKTOP` (`KDE`, `GNOME`, `ubuntu:GNOME`…); any other desktop gets the
/// GNOME look, the one most GTK desktops are closest to.
fn system_look(desktop: Option<&str>) -> Look {
    if cfg!(target_os = "macos") {
        Look::Mac
    } else if cfg!(windows) {
        Look::Windows
    } else {
        linux_look(desktop)
    }
}

fn linux_look(desktop: Option<&str>) -> Look {
    let is_kde = desktop.is_some_and(|names| {
        names
            .split(':')
            .any(|name| name.eq_ignore_ascii_case("KDE"))
    });
    if is_kde { Look::Kde } else { Look::Gnome }
}

pub fn path(settings: &Path) -> PathBuf {
    settings.with_file_name("appearance.json")
}

/// What a start found in `appearance.json`.
pub struct Started {
    pub prefs: Prefs,
    pub last_version: String,
    /// The version this start was updated from, when the window should say so.
    pub updated_from: Option<String>,
    /// The file is there but this build cannot read it, as one a newer build wrote: the
    /// defaults stand in, and only a choice made in Settings writes over it.
    pub unreadable: bool,
}

/// Reads the choices and keeps `running` as the version that last opened. `pretended_last`
/// stands in for the version read, and a pretended `running` is never kept (`update`).
pub fn start(
    path: &Path,
    running: &str,
    pretended_last: Option<&str>,
    running_pretended: bool,
) -> Started {
    let (mut saved, unreadable) = load(path);
    let kept = saved.last_version.clone();
    if let Some(pretended) = pretended_last {
        pretended.clone_into(&mut saved.last_version);
    }
    let updated_from = saved.note_opening(running);
    if running_pretended {
        // Never kept: the next real start compares with the version that really opened.
        saved.last_version.clone_from(&kept);
    }
    if saved.last_version != kept
        && !unreadable
        && let Err(error) = save(path, &saved)
    {
        tracing::warn!(%error, "could not keep the version that opened");
    }
    Started {
        prefs: saved.prefs,
        last_version: saved.last_version,
        updated_from,
        unreadable,
    }
}

/// The saved choices, or the defaults when there are none or they cannot be read, with
/// whether a file was there unread: a look setting is never worth refusing to start over.
fn load(path: &Path) -> (Saved, bool) {
    let saved = match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map_err(anyhow::Error::from),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            let mut fresh = Saved::default();
            fresh.prefs.setup = Setup::New;
            return (fresh, false);
        }
        Err(error) => Err(error.into()),
    };
    match saved {
        Ok(saved) => (saved, false),
        Err(error) => {
            tracing::warn!(%error, path = %path.display(), "could not read the appearance; using the defaults");
            (Saved::default(), true)
        }
    }
}

pub fn save(path: &Path, saved: &Saved) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, serde_json::to_string_pretty(saved)? + "\n")?;
    fs::rename(&temporary, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    fn scratch() -> PathBuf {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        std::env::temp_dir()
            .join(format!(
                "musubi-prefs-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ))
            .join("appearance.json")
    }

    fn chosen() -> Saved {
        Saved {
            prefs: Prefs {
                style: Style::Windows,
                theme: Theme::Light,
                language: Language::from_tag("es"),
                any_mouse_seen: musubi_core::any_mouse::BACK,
                updates: Updates {
                    channel: Channel::Dev,
                    show_after_update: false,
                },
                menu_bar: false,
                download_pictures: false,
                sidebar: false,
                setup: Setup::Step(3),
            },
            last_version: "0.2.0".into(),
        }
    }

    #[test]
    fn a_saved_choice_loads_back() {
        let path = scratch();
        save(&path, &chosen()).unwrap();
        assert_eq!(load(&path), (chosen(), false));
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn no_file_or_a_broken_one_gives_the_defaults() {
        let path = scratch();
        let mut fresh = Saved::default();
        fresh.prefs.setup = Setup::New;
        assert_eq!(load(&path), (fresh, false), "no file: the first time");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "{ nope").unwrap();
        assert_eq!(load(&path), (Saved::default(), true), "a broken one");
        fs::write(&path, [0xff, 0xfe]).unwrap();
        assert_eq!(load(&path), (Saved::default(), true), "one not even text");
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_start_keeps_the_version_that_opened() {
        let path = scratch();
        save(&path, &chosen()).unwrap();
        let started = start(&path, "0.3.0", None, false);
        assert_eq!(started.prefs, chosen().prefs);
        assert!(!started.unreadable);
        assert_eq!(load(&path).0.last_version, "0.3.0");
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_start_leaves_a_file_it_cannot_read_as_it_is() {
        let path = scratch();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        // As a newer build might write it: a style this build does not know.
        let newer =
            r#"{"style": "visionos", "theme": "dark", "language": "es", "last_version": "0.4.0"}"#;
        fs::write(&path, newer).unwrap();
        let started = start(&path, "0.3.0", None, false);
        assert!(started.unreadable);
        assert_eq!(started.prefs, Prefs::default(), "the defaults stand in");
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            newer,
            "not written over"
        );
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_pretended_version_is_never_kept() {
        let path = scratch();
        let opened = Saved {
            last_version: "0.2.0".into(),
            ..Saved::default()
        };
        save(&path, &opened).unwrap();
        let started = start(&path, "9.0.0", Some("0.1.0"), true);
        assert_eq!(started.updated_from.as_deref(), Some("0.1.0"));
        assert_eq!(started.last_version, "0.2.0");
        assert_eq!(load(&path).0.last_version, "0.2.0");
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_partial_file_keeps_the_missing_choice_at_its_default() {
        let prefs: Prefs = serde_json::from_str(r#"{"theme": "dark"}"#).unwrap();
        assert_eq!(
            prefs,
            Prefs {
                theme: Theme::Dark,
                ..Prefs::default()
            }
        );
    }

    #[test]
    fn what_changed_is_shown_unless_turned_off() {
        for saved in [
            "{}",
            r#"{"theme": "dark"}"#,
            r#"{"updates": {}}"#,
            r#"{"updates": {"channel": "dev"}}"#,
            r#"{"updates": {"automatic": false}}"#,
        ] {
            let prefs: Prefs = serde_json::from_str(saved).unwrap();
            assert!(prefs.updates.show_after_update, "{saved}");
        }
        assert_eq!(Prefs::default().updates.channel, Channel::Stable);
        let off: Prefs =
            serde_json::from_str(r#"{"updates": {"show_after_update": false}}"#).unwrap();
        assert!(!off.updates.show_after_update);
    }

    #[test]
    fn the_menu_bar_icon_shows_unless_hidden() {
        for saved in ["{}", r#"{"theme": "dark"}"#, r#"{"menu_bar": true}"#] {
            let prefs: Prefs = serde_json::from_str(saved).unwrap();
            assert!(prefs.menu_bar, "{saved}");
        }
        assert!(Prefs::default().menu_bar);
        let hidden: Prefs = serde_json::from_str(r#"{"menu_bar": false}"#).unwrap();
        assert!(!hidden.menu_bar);
    }

    #[test]
    fn pictures_download_unless_turned_off() {
        for saved in [
            "{}",
            r#"{"menu_bar": false}"#,
            r#"{"download_pictures": true}"#,
        ] {
            let prefs: Prefs = serde_json::from_str(saved).unwrap();
            assert!(prefs.download_pictures, "{saved}");
        }
        assert!(Prefs::default().download_pictures);
        let off: Prefs = serde_json::from_str(r#"{"download_pictures": false}"#).unwrap();
        assert!(!off.download_pictures);
    }

    #[test]
    fn the_sidebar_shows_unless_hidden() {
        for saved in ["{}", r#"{"menu_bar": false}"#, r#"{"sidebar": true}"#] {
            let prefs: Prefs = serde_json::from_str(saved).unwrap();
            assert!(prefs.sidebar, "{saved}");
        }
        let hidden: Prefs = serde_json::from_str(r#"{"sidebar": false}"#).unwrap();
        assert!(!hidden.sidebar);
    }

    #[test]
    fn what_changed_shows_once_after_an_update_and_never_on_a_fresh_install() {
        let mut fresh = Saved::default();
        assert_eq!(fresh.note_opening("0.2.0"), None, "a fresh install");
        assert_eq!(fresh.last_version, "0.2.0", "but it keeps the version");
        assert_eq!(fresh.note_opening("0.2.0"), None, "the same version again");

        let mut updated = Saved {
            last_version: "0.1.0".into(),
            ..Saved::default()
        };
        assert_eq!(updated.note_opening("0.2.0"), Some("0.1.0".into()));
        assert_eq!(updated.note_opening("0.2.0"), None, "once");

        let mut quiet = Saved {
            last_version: "0.1.0".into(),
            prefs: Prefs {
                updates: Updates {
                    show_after_update: false,
                    ..Updates::default()
                },
                ..Prefs::default()
            },
        };
        assert_eq!(quiet.note_opening("0.2.0"), None, "turned off in Settings");
        assert_eq!(quiet.last_version, "0.2.0");
    }

    #[test]
    fn kde_is_told_apart_from_other_linux_desktops() {
        assert_eq!(linux_look(Some("KDE")), Look::Kde);
        assert_eq!(linux_look(Some("kde")), Look::Kde);
        assert_eq!(linux_look(Some("ubuntu:GNOME")), Look::Gnome);
        assert_eq!(linux_look(Some("X-Cinnamon")), Look::Gnome);
        assert_eq!(linux_look(None), Look::Gnome);
    }

    #[test]
    fn automatic_follows_this_system() {
        let expected = if cfg!(target_os = "macos") {
            Look::Mac
        } else if cfg!(windows) {
            Look::Windows
        } else {
            linux_look(std::env::var("XDG_CURRENT_DESKTOP").ok().as_deref())
        };
        assert_eq!(Style::Automatic.look(), expected);
        assert_eq!(Style::Kde.look(), Look::Kde);
    }

    #[test]
    fn the_theme_follows_the_system_only_when_asked() {
        assert!(Theme::System.is_dark(true));
        assert!(!Theme::System.is_dark(false));
        assert!(Theme::Dark.is_dark(false));
        assert!(!Theme::Light.is_dark(true));
    }

    #[test]
    fn the_settings_file_lives_beside_the_config() {
        let config = Path::new("/home/someone/.config/Musubi/config.json");
        assert_eq!(
            path(config),
            Path::new("/home/someone/.config/Musubi/appearance.json")
        );
    }
}
