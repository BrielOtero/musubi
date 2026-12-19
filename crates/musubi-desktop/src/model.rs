//! What the window and the menu-bar icon show, in one place: the agent's events land
//! here, and edits go from here to the config file and to the agent.

use std::{
    collections::BTreeMap,
    path::PathBuf,
    time::{Duration, Instant},
};

use gpui::{Context, Entity, Global, WindowHandle};
use musubi_agent::{Command, Event, Handle};
use musubi_core::{Action, App, AppProfile, Binding, Config, InApp, Scrolling, Step, store};
use musubi_devices::{Change, DeviceInfo, Settings};

use crate::{
    install::{self, Staged},
    login::AtLogin,
    prefs::{self, Prefs, Saved, Setup, Updates},
    update::{self, Release, Version},
    view::MusubiWindow,
};

/// A press stays lit this long after its release: a wheel step comes and goes within one
/// report, too fast to see otherwise.
const LINGER: Duration = Duration::from_millis(350);
/// The first automatic check waits this long, so it never slows the start.
const FIRST_CHECK: Duration = Duration::from_secs(10);
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// A mouse Musubi reads, or knows and waits for, with what the window shows of it.
pub struct DeviceEntry {
    pub info: DeviceInfo,
    pub connected: bool,
    presses: Presses,
    pub mouse: MouseState,
}

