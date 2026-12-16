//! The window's and menu's language from Fluent files in `locales/<tag>/musubi.ftl`; a
//! missing message falls back to the parent language, then English, so partial translations
//! show.

use std::{
    borrow::Cow,
    collections::HashMap,
    fmt::Display,
    sync::{Mutex, OnceLock},
};

use fluent_bundle::{FluentArgs, FluentResource, FluentValue, concurrent::FluentBundle};
use musubi_core::Action;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use unic_langid::LanguageIdentifier;

include!(concat!(env!("OUT_DIR"), "/locales.rs"));

/// A message, by its id in the Fluent files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Msg {
    pub id: &'static str,
    /// Its values' names in the order English uses them: `fill` takes values in that order,
    /// and each language may place them as it needs.
    pub args: &'static [&'static str],
}

/// The language chosen in Settings, saved by its tag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    /// The system's language, when Musubi speaks it; English otherwise.
    #[default]
    System,
    /// A language in `LOCALES`, by its place there.
    Locale(u16),
}

impl Language {
    pub fn all() -> Vec<Language> {
        std::iter::once(Language::System)
            .chain((0..LOCALES.len()).map(|index| Language::Locale(index as u16)))
            .collect()
    }

    /// The language's name in itself, so it can be found whatever is chosen now; `None`
    /// for the system's.
    pub fn label(self) -> Option<&'static str> {
        match self {
            Language::System => None,
            Language::Locale(index) => Lang(index).text("language-name"),
        }
    }

    pub fn resolve(self) -> Lang {
        match self {
            Language::System => {
                static SYSTEM: OnceLock<Lang> = OnceLock::new();
                *SYSTEM.get_or_init(|| negotiate(sys_locale::get_locale().as_deref()))
            }
            Language::Locale(index) => Lang(index),
        }
    }

    fn tag(self) -> &'static str {
        match self {
            Language::System => "system",
            Language::Locale(index) => LOCALES[usize::from(index)].0,
        }
    }

    /// A saved choice by tag; `english` and `spanish` read as `en-US` and `es`.
    pub fn from_tag(tag: &str) -> Self {
        let tag = match tag {
            "english" => "en-US",
            "spanish" => "es",
            other => other,
        };
        LOCALES
            .iter()
            .position(|(known, _)| known.eq_ignore_ascii_case(tag))
            .map_or(Language::System, |index| Language::Locale(index as u16))
    }
}

impl Serialize for Language {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.tag())
    }
}

impl<'de> Deserialize<'de> for Language {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Language::from_tag(&String::deserialize(deserializer)?))
    }
}

/// A language with System worked out: its place in `LOCALES`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lang(u16);

/// The language Musubi speaks closest to a locale such as `es-ES`, `es_MX.UTF-8` or
/// `en-US`: the same tag, else the same language, else English.
fn negotiate(locale: Option<&str>) -> Lang {
    let Some(tag) =
        locale.map(|locale| locale.split('.').next().unwrap_or(locale).replace('_', "-"))
    else {
        return Lang::ENGLISH;
    };
    let language = tag.split('-').next().unwrap_or_default();
    let exact = LOCALES
        .iter()
        .position(|(known, _)| known.eq_ignore_ascii_case(&tag));
    let same_language = || {
        LOCALES.iter().position(|(known, _)| {
            known
                .split('-')
                .next()
                .is_some_and(|known| known.eq_ignore_ascii_case(language))
        })
    };
    exact
        .or_else(same_language)
        .map_or(Lang::ENGLISH, |index| Lang(index as u16))
}

impl Lang {
    pub const ENGLISH: Lang = Lang(0);

