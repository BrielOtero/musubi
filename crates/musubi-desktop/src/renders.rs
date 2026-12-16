//! The renders the window shows, with the button markers Logitech's depots ship
//! (`core_metadata.json`, or G HUB's `metadata.json`). The vendors' come from Musubi's install
//! folder, else from the user's cache, where `fetch` downloads what `assets/renders.txt` pins
//! and keeps smaller copies; the plain mouse's are built in.

mod fetch;
mod manifest;
mod sha256;
mod shrink;

use std::{
    collections::{HashMap, hash_map::Entry},
    io::Read as _,
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use serde::Deserialize;

pub use fetch::{recheck, serve};
pub use shrink::smaller;

use crate::layout::{Picture, View};

/// The plain mouse's folder, which `fetch` puts in the cache from the bytes built in: it is
/// drawn from a file, as every render is.
const PLAIN: &str = "plain_mouse";
const PLAIN_PNGS: [(&str, &[u8]); 2] = [
    ("plain.png", include_bytes!("../assets/mice/plain.png")),
    ("sided.png", include_bytes!("../assets/mice/sided.png")),
];

/// Pixels drawn per point, as on Retina screens; a 1x screen gets twice the pixels it needs.
const SCALE: f32 = 2.0;
/// The longer sides, in pixels, of the copies kept of each render, smallest first: one for
/// each size the window draws renders at (`view::RENDER_POINTS`).
const COPIES: [u32; 3] = {
    let [thumbnail, home, buttons] = crate::view::RENDER_POINTS;
    [pixels(thumbnail), pixels(home), pixels(buttons)]
};

const fn pixels(points: f32) -> u32 {
    (points * SCALE) as u32
}

/// A render and what is known of where its buttons are.
#[derive(Debug, PartialEq)]
pub struct Render {
    /// Width over height.
    pub aspect: f32,
    pub markers: Vec<Marker>,
    /// Smaller copies by their longer side in pixels, smallest first.
    copies: Vec<(u32, PathBuf)>,
    /// The render as fetched, or its largest copy when that is as large as the window draws.
    full: PathBuf,
}

impl Render {
    /// The smallest copy that covers `points` on the longer side, else the largest there is.
    pub fn sized(&self, points: f32) -> &Path {
        let needed = points * SCALE;
        self.copies
            .iter()
            .find(|(pixels, _)| *pixels as f32 >= needed)
            .map_or(&self.full, |(_, path)| path)
    }

    fn paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.copies.iter().map(|(_, path)| path).chain([&self.full])
    }
}

/// A button on a render, in percent of its width and height, by Logi's slot name or G HUB's
/// slot id (`g203_g4_m1`).
#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    pub slot: String,
    pub x: f32,
    pub y: f32,
}

type Loaded = HashMap<(Picture, View), Option<Arc<Render>>>;

static LOADED: LazyLock<Mutex<Loaded>> = LazyLock::new(Mutex::default);

fn loaded() -> std::sync::MutexGuard<'static, Loaded> {
    LOADED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A device's render from one side, read once and again after `fetch` changes its files;
/// `None` until it is on this computer. The first read of a device asks `fetch` to check it.
pub fn load(picture: Picture, view: View) -> Option<Arc<Render>> {
    // Read under the same lock as the insert: the tray's thread on Linux could otherwise put
    // back a render read before a `reload`, and keep it all session.
    let render = match loaded().entry((picture, view)) {
        Entry::Occupied(known) => return known.get().clone(),
        Entry::Vacant(slot) => slot.insert(read(picture, view).map(Arc::new)).clone(),
    };
    if let Some((folder, _, _)) = files(picture, view) {
        fetch::want(folder);
    }
    render
}

/// Counts `reload`s, for what keeps its own copy of a render to know it may have changed.
/// Raised once the new renders are in, so a copy made from the old ones is never taken as new.
static GENERATION: AtomicU64 = AtomicU64::new(0);

pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

