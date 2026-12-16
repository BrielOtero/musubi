//! GPUI's key names as HID keyboard usages, for recording a shortcut.

pub fn usage(key: &str) -> Option<u8> {
    let bytes = key.as_bytes();
    if let [letter @ b'a'..=b'z'] = bytes {
        return Some(0x04 + (letter - b'a'));
    }
    if let [digit @ b'1'..=b'9'] = bytes {
        return Some(0x1e + (digit - b'1'));
    }
    if let Some(number) = key.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
        return match number {
            1..=12 => Some(0x3a + number - 1),
            13..=24 => Some(0x68 + number - 13),
            _ => None,
        };
    }
    Some(match key {
        "0" => 0x27,
        "enter" => 0x28,
        "escape" => 0x29,
        "backspace" => 0x2a,
        "tab" => 0x2b,
        "space" => 0x2c,
        "-" => 0x2d,
        "=" => 0x2e,
        "[" => 0x2f,
        "]" => 0x30,
        "\\" => 0x31,
        ";" => 0x33,
        "'" => 0x34,
        "`" => 0x35,
        "," => 0x36,
        "." => 0x37,
        "/" => 0x38,
        "insert" => 0x49,
        "home" => 0x4a,
        "pageup" => 0x4b,
        "delete" => 0x4c,
        "end" => 0x4d,
        "pagedown" => 0x4e,
        "right" => 0x4f,
        "left" => 0x50,
        "down" => 0x51,
        "up" => 0x52,
        _ => return None,
    })
}

/// The key and modifiers of a press as GPUI reports it: a digit or symbol with Shift comes as
/// what it types, "$" for Shift and 4, with no Shift among the modifiers.
pub fn pressed(key: &str, modifiers: u8) -> Option<(u8, u8)> {
    if let Some(usage) = usage(key) {
        return Some((usage, modifiers));
    }
    let (_, plain) = SHIFTED.iter().find(|(typed, _)| *typed == key)?;
    Some((
        usage(plain)?,
        modifiers | musubi_core::action::modifier::SHIFT,
    ))
}

/// What Shift types on a U.S. keyboard, whose key positions HID usages are.
const SHIFTED: [(&str, &str); 21] = [
    ("!", "1"),
    ("@", "2"),
    ("#", "3"),
    ("$", "4"),
    ("%", "5"),
    ("^", "6"),
    ("&", "7"),
    ("*", "8"),
    ("(", "9"),
    (")", "0"),
    ("_", "-"),
    ("+", "="),
    ("{", "["),
    ("}", "]"),
    ("|", "\\"),
    (":", ";"),
    ("\"", "'"),
    ("~", "`"),
    ("<", ","),
    (">", "."),
    ("?", "/"),
];

/// A shortcut typed out, such as "ctrl alt f11" or "cmd+shift+4".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Typed {
    /// `musubi_core::action::modifier` bits.
    pub modifiers: u8,
    pub key: Option<u8>,
    /// The last word, which names no modifier or key yet.
    pub unfinished: String,
}

/// Reads words split by spaces or `+`; the last key named wins.
pub fn parse(text: &str) -> Typed {
    let mut typed = Typed::default();
    for word in text
        .split(|character: char| character == '+' || character.is_whitespace())
        .filter(|word| !word.is_empty())
    {
        let word = word.to_lowercase();
        if let Some(bit) = modifier(&word) {
            typed.modifiers |= bit;
            typed.unfinished.clear();
        } else if let Some(usage) = usage(alias(&word)) {
            typed.key = Some(usage);
            typed.unfinished.clear();
        } else {
            typed.unfinished = word;
        }
    }
    typed
}

/// The modifier a word names, as its bit in the stored mask.
pub fn modifier(word: &str) -> Option<u8> {
    Some(match word {
        "ctrl" | "control" | "⌃" | "^" => 1,
        "shift" | "⇧" => 2,
        "alt" | "opt" | "option" | "⌥" => 4,
        "cmd" | "command" | "⌘" | "meta" | "super" => 8,
        _ => return None,
    })
}

fn alias(word: &str) -> &str {
    match word {
        "esc" => "escape",
        "return" => "enter",
        "del" => "delete",
        "pgup" => "pageup",
        "pgdn" => "pagedown",
        "←" => "left",
        "→" => "right",
        "↑" => "up",
        "↓" => "down",
        other => other,
    }
}

