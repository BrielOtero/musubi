//! Putting an update in place of the Musubi running: downloaded, checked against its feed and
//! unpacked beside it in the background, then swapped in and opened when asked. macOS and
//! Windows only: on Linux the program belongs to the package manager.

use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use anyhow::{Context as _, bail, ensure};
use gpui::App;
use sha2::{Digest as _, Sha256};

use crate::update::Asset;

/// Beside what it replaces, so the swap is two renames on one disk.
const FOLDER: &str = ".musubi-update";
/// In bytes: several times a build's size; anything past this is not one.
const MOST_BYTES: u64 = 256 * 1024 * 1024;
/// What Windows passes to the Musubi it opens after an update, for it to wait out the old one.
#[cfg(windows)]
pub const AFTER_UPDATE: &str = "--after-update";

/// An update unpacked and checked, ready to take its place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Staged {
    new: PathBuf,
    place: PathBuf,
}

impl Staged {
    /// Moves the running Musubi aside and the new one in, or leaves everything as it was. A
    /// running program can be renamed on both systems, though not overwritten on Windows.
    pub fn put_in_place(&self) -> anyhow::Result<()> {
        ensure!(self.new.exists(), "the update is gone from {FOLDER}");
        let old = self.new.with_file_name("old");
        fs::rename(&self.place, &old).context("could not move the running Musubi aside")?;
        if let Err(error) = fs::rename(&self.new, &self.place) {
            fs::rename(&old, &self.place).context("could not put the running Musubi back")?;
            return Err(error).context("could not move the update in");
        }
        Ok(())
    }
}

/// Whether this copy of Musubi can be replaced by an update.
pub fn possible() -> bool {
    place().is_some()
}

/// What an update replaces: `Musubi.app`, or `musubi.exe`.
fn place() -> Option<PathBuf> {
    replaceable(&std::env::current_exe().ok()?, std::env::consts::OS)
}

fn replaceable(exe: &Path, os: &str) -> Option<PathBuf> {
    match os {
        "macos" => crate::login::app_bundle(exe)
            .filter(|app| !crate::login::temporary(app))
            .map(Path::to_owned),
        // Cargo keeps `deps` beside what it builds: a build run from there is not installed.
        "windows" => (!exe.parent()?.join("deps").is_dir()).then(|| exe.to_owned()),
        _ => None,
    }
}

fn folder(place: &Path) -> anyhow::Result<PathBuf> {
    Ok(place
        .parent()
        .context("no folder around Musubi")?
        .join(FOLDER))
}

fn clear(folder: &Path) -> io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Deletes what an update left: the Musubi it replaced, or a download never installed.
pub fn clean() {
    if let Some(folder) = place().and_then(|place| folder(&place).ok())
        && let Err(error) = clear(&folder)
    {
        tracing::warn!(%error, "could not delete what an update left");
    }
}

/// Downloads, checks and unpacks an update. Blocks for as long as the download takes.
pub fn prepare(asset: &Asset) -> anyhow::Result<Staged> {
    // Two at once, as after changing channel twice, would unpack over each other.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let place = place().context("this copy of Musubi cannot be replaced")?;
    let folder = folder(&place)?;
    clear(&folder)?;
    fs::create_dir(&folder).context("cannot write beside Musubi")?;
    let staged = fetch(asset, &folder).map(|new| Staged { new, place });
    if staged.is_err() {
        let _ = clear(&folder);
    }
    staged
}

fn fetch(asset: &Asset, folder: &Path) -> anyhow::Result<PathBuf> {
    ensure!(asset.url.starts_with("https://"), "not a web address");
    let download = folder.join("download");
    crate::curl::download(&asset.url, MOST_BYTES, &download)?;
    check(&download, &asset.sha256)?;
    let new = unpack(&download, folder)?;
    fs::remove_file(&download)?;
    Ok(new)
}

/// Refuses a download that is not the file its feed names.
fn check(download: &Path, sha256: &str) -> anyhow::Result<()> {
    let mut hash = Sha256::new();
    io::copy(&mut File::open(download)?, &mut hash)?;
    let found = format!("{:x}", hash.finalize());
    ensure!(
        found.eq_ignore_ascii_case(sha256),
        "the download's SHA-256 is {found}, not {sha256}"
    );
    Ok(())
}

#[cfg(target_os = "macos")]
fn unpack(image: &Path, folder: &Path) -> anyhow::Result<PathBuf> {
    // Not inside `folder`: an image left attached there could not be cleared away.
    let mount = std::env::temp_dir().join(format!("musubi-update-{}", std::process::id()));
    fs::create_dir_all(&mount)?;
    run(std::process::Command::new("/usr/bin/hdiutil")
        .args(["attach", "-quiet", "-nobrowse", "-readonly", "-noautoopen"])
        .arg("-mountpoint")
        .arg(&mount)
        .arg(image))?;
    let app = folder.join("Musubi.app");
    let copied = run(std::process::Command::new("/usr/bin/ditto")
        .arg(mount.join("Musubi.app"))
        .arg(&app));
    if let Err(error) = run(std::process::Command::new("/usr/bin/hdiutil")
        .args(["detach", "-quiet", "-force"])
        .arg(&mount))
    {
        tracing::warn!("could not close the update's disk image: {error:#}");
    }
    let _ = fs::remove_dir(&mount);
    copied?;
    run(std::process::Command::new("/usr/bin/codesign")
        .args(["--verify", "--strict"])
        .arg(&app))?;
    Ok(app)
}

