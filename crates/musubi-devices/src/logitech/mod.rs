//! Logitech mice over HID++ 2.0: the devices paired to a Logi Bolt (or older) receiver, a
//! mouse on its own cable, or one paired over Bluetooth LE. A port of an existing HID++
//! driver (ACKNOWLEDGEMENTS.md), except turning diversion on and decoding its events, which
//! follow Logitech's HID++ 2.0 specification of feature 0x1B04, and the onboard profiles
//! (`onboard`).

#![allow(
    dead_code,
    reason = "the HID++ client is ported and tested whole; Musubi drives part of it"
)]

pub mod client;
pub mod controls;
pub mod detect;
#[cfg(any(test, debug_assertions))]
pub mod fake;
pub mod features;
pub mod frame;
pub mod mice;
pub mod onboard;
#[cfg(test)]
mod probe;
pub mod receiver;
#[cfg(test)]
mod tests;

use crate::LinkError;

/// What the client needs from a HID handle: the same shape as the crate's own
/// `Transport`, so one can replace the other.
pub trait Transport {
    fn write(&self, data: &[u8]) -> Result<usize, LinkError>;
    /// Waits up to `timeout_ms` for an input report; zero bytes when none came.
    fn read_timeout(&self, buffer: &mut [u8], timeout_ms: i32) -> Result<usize, LinkError>;
}

impl Transport for hidapi::HidDevice {
    fn write(&self, data: &[u8]) -> Result<usize, LinkError> {
        hidapi::HidDevice::write(self, data).map_err(LinkError::from)
    }

    fn read_timeout(&self, buffer: &mut [u8], timeout_ms: i32) -> Result<usize, LinkError> {
        hidapi::HidDevice::read_timeout(self, buffer, timeout_ms).map_err(LinkError::from)
    }
}

impl<T: Transport + ?Sized> Transport for Box<T> {
    fn write(&self, data: &[u8]) -> Result<usize, LinkError> {
        (**self).write(data)
    }

    fn read_timeout(&self, buffer: &mut [u8], timeout_ms: i32) -> Result<usize, LinkError> {
        (**self).read_timeout(buffer, timeout_ms)
    }
}
