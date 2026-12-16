//! Downloads each device's missing renders into the user's cache when Settings allows, refusing
//! any that differ from their pin, and makes the copies the window draws. A device is checked
//! once a launch, and again if downloads are turned on after a check found something missing.

use std::{
    collections::{BTreeSet, HashMap},
    fs,
    path::Path,
    sync::{LazyLock, Mutex, MutexGuard},
};

use futures::{StreamExt as _, channel::mpsc};
use gpui::{App, Entity};

use super::{
    COPIES, PLAIN, PLAIN_PNGS, cache, copy_path, fresh, installed, manifest, png_size, sha256,
    shrink, stale_copy,
};
use crate::model::Model;

/// Devices are checked one at a time, so a stalled download must not hold the rest for long.
const TIMEOUT_SECONDS: u32 = 30;
/// The largest render is under 1 MB; anything past this is not one.
const MOST_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Default)]
struct Queue {
    /// Devices whose renders the window has asked for, by folder.
    wanted: BTreeSet<&'static str>,
    /// Each device checked this launch: whether downloads were allowed, and whether
    /// anything was still missing after.
    checked: HashMap<&'static str, Checked>,
    /// Wakes `serve`'s loop.
    wake: Option<mpsc::UnboundedSender<()>>,
}

#[derive(Clone, Copy)]
struct Checked {
    downloads: bool,
    missing: bool,
}

impl Queue {
    /// The plain mouse first: built in, it need not wait for the others' downloads.
    fn next(&self, downloads: bool) -> Option<&'static str> {
        let plain = self.wanted.get(PLAIN);
        plain
            .into_iter()
            .chain(&self.wanted)
            .copied()
            .find(|folder| {
                self.checked
                    .get(folder)
                    .is_none_or(|checked| downloads && !checked.downloads && checked.missing)
            })
    }

    fn poke(&self) {
        if let Some(wake) = &self.wake {
            let _ = wake.unbounded_send(());
        }
    }
}

fn queue() -> MutexGuard<'static, Queue> {
    static QUEUE: LazyLock<Mutex<Queue>> = LazyLock::new(Mutex::default);
    QUEUE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The window asks for a device's renders: check them, unless done already.
pub(super) fn want(folder: &'static str) {
    let mut queue = queue();
    if queue.wanted.insert(folder) {
        queue.poke();
    }
}

/// Downloads were turned on: fetch what an earlier check left missing.
pub fn recheck() {
    queue().poke();
}

/// Checks each device the window asks for, one at a time, off the thread that draws; a
/// device whose files changed is read again and the windows redrawn.
pub fn serve(model: Entity<Model>, cx: &mut App) {
    let (wake, mut wakes) = mpsc::unbounded();
    {
        let mut queue = queue();
        queue.wake = Some(wake);
        // Whatever was asked for before this started.
        queue.poke();
    }
    cx.spawn(async move |cx| {
        while wakes.next().await.is_some() {
            loop {
                let downloads = cx.update(|cx| model.read(cx).prefs.download_pictures);
                let Some(folder) = queue().next(downloads) else {
                    break;
                };
                let (found, stale) = cx
                    .background_executor()
                    .spawn(async move {
                        let found = check(folder, downloads);
                        let stale = if found.changed {
                            super::reload(folder)
                        } else {
                            Vec::new()
                        };
                        (found, stale)
                    })
                    .await;
                queue().checked.insert(
                    folder,
                    Checked {
                        downloads,
                        missing: found.missing,
                    },
                );
                if !found.changed {
                    continue;
                }
                cx.update(|cx| {
                    for path in stale {
                        gpui::ImageSource::from(path).remove_asset(cx);
                    }
                    model.update(cx, |_, cx| cx.notify());
                });
            }
        }
    })
    .detach();
}

#[derive(Default)]
struct Found {
    /// A file was downloaded, removed or copied.
    changed: bool,
    /// A file is not on this computer and could not be fetched.
    missing: bool,
}

