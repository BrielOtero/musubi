use std::fmt::Display;

use crate::logitech;

/// The system's own words for a HID or Bluetooth operation that failed.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct LinkError(String);

impl LinkError {
    pub fn new(message: impl Display) -> Self {
        Self(message.to_string())
    }
}

impl From<hidapi::HidError> for LinkError {
    fn from(error: hidapi::HidError) -> Self {
        Self::new(error)
    }
}

/// Why a read or a change of a mouse's settings did not go through, worded for the window.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DeviceError {
    #[error("the mouse is not connected")]
    NotConnected,
    /// The receiver reports the mouse's link down.
    #[error("the mouse is asleep or not connected")]
    Unlinked,
    #[error("the mouse did not answer; it may be asleep, move it to wake it")]
    NoAnswer,
    /// The firmware's `FF AA` refusal.
    #[error("the mouse is asleep or out of range; move it to wake it")]
    Refused,
    #[error("the Logitech receiver did not answer")]
    ReceiverSilent,
    #[error("could not write to the mouse: {0}")]
    Write(LinkError),
    #[error("could not read from the mouse: {0}")]
    Read(LinkError),
    #[error("the {0} reply is too short")]
    ShortReply(&'static str),
    #[error("the {name} reply starts unexpectedly: {start:02x?}")]
    UnexpectedReply { name: &'static str, start: Vec<u8> },
    #[error("unknown polling value {0:#04x}")]
    UnknownPolling(u8),
    #[error("the mouse reports DPI preset {0}")]
    UnknownPreset(u8),
    /// A preset counted from 0, said counted from 1.
    #[error("there is no DPI preset {}", .0 + 1)]
    NoPreset(usize),
    #[error("DPI must be {min} to {max} in steps of {step}")]
    Dpi { min: u16, max: u16, step: u16 },
    #[error("{0} Hz is not a rate this mouse offers")]
    PollingRate(u16),
    #[error("{0} ms is not a button response this mouse offers")]
    Debounce(u8),
    #[error("there is no profile {0}")]
    NoProfile(u8),
    #[error("this mouse has no sleep timer")]
    NoSleepTimer,
    #[error("{0} minutes is not a sleep time this mouse offers")]
    SleepTime(u8),
    #[error("{0} cannot be remapped in the mouse")]
    NotRemappable(&'static str),
    #[error("this mouse does not keep that setting")]
    Unsupported,
    #[error("the mouse did not keep the change")]
    NotKept,
    /// Once a write went out the mouse may well have taken it, so not knowing is said as
    /// such, never as unchanged.
    #[error("the change was sent but not confirmed ({0}); read the mouse again to see it")]
    Unconfirmed(Box<DeviceError>),
    #[error(transparent)]
    Logitech(#[from] logitech::frame::Error),
    #[error("this computer has no Bluetooth")]
    NoBluetooth,
    #[error("no connected {0} offers a settings service over Bluetooth")]
    NoBluetoothService(String),
    #[error(transparent)]
    Bluetooth(LinkError),
}

impl DeviceError {
    /// Silence can be asked again; a broken connection cannot.
    pub(crate) fn is_silence(&self) -> bool {
        matches!(self, Self::NoAnswer | Self::Refused)
    }
}
