//! Assignments as JSON in another mouse app's `hostButtons` shape, so its setups carry over.

use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use serde::{Deserialize, Serialize};

use crate::Scrolling;
use serde_json::{Map, Value, json};

/// An app by name and executable, the way profiles and scrolling settings name it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct App {
    pub name: String,
    pub path: String,
    /// macOS's bundle id, which stays when the app moves or updates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle: Option<String>,
}

impl App {
    /// The same app, by bundle id when both have one, else by executable.
    pub fn is(&self, other: &App) -> bool {
        match (&self.bundle, &other.bundle) {
            (Some(mine), Some(theirs)) => mine == theirs,
            _ => self.path == other.path,
        }
    }
}

use crate::{
    action::{Action, MouseButton, ScrollDirection, SystemAction},
    binding::{Back, Binding, Direction, Gesture, Latch, Swipe},
    command::Command,
};

/// A settle longer than this would swallow deliberate flicks rather than one wheel spin.
const MAX_SETTLE: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Config {
    pub version: u32,
    /// Assignments per device id (`"ASUS:ProArt Mouse MD301"`), keyed by the control's
    /// bit in its report, written as a decimal string.
    pub devices: BTreeMap<String, Map<String, Value>>,
    /// Applies to every mouse wheel: macOS does not say which mouse a scroll came from.
    #[serde(default, skip_serializing_if = "Scrolling::is_default")]
    pub scrolling: Scrolling,
    /// Controls that work differently while an app is in front.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub apps: Vec<AppProfile>,
    /// Mice whose own memory Musubi may change (`DeviceInfo::memory`), by device id, as the
    /// person agreed when first binding such a control.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub mouse_memory: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AppProfile {
    /// The app's executable when added: the profile's own name in these settings.
    pub path: String,
    pub name: String,
    /// The bundle id it matches first, so a moved or updated app keeps its profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle: Option<String>,
    /// More apps that share the profile, such as every browser.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<App>,
    /// The profile's own name, given once it serves more than its first app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Per device id and control bit, as in `Config::devices`: an assignment for this app,
    /// or `null` for the control's own job here, whatever every other app does.
    pub devices: BTreeMap<String, Map<String, Value>>,
}

impl AppProfile {
    /// What the profile is called: its own name, or its first app's.
    pub fn label(&self) -> &str {
        self.title.as_deref().unwrap_or(&self.name)
    }

    /// Every app the profile is for: the one it was made for first.
    pub fn members(&self) -> impl Iterator<Item = App> + '_ {
        std::iter::once(App {
            name: self.name.clone(),
            path: self.path.clone(),
            bundle: self.bundle.clone(),
        })
        .chain(self.also.iter().cloned())
    }
}

/// What a control does in one app, next to what it does everywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InApp {
    /// As in every other app.
    Same,
    /// The control's own job, as if Musubi had no assignment for it.
    Own,
    Bound(Binding),
}

impl Config {
    pub fn app(&self, path: &str) -> Option<&AppProfile> {
        self.apps.iter().find(|app| app.path == path)
    }

    /// The profile for an app in front: by its bundle id, else by its executable.
    pub fn profile_for(&self, front: &App) -> Option<&AppProfile> {
        let bundled = |app: &App| app.bundle.is_some() && app.bundle == front.bundle;
        self.apps
            .iter()
            .find(|profile| profile.members().any(|app| bundled(&app)))
            .or_else(|| {
                self.apps
                    .iter()
                    .find(|profile| profile.members().any(|app| app.path == front.path))
            })
    }

    /// Adds `app` to the profile named by `path`, unless some profile has it already.
    pub fn add_to(&mut self, path: &str, app: &App) {
        if self
            .apps
            .iter()
            .any(|profile| profile.members().any(|member| member.is(app)))
        {
            return;
        }
        if let Some(profile) = self.apps.iter_mut().find(|profile| profile.path == path) {
            profile.also.push(app.clone());
        }
    }

    /// Takes `app` out of the profile named by `path`; the app it was made for stays.
    pub fn remove_from(&mut self, path: &str, app: &App) {
        if let Some(profile) = self.apps.iter_mut().find(|profile| profile.path == path) {
            profile.also.retain(|member| !member.is(app));
        }
    }