/// Reads a device's renders again after `fetch` changed its files; the paths no longer
/// drawn, for their decoded pixels to be dropped. Reads files: not on the thread that draws.
fn reload(folder: &str) -> Vec<PathBuf> {
    let mut loaded = loaded();
    let mut stale = Vec::new();
    for (&(picture, view), render) in loaded.iter_mut() {
        if files(picture, view).is_none_or(|(of, _, _)| of != folder) {
            continue;
        }
        let fresh = read(picture, view).map(Arc::new);
        if let Some(old) = render.as_ref() {
            stale.extend(
                old.paths()
                    .filter(|path| {
                        fresh
                            .as_ref()
                            .is_none_or(|new| !new.paths().any(|kept| kept == *path))
                    })
                    .cloned(),
            );
        }
        *render = fresh;
    }
    GENERATION.fetch_add(1, Ordering::Relaxed);
    stale
}

/// Every render read so far, each copy of it, for the window to drop their decoded pixels
/// once it closes.
pub fn read_so_far() -> Vec<PathBuf> {
    loaded()
        .values()
        .flatten()
        .flat_map(|render| render.paths().cloned().collect::<Vec<_>>())
        .collect()
}

/// A picture's folder, its render from `view` and the file with its markers: as
/// `assets/renders.txt` names them, or in `PLAIN` for the mouse built in.
fn files(
    picture: Picture,
    view: View,
) -> Option<(&'static str, &'static str, Option<&'static str>)> {
    match picture {
        Picture::ProArt => {
            let side = match view {
                View::Top => "top.png",
                View::Angled => "angled.png",
                View::Side => "side.png",
            };
            Some(("asus_proart_md301", side, None))
        }
        Picture::Logitech(depot) => Some((depot, "side_core.png", Some("core_metadata.json"))),
        Picture::LogitechGaming(depot) => Some((depot, "front_black.png", Some("metadata.json"))),
        Picture::Generic => Some((PLAIN, "plain.png", None)),
        Picture::GenericSided => Some((PLAIN, "sided.png", None)),
    }
}

/// Where renders installed with Musubi are: in the app bundle, under the prefix on Linux
/// (`/usr/share/musubi/devices` for `/usr/bin/musubi`), in `devices` beside the executable on
/// Windows, and in the folder `scripts/sync-assets.sh` fills in a checkout.
fn installed() -> &'static [PathBuf] {
    static INSTALLED: LazyLock<Vec<PathBuf>> = LazyLock::new(|| {
        let Some(folder) = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf))
        else {
            return Vec::new();
        };
        let prefix = folder.parent().unwrap_or(&folder);
        [
            prefix.join("Resources/devices"),
            prefix.join("share/musubi/devices"),
            folder.join("devices"),
            Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/vendor/devices"),
        ]
        .into_iter()
        .filter(|root| root.is_dir())
        .collect()
    });
    &INSTALLED
}

/// The user's cache, where Musubi keeps the renders it downloads and every smaller copy.
fn cache() -> Option<&'static Path> {
    static CACHE: LazyLock<Option<PathBuf>> = LazyLock::new(|| {
        cache_for(std::env::consts::OS, |name| {
            std::env::var_os(name).map(PathBuf::from)
        })
    });
    CACHE.as_deref()
}

/// `~/Library/Caches/Musubi/devices` on macOS, `%LOCALAPPDATA%\Musubi\devices` on Windows,
/// and `$XDG_CACHE_HOME/musubi/devices`, else `~/.cache/musubi/devices`, elsewhere.
fn cache_for(os: &str, var: impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    let base = match os {
        "macos" => var("HOME")?.join("Library/Caches/Musubi"),
        "windows" => var("LOCALAPPDATA")?.join("Musubi"),
        // The XDG spec has a relative path ignored.
        _ => var("XDG_CACHE_HOME")
            .filter(|dir| dir.is_absolute())
            .or_else(|| Some(var("HOME")?.join(".cache")))?
            .join("musubi"),
    };
    Some(base.join("devices"))
}

