//! Opening Musubi at login, in the background: a login item on macOS, the Run key on Windows and
//! an autostart entry on Linux, read back each time so a change in the system's settings shows.

#[cfg(any(not(windows), test))]
use std::path::Path;

/// What a start at login passes, for Musubi to start without opening its window.
pub const BACKGROUND: &str = "--background";
/// The autostart entry's name: the app's own id.
#[cfg(any(target_os = "linux", test))]
const ID: &str = "io.github.BrielOtero.Musubi";
/// The id of Musubi 0.1.0, whose entry would keep starting Musubi with the switch off.
#[cfg(any(target_os = "linux", test))]
const OLD_ID: &str = "io.github.musubi-industries.Musubi";

/// Whether the system opens Musubi at login, as Settings shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtLogin {
    Off,
    On,
    /// Turned on, and held back until the person allows it in System Settings (macOS).
    NeedsApproval,
    /// This copy of Musubi cannot be opened at login (macOS).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "macOS only"))]
    Unavailable(Unavailable),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "macOS only"))]
pub enum Unavailable {
    /// Run from source, outside an app.
    NotAnApp,
    /// Run from a disk image, or from where macOS moved it aside: gone by the next login.
    TemporaryCopy,
}

impl AtLogin {
    /// Whether the switch shows on.
    pub fn on(self) -> bool {
        matches!(self, AtLogin::On | AtLogin::NeedsApproval)
    }
}

pub fn state() -> AtLogin {
    system::state()
}

/// Starts Musubi at login, in the background, or stops doing so.
pub fn set(on: bool) -> anyhow::Result<()> {
    if on { system::add() } else { system::remove() }
}

/// Writes the entry again while it is on: it names this program by its path, so a Musubi
/// moved since keeps starting (Windows and Linux; macOS follows the app itself).
pub fn refresh() {
    #[cfg(target_os = "linux")]
    if let Err(error) = system::adopt() {
        tracing::warn!(%error, "could not take over the old entry for opening at login");
    }
    #[cfg(not(target_os = "macos"))]
    if state() == AtLogin::On
        && let Err(error) = system::add()
    {
        tracing::warn!(%error, "could not renew opening at login");
    }
}

/// Shows the login items in System Settings, where one held back is allowed (macOS).
pub fn open_login_items() {
    #[cfg(target_os = "macos")]
    system::open_login_items();
}

/// Whether macOS opened Musubi as a login item. The launch's Apple event says so, and is the
/// current one while the app finishes launching, when GPUI hands over.
#[cfg(target_os = "macos")]
pub fn launched_at_login() -> bool {
    use objc2::{class, msg_send, rc::Retained, runtime::NSObject};

    // AppleEvents.h and AERegistry.h.
    const OPEN_APPLICATION: u32 = u32::from_be_bytes(*b"oapp");
    const PROPERTY_DATA: u32 = u32::from_be_bytes(*b"prdt");
    const LAUNCHED_AS_LOGIN_ITEM: u32 = u32::from_be_bytes(*b"lgit");
    // SAFETY: NSAppleEventManager and NSAppleEventDescriptor methods with the types Foundation
    // declares; the event and its parameter may be nil, which the `Option`s take.
    unsafe {
        let manager: Retained<NSObject> =
            msg_send![class!(NSAppleEventManager), sharedAppleEventManager];
        let Some(event): Option<Retained<NSObject>> = msg_send![&*manager, currentAppleEvent]
        else {
            return false;
        };
        let id: u32 = msg_send![&*event, eventID];
        tracing::debug!(event = %String::from_utf8_lossy(&id.to_be_bytes()), "launch event");
        if id != OPEN_APPLICATION {
            return false;
        }
        let Some(data): Option<Retained<NSObject>> =
            msg_send![&*event, paramDescriptorForKeyword: PROPERTY_DATA]
        else {
            return false;
        };
        let code: u32 = msg_send![&*data, enumCodeValue];
        code == LAUNCHED_AS_LOGIN_ITEM
    }
}

/// The app `exe` runs inside, if it runs from one.
#[cfg(any(target_os = "macos", test))]
fn app_bundle(exe: &Path) -> Option<&Path> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let app = contents.parent()?;
    (macos.file_name()? == "MacOS"
        && contents.file_name()? == "Contents"
        && app.extension()? == "app")
        .then_some(app)
}

/// On a disk image, or translocated: macOS runs an app it has not seen moved from a
/// quarantined download in a read-only copy of its own.
#[cfg(any(target_os = "macos", test))]
fn temporary(app: &Path) -> bool {
    app.starts_with("/Volumes")
        || app
            .components()
            .any(|part| part.as_os_str() == "AppTranslocation")
}

