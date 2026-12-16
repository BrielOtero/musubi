//! macOS's own shortcuts, as set in Keyboard Shortcuts: pressed the way the person set them,
//! and not at all when they turned one off, so nothing stray reaches the app in front.

use std::{path::PathBuf, process::Command};

use serde_json::Value;

/// Ids in `com.apple.symbolichotkeys`, with macOS's keys for when the person never changed
/// them: a Mac virtual key code and `CGEventFlags`.
#[derive(Clone, Copy, Debug)]
pub enum Shortcut {
    PreviousDesktop,
    NextDesktop,
    Spotlight,
}

impl Shortcut {
    fn id(self) -> u16 {
        match self {
            Shortcut::PreviousDesktop => 79,
            Shortcut::NextDesktop => 81,
            Shortcut::Spotlight => 64,
        }
    }

    fn default_keys(self) -> Keys {
        // Arrows carry the function-key flag (1 << 23) in macOS's own table.
        const CONTROL_ARROW: u64 = (1 << 18) | (1 << 23);
        match self {
            Shortcut::PreviousDesktop => Keys {
                code: 123,
                flags: CONTROL_ARROW,
            },
            Shortcut::NextDesktop => Keys {
                code: 124,
                flags: CONTROL_ARROW,
            },
            Shortcut::Spotlight => Keys {
                code: 49,
                flags: 1 << 20,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keys {
    pub code: u16,
    pub flags: u64,
}

/// The keys to press for `shortcut`, or `None` when it is turned off.
pub fn keys(shortcut: Shortcut) -> Option<Keys> {
    let file = PathBuf::from(std::env::var_os("HOME")?)
        .join("Library/Preferences/com.apple.symbolichotkeys.plist");
    let output = Command::new("/usr/bin/plutil")
        .args([
            "-extract",
            &format!("AppleSymbolicHotKeys.{}", shortcut.id()),
            "json",
            "-o",
            "-",
        ])
        .arg(file)
        .output()
        .ok()?;
    if !output.status.success() {
        return Some(shortcut.default_keys());
    }
    parse(&String::from_utf8_lossy(&output.stdout))
}

/// An entry is `{"enabled": bool, "value": {"parameters": [character, key code, flags]}}`.
fn parse(entry: &str) -> Option<Keys> {
    let entry: Value = serde_json::from_str(entry).ok()?;
    if !entry.get("enabled")?.as_bool()? {
        return None;
    }
    let parameters = entry.get("value")?.get("parameters")?.as_array()?;
    Some(Keys {
        code: u16::try_from(parameters.get(1)?.as_u64()?).ok()?,
        flags: parameters.get(2)?.as_u64()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_turned_on_gives_its_keys_and_one_turned_off_none() {
        assert_eq!(
            parse(
                r#"{"enabled":true,"value":{"type":"standard","parameters":[65535,123,8650752]}}"#
            ),
            Some(Shortcut::PreviousDesktop.default_keys())
        );
        assert_eq!(
            parse(r#"{"enabled":false,"value":{"type":"standard","parameters":[32,49,1048576]}}"#),
            None
        );
    }
}
