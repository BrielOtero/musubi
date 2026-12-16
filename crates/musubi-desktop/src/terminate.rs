//! Lets go of held keys and hands every control back when SIGINT, SIGTERM or SIGHUP stops
//! Musubi (Ctrl+C, `pkill`, a closed terminal), as quitting from the menu does.

use std::{
    io::{PipeReader, Read},
    os::fd::IntoRawFd,
    sync::atomic::{AtomicI32, Ordering},
};

const SIGNALS: [libc::c_int; 3] = [libc::SIGINT, libc::SIGTERM, libc::SIGHUP];

/// The handler may only make async-signal-safe calls, so it wakes the thread that releases
/// through this pipe's writing end, sending the signal's number. Never closed: a signal may
/// come until the process ends.
static WAKE: AtomicI32 = AtomicI32::new(-1);

extern "C" fn on_signal(signal: libc::c_int) {
    // SAFETY: errno is saved and put back around write(2), which is async-signal-safe and
    // writes one byte from a local into a pipe that stays open.
    unsafe {
        let saved = *errno();
        let byte = u8::try_from(signal).unwrap_or(0);
        libc::write(WAKE.load(Ordering::Relaxed), (&raw const byte).cast(), 1);
        *errno() = saved;
    }
}

#[cfg(target_os = "linux")]
unsafe fn errno() -> *mut libc::c_int {
    // SAFETY: the calling thread's errno, which lives as long as the thread.
    unsafe { libc::__errno_location() }
}

#[cfg(not(target_os = "linux"))]
unsafe fn errno() -> *mut libc::c_int {
    // SAFETY: the calling thread's errno, which lives as long as the thread.
    unsafe { libc::__error() }
}

/// Runs `release` once one of `SIGNALS` arrives, then stops Musubi with that same signal, so
/// the shell or the service manager sees how it ended.
pub fn release_on_signal(release: impl FnOnce() + Send + 'static) {
    let (reader, writer) = match std::io::pipe() {
        Ok(ends) => ends,
        Err(error) => {
            tracing::warn!(%error, "cannot watch for signals; a killed Musubi keeps its controls");
            return;
        }
    };
    let waiting = std::thread::Builder::new()
        .name("musubi-signals".into())
        .spawn(move || wait(reader, release));
    if let Err(error) = waiting {
        tracing::warn!(%error, "cannot watch for signals");
        return;
    }
    WAKE.store(writer.into_raw_fd(), Ordering::Relaxed);
    for signal in SIGNALS {
        // SAFETY: a zeroed sigaction is valid to fill; the handler only writes to a pipe.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = on_signal as *const () as libc::sighandler_t;
            action.sa_flags = libc::SA_RESTART;
            let mut before: libc::sigaction = std::mem::zeroed();
            libc::sigaction(signal, std::ptr::null(), &raw mut before);
            // Started with it ignored, as under nohup: it stays ignored.
            if before.sa_sigaction != libc::SIG_IGN {
                libc::sigaction(signal, &raw const action, std::ptr::null_mut());
            }
        }
    }
}

fn wait(mut reader: PipeReader, release: impl FnOnce()) {
    let mut byte = [0u8];
    if let Err(error) = reader.read_exact(&mut byte) {
        tracing::warn!(%error, "stopped watching for signals");
        return;
    }
    let signal = libc::c_int::from(byte[0]);
    // SAFETY: back to the default action, so a second signal stops Musubi at once and the
    // one raised below ends it.
    unsafe {
        libc::signal(signal, libc::SIG_DFL);
    }
    tracing::info!(signal, "stopped by a signal; handing the mice back");
    release();
    // SAFETY: raising a signal whose action is the default, which ends the process.
    unsafe {
        libc::raise(signal);
    }
}