#[cfg(target_os = "macos")]
mod system {
    use anyhow::anyhow;
    use objc2::{class, msg_send, rc::Retained, runtime::NSObject};
    use objc2_foundation::NSString;

    use super::{AtLogin, Unavailable};

    #[link(name = "ServiceManagement", kind = "framework")]
    unsafe extern "C" {}

    /// `SMAppServiceStatus` (SMAppService.h).
    const ENABLED: isize = 1;
    const REQUIRES_APPROVAL: isize = 2;

    fn available() -> Result<(), Unavailable> {
        let exe = std::env::current_exe().map_err(|_| Unavailable::NotAnApp)?;
        let app = super::app_bundle(&exe).ok_or(Unavailable::NotAnApp)?;
        if super::temporary(app) {
            return Err(Unavailable::TemporaryCopy);
        }
        Ok(())
    }

    /// Musubi itself as a login item: macOS opens the app, and unregistering leaves it
    /// running, where a launch agent would be started at once and killed on the way out
    /// (SMAppService.h).
    fn service() -> Retained<NSObject> {
        // SAFETY: a class property that is never nil, from macOS 13, the oldest Musubi runs on.
        unsafe { msg_send![class!(SMAppService), mainAppService] }
    }

    fn status(service: &NSObject) -> isize {
        // SAFETY: `status` is an `SMAppServiceStatus`, an `NSInteger`.
        unsafe { msg_send![service, status] }
    }

    fn described(error: &NSObject) -> anyhow::Error {
        // SAFETY: the error an `…AndReturnError:` method gives is an `NSError`.
        let text: Retained<NSString> = unsafe { msg_send![error, localizedDescription] };
        anyhow!("{text}")
    }

    pub fn state() -> AtLogin {
        if let Err(why) = available() {
            return AtLogin::Unavailable(why);
        }
        match status(&service()) {
            ENABLED => AtLogin::On,
            REQUIRES_APPROVAL => AtLogin::NeedsApproval,
            // Not registered, or not found, as macOS also says of an app never registered.
            _ => AtLogin::Off,
        }
    }

    pub fn add() -> anyhow::Result<()> {
        available().map_err(|why| anyhow!("this copy cannot open at login: {why:?}"))?;
        let service = service();
        if matches!(status(&service), ENABLED | REQUIRES_APPROVAL) {
            return Ok(());
        }
        // SAFETY: `registerAndReturnError:` returns a BOOL and takes an `NSError **`.
        let registered: Result<(), Retained<NSObject>> =
            unsafe { msg_send![&*service, registerAndReturnError: _] };
        registered.map_err(|error| described(&error))
    }

    pub fn remove() -> anyhow::Result<()> {
        let service = service();
        if !matches!(status(&service), ENABLED | REQUIRES_APPROVAL) {
            return Ok(());
        }
        // SAFETY: as `registerAndReturnError:`.
        let unregistered: Result<(), Retained<NSObject>> =
            unsafe { msg_send![&*service, unregisterAndReturnError: _] };
        unregistered.map_err(|error| described(&error))
    }

    pub fn open_login_items() {
        // SAFETY: a class method that takes and returns nothing.
        unsafe { msg_send![class!(SMAppService), openSystemSettingsLoginItems] }
    }
}

/// Writes through a temporary file, so a crash mid-write never leaves half an entry.
#[cfg(target_os = "linux")]
fn write(path: &Path, text: &str) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temporary = path.with_extension("tmp");
    std::fs::write(&temporary, text)?;
    std::fs::rename(&temporary, path)?;
    Ok(())
}

#[cfg(target_os = "linux")]
mod system {
    use std::path::PathBuf;

    use super::{AtLogin, ID};

    /// Desktops start what this folder lists at login (XDG Autostart Specification).
    fn folder() -> anyhow::Result<PathBuf> {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
            .ok_or_else(|| anyhow::anyhow!("no home folder"))?;
        Ok(config.join("autostart"))
    }

    fn entry() -> anyhow::Result<PathBuf> {
        Ok(folder()?.join(format!("{ID}.desktop")))
    }

    pub fn adopt() -> anyhow::Result<()> {
        Ok(super::adopt(&folder()?)?)
    }

    pub fn state() -> AtLogin {
        let on = entry()
            .and_then(|entry| Ok(std::fs::read_to_string(entry)?))
            .is_ok_and(|text| super::starts(&text));
        if on { AtLogin::On } else { AtLogin::Off }
    }

