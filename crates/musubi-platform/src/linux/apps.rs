//! Apps on Linux: installed ones from their desktop entries, and the one in front from the
//! window manager where it says (Hyprland, sway, X11). GNOME and KDE under Wayland do not
//! tell other programs which window is in front.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

use musubi_core::App;
use x11rb::{
    connection::Connection,
    protocol::xproto::{AtomEnum, ConnectionExt},
};

/// The folders desktop entries live in, per the XDG base directory rules, Flatpak's too.
fn entry_folders() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|home| home.join(".local/share")));
    let data_dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let mut folders: Vec<PathBuf> = data_home.into_iter().collect();
    folders.extend(data_dirs.split(':').map(PathBuf::from));
    folders.push("/var/lib/flatpak/exports/share".into());
    if let Some(home) = home {
        folders.push(home.join(".local/share/flatpak/exports/share"));
    }
    folders
        .into_iter()
        .map(|folder| folder.join("applications"))
        .collect()
}

/// A program named in `Exec`, found on `PATH` when not given whole.
fn program(exec: &str) -> Option<String> {
    let words: Vec<&str> = exec
        .split_whitespace()
        .map(|word| word.trim_matches('"'))
        .collect();
    let mut words = words.as_slice();
    // `env NAME=value … program`: the program comes after the settings.
    if words
        .first()
        .is_some_and(|word| *word == "env" || word.ends_with("/env"))
    {
        words = &words[1..];
        while words.first().is_some_and(|word| word.contains('=')) {
            words = &words[1..];
        }
    }
    let first = *words.first()?;
    // A Flatpak runs inside its sandbox under its app id, which then names it here.
    if first == "flatpak" || first.ends_with("/flatpak") {
        let id = words
            .iter()
            .skip_while(|word| **word != "run")
            .skip(1)
            .find(|word| !word.starts_with('-'))?;
        return Some(format!("flatpak:{id}"));
    }
    if first.contains('/') {
        return Some(first.to_owned());
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|folder| folder.join(first))
        .find(|candidate| candidate.is_file())
        .map(|found| found.to_string_lossy().into_owned())
        .or_else(|| Some(first.to_owned()))
}

/// The app a desktop entry describes, with the icon it names; `None` when hidden from menus.
fn entry(id: &str, text: &str) -> Option<(App, Option<String>)> {
    let mut in_entry = false;
    let (mut name, mut exec, mut class, mut icon) = (None, None, None, None);
    let mut shown = true;
    let mut application = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        let Some((key, value)) = line.split_once('=').filter(|_| in_entry) else {
            continue;
        };
        match key.trim() {
            "Name" => name = name.or_else(|| Some(value.trim().to_owned())),
            "Exec" => exec = Some(value.trim().to_owned()),
            "StartupWMClass" => class = Some(value.trim().to_lowercase()),
            "Icon" => icon = Some(value.trim().to_owned()),
            "Type" => application = value.trim() == "Application",
            "NoDisplay" | "Hidden" if value.trim() == "true" => shown = false,
            _ => {}
        }
    }
    (shown && application).then_some(())?;
    let app = App {
        name: name?,
        path: program(&exec?)?,
        bundle: Some(class.unwrap_or_else(|| id.to_lowercase())),
    };
    Some((app, icon))
}

pub fn installed_apps() -> Vec<App> {
    entries().into_iter().map(|(app, _)| app).collect()
}

/// The entries read once, for names and icons asked for often; installed apps are listed
/// afresh each time instead.
fn known() -> &'static [(App, Option<String>)] {
    static KNOWN: OnceLock<Vec<(App, Option<String>)>> = OnceLock::new();
    KNOWN.get_or_init(entries)
}

fn entries() -> Vec<(App, Option<String>)> {
    let mut apps: Vec<(App, Option<String>)> = Vec::new();
    for folder in entry_folders() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for path in entries.flatten().map(|entry| entry.path()) {
            let Some(id) = path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_suffix(".desktop"))
            else {
                continue;
            };
            let Some(found) = std::fs::read_to_string(&path)
                .ok()
                .and_then(|text| entry(id, &text))
            else {
                continue;
            };
            if !apps.iter().any(|(listed, _)| listed.is(&found.0)) {
                apps.push(found);
            }
        }
    }
    apps.sort_by_key(|(app, _)| app.name.to_lowercase());
    apps
}

/// The folders icon themes live in, in the order the icon theme rules search them.
fn icon_folders() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut folders: Vec<PathBuf> = home.iter().map(|home| home.join(".icons")).collect();
    folders.extend(
        entry_folders()
            .into_iter()
            .filter_map(|applications| Some(applications.parent()?.join("icons"))),
    );
    folders
}