/// Every key the composer offers: as typed, and its usage.
pub fn all() -> Vec<(String, u8)> {
    let letters = (b'a'..=b'z').map(|letter| char::from(letter).to_string());
    let digits = (0..=9).map(|digit| digit.to_string());
    let functions = (1..=20).map(|number| format!("f{number}"));
    let named = [
        "left",
        "right",
        "up",
        "down",
        "space",
        "enter",
        "escape",
        "tab",
        "backspace",
        "delete",
        "home",
        "end",
        "pageup",
        "pagedown",
        "-",
        "=",
        "[",
        "]",
        "\\",
        ";",
        "'",
        "`",
        ",",
        ".",
        "/",
    ]
    .map(str::to_owned);
    letters
        .chain(digits)
        .chain(functions)
        .chain(named)
        .filter_map(|name| usage(&name).map(|usage| (name, usage)))
        .collect()
}

/// The keys whose typed names start with `word`, functions in order, at most `limit`.
pub fn starting_with(word: &str, limit: usize) -> Vec<(String, u8)> {
    let word = alias(word);
    all()
        .into_iter()
        .filter(|(name, _)| name.starts_with(word))
        .take(limit)
        .collect()
}

/// The `musubi_core::action::modifier` bits of the keys held.
pub fn modifiers(modifiers: &gpui::Modifiers) -> u8 {
    use musubi_core::action::modifier::{COMMAND, CONTROL, OPTION, SHIFT};
    [
        (modifiers.control, CONTROL),
        (modifiers.shift, SHIFT),
        (modifiers.alt, OPTION),
        (modifiers.platform, COMMAND),
    ]
    .into_iter()
    .filter(|(held, _)| *held)
    .fold(0, |bits, (_, bit)| bits | bit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shifted_digit_or_symbol_is_its_key_and_shift() {
        use musubi_core::action::modifier::{COMMAND, SHIFT};
        // What GPUI reports on macOS for Command, Shift and 4.
        assert_eq!(pressed("$", COMMAND), Some((0x21, COMMAND | SHIFT)));
        assert_eq!(pressed("?", COMMAND), Some((0x38, COMMAND | SHIFT)));
        assert_eq!(pressed("4", COMMAND), Some((0x21, COMMAND)));
        assert_eq!(pressed("a", COMMAND | SHIFT), Some((0x04, COMMAND | SHIFT)));
        assert_eq!(pressed("ñ", 0), None);
        for (_, plain) in SHIFTED {
            assert!(usage(plain).is_some(), "{plain}");
        }
    }

    #[test]
    fn key_names_become_usages() {
        assert_eq!(usage("a"), Some(0x04));
        assert_eq!(usage("z"), Some(0x1d));
        assert_eq!(usage("1"), Some(0x1e));
        assert_eq!(usage("0"), Some(0x27));
        assert_eq!(usage("f1"), Some(0x3a));
        assert_eq!(usage("f12"), Some(0x45));
        assert_eq!(usage("f13"), Some(0x68));
        assert_eq!(usage("left"), Some(0x50));
        assert_eq!(usage("f25"), None);
        assert_eq!(usage("shift"), None);
    }

    #[test]
    fn modifiers_follow_the_stored_mask() {
        let held = gpui::Modifiers {
            control: true,
            alt: true,
            ..Default::default()
        };
        assert_eq!(modifiers(&held), 0b0101);
    }

    #[test]
    fn a_typed_shortcut_reads_its_modifiers_and_key() {
        assert_eq!(
            parse("ctrl alt f11"),
            Typed {
                modifiers: 0b0101,
                key: Some(0x44),
                unfinished: String::new()
            }
        );
        assert_eq!(parse("Cmd+Shift+4").modifiers, 0b1010);
        assert_eq!(parse("Cmd+Shift+4").key, Some(0x21));
        assert_eq!(parse("⌥ ←").key, Some(0x50));
        let typing = parse("ctrl pa");
        assert_eq!((typing.key, typing.unfinished.as_str()), (None, "pa"));
    }

    #[test]
    fn keys_are_offered_by_how_they_start() {
        let names: Vec<String> = starting_with("f1", 20)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(names[..3], ["f1", "f10", "f11"]);
        assert!(
            starting_with("page", 5)
                .iter()
                .any(|(name, _)| name == "pageup")
        );
        assert!(
            all()
                .iter()
                .all(|(name, usage)| super::usage(name) == Some(*usage))
        );
    }
}