/// Downloads `folder`'s missing files when `downloads` allows, and makes its renders' copies.
/// Blocks on curl: run it off the thread that draws.
fn check(folder: &'static str, downloads: bool) -> Found {
    let mut found = Found::default();
    let Some(cache) = cache() else {
        tracing::warn!(folder, "no cache folder for the mouse pictures");
        found.missing = true;
        return found;
    };
    if folder == PLAIN {
        return built_in(cache);
    }
    for entry in manifest::of(folder) {
        let installed = installed()
            .iter()
            .map(|root| root.join(folder).join(entry.file))
            .find(|path| path.is_file());
        let path = match installed {
            Some(path) => path,
            None => {
                let cached = cache.join(folder).join(entry.file);
                match fs::read(&cached) {
                    Ok(bytes) if sha256::hex(&bytes) == entry.sha256 => {}
                    Ok(_) => {
                        tracing::warn!(path = %cached.display(), "a cached picture no longer matches its pin; removed");
                        let _ = fs::remove_file(&cached);
                        found.changed = true;
                        found.missing |= !(downloads && fetched(&entry, &cached));
                    }
                    Err(_) if downloads => {
                        if fetched(&entry, &cached) {
                            found.changed = true;
                        } else {
                            found.missing = true;
                        }
                    }
                    Err(_) => found.missing = true,
                }
                cached
            }
        };
        if entry.file.ends_with(".png") && path.is_file() {
            found.changed |= copied(cache, folder, entry.file, &path);
        }
    }
    found
}

/// Puts the plain mouse's renders in the cache, unless this build's are there, with their
/// copies.
fn built_in(cache: &Path) -> Found {
    let mut found = Found::default();
    for (file, png) in PLAIN_PNGS {
        let path = cache.join(PLAIN).join(file);
        if !fs::read(&path).is_ok_and(|bytes| bytes == png) {
            if let Err(error) = write(&path, png) {
                tracing::warn!(path = %path.display(), "could not keep the plain mouse's picture: {error:#}");
                found.missing = true;
                continue;
            }
            found.changed = true;
        }
        found.changed |= copied(cache, PLAIN, file, &path);
    }
    found
}

/// Downloads `entry` to `to`, kept only if it matches its pin.
fn fetched(entry: &manifest::Entry, to: &Path) -> bool {
    match download(entry, to) {
        Ok(()) => {
            tracing::info!(url = entry.url, "downloaded a mouse picture");
            true
        }
        Err(error) => {
            tracing::warn!(
                url = entry.url,
                "could not download a mouse picture: {error:#}"
            );
            false
        }
    }
}

fn download(entry: &manifest::Entry, to: &Path) -> anyhow::Result<()> {
    let bytes = crate::curl::get(entry.url, TIMEOUT_SECONDS, MOST_BYTES)?;
    let digest = sha256::hex(&bytes);
    anyhow::ensure!(
        digest == entry.sha256,
        "its sha256 is {digest}, not the {} it is pinned to; refused",
        entry.sha256
    );
    write(to, &bytes)
}

/// Writes through a temporary file, so a picture is never read half written.
fn write(to: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir)?;
    }
    let part = to.with_extension("part");
    fs::write(&part, bytes)?;
    fs::rename(&part, to)?;
    Ok(())
}

/// Removes `file`'s copies at sizes this build does not make, which nothing would read again.
fn prune(dir: &Path, file: &str) {
    let Ok(names) = fs::read_dir(dir) else {
        return;
    };
    for name in names.flatten().map(|found| found.file_name()) {
        if name.to_str().is_some_and(|name| stale_copy(file, name)) {
            let _ = fs::remove_file(dir.join(&name));
        }
    }
}

