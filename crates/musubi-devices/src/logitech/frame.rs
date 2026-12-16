//! HID++ framing: the requests this client sends, and the replies, errors and
//! notifications that come back, report id first as hidapi reads and writes them.

use std::fmt;

use crate::LinkError;

pub const SHORT_REPORT_ID: u8 = 0x10;
/// Bytes, report id included.
pub const SHORT_REPORT_LEN: usize = 7;
pub const LONG_REPORT_ID: u8 = 0x11;
/// Bytes, report id included.
pub const LONG_REPORT_LEN: usize = 20;
/// What a long report carries after its report id, device, feature and address bytes.
pub const LONG_PARAMS: usize = LONG_REPORT_LEN - 4;

/// Marks this client's requests in the low nibble of the address byte. Nonzero, because
/// the device sends its own notifications with 0.
pub const SOFTWARE_ID: u8 = 0x05;

/// Where an error report puts the feature byte: HID++ 2.0 errors come from the device,
/// 1.0 errors from a receiver.
const HIDPP20_ERROR: u8 = 0xff;
const HIDPP10_ERROR: u8 = 0x8f;

/// One HID++ report as read: a reply, an error or a notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Message {
    pub device: u8,
    /// The feature index; 0xFF or 0x8F on an error, a sub-id on a receiver notification.
    pub feature: u8,
    /// The function or event in the high nibble, the software id in the low one.
    pub address: u8,
    /// Zero past the three bytes a short report carries.
    pub params: [u8; LONG_PARAMS],
}

impl Message {
    /// `None` for anything that is not a whole short or long HID++ report.
    pub fn parse(report: &[u8]) -> Option<Self> {
        let size = match *report.first()? {
            SHORT_REPORT_ID => SHORT_REPORT_LEN,
            LONG_REPORT_ID => LONG_REPORT_LEN,
            _ => return None,
        };
        let [_, device, feature, address, rest @ ..] = report.get(..size)? else {
            return None;
        };
        let mut params = [0; LONG_PARAMS];
        params[..rest.len()].copy_from_slice(rest);
        Some(Self {
            device: *device,
            feature: *feature,
            address: *address,
            params,
        })
    }

    pub fn function(&self) -> u8 {
        self.address >> 4
    }

    pub fn software_id(&self) -> u8 {
        self.address & 0x0f
    }
}

pub fn address(function: u8) -> u8 {
    (function << 4) | SOFTWARE_ID
}

/// A long request, padded with zeros to the report's full length.
pub fn request(
    device: u8,
    feature: u8,
    function: u8,
    params: &[u8],
) -> Result<[u8; LONG_REPORT_LEN], Error> {
    if function > 0x0f || params.len() > LONG_PARAMS {
        return Err(Error::Refused(format!(
            "a HID++ request takes a function up to 15 and up to {LONG_PARAMS} parameter bytes"
        )));
    }
    let mut report = [0; LONG_REPORT_LEN];
    report[..4].copy_from_slice(&[LONG_REPORT_ID, device, feature, address(function)]);
    report[4..4 + params.len()].copy_from_slice(params);
    Ok(report)
}

/// What `message` says about the request sent to `device`, `feature` and `address`:
/// its reply, its error, or `None` when it is about something else.
pub fn answer(
    message: &Message,
    device: u8,
    feature: u8,
    address: u8,
) -> Option<Result<Message, Error>> {
    if message.device != device {
        return None;
    }
    if message.feature == feature && message.address == address {
        return Some(Ok(*message));
    }
    // An error report shifts the request along one byte, behind its 0xFF or 0x8F, and
    // puts its code after: [device, 0xFF, feature, address, code].
    let [echoed_address, code, ..] = message.params;
    if (message.address, echoed_address) != (feature, address) {
        return None;
    }
    match message.feature {
        HIDPP20_ERROR => Some(Err(Error::Device {
            feature,
            function: address >> 4,
            code,
        })),
        HIDPP10_ERROR => Some(Err(Error::Receiver { code })),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Writing to or reading from the HID handle failed, so no device was asked.
    Transport(LinkError),
    /// No answer in time: nothing is on that index, or the device sleeps.
    Timeout,
    /// The device refused the request with a HID++ 2.0 error code.
    Device { feature: u8, function: u8, code: u8 },
    /// A HID++ 1.0 error code, as a receiver answers for an index with nothing on it.
    Receiver { code: u8 },
    /// The device lacks this HID++ 2.0 feature.
    Unsupported(u16),
    /// A reply shorter or stranger than its feature's layout.
    Malformed(&'static str),
    /// Refused here, before anything was sent.
    Refused(String),
    /// The device took a write and kept its old value.
    NotKept(String),
}

impl Error {
    /// HID++ 1.0 0x08: the receiver has nothing paired on the index asked.
    pub const UNKNOWN_DEVICE: u8 = 0x08;
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transport(error) => write!(f, "could not reach the mouse: {error}"),
            Self::Timeout => f.write_str(TIMEOUT),
            Self::Device {
                feature,
                function,
                code,
            } => {
                let reason = hidpp20_reason(*code)
                    .map_or_else(|| format!("HID++ 2.0 error 0x{code:02x}"), str::to_owned);
                write!(f, "the mouse rejected that request ({reason}; ")?;
                write!(f, "feature index 0x{feature:02x}, function {function})")
            }
            Self::Receiver { code } => {
                let reason = hidpp10_reason(*code).map_or_else(
                    || format!("HID++ 1.0 error 0x{code:02x}"),
                    |reason| format!("HID++ 1.0: {reason}"),
                );
                write!(f, "the receiver rejected that request ({reason})")
            }
            Self::Unsupported(feature) => {
                write!(f, "this mouse has no HID++ feature 0x{feature:04X}")
            }
            Self::Malformed(what) => {
                write!(f, "the mouse sent a reply that does not decode: {what}")
            }
            Self::Refused(why) | Self::NotKept(why) => f.write_str(why),
        }
    }
}

