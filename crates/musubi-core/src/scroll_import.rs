//! Reads another scrolling app's settings so they carry over: plain preference values for its
//! switches and numbers, and JSON in data values for its hotkeys and per-app list.

use serde::Deserialize;

use crate::{AppScrolling, Feel, Hold, Scrolling};

/// The settings from `read`, which gives a preference's raw value: `true` or `false`, a
/// number, or base64 for data. `None` when the app has never saved any.
pub fn import(read: impl Fn(&str) -> Option<String>) -> Option<Scrolling> {
    let flag = |key: &str| read(key).map(|value| value == "true" || value == "1");
    let number = |key: &str| read(key).and_then(|value| value.parse::<f64>().ok());
    let json = |key: &str| read(key).and_then(|value| decode_base64(&value));
    let smooth = flag("smooth")?;
    let reverse = flag("reverse").unwrap_or(false);
    let defaults = Feel::default();
    let hold = |key: &str| {
        json(key)
            .and_then(|bytes| serde_json::from_slice::<Hotkey>(&bytes).ok())
            .map_or(Hold::None, Hotkey::hold)
    };
    let feel = Feel {
        reverse_vertical: reverse && flag("reverseVertical").unwrap_or(true),
        reverse_horizontal: reverse && flag("reverseHorizontal").unwrap_or(true),
        smooth_vertical: smooth && flag("smoothVertical").unwrap_or(true),
        smooth_horizontal: smooth && flag("smoothHorizontal").unwrap_or(true),
        step: number("step").unwrap_or(defaults.step),
        gain: number("speed").unwrap_or(defaults.gain),
        duration: number("duration").unwrap_or(defaults.duration),
        dash: hold("dash"),
        toggle: hold("toggle"),
        block: hold("block"),
    };
    let apps = json("applications")
        .and_then(|bytes| serde_json::from_slice::<Vec<ImportedApp>>(&bytes).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|app| !app.inherit)
        .map(ImportedApp::into_app)
        .collect();
    Some(Scrolling { feel, apps })
}

/// A saved hotkey: a keyboard key code, where the modifiers' codes are macOS's virtual key
/// codes (`kVK_Shift` 56 and so on, Events.h).
#[derive(Deserialize)]
struct Hotkey {
    #[serde(default)]
    code: u16,
}

