//! The apps running on macOS, by the executable each process runs: the scrolling settings
//! name apps that way, since a wheel event names only its target's process.

use std::{path::Path, process::Command, ptr::NonNull};

use block2::RcBlock;
use objc2::AnyThread as _;
use objc2_app_kit::{
    NSApplicationActivationPolicy, NSBitmapImageFileType, NSBitmapImageRep, NSRunningApplication,
    NSWorkspace, NSWorkspaceDidActivateApplicationNotification,
};
use objc2_foundation::{
    NSBundle, NSDictionary, NSFileManager, NSNotification, NSPoint, NSRect, NSSize, NSString,
};

use crate::App;

pub fn executable(pid: i32) -> Option<String> {
    let mut buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer is as long as the length passed.
    let length = unsafe {
        libc::proc_pidpath(
            pid,
            buffer.as_mut_ptr().cast(),
            u32::try_from(buffer.len()).unwrap_or(u32::MAX),
        )
    };
    let length = usize::try_from(length).ok().filter(|length| *length > 0)?;
    String::from_utf8(buffer[..length].to_vec()).ok()
}

/// An app as macOS runs it: its name, executable and bundle id.
fn described(running: &NSRunningApplication) -> Option<App> {
    let path = running.executableURL()?.path()?.to_string();
    let name = running
        .localizedName()
        .map(|name| name.to_string())
        .or_else(|| app_of(&path).map(|app| app.name))?;
    Some(App {
        name,
        path,
        bundle: running.bundleIdentifier().map(|bundle| bundle.to_string()),
    })
}

/// The app in front, the one keys go to.
pub fn front() -> Option<App> {
    let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
    described(&app)
}

/// The apps with a place in the Dock running now, by name, to pick one for a profile.
pub fn regular() -> Vec<App> {
    let mut apps: Vec<App> = NSWorkspace::sharedWorkspace()
        .runningApplications()
        .iter()
        .filter(|app| app.activationPolicy() == NSApplicationActivationPolicy::Regular)
        .filter_map(|app| described(&app))
        .collect();
    apps.sort_by_key(|app| app.name.to_lowercase());
    apps.dedup_by(|a, b| a.path == b.path);
    apps
}

/// Folders apps are installed in; one level of folders inside each is searched too, for
/// suites that keep their apps together.
const APP_FOLDERS: [&str; 4] = [
    "/Applications",
    "/System/Applications",
    "/System/Applications/Utilities",
    "/System/Library/CoreServices/Applications",
];

/// Every app installed, by name, from the system's folders and the home folder's own.
pub fn installed() -> Vec<App> {
    let home = std::env::var_os("HOME").map(|home| Path::new(&home).join("Applications"));
    let folders = APP_FOLDERS
        .iter()
        .map(|folder| Path::new(folder).to_owned())
        .chain(home);
    let mut bundles = Vec::new();
    for folder in folders {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|extension| extension == "app") {
                bundles.push(path);
            } else if path.is_dir()
                && let Ok(inner) = std::fs::read_dir(&path)
            {
                bundles.extend(
                    inner.flatten().map(|entry| entry.path()).filter(|path| {
                        path.extension().is_some_and(|extension| extension == "app")
                    }),
                );
            }
        }
    }
    let files = NSFileManager::defaultManager();
    let mut apps: Vec<App> = bundles
        .iter()
        .filter_map(|bundle| {
            let text = NSString::from_str(&bundle.to_string_lossy());
            let read = NSBundle::bundleWithPath(&text)?;
            Some(App {
                name: files.displayNameAtPath(&text).to_string(),
                path: read.executablePath()?.to_string(),
                bundle: read.bundleIdentifier().map(|bundle| bundle.to_string()),
            })
        })
        .collect();
    apps.sort_by_key(|app| app.name.to_lowercase());
    apps.dedup_by(|a, b| a.path == b.path);
    apps
}

/// Calls `changed` with the app in front each time another comes forward. macOS posts this
/// on the main thread's run loop, so it needs one running; the observer lives as long as
/// the process.
pub fn watch_front(changed: impl Fn(Option<App>) + Send + Sync + 'static) {
    let block = RcBlock::new(move |_: NonNull<NSNotification>| changed(front()));
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    // SAFETY: no object filter, the block is `Send + Sync`, and macOS posts this
    // notification on the main thread.
    let observer = unsafe {
        center.addObserverForName_object_queue_usingBlock(
            Some(NSWorkspaceDidActivateApplicationNotification),
            None,
            None,
            &block,
        )
    };
    std::mem::forget(observer);
}