    pub fn t(self, msg: Msg) -> &'static str {
        self.text(msg.id).unwrap_or(msg.id)
    }

    /// `msg` with `values` in its variables, in the order `Msg::args` names them.
    pub fn fill(self, msg: Msg, values: &[&dyn Display]) -> String {
        let mut args = FluentArgs::new();
        for (name, value) in msg.args.iter().zip(values) {
            let text = value.to_string();
            // As a number it picks a plural form and is written the language's way.
            match text.parse::<f64>() {
                Ok(number) if !text.starts_with('+') => {
                    args.set(*name, FluentValue::from(number));
                }
                _ => args.set(*name, FluentValue::from(text)),
            }
        }
        let text = self
            .format(msg.id, Some(&args))
            .map_or_else(|| msg.id.to_owned(), Cow::into_owned);
        pseudo(text)
    }

    /// Text from a table, such as a control's or an action's name, by `key` of its English.
    pub fn name(self, english: &str) -> String {
        match self.format(&key(english), None) {
            Some(text) => pseudo(text.into_owned()),
            None => english.to_owned(),
        }
    }

    /// An action's name. Shortcuts stay as they are: key names read the same everywhere.
    pub fn action(self, action: Action) -> String {
        let label = action.label();
        if matches!(action, Action::Key { .. }) {
            label
        } else {
            self.name(&label)
        }
    }

    /// The languages a message is looked for in: this one, the language it is a variant
    /// of when Musubi has that too (`es` for `es-MX`), then English.
    fn chain(self) -> Vec<usize> {
        let mine = usize::from(self.0);
        let mut chain = vec![mine];
        if let Some((language, _)) = LOCALES[mine].0.split_once('-')
            && let Some(parent) = LOCALES.iter().position(|(known, _)| *known == language)
        {
            chain.push(parent);
        }
        if !chain.contains(&0) {
            chain.push(0);
        }
        chain
    }

    fn format(self, id: &str, args: Option<&FluentArgs>) -> Option<Cow<'static, str>> {
        let bundles = bundles();
        self.chain().into_iter().find_map(|index| {
            let bundle = &bundles[index];
            let pattern = bundle.get_message(id)?.value()?;
            let mut errors = Vec::new();
            let text = bundle.format_pattern(pattern, args, &mut errors);
            if !errors.is_empty() {
                tracing::debug!(id, ?errors, "a message did not format cleanly");
            }
            Some(text)
        })
    }

    /// A message with no values, kept once so callers can hold it as `&'static str`.
    fn text(self, id: &'static str) -> Option<&'static str> {
        static KEPT: OnceLock<Mutex<HashMap<(u16, &'static str), &'static str>>> = OnceLock::new();
        let mut kept = KEPT
            .get_or_init(Mutex::default)
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(text) = kept.get(&(self.0, id)) {
            return Some(text);
        }
        let text: &'static str = match (self.format(id, None)?, pseudo_on()) {
            (Cow::Borrowed(text), false) => text,
            (text, _) => Box::leak(pseudo(text.into_owned()).into_boxed_str()),
        };
        kept.insert((self.0, id), text);
        Some(text)
    }
}

fn bundles() -> &'static [FluentBundle<FluentResource>] {
    static BUNDLES: OnceLock<Vec<FluentBundle<FluentResource>>> = OnceLock::new();
    BUNDLES.get_or_init(|| {
        LOCALES
            .iter()
            .map(|(tag, source)| {
                let resource = FluentResource::try_new((*source).to_owned()).unwrap_or_else(
                    |(resource, errors)| {
                        tracing::warn!(tag, ?errors, "a language file has errors; skipping them");
                        resource
                    },
                );
                let language: LanguageIdentifier = tag.parse().unwrap_or_default();
                let mut bundle = FluentBundle::new_concurrent(vec![language]);
                // Fluent wraps values in Unicode isolation marks for right-to-left text, which
                // the window would draw as boxes; right-to-left support turns them back on.
                bundle.set_use_isolating(false);
                if let Err(errors) = bundle.add_resource(resource) {
                    tracing::warn!(tag, ?errors, "a language file repeats messages");
                }
                bundle
            })
            .collect()
    })
}

/// The system Musubi runs on, by its own name, for text that names it.
pub fn system_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "macOS"
    } else if cfg!(windows) {
        "Windows"
    } else {
        "Linux"
    }
}

/// The id of a table's text, from its English: lowercase words joined by `-`, and past 40
/// characters its first six words and a short hash, so long sentences stay distinct.
pub fn key(english: &str) -> String {
    let mut slug = String::new();
    for character in english.chars().flat_map(char::to_lowercase) {
        if character.is_ascii_alphanumeric() {
            slug.push(character);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let mut slug = slug.trim_matches('-').to_owned();
    if slug.len() > 40 {
        let words: Vec<&str> = slug.split('-').take(6).collect();
        // FNV-1a, 32 bits, kept to its low 16.
        let hash = english.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
            (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
        });
        slug = format!("{}-{:04x}", words.join("-"), hash & 0xffff);
    }
    if !slug.starts_with(|c: char| c.is_ascii_alphabetic()) {
        slug.insert_str(0, "m-");
    }
    slug
}

/// Set `MUSUBI_PSEUDO` to see every string accented and a third longer, to find text that
/// does not fit or never went through a translation.
fn pseudo_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MUSUBI_PSEUDO").is_some())
}