impl DeviceEntry {
    fn new(info: DeviceInfo, connected: bool) -> Self {
        Self {
            info,
            connected,
            presses: Presses::default(),
            mouse: MouseState::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Changed {
    Control {
        control: String,
        device_id: String,
    },
    /// The apps with buttons of their own.
    Apps,
    Scrolling,
    /// Mice given back what Musubi wrote in their memory, and their bindings that needed it.
    MouseMemory,
}

/// How many changes undo can take back, oldest dropped first.
const UNDO_DEPTH: usize = 50;
/// Saves of the same thing this close together undo as one: a slider saves at every step
/// of a drag, which would otherwise fill the history.
const ONE_CHANGE: Duration = Duration::from_secs(1);

/// The settings as last saved, and as they were before each change since.
struct History {
    saved: Config,
    earlier: Vec<Config>,
}

impl History {
    fn new(config: &Config) -> Self {
        Self {
            saved: config.clone(),
            earlier: Vec::new(),
        }
    }

    /// Keeps the settings as they were before `now`; false when `now` changes nothing.
    fn record(&mut self, now: &Config) -> bool {
        if *now == self.saved {
            return false;
        }
        if self.earlier.len() == UNDO_DEPTH {
            self.earlier.remove(0);
        }
        let before = std::mem::replace(&mut self.saved, now.clone());
        self.earlier.push(before);
        true
    }

    /// Takes `now` as the saved settings without keeping the ones it replaces, so one undo
    /// goes back past both; false when `now` changes nothing.
    fn amend(&mut self, now: &Config) -> bool {
        if *now == self.saved {
            return false;
        }
        self.saved = now.clone();
        true
    }

    fn can_undo(&self) -> bool {
        !self.earlier.is_empty()
    }

    /// The settings as they were before the last change, now the saved ones.
    fn undo(&mut self) -> Option<Config> {
        self.saved = self.earlier.pop()?;
        Some(self.saved.clone())
    }
}

pub struct Model {
    /// Every mouse known: those Musubi supports, waiting or connected, any mouse read
    /// through the system, and others found while running.
    pub devices: Vec<DeviceEntry>,
    /// `musubi_platform::any_mouse_controls`, set by `set_detected`.
    detected: Option<u16>,
    /// The one the window shows and edits.
    pub selected: usize,
    /// A device chosen from the menu bar, for the window to show when it next draws.
    pub shown_from_menu: std::cell::Cell<Option<usize>>,
    /// Started beside another app that already acts on the mouse: report, don't act.
    pub dry_run: bool,
    /// Whether the system lets Musubi press keys; without it, actions do nothing.
    pub allowed: bool,
    pub last_action: Option<String>,
    /// How many actions the buttons have set off, and the last one.
    fired: (u64, Option<Action>),
    pub save_error: Option<String>,
    /// The settings file could not be read at the start; it stays where it is, to be mended,
    /// until the first change sets it aside.
    pub config_unreadable: bool,
    /// The name an unreadable settings file was just kept under, until the next change.
    pub config_kept: Option<String>,
    /// The saved choices: theme, language, both sidebars and how far the first steps have come.
    pub prefs: Prefs,
    /// Kept beside `prefs` in their file (`prefs::Saved`).
    last_version: String,
    /// `prefs::Started::unreadable`, until a choice in Settings writes the file.
    pub prefs_unreadable: bool,
    pub window: Option<WindowHandle<MusubiWindow>>,
    /// The Settings window, while one is open.
    pub settings_window: Option<WindowHandle<MusubiWindow>>,
    /// Whether the Settings window shows the onigiri: there is one in all, so the main window
    /// then has none.
    pub onigiri_in_settings: bool,
    /// Whether the opening is playing, whose mark lands in the main window once it is over.
    pub opening_playing: bool,
    /// Whether the system opens Musubi at login, as last read from it.
    pub open_at_login: AtLogin,
    pub update_state: UpdateState,
    /// The newer version Settings has shown, so the sidebar stops pointing at it.
    update_seen: Option<Version>,
    /// The newer version whose card in the sidebar was closed.
    offer_closed: Option<Version>,
    /// Counts checks, so an answer that arrives after a newer check or a change of channel
    /// is dropped.
    update_check: u64,
    /// When the last check started, for automatic checks to keep their spacing.
    checked_at: Option<Instant>,
    /// The version this start was updated from, until the window takes it to say so.
    pub updated_from: std::cell::Cell<Option<String>>,
    config: Config,
    history: History,
    /// What each change that undo can take back was about, and when; newest last.
    changes: Vec<(Changed, Instant)>,
    /// The app whose profile the agent follows now, by executable.
    in_use: Option<String>,
    config_path: PathBuf,
    prefs_path: PathBuf,
    agent: Handle,
}

pub struct AppModel(pub Entity<Model>);

impl Global for AppModel {}

impl Model {
    pub fn new(
        config: Config,
        config_path: PathBuf,
        agent: Handle,
        dry_run: bool,
        allowed: bool,
    ) -> Self {
        let prefs_path = prefs::path(&config_path);
        let started = prefs::start(
            &prefs_path,
            update::running(),
            update::pretended_last_version(),
            update::version_pretended(),
        );
        let history = History::new(&config);
        Self {
            detected: musubi_platform::any_mouse_controls(),
            devices: musubi_devices::catalog()
                .into_iter()
                .map(|info| DeviceEntry::new(info, false))
                .chain([DeviceEntry::new(musubi_devices::any_mouse(), false)])
                .collect(),
            selected: 0,
            shown_from_menu: std::cell::Cell::new(None),
            dry_run,
            allowed,
            last_action: None,
            fired: (0, None),
            save_error: None,
            config_unreadable: false,
            config_kept: None,
            prefs: started.prefs,
            last_version: started.last_version,
            prefs_unreadable: started.unreadable,
            window: None,
            settings_window: None,
            onigiri_in_settings: false,
            opening_playing: false,
            open_at_login: crate::login::state(),
            update_state: UpdateState::Idle,
            update_seen: None,
            offer_closed: None,
            update_check: 0,
            checked_at: None,
            updated_from: std::cell::Cell::new(started.updated_from),
            config,
            history,
            changes: Vec::new(),
            in_use: None,
            prefs_path,
            config_path,
            agent,
        }
    }

    /// The device whose buttons the window shows and edits.
    pub fn current(&self) -> &DeviceInfo {
        &self.entry().info
    }

    pub fn entry(&self) -> &DeviceEntry {
        &self.devices[self.selected.min(self.devices.len() - 1)]
    }

    /// The controls to show, narrowed only for any mouse (`any_mouse_shown`); `None` shows all.
    pub fn shown(&self) -> Option<u16> {
        (self.current().id == musubi_devices::ANY_MOUSE)
            .then(|| any_mouse_shown(self.detected, self.prefs.any_mouse_seen, &self.config))
    }

    pub fn reports_controls(&self) -> bool {
        self.detected.is_some()
    }

    #[cfg(not(target_os = "macos"))]
    pub fn set_detected(&mut self, now: Option<u16>, cx: &mut Context<Self>) {
        // A failed answer keeps the last one: it fails while a mouse is plugged in, the
        // moment its controls matter most.
        let Some(now) = now else {
            return;
        };
        let now = Some(now);
        if now != self.detected {
            self.detected = now;
            cx.notify();
        }
    }

    /// Keeps any mouse's controls pressed for the first time, so they stay shown.
    fn learn(&mut self, mask: u16, cx: &mut Context<Self>) {
        let seen = self.prefs.any_mouse_seen | (mask & musubi_core::any_mouse::CONTROLS);
        if seen != self.prefs.any_mouse_seen {
            self.prefs.any_mouse_seen = seen;
            if !self.prefs_unreadable {
                self.save_prefs();
            }
            cx.notify();
        }
    }

    /// Whether the sidebar and the menu list `entry`.
    pub fn listed(&self, entry: &DeviceEntry) -> bool {
        listed(entry, &self.config)
    }

    /// Moves the window off a device the sidebar no longer lists, as when Any mouse leaves
    /// with its last mouse, to the first one it does.
    fn keep_selection_listed(&mut self) {
        if self.listed(self.entry()) {
            return;
        }
        if let Some(index) = self.devices.iter().position(|entry| self.listed(entry)) {
            self.selected = index;
        }
    }

    fn entry_by(&mut self, id: &str) -> Option<&mut DeviceEntry> {
        self.devices.iter_mut().find(|entry| entry.info.id == id)
    }

    /// Picks a device from the menu bar: the window shows its page.
    pub fn show_device(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.devices.len() {
            self.selected = index;
            self.shown_from_menu.set(Some(index));
            cx.notify();
        }
    }

    pub fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.devices.len() && index != self.selected {
            self.selected = index;
            cx.notify();
        }
    }

    pub fn bit(&self, control: &str) -> Option<u16> {
        self.current()
            .controls
            .iter()
            .find(|candidate| candidate.name == control)
            .map(|candidate| candidate.bit)
    }

    pub fn is_step(&self, control: &str) -> bool {
        self.current()
            .controls
            .iter()
            .any(|candidate| candidate.name == control && candidate.step)
    }

    /// Held down right now, without the moment a press lingers on screen.
    pub fn held(&self, bit: u16) -> bool {
        self.entry().presses.held & bit != 0
    }

    pub fn pressed(&self, bit: u16) -> bool {
        self.entry().presses.pressed(bit, Instant::now())
    }

    pub fn apply(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Connected(device) => {
                crate::layout::note_models(&device.id, &device.models);
                match self.entry_by(&device.id) {
                    Some(entry) => {
                        entry.info = device;
                        entry.connected = true;
                    }
                    None => self.devices.push(DeviceEntry::new(device, true)),
                }
                self.keep_selection_listed();
            }
            Event::Disconnected(device) => {
                if let Some(entry) = self.entry_by(&device) {
                    entry.connected = false;
                    entry.presses.clear();
                    entry.mouse.disconnected();
                }
                self.keep_selection_listed();
            }
            Event::Settings(device, settings) => {
                if let Some(entry) = self.entry_by(&device) {
                    entry.mouse.received(settings);
                }
            }
            Event::SettingsFailed(device, error) => {
                if let Some(entry) = self.entry_by(&device) {
                    entry.mouse.failed(error);
                }
            }
            Event::ProfileInUse(app) => self.in_use = app,
            Event::Buttons(device, mask) => {
                if device == musubi_devices::ANY_MOUSE {
                    self.learn(mask, cx);
                }
                let Some(entry) = self.entry_by(&device) else {
                    return;
                };
                if entry.presses.update(mask, Instant::now()) {
                    cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(LINGER + Duration::from_millis(20))
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            if let Some(entry) = this.entry_by(&device) {
                                entry.presses.expire(Instant::now());
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                }
            }
            Event::Step {
                step: Step::Press(action),
                ..
            } => self.note(action),
            Event::Step {
                step: Step::Glide(frame),
                ..
            } => match frame.finished() {
                Some(action) => self.note(action),
                None => return,
            },
            Event::Step { .. } => return,
        }
        cx.notify();
    }

    fn note(&mut self, action: Action) {
        self.last_action = Some(action.label());
        self.fired = (self.fired.0 + 1, Some(action));
    }

    pub fn fired(&self) -> (u64, Option<Action>) {
        self.fired
    }

    /// The mouse one of whose buttons is held now, if it is not the one shown.
    pub fn pressing(&self) -> Option<usize> {
        let index = self.devices.iter().position(|entry| {
            entry.presses.held != 0 && entry.info.id != musubi_devices::ANY_MOUSE
        })?;
        (index != self.selected).then_some(index)
    }

    /// The bindings shown while setting `app`, or every app.
    pub fn bindings_in(&self, app: Option<&str>) -> BTreeMap<u16, Binding> {
        self.config.bindings_in(&self.current().id, app)
    }

    /// A listed mouse's bindings in Every app, by the mouse's id.
    pub fn bindings_of(&self, device: &str) -> BTreeMap<u16, Binding> {
        self.config.bindings(device)
    }

    pub fn apps(&self) -> &[AppProfile] {
        &self.config.apps
    }

    /// How many of this mouse's controls `app` changes.
    pub fn changes_in(&self, app: &str) -> usize {
        self.config
            .app(app)
            .and_then(|app| app.devices.get(&self.current().id))
            .map_or(0, |controls| controls.len())
    }

    pub fn every_app(&self, control: &str) -> Option<Binding> {
        let bit = self.bit(control)?;
        self.config.bindings(&self.current().id).get(&bit).copied()
    }

    /// The name of the app whose profile the buttons follow now, if any.
    pub fn in_use(&self) -> Option<&str> {
        self.in_use_profile().map(AppProfile::label)
    }

    /// The app profile the buttons follow now, if any.
    pub fn in_use_profile(&self) -> Option<&AppProfile> {
        self.config.app(self.in_use.as_deref()?)
    }

    pub fn add_to(&mut self, profile: &str, app: &App, cx: &mut Context<Self>) {
        self.config.add_to(profile, app);
        self.save_config(Changed::Apps);
        cx.notify();
    }

    pub fn remove_from(&mut self, profile: &str, app: &App, cx: &mut Context<Self>) {
        self.config.remove_from(profile, app);
        self.save_config(Changed::Apps);
        cx.notify();
    }

    pub fn rename(&mut self, profile: &str, name: &str, cx: &mut Context<Self>) {
        self.config.rename(profile, name);
        self.save_config(Changed::Apps);
        cx.notify();
    }

    pub fn in_app(&self, app: &str, control: &str) -> InApp {
        self.bit(control).map_or(InApp::Same, |bit| {
            self.config.in_app(app, &self.current().id, bit)
        })
    }

    pub fn set_in_app(&mut self, app: &App, control: &str, what: InApp, cx: &mut Context<Self>) {
        let Some(bit) = self.bit(control) else {
            return;
        };
        let id = self.current().id.clone();
        self.config.set_in_app(app, &id, bit, what);
        self.save_config(self.control_change(control));
        cx.notify();
    }

    pub fn add_app(&mut self, app: &App, cx: &mut Context<Self>) {
        self.config.add_app(app);
        self.save_config(Changed::Apps);
        cx.notify();
    }

    pub fn remove_app(&mut self, path: &str, cx: &mut Context<Self>) {
        self.config.remove_app(path);
        self.save_config(Changed::Apps);
        cx.notify();
    }

    /// Saves the change and hands it to the agent, which acts on it from the next press.
    pub fn set_binding(&mut self, control: &str, binding: Option<Binding>, cx: &mut Context<Self>) {
        let Some(bit) = self.bit(control) else {
            return;
        };
        let id = self.current().id.clone();
        self.config.set_binding(&id, bit, binding.as_ref());
        self.save_config(self.control_change(control));
        cx.notify();
    }

    /// Whether the person let Musubi change `device`'s own memory.
    pub fn memory_allowed(&self, device: &str) -> bool {
        self.config.mouse_memory.contains(device)
    }

    /// Lets Musubi change `device`'s own memory, as the person agreed.
    pub fn allow_mouse_memory(&mut self, device: &str) {
        if self.config.mouse_memory.insert(device.to_owned()) {
            self.write_config();
        }
    }

    /// Gives `device` back what Musubi wrote in its memory, unbinding the controls that need
    /// it everywhere so nothing writes it again.
    pub fn restore_memory(&mut self, device: &str, cx: &mut Context<Self>) {
        self.forget_memory(device);
        self.save_config(Changed::MouseMemory);
        cx.notify();
    }

    /// `restore_memory` for every mouse connected, and the leave taken back for every mouse.
    pub fn restore_every_memory(&mut self, cx: &mut Context<Self>) {
        let connected: Vec<String> = self
            .devices
            .iter()
            .filter(|entry| entry.connected)
            .map(|entry| entry.info.id.clone())
            .collect();
        for device in connected {
            self.forget_memory(&device);
        }
        self.config.mouse_memory.clear();
        self.save_config(Changed::MouseMemory);
        cx.notify();
    }

    fn forget_memory(&mut self, device: &str) {
        let Some(memory) = self.entry_by(device).map(|entry| entry.info.memory) else {
            return;
        };
        self.config
            .forget_memory(device, memory.needs | memory.written);
        self.agent.send(Command::ChangeDevice(
            device.to_owned(),
            Change::RestoreMemory,
        ));
    }

    /// Sends a change to the mouse, which saves it and reads it back.
    pub fn change_device(&mut self, change: Change, cx: &mut Context<Self>) {
        self.change_device_of(self.current().id.clone(), change, cx);
    }

    pub fn change_device_of(&mut self, id: String, change: Change, cx: &mut Context<Self>) {
        if let Some(entry) = self.entry_by(&id) {
            entry.mouse.changing();
        }
        self.agent.send(Command::ChangeDevice(id, change));
        cx.notify();
    }

    pub fn read_device(&mut self) {
        self.agent
            .send(Command::ReadDevice(self.current().id.clone()));
    }

    pub fn scrolling(&self) -> Scrolling {
        self.config.scrolling.clone()
    }

    pub fn set_scrolling(&mut self, scrolling: Scrolling, cx: &mut Context<Self>) {
        self.config.scrolling = scrolling;
        self.save_config(Changed::Scrolling);
        cx.notify();
    }

    fn save_config(&mut self, what: Changed) {
        let continues = self
            .changes
            .last()
            .is_some_and(|(last, at)| *last == what && at.elapsed() < ONE_CHANGE);
        if continues {
            if self.history.amend(&self.config)
                && let Some((_, at)) = self.changes.last_mut()
            {
                *at = Instant::now();
            }
        } else if self.history.record(&self.config) {
            if self.changes.len() == UNDO_DEPTH {
                self.changes.remove(0);
            }
            self.changes.push((what, Instant::now()));
        }
        self.write_config();
    }

    pub fn changes(&self) -> &[(Changed, Instant)] {
        &self.changes
    }

    fn control_change(&self, control: &str) -> Changed {
        Changed::Control {
            control: control.to_owned(),
            device_id: self.current().id.clone(),
        }
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    /// Puts the settings back as they were before the last change, and hands them to the
    /// agent at once.
    pub fn undo(&mut self, cx: &mut Context<Self>) {
        let Some(before) = self.history.undo() else {
            return;
        };
        self.config = before;
        self.changes.pop();
        self.write_config();
        cx.notify();
    }

    fn write_config(&mut self) {
        self.save_error = self.save().err().map(|error| format!("{error:#}"));
        if let Some(error) = &self.save_error {
            tracing::warn!(%error, "could not save the settings");
        }
        self.agent.send(Command::SetConfig(self.config.clone()));
    }

    fn save(&mut self) -> anyhow::Result<()> {
        self.config_kept = None;
        if self.config_unreadable {
            self.config_kept = store::set_aside(&self.config_path)?;
            self.config_unreadable = false;
        }
        store::save(&self.config_path, &self.config)
    }

    /// Applies a choice made in Settings at once, and keeps it for the next start.
    pub fn set_prefs(&mut self, prefs: Prefs, cx: &mut Context<Self>) {
        let downloads_on = prefs.download_pictures && !self.prefs.download_pictures;
        self.prefs = prefs;
        self.save_prefs();
        if downloads_on {
            crate::renders::recheck();
        }
        cx.notify();
    }

    /// Starts a first time here at the first of the first steps, with no round gone through;
    /// any later time stays as it is.
    pub fn take_first_opening(&mut self, cx: &mut Context<Self>) {
        if self.prefs.setup == Setup::New {
            self.set_prefs(
                Prefs {
                    setup: Setup::Step(0),
                    steps_round: 0,
                    ..self.prefs
                },
                cx,
            );
        }
    }

    /// Puts the window at the first steps due here: those of a newer round than this computer
    /// went through, past the rice when the opening plays, since it makes the onigiri.
    pub fn take_steps_due(&mut self, opening: bool, cx: &mut Context<Self>) {
        let due = match self.prefs.setup {
            Setup::Done => crate::view::first_step_due(self.prefs.steps_round),
            Setup::Step(step) if opening => Some(crate::view::after_opening(step)),
            _ => None,
        };
        if let Some(step) = due {
            self.set_setup(Setup::Step(step), cx);
        }
    }

    /// Ends the first steps: none of this version's show here again.
    pub fn finish_steps(&mut self, cx: &mut Context<Self>) {
        self.set_prefs(
            Prefs {
                setup: Setup::Done,
                steps_round: crate::view::STEPS_ROUND,
                ..self.prefs
            },
            cx,
        );
    }

    /// As on the first day: the opening plays and the first steps show the next time the window
    /// opens.
    pub fn welcome_again(&mut self, cx: &mut Context<Self>) {
        self.set_prefs(
            Prefs {
                setup: Setup::New,
                opening_seen: false,
                ..self.prefs
            },
            cx,
        );
    }

    pub fn saw_opening(&mut self, cx: &mut Context<Self>) {
        if !self.prefs.opening_seen {
            self.set_prefs(
                Prefs {
                    opening_seen: true,
                    ..self.prefs
                },
                cx,
            );
        }
    }

    pub fn set_setup(&mut self, setup: Setup, cx: &mut Context<Self>) {
        if self.prefs.setup != setup {
            self.set_prefs(
                Prefs {
                    setup,
                    ..self.prefs
                },
                cx,
            );
        }
    }

    fn save_prefs(&mut self) {
        let saved = Saved {
            prefs: self.prefs,
            last_version: self.last_version.clone(),
        };
        if self.prefs_unreadable {
            match store::set_aside(&self.prefs_path) {
                Ok(kept) => tracing::info!(?kept, "kept the appearance that could not be read"),
                Err(error) => {
                    tracing::warn!("did not save the appearance: {error:#}");
                    return;
                }
            }
            self.prefs_unreadable = false;
        }
        if let Err(error) = prefs::save(&self.prefs_path, &saved) {
            tracing::warn!("could not save the appearance: {error:#}");
        }
    }

    /// Takes the update choices from Settings. A new channel forgets what the other one said.
    pub fn set_updates(&mut self, updates: Updates, cx: &mut Context<Self>) {
        let before = self.prefs.updates;
        self.set_prefs(
            Prefs {
                updates,
                ..self.prefs
            },
            cx,
        );
        if updates.channel != before.channel {
            self.update_check += 1;
            self.update_state = UpdateState::Idle;
            self.check_for_updates(cx);
        }
    }

    /// Asks the channel's feed for a newer version, off the thread that draws. One already
    /// on offer stays on offer meanwhile.
    pub fn check_for_updates(&mut self, cx: &mut Context<Self>) {
        self.update_check += 1;
        let check = self.update_check;
        let channel = self.prefs.updates.channel;
        if !matches!(self.update_state, UpdateState::Available(..)) {
            self.update_state = UpdateState::Checking;
        }
        self.checked_at = Some(Instant::now());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let answer = cx
                .background_executor()
                .spawn(async move { update::check(channel) })
                .await;
            let _ = this.update(cx, |model, cx| {
                if model.update_check != check {
                    return;
                }
                model.take_answer(answer, cx);
            });
        })
        .detach();
    }

    fn take_answer(&mut self, answer: anyhow::Result<Option<Release>>, cx: &mut Context<Self>) {
        let on_offer = match &self.update_state {
            UpdateState::Available(release, delivery) => Some((release.version, delivery)),
            _ => None,
        };
        if matches!(on_offer, Some((_, Delivery::Installing))) {
            return;
        }
        match answer {
            Ok(Some(release)) => {
                let on_its_way = on_offer.is_some_and(|(version, delivery)| {
                    version == release.version
                        && matches!(delivery, Delivery::Downloading | Delivery::Ready(_))
                });
                if !on_its_way {
                    tracing::info!(version = %release.version, "a newer version is out");
                    self.deliver(release, cx);
                }
            }
            Ok(None) => {
                tracing::info!("no newer version");
                self.update_state = UpdateState::UpToDate;
            }
            Err(error) => {
                tracing::warn!("could not check for updates: {error:#}");
                if on_offer.is_none() {
                    self.update_state = UpdateState::Failed;
                }
            }
        }
        cx.notify();
    }

    /// Downloads and unpacks `release` in the background where Musubi can replace itself;
    /// elsewhere, or when that fails, it is left to be downloaded by hand.
    fn deliver(&mut self, release: Release, cx: &mut Context<Self>) {
        let version = release.version;
        let Some(asset) = release.asset().cloned().filter(|_| install::possible()) else {
            self.update_state = UpdateState::Available(release, Delivery::ByHand);
            return;
        };
        self.update_state = UpdateState::Available(release, Delivery::Downloading);
        cx.spawn(async move |this, cx| {
            let staged = cx
                .background_executor()
                .spawn(async move { install::prepare(&asset) })
                .await;
            let _ = this.update(cx, |model, cx| {
                let UpdateState::Available(release, delivery @ Delivery::Downloading) =
                    &mut model.update_state
                else {
                    return;
                };
                if release.version != version {
                    return;
                }
                *delivery = match staged {
                    Ok(staged) => {
                        tracing::info!(%version, "the update is ready to install");
                        Delivery::Ready(staged)
                    }
                    Err(error) => {
                        tracing::warn!(%version, "could not prepare the update: {error:#}");
                        Delivery::ByHand
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }

    /// Puts the update that is ready in this Musubi's place, and opens it.
    pub fn install_update(&mut self, cx: &mut Context<Self>) {
        let UpdateState::Available(_, delivery @ Delivery::Ready(_)) = &mut self.update_state
        else {
            return;
        };
        let Delivery::Ready(staged) = std::mem::replace(delivery, Delivery::Installing) else {
            return;
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let placed = cx
                .background_executor()
                .spawn(async move { staged.put_in_place() })
                .await;
            let _ = this.update(cx, |model, cx| {
                if let Err(error) = placed.and_then(|()| install::restart(cx)) {
                    tracing::warn!("could not install the update: {error:#}");
                    if let UpdateState::Available(_, delivery) = &mut model.update_state {
                        *delivery = Delivery::Failed;
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The newer version the sidebar's card offers: one ready to install or to be downloaded
    /// by hand, until its card is closed.
    pub fn offer(&self) -> Option<(&Release, &Delivery)> {
        match &self.update_state {
            UpdateState::Available(release, delivery)
                if *delivery != Delivery::Downloading
                    && self.offer_closed != Some(release.version) =>
            {
                Some((release, delivery))
            }
            _ => None,
        }
    }

    pub fn close_offer(&mut self, cx: &mut Context<Self>) {
        self.offer_closed = self.offer().map(|(release, _)| release.version);
        cx.notify();
    }

    /// Checks soon after Musubi starts, then every `CHECK_EVERY`.
    pub fn watch_for_updates(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FIRST_CHECK).await;
            // Left until now: just after an update, Windows may still be closing the old one.
            cx.background_executor()
                .spawn(async { install::clean() })
                .await;
            while let Ok(wait) = this.update(cx, |model, cx| model.check_if_due(cx)) {
                cx.background_executor().timer(wait).await;
            }
        })
        .detach();
    }

    /// Checks when a check is due; how long until the next may be.
    fn check_if_due(&mut self, cx: &mut Context<Self>) -> Duration {
        let due = due_in(self.checked_at, Instant::now());
        if due.is_zero() {
            self.check_for_updates(cx);
            CHECK_EVERY
        } else {
            due
        }
    }

    /// Shows an update state without asking the feed, for a scene's screenshot.
    #[cfg(debug_assertions)]
    pub fn show_update_state(&mut self, state: UpdateState, cx: &mut Context<Self>) {
        self.update_check += 1;
        self.update_state = state;
        self.checked_at = Some(Instant::now());
        cx.notify();
    }

    /// A newer version waits that Settings has not shown since it was found.
    pub fn update_waiting(&self) -> bool {
        matches!(&self.update_state, UpdateState::Available(release, delivery)
            if *delivery != Delivery::Downloading && self.update_seen != Some(release.version))
    }

    pub fn set_opening_playing(&mut self, playing: bool, cx: &mut Context<Self>) {
        if self.opening_playing != playing {
            self.opening_playing = playing;
            cx.notify();
        }
    }

    pub fn hold_onigiri_in_settings(&mut self, held: bool, cx: &mut Context<Self>) {
        if self.onigiri_in_settings != held {
            self.onigiri_in_settings = held;
            cx.notify();
        }
    }

    /// Settings is showing the version on offer, if any.
    pub fn saw_update(&mut self, cx: &mut Context<Self>) {
        if let UpdateState::Available(release, delivery) = &self.update_state
            && *delivery != Delivery::Downloading
            && self.update_seen != Some(release.version)
        {
            self.update_seen = Some(release.version);
            cx.notify();
        }
    }

    /// Reads again whether the system opens Musubi at login, which its own settings can change.
    pub fn read_open_at_login(&mut self, cx: &mut Context<Self>) {
        let now = crate::login::state();
        if now != self.open_at_login {
            self.open_at_login = now;
            cx.notify();
        }
    }

    pub fn set_open_at_login(&mut self, on: bool, cx: &mut Context<Self>) {
        if let Err(error) = crate::login::set(on) {
            tracing::warn!(%error, on, "could not change opening at login");
        }
        self.open_at_login = crate::login::state();
        cx.notify();
    }
}

/// Where the check for a newer Musubi stands, for About and updates in Settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum UpdateState {
    /// Not asked yet on this channel.
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(Release, Delivery),
    Failed,
}

/// How far a newer version has come.
#[derive(Clone, Debug, PartialEq)]
pub enum Delivery {
    Downloading,
    Ready(Staged),
    Installing,
    /// Not for Musubi to install here: the person downloads it.
    ByHand,
    /// It could not be put in place, and is left to the person too.
    Failed,
}

/// How long until an automatic check is due, after one started at `last`.
fn due_in(last: Option<Instant>, now: Instant) -> Duration {
    last.map_or(Duration::ZERO, |at| {
        CHECK_EVERY.saturating_sub(now.saturating_duration_since(at))
    })
}

/// Which controls to light: those held, and those let go, for a moment after.
#[derive(Debug, Default)]
struct Presses {
    held: u16,
    linger: BTreeMap<u16, Instant>,
}

impl Presses {
    /// Takes the controls held now; true when one was let go, so a redraw is due once
    /// its moment ends.
    fn update(&mut self, mask: u16, now: Instant) -> bool {
        let released = self.held & !mask;
        for bit in (0..16)
            .map(|index| 1u16 << index)
            .filter(|bit| released & bit != 0)
        {
            self.linger.insert(bit, now + LINGER);
        }
        self.held = mask;
        released != 0
    }

    fn pressed(&self, bit: u16, now: Instant) -> bool {
        self.held & bit != 0 || self.linger.get(&bit).is_some_and(|until| *until > now)
    }

    fn expire(&mut self, now: Instant) {
        self.linger.retain(|_, until| *until > now);
    }

    fn clear(&mut self) {
        self.held = 0;
        self.linger.clear();
    }
}

/// The mouse's own settings as the window knows them.
#[derive(Debug, Default)]
pub struct MouseState {
    /// As last read; `None` until the first read answers.
    pub settings: Option<Settings>,
    /// A change sent to the mouse and not answered yet.
    pub busy: bool,
    /// Why the last change did not go through.
    pub error: Option<String>,
    /// Why the mouse could not be read, shown until a read answers.
    pub read_error: Option<String>,
}

impl MouseState {
    fn changing(&mut self) {
        self.busy = true;
        self.error = None;
    }

    fn received(&mut self, settings: Settings) {
        self.settings = Some(settings);
        self.busy = false;
        self.error = None;
        self.read_error = None;
    }

    /// A failure answers the change when one is waiting, and otherwise a read.
    fn failed(&mut self, error: String) {
        if self.busy {
            self.busy = false;
            self.error = Some(error);
        } else {
            self.read_error = Some(error);
        }
    }

    fn disconnected(&mut self) {
        self.settings = None;
        self.busy = false;
    }
}

/// Middle on every mouse, then what the mice report or were seen to press, and any control
/// with an assignment in any profile, so a setup never disappears.
fn any_mouse_shown(detected: Option<u16>, seen: u16, config: &Config) -> u16 {
    let bound = std::iter::once(&config.devices)
        .chain(config.apps.iter().map(|app| &app.devices))
        .filter_map(|devices| devices.get(musubi_devices::ANY_MOUSE))
        .flat_map(|controls| controls.keys())
        .filter_map(|bit| bit.parse::<u16>().ok())
        .fold(0, |all, bit| all | bit);
    // Where the system cannot tell which controls the mice have (macOS), every one is shown:
    // a control with nothing set never reaches the window, so it could not be learned.
    let known = detected.unwrap_or(musubi_core::any_mouse::CONTROLS);
    musubi_core::any_mouse::MIDDLE | known | seen | bound
}

/// A connected device, or one set up before that is asleep or unplugged now, so a supported
/// mouse nobody here owns stays out. Any mouse comes and goes with the mice it reads.
fn listed(entry: &DeviceEntry, config: &Config) -> bool {
    let id = &entry.info.id;
    entry.connected
        || (id != musubi_devices::ANY_MOUSE
            && (config.devices.contains_key(id)
                || config.apps.iter().any(|app| app.devices.contains_key(id))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_automatic_check_is_due_at_once_then_every_few_hours() {
        let now = Instant::now();
        assert_eq!(due_in(None, now), Duration::ZERO, "never checked");
        assert_eq!(due_in(Some(now), now), CHECK_EVERY);
        assert_eq!(due_in(Some(now), now + CHECK_EVERY / 2), CHECK_EVERY / 2);
        assert_eq!(due_in(Some(now), now + CHECK_EVERY * 2), Duration::ZERO);
    }

    #[test]
    fn undo_takes_changes_back_newest_first_and_skips_saves_that_change_nothing() {
        let scrolled = |speed| {
            let mut config = Config::default();
            config.scrolling.feel.gain = speed;
            config
        };
        let mut history = History::new(&scrolled(1.0));
        assert!(!history.record(&scrolled(1.0)), "nothing changed");
        assert!(!history.can_undo());
        assert!(history.record(&scrolled(2.0)));
        assert!(history.record(&scrolled(3.0)));
        assert_eq!(history.undo(), Some(scrolled(2.0)));
        assert_eq!(history.undo(), Some(scrolled(1.0)));
        assert_eq!(history.undo(), None);
        assert!(history.record(&scrolled(4.0)), "a change after undoing");
        assert_eq!(history.undo(), Some(scrolled(1.0)));
    }

    #[test]
    fn an_amended_change_undoes_with_the_one_it_continues() {
        let scrolled = |speed| {
            let mut config = Config::default();
            config.scrolling.feel.gain = speed;
            config
        };
        let mut history = History::new(&scrolled(1.0));
        assert!(history.record(&scrolled(2.0)));
        assert!(history.amend(&scrolled(3.0)));
        assert!(!history.amend(&scrolled(3.0)), "nothing changed");
        assert_eq!(
            history.undo(),
            Some(scrolled(1.0)),
            "one undo for the whole drag"
        );
        assert_eq!(history.undo(), None);
    }

    #[test]
    fn undo_forgets_the_oldest_change_past_its_depth() {
        let mut history = History::new(&Config::default());
        for step in 1..=UNDO_DEPTH + 5 {
            let mut config = Config::default();
            config.scrolling.feel.gain = step as f64;
            history.record(&config);
        }
        let mut undone = 0;
        while history.undo().is_some() {
            undone += 1;
        }
        assert_eq!(undone, UNDO_DEPTH);
        assert_eq!(
            history.saved.scrolling.feel.gain, 5.0,
            "the five oldest are gone"
        );
    }

    #[test]
    fn any_mouse_shows_middle_what_is_detected_or_pressed_and_what_is_set_up() {
        use musubi_core::any_mouse::{BACK, BUTTON_7, FORWARD, MIDDLE, WHEEL_LEFT};
        let mut config = Config::default();
        assert_eq!(
            any_mouse_shown(Some(0), 0, &config),
            MIDDLE,
            "a plain mouse"
        );
        assert_eq!(
            any_mouse_shown(Some(BACK | FORWARD), 0, &config),
            MIDDLE | BACK | FORWARD
        );
        assert_eq!(
            any_mouse_shown(Some(0), WHEEL_LEFT, &config),
            MIDDLE | WHEEL_LEFT,
            "pressed"
        );
        assert_eq!(
            any_mouse_shown(None, 0, &config),
            musubi_core::any_mouse::CONTROLS,
            "every control where the system cannot tell"
        );
        config.devices.insert(
            musubi_devices::ANY_MOUSE.to_owned(),
            [(BUTTON_7.to_string(), serde_json::json!({"key": 4}))]
                .into_iter()
                .collect(),
        );
        assert_eq!(
            any_mouse_shown(Some(0), 0, &config),
            MIDDLE | BUTTON_7,
            "set up before"
        );
    }

    #[test]
    fn a_supported_mouse_is_listed_once_connected_or_set_up_here() {
        let md301 = musubi_devices::catalog().remove(0);
        let mut config = Config::default();
        let waiting = DeviceEntry::new(md301.clone(), false);
        assert!(!listed(&waiting, &config), "never connected or set up here");
        assert!(listed(&DeviceEntry::new(md301.clone(), true), &config));
        config.devices.insert(md301.id.clone(), Default::default());
        assert!(listed(&waiting, &config), "set up before, asleep now");

        let mut for_an_app = Config::default();
        for_an_app.apps.push(AppProfile {
            path: "/usr/bin/editor".into(),
            name: "Editor".into(),
            bundle: None,
            also: Vec::new(),
            title: None,
            devices: [(md301.id.clone(), Default::default())].into(),
        });
        assert!(listed(&waiting, &for_an_app), "set up for one app only");

        let any = DeviceEntry::new(musubi_devices::any_mouse(), false);
        config
            .devices
            .insert(any.info.id.clone(), Default::default());
        assert!(
            !listed(&any, &config),
            "Any mouse only while it reads a mouse"
        );
    }

    const DPI: u16 = 1 << 5;
    const BACK: u16 = 1 << 3;

    fn settings(polling_hz: u16) -> Settings {
        Settings {
            dpi_presets: vec![1200, 1600, 2400],
            active_preset: 1,
            polling_hz,
            debounce_ms: Some(12),
            profile: 1,
            battery: None,
            sleep: None,
            bindings: Vec::new(),
            wheel: None,
        }
    }

    #[test]
    fn a_held_control_lights_until_a_moment_after_it_is_let_go() {
        let start = Instant::now();
        let mut presses = Presses::default();
        assert!(!presses.update(DPI, start), "a press needs no later redraw");
        assert!(presses.pressed(DPI, start));
        assert!(presses.update(0, start), "a release does");
        assert!(
            presses.pressed(DPI, start + LINGER / 2),
            "still lit just after"
        );
        assert!(
            !presses.pressed(DPI, start + LINGER),
            "dark once the moment ends"
        );
    }

    #[test]
    fn a_wheel_step_shows_although_it_comes_and_goes_at_once() {
        let start = Instant::now();
        let mut presses = Presses::default();
        presses.update(DPI, start);
        presses.update(0, start);
        presses.expire(start + LINGER / 2);
        assert!(
            presses.pressed(DPI, start + LINGER / 2),
            "not expired early"
        );
        presses.expire(start + LINGER);
        assert!(!presses.pressed(DPI, start + LINGER));
    }

    #[test]
    fn controls_light_on_their_own() {
        let start = Instant::now();
        let mut presses = Presses::default();
        presses.update(DPI | BACK, start);
        presses.update(BACK, start);
        assert!(presses.pressed(BACK, start + LINGER * 2), "still held");
        assert!(!presses.pressed(DPI, start + LINGER * 2));
    }

    #[test]
    fn losing_the_mouse_darkens_everything() {
        let start = Instant::now();
        let mut presses = Presses::default();
        presses.update(DPI, start);
        presses.update(BACK, start);
        presses.clear();
        assert!(!presses.pressed(DPI, start) && !presses.pressed(BACK, start));
    }

    #[test]
    fn a_failure_during_a_change_belongs_to_the_change() {
        let mut mouse = MouseState::default();
        mouse.received(settings(1000));
        mouse.changing();
        assert!(mouse.busy);
        mouse.failed("the change was sent but not confirmed".into());
        assert!(!mouse.busy);
        assert_eq!(
            mouse.error.as_deref(),
            Some("the change was sent but not confirmed")
        );
        assert_eq!(mouse.read_error, None, "not shown as a failed read");
        assert_eq!(
            mouse.settings,
            Some(settings(1000)),
            "the last good read stays"
        );
    }

    #[test]
    fn a_failure_with_no_change_waiting_is_a_failed_read() {
        let mut mouse = MouseState::default();
        mouse.failed("asleep".into());
        assert_eq!(mouse.read_error.as_deref(), Some("asleep"));
        assert_eq!(mouse.error, None, "not shown as \"Not changed\"");
    }

    #[test]
    fn new_settings_clear_both_failures() {
        let mut mouse = MouseState::default();
        mouse.failed("asleep".into());
        mouse.changing();
        mouse.failed("refused".into());
        mouse.received(settings(500));
        assert_eq!(
            (mouse.error, mouse.read_error, mouse.busy),
            (None, None, false)
        );
        assert_eq!(
            mouse.settings.map(|settings| settings.polling_hz),
            Some(500)
        );
    }

    #[test]
    fn losing_the_mouse_forgets_its_settings_and_any_change_in_flight() {
        let mut mouse = MouseState::default();
        mouse.received(settings(1000));
        mouse.changing();
        mouse.disconnected();
        assert_eq!(mouse.settings, None);
        assert!(!mouse.busy);
    }
}