/// An app's icon as a PNG `pixels` wide, from the bundle its executable is in.
pub fn icon_png(executable: &str, pixels: f64) -> Option<Vec<u8>> {
    let (bundle, _) = executable.split_once(".app/Contents/")?;
    let image =
        NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(&format!("{bundle}.app")));
    let mut rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(pixels, pixels));
    // SAFETY: the rect lives across the call, and no context or hints are passed.
    let cg = unsafe { image.CGImageForProposedRect_context_hints(&mut rect, None, None) }?;
    let rep = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &cg);
    // SAFETY: an empty properties dictionary is valid for PNG.
    let data = unsafe {
        rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }?;
    Some(data.to_vec())
}

/// Every app running now, by name, once each.
pub fn running() -> Vec<App> {
    // SAFETY: a null buffer asks only for the count.
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    let Ok(count) = usize::try_from(count) else {
        return Vec::new();
    };
    // Room for processes started since the count.
    let mut pids = vec![0i32; count + 64];
    // SAFETY: the buffer holds as many bytes as the size passed.
    let filled = unsafe {
        libc::proc_listallpids(
            pids.as_mut_ptr().cast(),
            i32::try_from(pids.len() * std::mem::size_of::<i32>()).unwrap_or(i32::MAX),
        )
    };
    pids.truncate(usize::try_from(filled).unwrap_or(0));
    let mut apps: Vec<App> = pids
        .into_iter()
        .filter_map(executable)
        .filter_map(|path| app_of(&path))
        .collect();
    apps.sort_by_key(|app| app.name.to_lowercase());
    apps.dedup_by(|a, b| a.path == b.path);
    apps
}

/// The app an executable belongs to, when it is an app's own: helpers nested inside
/// another app's bundle are left out.
pub fn app_of(path: &str) -> Option<App> {
    let (bundle, rest) = path.split_once(".app/Contents/MacOS/")?;
    if bundle.contains(".app/") || rest.contains('/') {
        return None;
    }
    let name = Path::new(bundle)
        .file_name()?
        .to_string_lossy()
        .into_owned();
    Some(App {
        name,
        path: path.to_owned(),
        bundle: None,
    })
}

/// A value from an app's preferences file as `plutil` prints it raw: `true` or `false`, a
/// number, text, or base64 for data.
pub fn preference(file: &Path, key: &str) -> Option<String> {
    let output = Command::new("/usr/bin/plutil")
        .args(["-extract", key, "raw", "-o", "-"])
        .arg(file)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_installed_apps_include_the_system_ones() {
        let apps = installed();
        assert!(
            apps.iter()
                .any(|app| app.bundle.as_deref() == Some("com.apple.Safari")),
            "{} apps",
            apps.len()
        );
    }

    #[test]
    #[ignore = "asks the running system which app is in front"]
    fn the_front_app_is_an_app_on_this_computer() {
        let front = front().expect("some app is in front");
        assert!(front.bundle.is_some(), "{front:?}");
        let icon = icon_png(&front.path, 32.0).expect("an icon");
        assert!(icon.starts_with(b"\x89PNG"), "a PNG");
    }

    #[test]
    fn an_apps_own_executable_names_it_and_helpers_are_left_out() {
        assert_eq!(
            app_of("/Applications/Editor.app/Contents/MacOS/Editor").map(|app| app.name),
            Some("Editor".into())
        );
        assert_eq!(
            app_of(
                "/Applications/Browser.app/Contents/Frameworks/Browser Framework.framework/Helpers/Browser Helper.app/Contents/MacOS/Browser Helper"
            ),
            None
        );
        assert_eq!(app_of("/usr/sbin/cfprefsd"), None);
    }

    #[test]
    fn this_process_has_an_executable() {
        let pid = i32::try_from(std::process::id()).expect("fits");
        assert!(executable(pid).is_some_and(|path| path.starts_with('/')));
    }

    #[test]
    #[ignore = "reads the other scrolling app's preferences on this computer"]
    fn imported_settings_on_this_computer() {
        eprintln!("{:#?}", crate::imported_scrolling());
        eprintln!(
            "other scroller running: {}",
            crate::other_scroller_running()
        );
    }
}