    pub fn rename(&mut self, path: &str, name: &str) {
        let name = name.trim();
        if let Some(profile) = self.apps.iter_mut().find(|profile| profile.path == path) {
            profile.title = (!name.is_empty() && name != profile.name).then(|| name.to_owned());
        }
    }

    /// A device's bindings while `app` is in front: every app's, changed by the app's own.
    pub fn bindings_in(&self, device: &str, app: Option<&str>) -> BTreeMap<u16, Binding> {
        let mut bindings = self.bindings(device);
        let changes = app
            .and_then(|path| self.app(path))
            .and_then(|app| app.devices.get(device));
        for (bit, value) in changes.into_iter().flatten() {
            let Some(bit) = bit.parse::<u16>().ok().filter(|bit| bit.count_ones() == 1) else {
                continue;
            };
            if value.is_null() {
                bindings.remove(&bit);
            } else if let Some(binding) = parse_binding(value) {
                bindings.insert(bit, binding);
            }
        }
        bindings
    }

    pub fn in_app(&self, app: &str, device: &str, bit: u16) -> InApp {
        let value = self
            .app(app)
            .and_then(|app| app.devices.get(device))
            .and_then(|controls| controls.get(&bit.to_string()));
        match value {
            None => InApp::Same,
            Some(Value::Null) => InApp::Own,
            Some(value) => parse_binding(value).map_or(InApp::Same, InApp::Bound),
        }
    }

    /// Lists `app` with its own profile, changing nothing yet; its index in `apps`.
    pub fn add_app(&mut self, app: &App) -> usize {
        if let Some(index) = self.apps.iter().position(|listed| listed.path == app.path) {
            return index;
        }
        self.apps.push(AppProfile {
            path: app.path.clone(),
            name: app.name.clone(),
            bundle: app.bundle.clone(),
            also: Vec::new(),
            title: None,
            devices: BTreeMap::new(),
        });
        self.apps.len() - 1
    }

    pub fn remove_app(&mut self, path: &str) {
        self.apps.retain(|app| app.path != path);
    }

    /// Sets what a control does in `app`, listing the app when it is not yet.
    pub fn set_in_app(&mut self, app: &App, device: &str, bit: u16, what: InApp) {
        let index = self.add_app(app);
        let controls = self.apps[index]
            .devices
            .entry(device.to_owned())
            .or_default();
        match what {
            InApp::Same => {
                controls.remove(&bit.to_string());
            }
            InApp::Own => {
                controls.insert(bit.to_string(), Value::Null);
            }
            InApp::Bound(binding) => {
                controls.insert(bit.to_string(), binding_json(&binding));
            }
        }
    }

    pub fn bindings(&self, device: &str) -> BTreeMap<u16, Binding> {
        let Some(controls) = self.devices.get(device) else {
            return BTreeMap::new();
        };
        controls
            .iter()
            .filter_map(|(bit, binding)| Some((bit.parse().ok()?, parse_binding(binding)?)))
            .filter(|(bit, _): &(u16, Binding)| bit.count_ones() == 1)
            .collect()
    }

    /// Which of `bits` `device` binds for every app or in some app's profile.
    pub fn bound_anywhere(&self, device: &str, bits: u16) -> u16 {
        std::iter::once(None)
            .chain(self.apps.iter().map(|app| Some(app.path.as_str())))
            .flat_map(|app| self.bindings_in(device, app).into_keys())
            .fold(0, |bound, bit| bound | bit)
            & bits
    }

    /// Unbinds `bits` of `device` for every app, and in every app's profile, and takes back
    /// the leave to change its memory: what restoring the mouse's memory does to the settings.
    pub fn forget_memory(&mut self, device: &str, bits: u16) {
        let keys: Vec<String> = (0..16)
            .map(|shift| 1u16 << shift)
            .filter(|bit| bits & bit != 0)
            .map(|bit| bit.to_string())
            .collect();
        let maps = self.devices.get_mut(device).into_iter().chain(
            self.apps
                .iter_mut()
                .filter_map(|app| app.devices.get_mut(device)),
        );
        for controls in maps {
            for key in &keys {
                controls.remove(key);
            }
        }
        self.mouse_memory.remove(device);
    }

