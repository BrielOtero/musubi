use std::sync::Mutex;

use windows_sys::Win32::{
    Foundation::{FALSE, TRUE},
    System::Console::SetConsoleCtrlHandler,
};

type Release = Box<dyn FnOnce() + Send>;

static RELEASE: Mutex<Option<Release>> = Mutex::new(None);

/// Windows calls it on a thread of its own, so it may block while the mice are handed back.
unsafe extern "system" fn on_stop(_event: u32) -> i32 {
    let release = RELEASE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    if let Some(release) = release {
        release();
    }
    // Not handled: Windows goes on to its own handler, which ends the process.
    FALSE
}

/// Runs `release` once Ctrl+C, Ctrl+Break or closing the console stops Musubi.
pub fn release_on_signal(release: impl FnOnce() + Send + 'static) {
    *RELEASE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Box::new(release));
    // SAFETY: the handler is a function that lives as long as the process.
    if unsafe { SetConsoleCtrlHandler(Some(on_stop), TRUE) } == 0 {
        tracing::warn!("cannot watch for Ctrl+C; a stopped Musubi keeps its controls");
    }
}