    pub fn add() -> anyhow::Result<()> {
        let program = std::env::current_exe()?;
        super::write(&entry()?, &super::desktop_entry(&program))
    }

    pub fn remove() -> anyhow::Result<()> {
        match std::fs::remove_file(entry()?) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }
}

/// Gives the entry under `OLD_ID` the app's own name, on or off as it was; an entry already
/// there wins.
#[cfg(any(target_os = "linux", test))]
fn adopt(folder: &Path) -> std::io::Result<()> {
    let old = folder.join(format!("{OLD_ID}.desktop"));
    if !old.try_exists()? {
        return Ok(());
    }
    let new = folder.join(format!("{ID}.desktop"));
    if new.try_exists()? {
        std::fs::remove_file(old)
    } else {
        std::fs::rename(old, new)
    }
}

/// The autostart entry that starts `program` at login.
#[cfg(any(target_os = "linux", test))]
fn desktop_entry(program: &Path) -> String {
    let exec = exec_argument(&program.to_string_lossy());
    format!(
        "[Desktop Entry]\nType=Application\nName=Musubi\nComment=Gestures, actions and settings for your mouse\nExec={exec} {BACKGROUND}\nIcon={ID}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n"
    )
}

/// One argument of an `Exec` line, quoted: inside quotes `"`, `` ` ``, `$` and `\` take a
/// backslash, then the file's own escaping doubles every backslash, and `%` is doubled
/// (Desktop Entry Specification, The Exec key).
#[cfg(any(target_os = "linux", test))]
fn exec_argument(argument: &str) -> String {
    let mut quoted = String::from("\"");
    for character in argument.chars() {
        match character {
            '"' | '`' | '$' => {
                quoted.push_str("\\\\");
                quoted.push(character);
            }
            '\\' => quoted.push_str("\\\\\\\\"),
            '%' => quoted.push_str("%%"),
            _ => quoted.push(character),
        }
    }
    quoted.push('"');
    quoted
}

/// Whether an autostart entry starts its app: `Hidden=true` is how a desktop deletes one,
/// and GNOME keeps a switch of its own.
#[cfg(any(target_os = "linux", test))]
fn starts(entry: &str) -> bool {
    let mut in_main_group = false;
    for line in entry.lines().map(str::trim) {
        if line.starts_with('[') {
            in_main_group = line == "[Desktop Entry]";
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let off = match key.trim() {
            "Hidden" => value.trim() == "true",
            "X-GNOME-Autostart-enabled" => value.trim() == "false",
            _ => false,
        };
        if in_main_group && off {
            return false;
        }
    }
    true
}

#[cfg(windows)]
mod system {
    use windows_sys::Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
        System::Registry::{
            HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegDeleteKeyValueW,
            RegGetValueW, RegSetKeyValueW,
        },
    };

    use super::{AtLogin, BACKGROUND};

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    /// Where Task Manager's Startup apps page keeps its own switch for each Run entry.
    const APPROVED: &str =
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    const NAME: &str = "Musubi";

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// The value's bytes, if it is there with one of `kinds`.
    fn read(key: &str, kinds: u32) -> Option<Vec<u8>> {
        let (key, name) = (wide(key), wide(NAME));
        let mut size = 0u32;
        // SAFETY: both strings end in a nul and outlive the call; no data is asked for.
        let found = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                kinds,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut size,
            )
        };
        if found != ERROR_SUCCESS {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        // SAFETY: `data` holds the `size` bytes the call above asked for.
        let read = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                kinds,
                std::ptr::null_mut(),
                data.as_mut_ptr().cast(),
                &mut size,
            )
        };
        (read == ERROR_SUCCESS).then(|| {
            data.truncate(size as usize);
            data
        })
    }

    fn delete(key: &str) -> anyhow::Result<()> {
        let (key, name) = (wide(key), wide(NAME));
        // SAFETY: both strings end in a nul and outlive the call.
        let deleted = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) };
        match deleted {
            ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
            error => Err(std::io::Error::from_raw_os_error(error as i32).into()),
        }
    }

    pub fn state() -> AtLogin {
        let on = read(RUN, RRF_RT_REG_SZ).is_some()
            && read(APPROVED, RRF_RT_REG_BINARY).is_none_or(|data| super::approved(&data));
        if on { AtLogin::On } else { AtLogin::Off }
    }

    pub fn add() -> anyhow::Result<()> {
        let program = std::env::current_exe()?;
        let command = wide(&format!("\"{}\" {BACKGROUND}", program.display()));
        let (key, name) = (wide(RUN), wide(NAME));
        // SAFETY: the strings end in a nul and outlive the call, which reads the command's
        // bytes, its nul included.
        let written = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                command.as_ptr().cast(),
                (command.len() * 2) as u32,
            )
        };
        if written != ERROR_SUCCESS {
            return Err(std::io::Error::from_raw_os_error(written as i32).into());
        }
        // Turned off in Task Manager, the entry would stay off: Musubi's switch wins.
        delete(APPROVED)
    }

    pub fn remove() -> anyhow::Result<()> {
        delete(RUN)?;
        delete(APPROVED)
    }
}