    /// Assigns `binding` to the control at `bit`, or gives the control back to the mouse.
    pub fn set_binding(&mut self, device: &str, bit: u16, binding: Option<&Binding>) {
        let controls = self.devices.entry(device.to_owned()).or_default();
        match binding {
            Some(binding) => {
                controls.insert(bit.to_string(), binding_json(binding));
            }
            None => {
                controls.remove(&bit.to_string());
            }
        }
    }
}

pub fn parse_action(value: &Value) -> Option<Action> {
    if let Some(command) = value.get("command") {
        return Command::from_id(command.as_str()?).map(Action::Command);
    }
    if let Some(action) = value.get("system") {
        return SystemAction::from_id(action.as_str()?).map(Action::System);
    }
    if let Some(direction) = value.get("scroll") {
        return Some(Action::Scroll(match direction.as_str()? {
            "up" => ScrollDirection::Up,
            "down" => ScrollDirection::Down,
            "left" => ScrollDirection::Left,
            "right" => ScrollDirection::Right,
            _ => return None,
        }));
    }
    if let Some(button) = value.get("button") {
        return match button.as_str()? {
            "middle" => Some(Action::Click(MouseButton::Middle)),
            "back" => Some(Action::Click(MouseButton::Back)),
            "forward" => Some(Action::Click(MouseButton::Forward)),
            _ => None,
        };
    }
    if let Some(usage) = value.get("consumer") {
        return Some(Action::Media(u16::try_from(usage.as_u64()?).ok()?));
    }
    let usage = u8::try_from(value.get("key")?.as_u64()?).ok()?;
    let modifiers = u8::try_from(value.get("modifiers").map_or(Some(0), Value::as_u64)?).ok()?;
    (modifiers <= 0x0f).then_some(Action::Key { usage, modifiers })
}

pub fn parse_binding(value: &Value) -> Option<Binding> {
    let Some(gesture) = value.get("gesture") else {
        let action = parse_action(value)?;
        return Some(match value.get("settleMs") {
            None => Binding::Hold(action),
            Some(ms) => Binding::Settle {
                action,
                settle: Duration::from_millis(ms.as_u64()?).min(MAX_SETTLE),
            },
        });
    };
    let mut parsed = Gesture::new(gesture.get("tap").map(parse_action).transpose_some()?);
    if let Some(step) = gesture.get("step") {
        parsed = parsed.with_step(u16::try_from(step.as_u64()?).ok()?);
    }
    if let Some(steps) = gesture.get("steps") {
        for direction in Direction::ALL {
            if let Some(step) = steps.get(direction.name()) {
                let step = u16::try_from(step.as_u64()?).ok()?;
                parsed = parsed.with_own_step(direction, Some(step));
            }
        }
    }
    if let Some(follow) = gesture.get("follow") {
        parsed = parsed.with_follow(follow.as_bool()?);
    }
    if let Some(diagonals) = gesture.get("diagonals") {
        parsed = parsed.with_diagonals(diagonals.as_bool()?);
    }
    if let Some(latch) = gesture.get("latch") {
        parsed = parsed.with_latch(match latch.as_str()? {
            "tap" => Latch::Tap,
            "long-press" => Latch::LongPress,
            _ => return None,
        });
    }
    for direction in Direction::ALL {
        if let Some(swipe) = gesture.get(direction.name()) {
            let flag = |name: &str| swipe.get(name).and_then(Value::as_bool).unwrap_or(false);
            let (repeat, hold) = (flag("repeat"), flag("hold"));
            parsed = parsed.with_swipe(
                direction,
                Swipe {
                    action: parse_action(swipe)?,
                    repeat,
                    hold,
                    back: match swipe.get("back") {
                        None => None,
                        Some(Value::String(again)) if again == "again" => Some(Back::Again),
                        Some(action) => Some(Back::Action(parse_action(action)?)),
                    },
                },
            );
        }
    }
    (!parsed.is_empty()).then_some(Binding::Gesture(parsed))
}