/// Where the copy of `folder`'s `file` with its longer side `pixels` is kept.
fn copy_path(cache: &Path, folder: &str, file: &str, pixels: u32) -> PathBuf {
    let stem = file.strip_suffix(".png").unwrap_or(file);
    cache.join(folder).join(format!("{stem}.{pixels}.png"))
}

/// Whether `name` is a copy of `file` at a size this build does not make.
fn stale_copy(file: &str, name: &str) -> bool {
    let stem = file.strip_suffix(".png").unwrap_or(file);
    name.strip_prefix(stem)
        .and_then(|rest| rest.strip_prefix('.'))
        .and_then(|rest| rest.strip_suffix(".png"))
        .and_then(|pixels| pixels.parse::<u32>().ok())
        .is_some_and(|pixels| !COPIES.contains(&pixels))
}

/// A copy made since its render last changed; an older one may be of an earlier render.
fn fresh(copy: &Path, render: &Path) -> bool {
    let modified = |path: &Path| {
        std::fs::metadata(path)
            .and_then(|meta| meta.modified())
            .ok()
    };
    match (modified(copy), modified(render)) {
        (Some(copy), Some(render)) => copy >= render,
        _ => false,
    }
}

fn read(picture: Picture, view: View) -> Option<Render> {
    let (folder, file, metadata) = files(picture, view)?;
    let dir = installed()
        .iter()
        .map(PathBuf::as_path)
        .chain(cache())
        .map(|root| root.join(folder))
        .find(|dir| dir.join(file).is_file())?;
    let path = dir.join(file);
    let (width, height) = png_size(&header(&path)?)?;
    let markers = metadata
        .and_then(|name| std::fs::read_to_string(dir.join(name)).ok())
        .map(|text| markers(&text))
        .unwrap_or_default();
    let mut copies: Vec<(u32, PathBuf)> = cache()
        .map(|cache| {
            COPIES
                .into_iter()
                .filter(|pixels| *pixels < width.max(height))
                .map(|pixels| (pixels, copy_path(cache, folder, file, pixels)))
                .filter(|(_, copy)| fresh(copy, &path))
                .collect()
        })
        .unwrap_or_default();
    let largest = COPIES[COPIES.len() - 1];
    let full = match copies.last() {
        Some((pixels, _)) if *pixels == largest => copies.pop().map(|(_, copy)| copy),
        _ => None,
    };
    Some(Render {
        aspect: width as f32 / height as f32,
        markers,
        copies,
        full: full.unwrap_or(path),
    })
}

/// The start of a PNG, as far as its size.
fn header(path: &Path) -> Option<[u8; 24]> {
    let mut start = [0; 24];
    std::fs::File::open(path)
        .ok()?
        .read_exact(&mut start)
        .ok()?;
    Some(start)
}

/// Width and height from a PNG's header, which always opens with its IHDR chunk.
fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    if !bytes.starts_with(SIGNATURE) || bytes.get(12..16)? != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
    let height = u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?);
    (width > 0 && height > 0).then_some((width, height))
}

#[derive(Deserialize)]
struct Metadata {
    images: Vec<Image>,
}

#[derive(Deserialize)]
struct Image {
    key: String,
    origin: Option<Size>,
    #[serde(default)]
    assignments: Vec<Assignment>,
}

#[derive(Deserialize)]
struct Size {
    width: f32,
    height: f32,
}

#[derive(Deserialize)]
struct Assignment {
    #[serde(rename = "slotName", default)]
    slot_name: String,
    #[serde(rename = "slotId", default)]
    slot_id: String,
    marker: Option<Point>,
}

#[derive(Deserialize)]
struct Point {
    x: f32,
    y: f32,
}