/// An icon by name from the hicolor theme, which every app installs its icon into, or
/// the older pixmaps folder: the sizes nearest a chip's first, then the drawing.
fn icon_file(name: &str) -> Option<PathBuf> {
    if name.starts_with('/') {
        return Some(PathBuf::from(name)).filter(|path| path.is_file());
    }
    const SIZES: [&str; 8] = [
        "64x64", "48x48", "96x96", "128x128", "32x32", "256x256", "512x512", "scalable",
    ];
    let mut candidates = Vec::new();
    for folder in icon_folders() {
        for size in SIZES {
            for extension in ["png", "svg"] {
                candidates.push(folder.join(format!("hicolor/{size}/apps/{name}.{extension}")));
            }
        }
    }
    for extension in ["png", "svg"] {
        candidates.push(PathBuf::from(format!(
            "/usr/share/pixmaps/{name}.{extension}"
        )));
    }
    candidates.into_iter().find(|path| path.is_file())
}

/// An SVG icon drawn `pixels` wide, as a PNG.
fn draw(svg: &[u8], pixels: u32) -> Option<Vec<u8>> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(pixels, pixels)?;
    let size = tree.size();
    let scale = pixels as f32 / size.width().max(size.height());
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap.encode_png().ok()
}

/// An app's icon by its program, as a PNG about `pixels` wide.
pub fn app_icon_png(executable: &str, pixels: f64) -> Option<Vec<u8>> {
    let program = Path::new(executable).file_name();
    let (_, icon) = known()
        .iter()
        .find(|(app, _)| app.path == executable || Path::new(&app.path).file_name() == program)?;
    let file = icon_file(icon.as_deref()?)?;
    let bytes = std::fs::read(&file).ok()?;
    if file.extension().is_some_and(|extension| extension == "svg") {
        draw(&bytes, pixels.round() as u32)
    } else {
        Some(bytes)
    }
}

/// The programs running now, by their executables, and the Flatpak apps among them, as
/// systemd names their scopes: `app-flatpak-<app id>-<number>.scope`.
fn running_programs() -> HashSet<String> {
    let Ok(processes) = std::fs::read_dir("/proc") else {
        return HashSet::new();
    };
    let mut running = HashSet::new();
    for process in processes.flatten().map(|process| process.path()) {
        if let Ok(exe) = std::fs::read_link(process.join("exe")) {
            running.insert(exe.to_string_lossy().into_owned());
        }
        if let Ok(groups) = std::fs::read_to_string(process.join("cgroup"))
            && let Some(id) = flatpak_scope(&groups)
        {
            running.insert(format!("flatpak:{id}"));
        }
    }
    running
}

fn flatpak_scope(groups: &str) -> Option<&str> {
    let scope = groups
        .lines()
        .flat_map(|line| line.split('/'))
        .find(|part| part.starts_with("app-flatpak-"))?;
    let id = scope.strip_prefix("app-flatpak-")?.strip_suffix(".scope")?;
    let (id, number) = id.rsplit_once('-')?;
    number
        .chars()
        .all(|digit| digit.is_ascii_digit())
        .then_some(id)
}

pub fn running_apps() -> Vec<App> {
    let running = running_programs();
    let names: HashSet<String> = running
        .iter()
        .filter_map(|exe| Path::new(exe).file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .collect();
    // Fresh, not `known()`: an app installed after Musubi started runs too.
    installed_apps()
        .into_iter()
        .filter(|app| {
            running.contains(&app.path)
                || Path::new(&app.path)
                    .file_name()
                    .is_some_and(|name| names.contains(name.to_string_lossy().as_ref()))
        })
        .collect()
}

/// The window class and process of the window in front, by whichever means the session has.
fn front_window() -> Option<(String, u32)> {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        let output = Command::new("hyprctl")
            .args(["activewindow", "-j"])
            .output()
            .ok()?;
        let window: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
        return Some((
            window.get("class")?.as_str()?.to_owned(),
            u32::try_from(window.get("pid")?.as_u64()?).ok()?,
        ));
    }
    if std::env::var_os("SWAYSOCK").is_some() {
        let output = Command::new("swaymsg")
            .args(["-t", "get_tree"])
            .output()
            .ok()?;
        let tree: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
        return focused(&tree);
    }
    let wayland = std::env::var("XDG_SESSION_TYPE").is_ok_and(|kind| kind == "wayland");
    if std::env::var_os("DISPLAY").is_some() && !wayland {
        return x11_front();
    }
    None
}