pub fn action_json(action: &Action) -> Value {
    match *action {
        Action::Key { usage, modifiers } => json!({"key": usage, "modifiers": modifiers}),
        Action::Media(usage) => json!({"consumer": usage}),
        Action::System(action) => json!({"system": action.id()}),
        Action::Command(command) => json!({"command": command.id()}),
        Action::Scroll(direction) => json!({"scroll": match direction {
            ScrollDirection::Up => "up",
            ScrollDirection::Down => "down",
            ScrollDirection::Left => "left",
            ScrollDirection::Right => "right",
        }}),
        Action::Click(MouseButton::Middle) => json!({"button": "middle"}),
        Action::Click(MouseButton::Back) => json!({"button": "back"}),
        Action::Click(MouseButton::Forward) => json!({"button": "forward"}),
    }
}

/// The reverse of `parse_binding`.
pub fn binding_json(binding: &Binding) -> Value {
    match binding {
        Binding::Hold(action) => action_json(action),
        Binding::Settle { action, settle } => {
            let mut value = action_json(action);
            value["settleMs"] = json!(u64::try_from(settle.as_millis()).unwrap_or(u64::MAX));
            value
        }
        Binding::Gesture(gesture) => {
            let mut map = Map::new();
            if let Some(tap) = &gesture.tap {
                map.insert("tap".into(), action_json(tap));
            }
            for direction in Direction::ALL {
                if let Some(swipe) = gesture.swipe(direction) {
                    let mut value = action_json(&swipe.action);
                    if swipe.repeat {
                        value["repeat"] = json!(true);
                    }
                    if swipe.hold {
                        value["hold"] = json!(true);
                    }
                    match swipe.back {
                        None => {}
                        Some(Back::Again) => value["back"] = json!("again"),
                        Some(Back::Action(action)) => value["back"] = action_json(&action),
                    }
                    map.insert(direction.name().into(), value);
                }
            }
            if gesture.step != Gesture::STEP {
                map.insert("step".into(), json!(gesture.step));
            }
            let steps: Map<String, Value> = Direction::ALL
                .into_iter()
                .filter_map(|towards| {
                    let step = gesture.own_step(towards)?;
                    Some((towards.name().to_owned(), json!(step)))
                })
                .collect();
            if !steps.is_empty() {
                map.insert("steps".into(), Value::Object(steps));
            }
            if !gesture.follow {
                map.insert("follow".into(), json!(false));
            }
            if gesture.diagonals {
                map.insert("diagonals".into(), json!(true));
            }
            match gesture.latch {
                Latch::Held => {}
                Latch::Tap => drop(map.insert("latch".into(), json!("tap"))),
                Latch::LongPress => drop(map.insert("latch".into(), json!("long-press"))),
            }
            json!({"gesture": map})
        }
    }
}

/// `Some(None)` for a missing value, `None` for one that does not parse, so a bad tap
/// rejects the whole gesture instead of silently dropping it.
trait TransposeSome<T> {
    fn transpose_some(self) -> Option<Option<T>>;
}

