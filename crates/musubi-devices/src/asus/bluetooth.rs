//! ASUS's settings protocol over Bluetooth LE, where the mouse has no vendor HID
//! collection: a service of its own takes each request on one characteristic and keeps the
//! reply readable on another until the next request, 20 bytes laid out as on the receiver
//! (read from an MD301, firmware 0x24). Requests are the receiver's, byte
//! for byte, without its report id.

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod gatt;

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub use gatt::Gatt;

use crate::{LinkError, Transport};

/// The settings service's two characteristics.
pub trait Service {
    fn request(&self, bytes: &[u8]) -> Result<(), LinkError>;
    /// The reply to the last request, which stays until the next one.
    fn reply(&self) -> Result<Vec<u8>, LinkError>;
}

/// The settings service as the settings channel uses a HID collection.
pub struct OverBluetooth<S>(pub S);

impl<S: Service> Transport for OverBluetooth<S> {
    fn write(&self, data: &[u8]) -> Result<usize, LinkError> {
        // The settings channel leads with hidapi's empty report id; Bluetooth has none.
        self.0.request(data.strip_prefix(&[0]).unwrap_or(data))?;
        Ok(data.len())
    }

    fn read_timeout(&self, buffer: &mut [u8], timeout_ms: i32) -> Result<usize, LinkError> {
        // Nothing queues up: the one reply is there to read whenever asked.
        if timeout_ms <= 0 {
            return Ok(0);
        }
        // Read at once, never after a pause: right after the write the mouse is still
        // listening and answers in 15 ms, 5 ms later it waits about 345 ms (MD301, firmware 0x24).
        let reply = self.0.reply()?;
        let length = reply.len().min(buffer.len());
        buffer[..length].copy_from_slice(&reply[..length]);
        buffer[length..].fill(0);
        Ok(length)
    }
}