impl Hotkey {
    fn hold(self) -> Hold {
        match self.code {
            56 | 60 => Hold::Shift,
            59 | 62 => Hold::Control,
            58 | 61 => Hold::Option,
            55 | 54 => Hold::Command,
            // 0 is an unset hotkey; other keys are not modifiers Musubi reads.
            _ => Hold::None,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportedApp {
    path: String,
    #[serde(default)]
    display_name: String,
    /// The listed app follows the global settings instead of its own.
    #[serde(default)]
    inherit: bool,
    scroll: Option<ImportedScroll>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportedScroll {
    #[serde(default)]
    smooth: bool,
    #[serde(default = "yes")]
    smooth_vertical: bool,
    #[serde(default = "yes")]
    smooth_horizontal: bool,
    #[serde(default)]
    reverse: bool,
    #[serde(default = "yes")]
    reverse_vertical: bool,
    #[serde(default = "yes")]
    reverse_horizontal: bool,
    step: Option<f64>,
    speed: Option<f64>,
    duration: Option<f64>,
    dash: Option<Hotkey>,
    toggle: Option<Hotkey>,
    block: Option<Hotkey>,
}

fn yes() -> bool {
    true
}

impl ImportedApp {
    fn into_app(self) -> AppScrolling {
        let name = if self.display_name.is_empty() {
            self.path
                .split_once(".app/")
                .and_then(|(bundle, _)| bundle.rsplit('/').next())
                .unwrap_or(&self.path)
                .to_owned()
        } else {
            self.display_name
        };
        let defaults = Feel::default();
        let feel = self.scroll.map(|scroll| Feel {
            reverse_vertical: scroll.reverse && scroll.reverse_vertical,
            reverse_horizontal: scroll.reverse && scroll.reverse_horizontal,
            smooth_vertical: scroll.smooth && scroll.smooth_vertical,
            smooth_horizontal: scroll.smooth && scroll.smooth_horizontal,
            step: scroll.step.unwrap_or(defaults.step),
            gain: scroll.speed.unwrap_or(defaults.gain),
            duration: scroll.duration.unwrap_or(defaults.duration),
            dash: scroll.dash.map_or(Hold::None, Hotkey::hold),
            toggle: scroll.toggle.map_or(Hold::None, Hotkey::hold),
            block: scroll.block.map_or(Hold::None, Hotkey::hold),
        });
        AppScrolling {
            path: self.path,
            name,
            feel: Some(feel.unwrap_or(defaults)),
        }
    }
}

/// Standard base64, as `plutil` prints data; `None` for anything else.
fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let mut bits: u32 = 0;
    let mut count = 0;
    let mut bytes = Vec::with_capacity(text.len() * 3 / 4);
    for character in text.bytes().filter(|byte| !byte.is_ascii_whitespace()) {
        let value = match character {
            b'A'..=b'Z' => character - b'A',
            b'a'..=b'z' => character - b'a' + 26,
            b'0'..=b'9' => character - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return None,
        };
        bits = bits << 6 | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
        }
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn base64(bytes: &[u8]) -> String {
        const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut text = String::new();
        for chunk in bytes.chunks(3) {
            let padded = [
                chunk[0],
                *chunk.get(1).unwrap_or(&0),
                *chunk.get(2).unwrap_or(&0),
            ];
            let bits =
                u32::from(padded[0]) << 16 | u32::from(padded[1]) << 8 | u32::from(padded[2]);
            for index in 0..4 {
                if index <= chunk.len() {
                    text.push(TABLE[(bits >> (18 - 6 * index) & 63) as usize] as char);
                } else {
                    text.push('=');
                }
            }
        }
        text
    }

    /// Preferences that smooth and reverse both axes, with one app set apart and Shift,
    /// Option and Command held for toggle, dash and block there.
    fn preferences() -> HashMap<&'static str, String> {
        let editor = r#"[{"displayName": "", "path": "/Applications/Editor.app/Contents/MacOS/Editor", "inherit": false, "scroll": {"reverseHorizontal": true, "block": {"code": 55, "type": "keyboard"}, "deadZone": 1, "step": 33.6, "speed": 2.7, "duration": 4.35, "reverseVertical": true, "smoothVertical": true, "reverse": true, "smoothSimTrackpad": false, "toggle": {"code": 56, "type": "keyboard"}, "smooth": true, "dash": {"code": 58, "type": "keyboard"}, "smoothHorizontal": true}}]"#;
        let unset = r#"{"type": "keyboard", "code": 0}"#;
        HashMap::from([
            ("smooth", "true".into()),
            ("smoothVertical", "true".into()),
            ("smoothHorizontal", "true".into()),
            ("reverse", "true".into()),
            ("reverseVertical", "true".into()),
            ("reverseHorizontal", "true".into()),
            ("step", "35".into()),
            ("speed", "3".into()),
            ("duration", "3.9".into()),
            ("dash", base64(unset.as_bytes())),
            ("toggle", base64(unset.as_bytes())),
            ("block", base64(unset.as_bytes())),
            ("applications", base64(editor.as_bytes())),
        ])
    }

    #[test]
    fn the_settings_come_across_with_the_per_app_list() {
        let prefs = preferences();
        let scrolling = import(|key| prefs.get(key).cloned()).expect("the app has settings");
        assert!(scrolling.feel.smooth_vertical && scrolling.feel.smooth_horizontal);
        assert!(scrolling.feel.reverse_vertical && scrolling.feel.reverse_horizontal);
        assert_eq!(
            (
                scrolling.feel.step,
                scrolling.feel.gain,
                scrolling.feel.duration
            ),
            (35.0, 3.0, 3.9)
        );
        assert_eq!(scrolling.feel.dash, Hold::None, "code 0 is unset");
        let [editor] = scrolling.apps.as_slice() else {
            panic!("one app: {:?}", scrolling.apps);
        };
        assert_eq!(editor.name, "Editor");
        let feel = editor.feel.expect("its own settings");
        assert_eq!(
            (feel.toggle, feel.dash, feel.block),
            (Hold::Shift, Hold::Option, Hold::Command)
        );
        assert_eq!((feel.step, feel.gain, feel.duration), (33.6, 2.7, 4.35));
    }

    #[test]
    fn an_app_that_never_saved_gives_nothing() {
        assert_eq!(import(|_| None), None);
    }

    #[test]
    fn base64_round_trips() {
        for text in ["", "a", "ab", "abc", "abcd", r#"{"code": 55}"#] {
            assert_eq!(
                decode_base64(&base64(text.as_bytes())).as_deref(),
                Some(text.as_bytes())
            );
        }
        assert_eq!(decode_base64("not*base64"), None);
    }
}