fn pseudo(text: String) -> String {
    if !pseudo_on() {
        return text;
    }
    let accented: String = text
        .chars()
        .map(|character| match character {
            'a' => 'á',
            'e' => 'é',
            'i' => 'í',
            'o' => 'ö',
            'u' => 'ü',
            'c' => 'ç',
            'n' => 'ñ',
            'A' => 'Å',
            'E' => 'É',
            'O' => 'Ø',
            other => other,
        })
        .collect();
    let padding = "~".repeat(text.chars().count().div_ceil(3));
    format!("⟦{accented}{padding}⟧")
}

/// Whether English has a message for a table's text.
#[cfg(test)]
pub fn has_english(english: &str) -> bool {
    bundles()[0].has_message(&key(english))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spanish() -> Lang {
        Language::from_tag("es").resolve()
    }

    #[test]
    fn every_language_parses_and_names_only_messages_english_has() {
        let english = &bundles()[0];
        for (tag, source) in LOCALES {
            let resource = FluentResource::try_new((*source).to_owned())
                .unwrap_or_else(|(_, errors)| panic!("{tag}: {errors:?}"));
            for entry in resource.entries() {
                if let fluent_syntax::ast::Entry::Message(message) = entry {
                    assert!(
                        english.has_message(message.id.name),
                        "{tag} has {} but English does not",
                        message.id.name
                    );
                }
            }
        }
    }

    #[test]
    fn values_go_in_by_name_and_plurals_follow_each_language() {
        let english = Lang::ENGLISH;
        assert_eq!(
            english.fill(msg::BUTTONS_CHANGED, &[&1]),
            "one button changed"
        );
        assert_eq!(
            english.fill(msg::BUTTONS_CHANGED, &[&3]),
            "3 buttons changed"
        );
        assert_eq!(
            spanish().fill(msg::BUTTONS_CHANGED, &[&1]),
            "un botón cambiado"
        );
        assert_eq!(spanish().fill(msg::MINUTES_COUNT, &[&5]), "5 minutos");
        assert_eq!(
            english.fill(msg::STEP_OF_TOTAL, &[&2, &7]),
            "Step 2 of 7",
            "values in the order English names them"
        );
    }

    #[test]
    fn text_from_tables_is_found_by_its_english_and_unknown_text_shows_as_it_is() {
        assert_ne!(spanish().name("Play/pause"), "Play/pause");
        assert_eq!(spanish().name("Something new"), "Something new");
        assert_eq!(key("Play/pause"), "play-pause");
        assert!(key("A shortcut another app already uses may trigger that app").len() <= 50);
    }

    #[test]
    fn the_system_locale_picks_the_closest_language() {
        assert_eq!(negotiate(Some("es_MX.UTF-8")), spanish());
        assert_eq!(negotiate(Some("en-GB")), Lang::ENGLISH);
        assert_eq!(negotiate(Some("fr-FR")), Lang::ENGLISH);
        assert_eq!(negotiate(None), Lang::ENGLISH);
    }

    #[test]
    fn a_language_falls_back_to_english() {
        assert_eq!(spanish().chain(), vec![usize::from(spanish().0), 0]);
        assert_eq!(Lang::ENGLISH.chain(), vec![0]);
    }

    #[test]
    fn earlier_choices_still_load() {
        for (saved, tag) in [
            ("\"spanish\"", "es"),
            ("\"english\"", "en-US"),
            ("\"es\"", "es"),
            ("\"system\"", "system"),
            ("\"klingon\"", "system"),
        ] {
            let language: Language = serde_json::from_str(saved).expect("parses");
            assert_eq!(language.tag(), tag, "{saved}");
        }
    }

    #[test]
    fn each_language_names_itself() {
        let names: Vec<&str> = Language::all()
            .into_iter()
            .filter_map(Language::label)
            .collect();
        assert!(
            names.contains(&"English") && names.contains(&"Español"),
            "{names:?}"
        );
    }
}