#[cfg(windows)]
fn unpack(archive: &Path, folder: &Path) -> anyhow::Result<PathBuf> {
    let unpacked = folder.join("unpacked");
    fs::create_dir(&unpacked)?;
    // The system's own, which reads zips: a `tar` found by name could be one that does not.
    let root = std::env::var_os("SystemRoot").context("no SystemRoot")?;
    run(
        crate::curl::without_console(&mut std::process::Command::new(
            Path::new(&root).join(r"System32\tar.exe"),
        ))
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(&unpacked),
    )?;
    let program = fs::read_dir(&unpacked)?
        .filter_map(Result::ok)
        .map(|entry| entry.path().join("musubi.exe"))
        .find(|path| path.is_file())
        .context("no musubi.exe in the update")?;
    // Beside `old`, where `put_in_place` puts the one running.
    let new = folder.join("musubi.exe");
    fs::rename(program, &new)?;
    Ok(new)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn unpack(_: &Path, _: &Path) -> anyhow::Result<PathBuf> {
    bail!("the package manager installs Musubi here")
}

#[cfg(any(target_os = "macos", windows))]
fn run(command: &mut std::process::Command) -> anyhow::Result<()> {
    let program = command.get_program().to_string_lossy().into_owned();
    let output = command
        .output()
        .with_context(|| format!("could not run {program}"))?;
    if !output.status.success() {
        bail!(
            "{program}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}

/// Quits, and opens the Musubi now in this one's place.
pub fn restart(cx: &mut App) -> anyhow::Result<()> {
    #[cfg(target_os = "macos")]
    crate::permission::open_after_quitting(crate::update::stop_pretending)?;
    #[cfg(windows)]
    {
        let mut opened = std::process::Command::new(place().context("no program to open")?);
        opened.arg(AFTER_UPDATE);
        crate::update::stop_pretending(&mut opened);
        opened.spawn()?;
    }
    cx.quit();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("musubi-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn only_an_installed_copy_is_replaced() {
        let mac = |exe| replaceable(Path::new(exe), "macos");
        assert_eq!(
            mac("/Applications/Musubi.app/Contents/MacOS/musubi"),
            Some("/Applications/Musubi.app".into())
        );
        assert_eq!(
            mac("/Volumes/Musubi/Musubi.app/Contents/MacOS/musubi"),
            None
        );
        assert_eq!(mac("/src/musubi/target/release/musubi"), None);
        assert_eq!(replaceable(Path::new("/usr/bin/musubi"), "linux"), None);

        let folder = scratch("replaceable");
        let exe = folder.join("musubi.exe");
        assert_eq!(replaceable(&exe, "windows"), Some(exe.clone()));
        fs::create_dir(folder.join("deps")).unwrap();
        assert_eq!(replaceable(&exe, "windows"), None, "Cargo's own folder");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_update_takes_the_place_of_the_old_one_or_changes_nothing() {
        let around = scratch("swap");
        let place = around.join("musubi");
        let staging = folder(&place).unwrap();
        fs::create_dir(&staging).unwrap();
        fs::write(&place, "old").unwrap();
        let staged = Staged {
            new: staging.join("musubi"),
            place: place.clone(),
        };

        assert!(staged.put_in_place().is_err(), "nothing unpacked");
        assert_eq!(fs::read_to_string(&place).unwrap(), "old");

        fs::write(&staged.new, "new").unwrap();
        staged.put_in_place().unwrap();
        assert_eq!(fs::read_to_string(&place).unwrap(), "new");

        clear(&staging).unwrap();
        assert!(!staging.exists());
        clear(&staging).unwrap();
        fs::remove_dir_all(around).unwrap();
    }

    #[test]
    fn a_download_that_is_not_the_one_named_is_refused() {
        let folder = scratch("sha256");
        let file = folder.join("download");
        fs::write(&file, "abc").unwrap();
        // FIPS 180-4's example, SHA-256 of "abc".
        let right = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        check(&file, right).unwrap();
        check(&file, &right.to_uppercase()).unwrap();
        assert!(check(&file, "").is_err(), "a feed that names none");
        fs::write(&file, "abd").unwrap();
        assert!(check(&file, right).is_err());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn only_a_web_address_is_downloaded() {
        let folder = scratch("address");
        let asset = Asset {
            url: "file:///etc/hosts".into(),
            sha256: String::new(),
        };
        assert!(fetch(&asset, &folder).is_err());
        assert!(!folder.join("download").exists());
        fs::remove_dir_all(folder).unwrap();
    }
}