/// The markers in percent of the render; none from a file that does not parse. An Options+
/// depot marks its buttons image in percent by slot name, and a G HUB depot its device image
/// in pixels of the image's origin by slot id.
fn markers(text: &str) -> Vec<Marker> {
    let Ok(metadata) = serde_json::from_str::<Metadata>(text) else {
        return Vec::new();
    };
    let mut images = metadata.images;
    if let Some(index) = images
        .iter()
        .position(|image| image.key == "device_buttons_image")
    {
        return images
            .swap_remove(index)
            .assignments
            .into_iter()
            .filter_map(|assignment| {
                let point = assignment.marker?;
                Some(Marker {
                    slot: assignment.slot_name,
                    x: point.x,
                    y: point.y,
                })
            })
            .collect();
    }
    images
        .into_iter()
        .find(|image| image.key == "device_image" && !image.assignments.is_empty())
        .and_then(|image| {
            let origin = image.origin?;
            Some(
                image
                    .assignments
                    .into_iter()
                    .filter_map(|assignment| {
                        let point = assignment.marker?;
                        Some(Marker {
                            slot: assignment.slot_id,
                            x: point.x / origin.width * 100.0,
                            y: point.y / origin.height * 100.0,
                        })
                    })
                    .collect(),
            )
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The MX Master 3S depot's buttons image, as `core_metadata.json` carries it, trimmed
    /// to two of its six markers.
    const MX_MASTER_3S: &str = r#"{"images": [
        {"key": "device_image", "origin": {"width": 636, "height": 1024}},
        {"key": "device_buttons_image", "origin": {"width": 636, "height": 1024},
         "assignments": [
           {"slotId": "mx-master-3s-2b034_c82", "slotName": "SLOT_NAME_MIDDLE_BUTTON",
            "label": 0, "marker": {"x": 71, "y": 15}},
           {"slotId": "mx-master-3s-2b034_c195", "slotName": "SLOT_NAME_GESTURE_BUTTON",
            "label": -1, "marker": {"x": 8, "y": 58}}]}]}"#;

    #[test]
    fn the_buttons_images_markers_are_read_and_other_images_ignored() {
        assert_eq!(
            markers(MX_MASTER_3S),
            [
                Marker {
                    slot: "SLOT_NAME_MIDDLE_BUTTON".into(),
                    x: 71.0,
                    y: 15.0
                },
                Marker {
                    slot: "SLOT_NAME_GESTURE_BUTTON".into(),
                    x: 8.0,
                    y: 58.0
                },
            ]
        );
        assert!(markers("not json").is_empty());
        assert!(markers(r#"{"images": [{"key": "device_image"}]}"#).is_empty());
    }

    #[test]
    fn a_g_hub_depots_pixel_markers_are_read_in_percent() {
        // The G203 depot's device image, trimmed to its wheel's marker.
        let g203 = r#"{"images": [{"key": "device_image",
            "origin": {"width": 1440, "height": 2791},
            "assignments": [{"slotId": "g203_g3_m1", "marker": {"x": 720, "y": 2791},
                             "label": {"x": 720, "y": -200}}]}]}"#;
        assert_eq!(
            markers(g203),
            [Marker {
                slot: "g203_g3_m1".into(),
                x: 50.0,
                y: 100.0
            }]
        );
    }

    #[test]
    fn a_pngs_size_comes_from_its_header() {
        let mut header = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        header.extend_from_slice(&636u32.to_be_bytes());
        header.extend_from_slice(&1024u32.to_be_bytes());
        assert_eq!(png_size(&header), Some((636, 1024)));
        assert_eq!(png_size(b"GIF89a"), None);
    }

    #[test]
    fn each_system_keeps_renders_in_its_own_cache() {
        let home = |name: &str| match name {
            "HOME" => Some(PathBuf::from("/home/someone")),
            "LOCALAPPDATA" => Some(PathBuf::from(r"C:\Users\someone\AppData\Local")),
            _ => None,
        };
        assert_eq!(
            cache_for("macos", home),
            Some(PathBuf::from("/home/someone/Library/Caches/Musubi/devices"))
        );
        assert_eq!(
            cache_for("windows", home),
            Some(
                Path::new(r"C:\Users\someone\AppData\Local")
                    .join("Musubi")
                    .join("devices")
            )
        );
        assert_eq!(
            cache_for("linux", home),
            Some(PathBuf::from("/home/someone/.cache/musubi/devices"))
        );
        // Absolute on the system running the test: `/var/cache` has no drive on Windows.
        let absolute = std::env::temp_dir().join("cache");
        let xdg = |relative: bool| {
            let absolute = absolute.clone();
            move |name: &str| match name {
                "XDG_CACHE_HOME" if relative => Some(PathBuf::from("cache")),
                "XDG_CACHE_HOME" => Some(absolute.clone()),
                other => home(other),
            }
        };
        assert_eq!(
            cache_for("linux", xdg(false)),
            Some(absolute.join("musubi").join("devices"))
        );
        assert_eq!(
            cache_for("linux", xdg(true)),
            Some(PathBuf::from("/home/someone/.cache/musubi/devices")),
            "a relative XDG_CACHE_HOME is ignored"
        );
        assert_eq!(cache_for("macos", |_| None), None, "no home folder");
    }

    #[test]
    fn the_window_draws_the_smallest_copy_that_covers_its_size() {
        let render = Render {
            aspect: 1.0,
            markers: Vec::new(),
            copies: vec![(72, "top.72.png".into()), (360, "top.360.png".into())],
            full: "top.920.png".into(),
        };
        assert_eq!(render.sized(26.0), Path::new("top.72.png"));
        assert_eq!(render.sized(36.0), Path::new("top.72.png"));
        assert_eq!(render.sized(44.0 * 0.86), Path::new("top.360.png"));
        assert_eq!(render.sized(180.0), Path::new("top.360.png"));
        assert_eq!(render.sized(460.0), Path::new("top.920.png"));
        let fresh = Render {
            copies: Vec::new(),
            full: "top.png".into(),
            ..render
        };
        assert_eq!(
            fresh.sized(36.0),
            Path::new("top.png"),
            "the render itself until its copies are made"
        );
    }

    #[test]
    fn copies_run_smallest_first_from_the_sizes_the_window_draws() {
        assert!(
            COPIES.windows(2).all(|pair| pair[0] < pair[1]),
            "{COPIES:?}"
        );
    }

    #[test]
    fn copies_sit_in_the_cache_by_their_render_and_size() {
        let cache = Path::new("/cache/devices");
        assert_eq!(
            copy_path(cache, "mx_master_3s", "side_core.png", 72),
            Path::new("/cache/devices/mx_master_3s/side_core.72.png")
        );
    }

    #[test]
    fn a_copy_is_stale_only_at_a_size_no_longer_made() {
        let [smallest, ..] = COPIES;
        assert!(stale_copy("top.png", &format!("top.{}.png", smallest + 1)));
        assert!(!stale_copy("top.png", &format!("top.{smallest}.png")));
        assert!(!stale_copy("top.png", "top.png"), "the render itself");
        assert!(!stale_copy("top.png", "top.part"));
        assert!(!stale_copy("top.png", "angled.72.png"), "another render's");
        assert!(!stale_copy("side_core.png", "core_metadata.json"));
    }

    #[test]
    fn every_render_the_window_asks_for_is_in_the_manifest() {
        let pictures = [
            "ASUS:ProArt Mouse MD301",
            "Logitech:MX Master 4",
            "Logitech:MX Master 3S",
            "Logitech:MX Master 3",
            "Logitech:MX Master 2S",
            "Logitech:Wireless Mouse MX Master",
            "Logitech:MX Anywhere 3S",
            "Logitech:G203 Prodigy Gaming Mouse",
            "Logitech:G203 LIGHTSYNC Gaming Mouse",
        ]
        .map(Picture::of);
        for picture in pictures {
            for view in picture.views() {
                let (folder, file, metadata) = files(picture, *view).expect("a render");
                for name in std::iter::once(file).chain(metadata) {
                    assert!(
                        manifest::of(folder).any(|entry| entry.file == name),
                        "{folder}/{name}"
                    );
                }
            }
        }
        assert!(
            manifest::of(PLAIN).next().is_none(),
            "built in, never downloaded"
        );
    }
}