/// Task Manager turns a Run entry off with an odd first byte in its StartupApproved value
/// (2 on, 3 off, as Windows 11 writes them), leaving the Run value in place.
#[cfg(any(windows, test))]
fn approved(data: &[u8]) -> bool {
    data.first().is_none_or(|first| first & 1 == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_installed_app_opens_at_login() {
        let installed = Path::new("/Applications/Musubi.app/Contents/MacOS/musubi");
        assert_eq!(
            app_bundle(installed),
            Some(Path::new("/Applications/Musubi.app"))
        );
        assert_eq!(
            app_bundle(Path::new("/src/musubi/target/debug/musubi")),
            None
        );
        assert_eq!(app_bundle(Path::new("musubi")), None);
        assert!(!temporary(Path::new("/Applications/Musubi.app")));
        assert!(temporary(Path::new("/Volumes/Musubi/Musubi.app")));
        assert!(temporary(Path::new(
            "/private/var/folders/x1/abc/T/AppTranslocation/5E1A-77/d/Musubi.app"
        )));
    }

    #[test]
    fn the_switch_shows_on_while_the_system_waits_for_approval() {
        assert!(AtLogin::On.on() && AtLogin::NeedsApproval.on());
        assert!(!AtLogin::Off.on());
        assert!(!AtLogin::Unavailable(Unavailable::NotAnApp).on());
    }

    #[test]
    fn the_autostart_entry_quotes_the_program_and_starts_in_the_background() {
        let entry = desktop_entry(Path::new("/opt/My Apps/musubi"));
        assert!(entry.starts_with("[Desktop Entry]\n"));
        assert!(entry.contains("\nExec=\"/opt/My Apps/musubi\" --background\n"));
        assert!(entry.contains("\nIcon=io.github.BrielOtero.Musubi\n"));
        assert!(starts(&entry));
    }

    #[test]
    fn an_entry_under_the_old_id_is_taken_over_once() {
        let folder = std::env::temp_dir().join(format!("musubi-autostart-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let old = folder.join(format!("{OLD_ID}.desktop"));
        let new = folder.join(format!("{ID}.desktop"));

        adopt(&folder).unwrap();
        assert!(!new.exists(), "nothing to take over");

        std::fs::write(&old, "Hidden=true").unwrap();
        adopt(&folder).unwrap();
        assert!(!old.exists());
        assert_eq!(std::fs::read_to_string(&new).unwrap(), "Hidden=true");

        std::fs::write(&old, "another").unwrap();
        adopt(&folder).unwrap();
        assert!(!old.exists());
        assert_eq!(std::fs::read_to_string(&new).unwrap(), "Hidden=true");

        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn an_exec_argument_escapes_what_the_specification_reserves() {
        assert_eq!(exec_argument("/usr/bin/musubi"), "\"/usr/bin/musubi\"");
        assert_eq!(exec_argument("/a$b\"c"), "\"/a\\\\$b\\\\\"c\"");
        assert_eq!(exec_argument("/100%"), "\"/100%%\"");
        assert_eq!(exec_argument("/a\\b"), "\"/a\\\\\\\\b\"");
    }

    #[test]
    fn an_autostart_entry_turned_off_by_the_desktop_does_not_start() {
        let entry = desktop_entry(Path::new("/usr/bin/musubi"));
        assert!(!starts(&format!("{entry}Hidden=true\n")));
        assert!(!starts(&entry.replace(
            "X-GNOME-Autostart-enabled=true",
            "X-GNOME-Autostart-enabled=false"
        )));
        assert!(
            starts(&format!("{entry}[Desktop Action Quit]\nHidden=true\n")),
            "another group's keys say nothing"
        );
    }

    #[test]
    fn task_managers_switch_reads_from_the_first_byte() {
        assert!(approved(&[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
        assert!(!approved(&[3, 0, 0, 0, 0x12, 0x34, 0, 0, 0, 0, 0, 0]));
        assert!(approved(&[]), "nothing written: on");
    }
}