/// The focused window in a sway tree: its app id, or its X11 class under XWayland.
fn focused(node: &serde_json::Value) -> Option<(String, u32)> {
    if node.get("focused").and_then(serde_json::Value::as_bool) == Some(true) {
        let class = node
            .get("app_id")
            .and_then(serde_json::Value::as_str)
            .or_else(|| node.pointer("/window_properties/class")?.as_str())?;
        let pid = u32::try_from(node.get("pid")?.as_u64()?).ok()?;
        return Some((class.to_owned(), pid));
    }
    ["nodes", "floating_nodes"]
        .iter()
        .filter_map(|key| node.get(key)?.as_array())
        .flatten()
        .find_map(focused)
}

fn x11_front() -> Option<(String, u32)> {
    let (connection, screen) = x11rb::connect(None).ok()?;
    let root = connection.setup().roots.get(screen)?.root;
    let atom = |name: &[u8]| -> Option<u32> {
        Some(connection.intern_atom(false, name).ok()?.reply().ok()?.atom)
    };
    let active = connection
        .get_property(
            false,
            root,
            atom(b"_NET_ACTIVE_WINDOW")?,
            AtomEnum::WINDOW,
            0,
            1,
        )
        .ok()?
        .reply()
        .ok()?
        .value32()?
        .next()?;
    let pid = connection
        .get_property(
            false,
            active,
            atom(b"_NET_WM_PID")?,
            AtomEnum::CARDINAL,
            0,
            1,
        )
        .ok()?
        .reply()
        .ok()?
        .value32()?
        .next()?;
    let class = connection
        .get_property(false, active, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 256)
        .ok()?
        .reply()
        .ok()?
        .value;
    // WM_CLASS holds the instance, then the class, each ended by a nul.
    let class = class.split(|byte| *byte == 0).nth(1)?;
    Some((String::from_utf8_lossy(class).into_owned(), pid))
}

pub fn front_app() -> Option<App> {
    let (class, pid) = front_window()?;
    let path = std::fs::read_link(format!("/proc/{pid}/exe"))
        .ok()?
        .to_string_lossy()
        .into_owned();
    let bundle = class.to_lowercase();
    let name = known()
        .iter()
        .find(|(app, _)| app.bundle.as_deref() == Some(bundle.as_str()))
        .map_or(class, |(app, _)| app.name.clone());
    Some(App {
        name,
        path,
        bundle: Some(bundle),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_desktop_entry_names_its_app_and_hidden_ones_are_left_out() {
        let firefox = "[Desktop Entry]\nType=Application\nName=Firefox\nName[es]=Firefox\n\
                       Exec=/usr/bin/firefox %u\nStartupWMClass=firefox\n\n[Desktop Action new]\nName=New Window\n";
        let app = entry("org.mozilla.firefox", firefox)
            .map(|(app, _)| app)
            .expect("an app");
        assert_eq!(app.name, "Firefox");
        assert_eq!(app.path, "/usr/bin/firefox");
        assert_eq!(app.bundle.as_deref(), Some("firefox"));
        let hidden = "[Desktop Entry]\nType=Application\nName=Helper\nExec=/usr/bin/helper\nNoDisplay=true\n";
        assert_eq!(entry("helper", hidden), None);
    }

    #[test]
    fn a_drawn_icon_comes_out_as_a_png_of_the_size_asked() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><circle cx="8" cy="8" r="6" fill="red"/></svg>"#;
        let png = draw(svg, 32).expect("drawn");
        assert!(png.starts_with(b"\x89PNG"));
        let (_, icon) = entry(
            "editor",
            "[Desktop Entry]\nType=Application\nName=Editor\nExec=/usr/bin/editor\nIcon=editor\n",
        )
        .expect("an app");
        assert_eq!(icon.as_deref(), Some("editor"));
    }

    #[test]
    fn launchers_are_looked_through_to_the_program_or_app_id() {
        assert_eq!(
            program(
                "env BAMF_DESKTOP_FILE_HINT=/var/lib/snapd/firefox.desktop /snap/bin/firefox %u"
            )
            .as_deref(),
            Some("/snap/bin/firefox")
        );
        assert_eq!(
            program("/usr/bin/flatpak run --branch=stable --arch=x86_64 --command=firefox org.mozilla.firefox @@u %u @@")
                .as_deref(),
            Some("flatpak:org.mozilla.firefox")
        );
        assert_eq!(
            flatpak_scope(
                "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-flatpak-org.mozilla.firefox-4242.scope\n"
            ),
            Some("org.mozilla.firefox")
        );
    }

    #[test]
    fn swaying_trees_are_searched_for_the_focused_window() {
        let tree = serde_json::json!({
            "nodes": [{"nodes": [
                {"focused": false, "app_id": "foot", "pid": 10},
                {"focused": true, "app_id": null, "window_properties": {"class": "Code"}, "pid": 20}
            ]}]
        });
        assert_eq!(focused(&tree), Some(("Code".into(), 20)));
    }
}