const TIMEOUT: &str =
    "the mouse did not answer; move it to wake it, and quit Logitech's own app if it is open";

impl std::error::Error for Error {}

/// What a HID++ 2.0 error code means.
fn hidpp20_reason(code: u8) -> Option<&'static str> {
    Some(match code {
        0x01 => "unknown request",
        0x02 => "invalid argument",
        0x03 => "value out of range",
        0x04 => "hardware error",
        0x05 => "Logitech internal error",
        0x06 => "invalid feature index",
        0x07 => "invalid function",
        0x08 => "device busy",
        0x09 => "unsupported",
        _ => return None,
    })
}

/// What a HID++ 1.0 error code means.
fn hidpp10_reason(code: u8) -> Option<&'static str> {
    Some(match code {
        0x01 => "invalid command",
        0x02 => "invalid address",
        0x03 => "invalid value",
        0x04 => "connection request failed",
        0x05 => "too many devices",
        0x06 => "already exists",
        0x07 => "device busy",
        0x08 => "unknown device",
        0x09 => "resource error",
        0x0a => "request unavailable",
        0x0b => "unsupported parameter value",
        0x0c => "wrong PIN code",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_carry_a_nonzero_software_id_under_the_function() {
        // As the ported driver addresses them.
        assert_eq!(address(0), 0x05);
        assert_eq!(address(1), 0x15);
        assert_eq!(address(2), 0x25);
    }

    #[test]
    fn a_request_is_a_long_report_padded_to_twenty_bytes() {
        let report = request(0x02, 0x00, 0, &[0x1b, 0x04]);
        let mut expected = [0; LONG_REPORT_LEN];
        expected[..6].copy_from_slice(&[0x11, 0x02, 0x00, 0x05, 0x1b, 0x04]);
        assert_eq!(report, Ok(expected));
    }

    #[test]
    fn a_request_that_does_not_fit_is_refused() {
        assert!(matches!(request(1, 0, 16, &[]), Err(Error::Refused(_))));
        assert!(matches!(request(1, 0, 0, &[0; 17]), Err(Error::Refused(_))));
    }

    #[test]
    fn short_and_long_reports_parse_and_others_do_not() {
        let short = Message::parse(&[0x10, 0x01, 0x8f, 0x00, 0x05, 0x08, 0x00]);
        assert_eq!(
            short.map(|message| (
                message.feature,
                message.address,
                message.params[..4].to_vec()
            )),
            Some((0x8f, 0x00, vec![0x05, 0x08, 0x00, 0]))
        );
        let mut long = [0; LONG_REPORT_LEN];
        long[..6].copy_from_slice(&[0x11, 0x02, 0x0a, 0x15, 0x00, 0x50]);
        let message = Message::parse(&long);
        assert_eq!(
            message.map(|message| (message.function(), message.software_id())),
            Some((1, 5))
        );
        assert_eq!(Message::parse(&long[..10]), None, "a cut long report");
        assert_eq!(
            Message::parse(&[0x02, 0x00, 0x01]),
            None,
            "a pointer report"
        );
        assert_eq!(Message::parse(&[]), None);
    }

    #[test]
    fn errors_are_decoded_by_protocol_and_matched_to_their_request() {
        // The ported tests' error reports, with the report ids WebHID strips put back.
        let hidpp10 = Message::parse(&[0x10, 0xff, 0x8f, 0x0d, 0x15, 0x0a, 0x00]);
        let mut hidpp20 = [0; LONG_REPORT_LEN];
        hidpp20[..6].copy_from_slice(&[0x11, 0x01, 0xff, 0x0d, 0x15, 0x09]);
        let hidpp20 = Message::parse(&hidpp20);
        let (Some(hidpp10), Some(hidpp20)) = (hidpp10, hidpp20) else {
            panic!("both error reports parse");
        };
        assert_eq!(
            answer(&hidpp10, 0xff, 0x0d, 0x15),
            Some(Err(Error::Receiver { code: 0x0a }))
        );
        assert_eq!(
            answer(&hidpp20, 0x01, 0x0d, 0x15),
            Some(Err(Error::Device {
                feature: 0x0d,
                function: 1,
                code: 0x09
            }))
        );
        assert_eq!(
            answer(&hidpp10, 0xff, 0x0e, 0x15),
            None,
            "another request's error"
        );
        assert_eq!(
            answer(&hidpp20, 0x02, 0x0d, 0x15),
            None,
            "another device's error"
        );
    }

    #[test]
    fn errors_read_with_their_documented_reason() {
        let rejected = Error::Device {
            feature: 0x07,
            function: 6,
            code: 0x02,
        };
        assert_eq!(
            rejected.to_string(),
            "the mouse rejected that request (invalid argument; feature index 0x07, function 6)"
        );
        assert!(
            Error::Receiver { code: 0x0a }
                .to_string()
                .contains("HID++ 1.0: request unavailable")
        );
        assert!(
            Error::Device {
                feature: 0,
                function: 0,
                code: 0x7f
            }
            .to_string()
            .contains("HID++ 2.0 error 0x7f"),
            "an unknown code still names itself"
        );
    }
}