impl<T> TransposeSome<T> for Option<Option<T>> {
    fn transpose_some(self) -> Option<Option<T>> {
        match self {
            None => Some(None),
            Some(None) => None,
            Some(Some(value)) => Some(Some(value)),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const VOLUME_UP: Action = Action::Media(0xe9);
    const PLAY: Action = Action::Media(0xcd);

    #[test]
    fn plain_settled_and_gesture_bindings_parse() {
        assert_eq!(
            parse_binding(&json!({"key": 69, "modifiers": 5})),
            Some(Binding::Hold(Action::Key {
                usage: 69,
                modifiers: 5
            }))
        );
        assert_eq!(
            parse_binding(&json!({"key": 69, "modifiers": 5, "settleMs": 300})),
            Some(Binding::Settle {
                action: Action::Key {
                    usage: 69,
                    modifiers: 5
                },
                settle: Duration::from_millis(300)
            })
        );
        assert_eq!(
            parse_binding(&json!({"button": "back"})),
            Some(Binding::Hold(Action::Click(MouseButton::Back)))
        );
        assert_eq!(
            parse_binding(
                &json!({"gesture": {"tap": {"consumer": 205}, "up": {"consumer": 233, "repeat": true}}})
            ),
            Some(Binding::Gesture(Gesture::new(Some(PLAY)).with_swipe(
                Direction::Up,
                Swipe {
                    action: VOLUME_UP,
                    repeat: true,
                    hold: false,
                    back: None,
                }
            )))
        );
    }

    #[test]
    fn bindings_round_trip_through_json() {
        let bindings = [
            Binding::Hold(Action::Key {
                usage: 69,
                modifiers: 5,
            }),
            Binding::Settle {
                action: Action::Click(MouseButton::Forward),
                settle: Duration::from_millis(300),
            },
            Binding::Gesture(Gesture::new(Some(PLAY)).with_swipe(
                Direction::Up,
                Swipe {
                    action: VOLUME_UP,
                    repeat: true,
                    hold: false,
                    back: None,
                },
            )),
        ];
        for binding in bindings {
            assert_eq!(parse_binding(&binding_json(&binding)), Some(binding));
        }
    }

    #[test]
    fn setting_and_clearing_a_binding_edits_the_device() {
        let mut config = Config::default();
        config.set_binding("ASUS:ProArt Mouse MD301", 32, Some(&Binding::Hold(PLAY)));
        assert_eq!(
            config.bindings("ASUS:ProArt Mouse MD301").get(&32),
            Some(&Binding::Hold(PLAY))
        );
        config.set_binding("ASUS:ProArt Mouse MD301", 32, None);
        assert!(config.bindings("ASUS:ProArt Mouse MD301").is_empty());
    }

    #[test]
    fn an_apps_profile_changes_only_its_own_controls_and_can_give_one_back() {
        const DEVICE: &str = "ASUS:ProArt Mouse MD301";
        let figma = App {
            name: "Figma".into(),
            path: "/Applications/Figma.app/Contents/MacOS/Figma".into(),
            bundle: Some("com.figma.Desktop".into()),
        };
        let play = Binding::Hold(Action::Media(0xcd));
        let zoom = Binding::Hold(Action::Command(Command::ZoomIn));
        let mut config = Config::default();
        config.set_binding(DEVICE, 1 << 3, Some(&play));
        config.set_binding(DEVICE, 1 << 4, Some(&play));
        config.set_in_app(&figma, DEVICE, 1 << 3, InApp::Bound(zoom));
        config.set_in_app(&figma, DEVICE, 1 << 4, InApp::Own);

        let in_figma = config.bindings_in(DEVICE, Some(&figma.path));
        assert_eq!(in_figma.get(&(1 << 3)), Some(&zoom));
        assert_eq!(in_figma.get(&(1 << 4)), None, "given back to the mouse");
        assert_eq!(
            config.bindings_in(DEVICE, Some("/elsewhere")),
            config.bindings(DEVICE)
        );
        assert_eq!(config.in_app(&figma.path, DEVICE, 1 << 4), InApp::Own);
        assert_eq!(config.in_app(&figma.path, DEVICE, 1 << 5), InApp::Same);

        let saved: Config = serde_json::from_value(serde_json::to_value(&config).unwrap()).unwrap();
        assert_eq!(saved, config, "null survives saving");
        config.set_in_app(&figma, DEVICE, 1 << 3, InApp::Same);
        assert_eq!(config.in_app(&figma.path, DEVICE, 1 << 3), InApp::Same);

        let moved = App {
            path: "/Users/me/Applications/Figma.app/Contents/MacOS/Figma".into(),
            ..figma.clone()
        };
        assert_eq!(
            config.profile_for(&moved).map(|app| &app.path),
            Some(&figma.path),
            "found by its bundle id after moving"
        );
        let unbundled = App {
            bundle: None,
            ..figma
        };
        assert!(
            config.profile_for(&unbundled).is_some(),
            "or by its executable"
        );
    }

    #[test]
    fn one_profile_can_serve_several_apps_and_keeps_its_own_name() {
        let app = |name: &str, bundle: &str| App {
            name: name.into(),
            path: format!("/Applications/{name}.app/Contents/MacOS/{name}"),
            bundle: Some(bundle.into()),
        };
        let (safari, chrome) = (
            app("Safari", "com.apple.Safari"),
            app("Chrome", "com.google.Chrome"),
        );
        let mut config = Config::default();
        config.add_app(&safari);
        config.add_to(&safari.path, &chrome);
        config.add_to(&safari.path, &chrome);
        config.rename(&safari.path, "  Browsers ");
        let profile = &config.apps[0];
        assert_eq!(profile.also.len(), 1, "added once");
        assert_eq!(profile.label(), "Browsers");
        assert_eq!(
            profile.members().next().map(|app| app.name),
            Some("Safari".into())
        );
        assert_eq!(
            config.profile_for(&chrome).map(|profile| &profile.path),
            Some(&safari.path)
        );
        config.add_app(&chrome);
        assert_eq!(
            config.apps.len(),
            2,
            "listing it alone is the caller's choice"
        );
        config.remove_from(&safari.path, &chrome);
        assert!(config.apps[0].also.is_empty());
        let saved: Config = serde_json::from_value(serde_json::to_value(&config).unwrap()).unwrap();
        assert_eq!(saved, config);
    }

    #[test]
    fn a_control_bound_in_any_profile_counts_and_forgetting_unbinds_it_everywhere() {
        const DPI: u16 = 1 << 10;
        let device = "Logitech:G203";
        let mut config = Config::default();
        let app = App {
            path: "/games/poe".into(),
            name: "Path of Exile".into(),
            bundle: None,
        };
        config.add_app(&app);
        let play = Binding::Hold(Action::Media(0xcd));
        config.set_in_app(&app, device, DPI, InApp::Bound(play));
        assert_eq!(
            config.bound_anywhere(device, DPI),
            DPI,
            "bound in one app only"
        );
        config.mouse_memory.insert(device.into());
        config.forget_memory(device, DPI);
        assert_eq!(config.bound_anywhere(device, DPI), 0);
        assert!(config.mouse_memory.is_empty());
        let saved = serde_json::to_value(&config).unwrap();
        assert!(saved.get("mouse_memory").is_none(), "{saved}");
    }

    #[test]
    fn a_directions_own_step_is_saved_and_the_rest_keep_the_gestures() {
        let gesture = Gesture::new(Some(Action::Media(0xcd)))
            .with_step(150)
            .with_own_step(Direction::Right, Some(20));
        let saved = binding_json(&Binding::Gesture(gesture));
        assert_eq!(saved["gesture"]["steps"], json!({"right": 20}));
        assert_eq!(parse_binding(&saved), Some(Binding::Gesture(gesture)));
        assert_eq!(gesture.step_of(Direction::Right), 20);
        assert_eq!(gesture.step_of(Direction::Left), 150);
        let same = gesture.with_own_step(Direction::Right, None);
        let saved = binding_json(&Binding::Gesture(same));
        assert!(saved["gesture"].get("steps").is_none(), "{saved}");
    }

    #[test]
    fn a_gesture_that_stays_on_is_saved_and_one_that_does_not_is_left_out() {
        for (latch, name) in [
            (Latch::Tap, Some("tap")),
            (Latch::LongPress, Some("long-press")),
            (Latch::Held, None),
        ] {
            let gesture = Gesture::new(Some(Action::Media(0xcd))).with_latch(latch);
            let saved = binding_json(&Binding::Gesture(gesture));
            assert_eq!(
                saved["gesture"].get("latch").and_then(Value::as_str),
                name,
                "{latch:?}"
            );
            assert_eq!(parse_binding(&saved), Some(Binding::Gesture(gesture)));
        }
        let diagonal = Gesture::new(Some(Action::Media(0xcd))).with_diagonals(true);
        let saved = binding_json(&Binding::Gesture(diagonal));
        assert_eq!(saved["gesture"]["diagonals"], json!(true));
        assert_eq!(parse_binding(&saved), Some(Binding::Gesture(diagonal)));
    }

    #[test]
    fn a_held_direction_is_saved_only_when_held() {
        let value = json!({"gesture": {"up": {"key": 26, "hold": true}, "down": {"key": 22}}});
        let binding = parse_binding(&value).expect("parses");
        let Binding::Gesture(gesture) = binding else {
            panic!("a gesture");
        };
        assert!(gesture.swipe(Direction::Up).is_some_and(|swipe| swipe.hold));
        assert!(
            gesture
                .swipe(Direction::Down)
                .is_some_and(|swipe| !swipe.hold)
        );
        let saved = binding_json(&binding);
        assert_eq!(saved["gesture"]["up"]["hold"], json!(true));
        assert!(saved["gesture"]["down"].get("hold").is_none(), "{saved}");
    }

    #[test]
    fn coming_back_is_saved_as_again_or_an_action() {
        for back in [json!("again"), json!({"consumer": 205})] {
            let value = json!({"gesture": {"up": {"system": "overview", "back": back}}});
            let binding = parse_binding(&value).expect("parses");
            assert_eq!(binding_json(&binding), value);
        }
        assert_eq!(
            parse_binding(&json!({"gesture": {"up": {"consumer": 233, "back": {"key": 999}}}})),
            None,
            "a bad coming-back action rejects the gesture"
        );
    }

    #[test]
    fn system_actions_and_commands_go_by_name() {
        for value in [
            json!({"system": "nextDesktop"}),
            json!({"command": "reopenTab"}),
        ] {
            let action = parse_action(&value).expect("parses");
            assert_eq!(action_json(&action), value);
        }
        assert_eq!(parse_action(&json!({"command": "fly"})), None);
    }

    #[test]
    fn a_gestures_step_is_kept_when_set_and_left_out_when_not() {
        let set = parse_binding(&json!({"gesture": {"left": {"consumer": 182}, "step": 150}}))
            .expect("parses");
        let Binding::Gesture(gesture) = set else {
            panic!("a gesture");
        };
        assert_eq!(gesture.step, 150);
        assert_eq!(binding_json(&set)["gesture"]["step"], json!(150));
        let plain = parse_binding(&json!({"gesture": {"left": {"consumer": 182}}})).unwrap();
        assert!(binding_json(&plain)["gesture"].get("step").is_none());
        assert!(
            binding_json(&plain)["gesture"].get("follow").is_none(),
            "following is the default"
        );
        let still =
            parse_binding(&json!({"gesture": {"up": {"system": "overview"}, "follow": false}}))
                .unwrap();
        assert!(matches!(still, Binding::Gesture(gesture) if !gesture.follow));
        assert_eq!(binding_json(&still)["gesture"]["follow"], json!(false));
        let Binding::Gesture(clamped) =
            parse_binding(&json!({"gesture": {"tap": {"consumer": 205}, "step": 1}})).unwrap()
        else {
            panic!("a gesture");
        };
        assert_eq!(clamped.step, Gesture::STEP_RANGE.0);
    }

    #[test]
    fn bad_bindings_are_rejected_whole() {
        assert_eq!(
            parse_binding(&json!({"key": 999})),
            None,
            "a key is one byte"
        );
        assert_eq!(
            parse_binding(&json!({"key": 4, "modifiers": 16})),
            None,
            "four modifier bits"
        );
        assert_eq!(
            parse_binding(&json!({"button": "left"})),
            None,
            "only middle, back and forward"
        );
        assert_eq!(
            parse_binding(&json!({"gesture": {}})),
            None,
            "a gesture does something"
        );
        assert_eq!(
            parse_binding(&json!({"gesture": {"tap": {"key": 999}, "up": {"consumer": 233}}})),
            None
        );
    }

    #[test]
    fn a_long_settle_is_capped() {
        let Some(Binding::Settle { settle, .. }) =
            parse_binding(&json!({"consumer": 205, "settleMs": 60_000}))
        else {
            panic!("expected a settled binding");
        };
        assert_eq!(settle, MAX_SETTLE);
    }

    #[test]
    fn assignments_skip_bits_that_are_not_one_control() {
        let config: Config = serde_json::from_value(json!({
            "version": 1,
            "devices": {"ASUS:ProArt Mouse MD301": {
                "32": {"gesture": {"tap": {"consumer": 205}}},
                "48": {"key": 4},
                "16384": {"key": 69, "modifiers": 5, "settleMs": 300}
            }}
        }))
        .expect("a saved config");
        let bindings = config.bindings("ASUS:ProArt Mouse MD301");
        assert_eq!(bindings.keys().copied().collect::<Vec<_>>(), [32, 16384]);
        assert!(config.bindings("Some other mouse").is_empty());
    }
}