/// Makes the copies of the render at `path` that are missing or older than it; whether any
/// was made.
fn copied(cache: &Path, folder: &str, file: &str, path: &Path) -> bool {
    prune(&cache.join(folder), file);
    let Ok(bytes) = fs::read(path) else {
        return false;
    };
    let Some((width, height)) = png_size(&bytes) else {
        return false;
    };
    let due: Vec<(u32, std::path::PathBuf)> = COPIES
        .into_iter()
        .filter(|pixels| *pixels < width.max(height))
        .map(|pixels| (pixels, copy_path(cache, folder, file, pixels)))
        .filter(|(_, copy)| !fresh(copy, path))
        .collect();
    if due.is_empty() {
        return false;
    }
    let Some(decoded) = shrink::decode(&bytes) else {
        tracing::warn!(path = %path.display(), "could not decode a mouse picture to copy it");
        return false;
    };
    let mut made = false;
    for (pixels, copy) in due {
        let written = decoded
            .shrunk(pixels)
            .ok_or_else(|| anyhow::anyhow!("could not encode it"))
            .and_then(|png| write(&copy, &png));
        match written {
            Ok(()) => made = true,
            Err(error) => {
                tracing::warn!(path = %copy.display(), "could not keep a smaller copy of a mouse picture: {error:#}");
            }
        }
    }
    made
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Through the real curl, from a file, as from a maker's site.
    #[test]
    fn a_download_is_kept_only_when_it_matches_its_pin() {
        if std::process::Command::new("curl")
            .arg("--version")
            .output()
            .is_err()
        {
            eprintln!("skipped: no curl on this machine");
            return;
        }
        let dir = std::env::temp_dir().join(format!("musubi-download-{}", std::process::id()));
        let served = dir.join("served.png");
        write(&served, b"a picture").unwrap();
        let path = served.display().to_string().replace('\\', "/");
        let slash = if path.starts_with('/') { "" } else { "/" };
        let url = format!("file://{slash}{path}").leak();
        let entry = |sha256| manifest::Entry {
            folder: "scratch",
            file: "top.png",
            url,
            sha256,
        };
        let kept = dir.join("cache/scratch/top.png");
        assert!(download(&entry("0".repeat(64).leak()), &kept).is_err());
        assert!(!kept.exists(), "refused, nothing kept");
        download(&entry(sha256::hex(b"a picture").leak()), &kept).unwrap();
        assert_eq!(fs::read(&kept).unwrap(), b"a picture");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_plain_mouse_is_put_in_the_cache_and_again_only_when_it_differs() {
        let cache = std::env::temp_dir().join(format!("musubi-plain-{}", std::process::id()));
        assert!(built_in(&cache).changed);
        for (file, png) in PLAIN_PNGS {
            assert_eq!(fs::read(cache.join(PLAIN).join(file)).unwrap(), png);
            for pixels in COPIES {
                assert!(
                    copy_path(&cache, PLAIN, file, pixels).is_file(),
                    "{file} {pixels}"
                );
            }
        }
        assert!(!built_in(&cache).changed, "there already");
        let (file, png) = PLAIN_PNGS[0];
        let path = cache.join(PLAIN).join(file);
        fs::write(&path, b"an earlier version's").unwrap();
        assert!(built_in(&cache).changed);
        assert_eq!(fs::read(&path).unwrap(), png);
        let _ = fs::remove_dir_all(&cache);
    }

    #[test]
    fn a_device_is_checked_once_and_again_only_to_download_what_was_missing() {
        let mut queue = Queue::default();
        queue.wanted.insert("mx_master_3s");
        assert_eq!(queue.next(false), Some("mx_master_3s"));
        let checked = |downloads, missing| Checked { downloads, missing };
        queue.checked.insert("mx_master_3s", checked(false, true));
        assert_eq!(queue.next(false), None, "once a launch");
        assert_eq!(
            queue.next(true),
            Some("mx_master_3s"),
            "turned on, it downloads"
        );
        queue.checked.insert("mx_master_3s", checked(true, true));
        assert_eq!(
            queue.next(true),
            None,
            "a failed download waits for the next launch"
        );
        queue.checked.insert("mx_master_3s", checked(false, false));
        assert_eq!(queue.next(true), None, "nothing was missing");
        queue.wanted.extend(["g203", PLAIN]);
        assert_eq!(queue.next(true), Some(PLAIN), "ahead of any download");
    }

    #[test]
    fn copies_of_a_render_are_made_once() {
        let cache = std::env::temp_dir().join(format!("musubi-renders-{}", std::process::id()));
        let (width, height) = (1000, 500);
        let rgba = vec![200; (width * height * 4) as usize];
        let mut png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png, width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&rgba)
                .unwrap();
        }
        let path = cache.join("scratch/top.png");
        write(&path, &png).unwrap();
        let stale = cache.join(format!("scratch/top.{}.png", COPIES[0] + 1));
        write(&stale, &png).unwrap();
        assert!(copied(&cache, "scratch", "top.png", &path), "copies made");
        assert!(!stale.exists(), "a copy at a size no longer made is gone");
        assert!(path.exists(), "the render stays");
        for pixels in COPIES {
            let copy = copy_path(&cache, "scratch", "top.png", pixels);
            let size = png_size(&fs::read(&copy).unwrap());
            assert_eq!(size, Some((pixels, pixels / 2)), "{pixels}");
        }
        assert!(
            !copied(&cache, "scratch", "top.png", &path),
            "and not again"
        );
        let _ = fs::remove_dir_all(&cache);
    }
}
