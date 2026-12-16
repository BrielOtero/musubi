//! Lets go of held keys and hands every control back when Ctrl+C, `pkill` or a closed terminal
//! stops Musubi, as quitting from the menu does.

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
pub use unix::release_on_signal;
#[cfg(windows)]
pub use windows::release_on_signal;
