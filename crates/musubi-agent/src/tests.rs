//! The agent loop driven as the mouse and the window drive it, with a host that records
//! what would reach the system instead of pressing anything.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use musubi_core::{
    Action, App, Binding, Config, Direction, Gesture, InApp, Latch, MouseButton, Point, Scrolling,
    Step, Swipe,
};
use musubi_devices::{Change, DeviceError, DeviceEvent, DeviceInfo, Settings};

use crate::{Command, Event, Host, Input, Options, run};

const PLAY_PAUSE: Action = Action::Media(0xcd);
const VOLUME_UP: Action = Action::Media(0xe9);
const SPACE_NEXT: Action = Action::Key {
    usage: 0x45,
    modifiers: 1 | 4,
};
const BACK: u16 = 1 << 3;
const DPI: u16 = 1 << 5;
const SIDE_WHEEL_UP: u16 = 1 << 14;

#[derive(Clone, Debug, PartialEq)]
enum Call {
    /// A device's controls bound while Musubi acts on it, or `None` when it hands them back.
    Bound(String, Option<u16>),
    Execute(Step),
    Scrolling(Scrolling),
    Read(String),
    Change(String, Change),
}

#[derive(Default)]
struct Recorder {
    calls: Mutex<Vec<Call>>,
    pointer: Mutex<Option<Point>>,
    front: Mutex<Option<App>>,
    glides: std::sync::atomic::AtomicBool,
    refused: std::sync::atomic::AtomicBool,
    /// How often the loop has asked for the pointer, and the count when it was last moved.
    asked: AtomicUsize,
    moved_at: Mutex<Option<usize>>,
    /// How many of `Agent::settle`'s marks the loop has reached.
    reached: AtomicUsize,
}

/// A device no test has: reading it marks how far the loop has got.
const MARK: &str = "Test:mark";
/// A busy computer may take this long over what usually takes a millisecond.
const PATIENCE: Duration = Duration::from_secs(10);

impl Recorder {
    fn record(&self, call: Call) {
        self.calls.lock().unwrap().push(call);
    }

    fn move_to(&self, point: Point) {
        *self.pointer.lock().unwrap() = Some(point);
        *self.moved_at.lock().unwrap() = Some(self.asked.load(Ordering::SeqCst));
    }

    fn set_front(&self, app: Option<App>) {
        *self.front.lock().unwrap() = app;
    }
}

impl Host for Recorder {
    fn execute(&self, step: Step) {
        self.record(Call::Execute(step));
    }

    fn pointer(&self) -> Option<Point> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        *self.pointer.lock().unwrap()
    }

    fn set_scrolling(&self, scrolling: Scrolling) {
        self.record(Call::Scrolling(scrolling));
    }

    fn front_app(&self) -> Option<App> {
        self.front.lock().unwrap().clone()
    }

    fn bind(&self, device: &str, bound: Option<u16>) {
        self.record(Call::Bound(device.to_owned(), bound));
    }

    fn bind_system(&self, device: &str, bound: Option<u16>) {
        self.record(Call::Bound(device.to_owned(), bound));
    }

    fn read_settings(&self, device: &str) {
        if device == MARK {
            self.reached.fetch_add(1, Ordering::SeqCst);
            return;
        }
        self.record(Call::Read(device.to_owned()));
    }

    fn change_settings(&self, device: &str, change: Change) {
        self.record(Call::Change(device.to_owned(), change));
    }

    fn leave_to_own_protocol(&self, _products: &std::collections::BTreeSet<(u16, u16)>) {}

    fn allowed(&self) -> bool {
        !self.refused.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn glides(&self) -> bool {
        self.glides.load(std::sync::atomic::Ordering::Relaxed)
    }
}

fn md301() -> DeviceInfo {
    musubi_devices::catalog().remove(0)
}

fn config(bindings: &[(u16, Binding)]) -> Config {
    let mut config = Config::default();
    for (bit, binding) in bindings {
        config.set_binding(&md301().id, *bit, Some(binding));
    }
    config
}

fn gesture() -> Binding {
    Binding::Gesture(Gesture::new(Some(PLAY_PAUSE)).with_swipe(
        Direction::Up,
        Swipe {
            action: VOLUME_UP,
            repeat: false,
            hold: false,
            back: None,
        },
    ))
}

/// A running agent loop, fed by `send` and stopped by `finish`.
struct Agent {
    inputs: mpsc::Sender<Input>,
    host: Arc<Recorder>,
    events: Arc<Mutex<Vec<Event>>>,
    thread: thread::JoinHandle<()>,
}

impl Agent {
    fn start(config: Config, options: Options) -> Self {
        Self::start_on(config, options, false)
    }

    /// On a system that animates views as they follow the movement, or not.
    fn start_on(config: Config, options: Options, glides: bool) -> Self {
        let host = Recorder::default();
        host.glides
            .store(glides, std::sync::atomic::Ordering::Relaxed);
        Self::start_with(config, options, host)
    }

    fn start_with(config: Config, options: Options, host: Recorder) -> Self {
        let (inputs, receiver) = mpsc::channel();
        let host = Arc::new(host);
        host.move_to((500.0, 500.0));
        host.moved_at.lock().unwrap().take();
        let events = Arc::new(Mutex::new(Vec::new()));
        let (loop_host, loop_events) = (host.clone(), events.clone());
        let thread = thread::spawn(move || {
            run(config, options, &receiver, &*loop_host, &|event| {
                loop_events.lock().unwrap().push(event);
            });
        });
        let agent = Self {
            inputs,
            host,
            events,
            thread,
        };
        agent.device(DeviceEvent::Connected(md301()));
        agent
    }

    fn device(&self, event: DeviceEvent) {
        self.inputs.send(Input::Device(event)).unwrap();
    }

    fn command(&self, command: Command) {
        self.inputs.send(Input::Command(command)).unwrap();
    }

    /// Another app comes forward, and the system says so.
    fn bring_to_front(&self, path: &str) {
        self.switch(Some(App {
            name: "App".into(),
            path: path.to_owned(),
            bundle: None,
        }));
    }

    /// Musubi's own window comes forward, which the host reports as no app.
    fn bring_musubi_to_front(&self) {
        self.switch(None);
    }

    fn switch(&self, app: Option<App>) {
        self.host.set_front(app.clone());
        self.inputs.send(Input::Front(app)).unwrap();
        self.wait(20);
    }

    fn press(&self, mask: u16) {
        self.device(DeviceEvent::Buttons(md301().id, mask));
        self.wait(30);
    }

    /// Lets this much time pass, then waits for the loop to catch up with it.
    fn wait(&self, milliseconds: u64) {
        thread::sleep(Duration::from_millis(milliseconds));
        self.settle();
    }

    /// Waits until the loop has handled all it was sent and followed the pointer's last move.
    fn settle(&self) {
        if let Some(from) = self.host.moved_at.lock().unwrap().take() {
            // Asked once for a press already sent, once for the move, and once after it. With no
            // control held the loop does not ask, so this gives up soon.
            let started = Instant::now();
            while self.host.asked.load(Ordering::SeqCst) < from + 3
                && started.elapsed() < Duration::from_secs(1)
            {
                thread::sleep(Duration::from_millis(1));
            }
        }
        let next = self.host.reached.load(Ordering::SeqCst) + 1;
        self.command(Command::ReadDevice(MARK.to_owned()));
        let started = Instant::now();
        while self.host.reached.load(Ordering::SeqCst) < next {
            assert!(started.elapsed() < PATIENCE, "the loop is stuck");
            thread::sleep(Duration::from_millis(1));
        }
    }

    /// Stops the loop and returns what the window saw and what reached the system.
    fn finish(self) -> (Vec<Event>, Vec<Call>) {
        self.wait(30);
        drop(self.inputs);
        self.thread.join().unwrap();
        let events = self.events.lock().unwrap().clone();
        let calls = self.host.calls.lock().unwrap().clone();
        (events, calls)
    }
}

fn steps(events: &[Event]) -> Vec<(Step, bool)> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Step { step, carried_out } => Some((*step, *carried_out)),
            _ => None,
        })
        .collect()
}

fn executed(calls: &[Call]) -> Vec<Step> {
    calls
        .iter()
        .filter_map(|call| match call {
            Call::Execute(step) => Some(*step),
            _ => None,
        })
        .collect()
}

#[test]
fn no_control_is_taken_until_musubi_may_press_keys() {
    let host = Recorder::default();
    host.refused
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let config = config(&[(DPI, gesture())]);
    let agent = Agent::start_with(config.clone(), Options::default(), host);
    agent.command(Command::SetConfig(config));
    agent.wait(30);
    let bound = |agent: &Agent| {
        let calls = agent.host.calls.lock().unwrap();
        calls
            .iter()
            .filter(|call| matches!(call, Call::Bound(_, Some(_))))
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(bound(&agent), []);
    agent
        .host
        .refused
        .store(false, std::sync::atomic::Ordering::Relaxed);
    agent.press(0);
    assert_eq!(bound(&agent), [Call::Bound(md301().id, Some(DPI))]);
    agent.finish();
}

#[test]
fn scrolling_is_adjusted_once_musubi_may() {
    let host = Recorder::default();
    host.refused
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let mut config = Config::default();
    config.scrolling.feel.smooth_vertical = true;
    let agent = Agent::start_with(config.clone(), Options::default(), host);
    agent.wait(30);
    let asked = |agent: &Agent| {
        let calls = agent.host.calls.lock().unwrap();
        calls
            .iter()
            .filter(|call| matches!(call, Call::Scrolling(_)))
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(asked(&agent), [], "macOS would refuse it");
    agent
        .host
        .refused
        .store(false, std::sync::atomic::Ordering::Relaxed);
    agent.press(0);
    assert_eq!(asked(&agent), [Call::Scrolling(config.scrolling)]);
    agent.finish();
}

#[test]
fn a_tap_carries_out_the_tap_action_once() {
    let agent = Agent::start(config(&[(DPI, gesture())]), Options::default());
    agent.press(DPI);
    agent.press(0);
    let (events, calls) = agent.finish();
    assert_eq!(executed(&calls), PLAY_PAUSE.tap());
    assert_eq!(
        steps(&events),
        [
            (Step::Press(PLAY_PAUSE), true),
            (Step::Release(PLAY_PAUSE), true)
        ]
    );
}

fn overview() -> Binding {
    Binding::Gesture(Gesture::new(None).with_swipe(
        Direction::Up,
        Swipe {
            action: Action::System(musubi_core::SystemAction::Overview),
            repeat: false,
            hold: false,
            back: None,
        },
    ))
}

#[test]
fn a_view_follows_the_mouse_where_the_system_animates_it() {
    use musubi_core::{GlideFrame, GlidePhase};
    let agent = Agent::start_on(config(&[(DPI, overview())]), Options::default(), true);
    agent.press(DPI);
    agent.host.move_to((500.0, 300.0));
    agent.wait(60);
    agent.press(0);
    let (_, calls) = agent.finish();
    let executed = executed(&calls);
    assert!(matches!(
        executed.first(),
        Some(Step::Glide(GlideFrame {
            phase: GlidePhase::Began,
            ..
        }))
    ));
    assert!(matches!(
        executed.last(),
        Some(Step::Glide(GlideFrame {
            phase: GlidePhase::Ended,
            ..
        }))
    ));
    assert!(
        !executed.iter().any(|step| matches!(step, Step::Press(_))),
        "the view is not opened at once"
    );
}

#[test]
fn elsewhere_a_view_opens_once_at_its_step() {
    let agent = Agent::start(config(&[(DPI, overview())]), Options::default());
    agent.press(DPI);
    agent.host.move_to((500.0, 300.0));
    agent.wait(60);
    agent.press(0);
    let (_, calls) = agent.finish();
    assert_eq!(
        executed(&calls),
        Action::System(musubi_core::SystemAction::Overview).tap()
    );
}

#[test]
fn moving_while_held_is_the_swipe_and_not_the_tap() {
    let agent = Agent::start(config(&[(DPI, gesture())]), Options::default());
    agent.press(DPI);
    agent.host.move_to((500.0, 400.0));
    agent.wait(60);
    agent.press(0);
    let (_, calls) = agent.finish();
    assert_eq!(
        executed(&calls),
        VOLUME_UP.tap(),
        "up by 100 points, past a step"
    );
}

#[test]
fn a_held_binding_is_let_go_with_its_control() {
    let agent = Agent::start(
        config(&[(BACK, Binding::Hold(SPACE_NEXT))]),
        Options::default(),
    );
    agent.press(BACK);
    let held = executed(&agent.host.calls.lock().unwrap());
    assert_eq!(held, [Step::Press(SPACE_NEXT)], "held while the button is");
    agent.press(0);
    let (_, calls) = agent.finish();
    assert_eq!(executed(&calls), SPACE_NEXT.tap());
}

#[test]
fn a_wheel_flick_fires_once_after_it_settles() {
    let settle = Duration::from_millis(150);
    let binding = Binding::Settle {
        action: Action::Click(MouseButton::Forward),
        settle,
    };
    let agent = Agent::start(config(&[(SIDE_WHEEL_UP, binding)]), Options::default());
    for _ in 0..4 {
        agent.device(DeviceEvent::Buttons(md301().id, SIDE_WHEEL_UP));
        agent.device(DeviceEvent::Buttons(md301().id, 0));
    }
    agent.wait(400);
    let (_, calls) = agent.finish();
    assert_eq!(executed(&calls), Action::Click(MouseButton::Forward).tap());
}

#[test]
fn a_dry_run_reports_without_carrying_out() {
    let mut config = config(&[(DPI, gesture())]);
    config.scrolling.feel.smooth_vertical = true;
    let options = Options {
        dry_run: true,
        ..Options::default()
    };
    let agent = Agent::start(config, options);
    agent.press(DPI);
    agent.press(0);
    let (events, calls) = agent.finish();
    assert_eq!(
        steps(&events),
        [
            (Step::Press(PLAY_PAUSE), false),
            (Step::Release(PLAY_PAUSE), false)
        ]
    );
    assert!(calls.is_empty(), "nothing reached the system: {calls:?}");
}

#[test]
fn losing_the_mouse_lets_go_of_a_held_key() {
    let agent = Agent::start(
        config(&[(BACK, Binding::Hold(SPACE_NEXT))]),
        Options::default(),
    );
    agent.press(BACK);
    agent.device(DeviceEvent::Disconnected(md301().id));
    let (events, calls) = agent.finish();
    assert_eq!(executed(&calls), SPACE_NEXT.tap());
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::Disconnected(_)))
    );
}

#[test]
fn a_new_assignment_applies_from_the_next_press() {
    let agent = Agent::start(Config::default(), Options::default());
    agent.press(BACK);
    agent.press(0);
    agent.command(Command::SetConfig(config(&[(
        BACK,
        Binding::Hold(PLAY_PAUSE),
    )])));
    agent.press(BACK);
    agent.press(0);
    let (_, calls) = agent.finish();
    assert_eq!(
        executed(&calls),
        PLAY_PAUSE.tap(),
        "the first press had nothing assigned"
    );
}

#[test]
fn scrolling_follows_the_settings() {
    let mut config = Config::default();
    config.scrolling.feel.reverse_vertical = true;
    let custom = config.scrolling.clone();
    let agent = Agent::start(config.clone(), Options::default());
    config.scrolling.feel.gain = 4.0;
    agent.command(Command::SetConfig(config.clone()));
    let (_, calls) = agent.finish();
    let scrolling: Vec<Scrolling> = calls
        .iter()
        .filter_map(|call| match call {
            Call::Scrolling(scrolling) => Some(scrolling.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        scrolling,
        [custom, config.scrolling],
        "set at start, then each new setting"
    );
}

#[test]
fn mouse_settings_requests_go_out_and_answers_come_back() {
    let agent = Agent::start(Config::default(), Options::default());
    agent.command(Command::ReadDevice(md301().id));
    agent.command(Command::ChangeDevice(md301().id, Change::PollingRate(500)));
    let settings = Settings {
        dpi_presets: vec![1200, 1600, 2400],
        active_preset: 1,
        polling_hz: 500,
        debounce_ms: Some(12),
        profile: 1,
        battery: None,
        sleep: None,
        bindings: Vec::new(),
        wheel: None,
    };
    agent.device(DeviceEvent::Settings(md301().id, settings.clone()));
    agent.device(DeviceEvent::SettingsFailed(
        md301().id,
        DeviceError::NoAnswer,
    ));
    let (events, calls) = agent.finish();
    assert!(calls.contains(&Call::Read(md301().id)));
    assert!(calls.contains(&Call::Change(md301().id, Change::PollingRate(500))));
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::Settings(_, read) if *read == settings))
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::SettingsFailed(_, error) if *error == DeviceError::NoAnswer.to_string()))
    );
}

#[test]
fn any_mouse_buttons_are_taken_only_while_bound_and_acted_on() {
    let back = musubi_core::any_mouse::BACK;
    let mut config = Config::default();
    config.set_binding(
        musubi_devices::ANY_MOUSE,
        back,
        Some(&Binding::Hold(PLAY_PAUSE)),
    );
    let agent = Agent::start(config, Options::default());
    agent.inputs.send(Input::Any(back)).unwrap();
    agent.wait(30);
    agent.inputs.send(Input::Any(0)).unwrap();
    agent.device(DeviceEvent::Connected(musubi_devices::any_mouse()));
    agent.wait(30);
    agent.inputs.send(Input::Any(back)).unwrap();
    agent.wait(30);
    agent.inputs.send(Input::Any(0)).unwrap();
    agent.wait(30);
    agent.command(Command::SetConfig(Config::default()));
    let (events, calls) = agent.finish();
    let any = musubi_devices::ANY_MOUSE.to_owned();
    assert!(
        calls.contains(&Call::Bound(any.clone(), Some(back))),
        "the bound button is taken: {calls:?}"
    );
    assert!(
        calls.contains(&Call::Bound(any, Some(0))),
        "and given back once nothing is bound"
    );
    assert_eq!(
        executed(&calls),
        PLAY_PAUSE.tap(),
        "its binding acts once, only after a mouse is read through the system"
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::Buttons(device, mask) if device == musubi_devices::ANY_MOUSE && *mask == back))
    );
}

#[test]
fn a_connected_mouse_has_its_bound_controls_taken_while_bound() {
    let device = md301();
    let bit = device.controls[0].bit;
    let mut config = Config::default();
    config.set_binding(&device.id, bit, Some(&Binding::Hold(PLAY_PAUSE)));
    // The test agent connects the MD301 as it starts.
    let agent = Agent::start(config, Options::default());
    agent.wait(30);
    agent.command(Command::SetConfig(Config::default()));
    let (_, calls) = agent.finish();
    let bound: Vec<&Call> = calls
        .iter()
        .filter(|call| matches!(call, Call::Bound(id, _) if *id == device.id))
        .collect();
    assert_eq!(
        bound,
        [
            &Call::Bound(device.id.clone(), Some(bit)),
            &Call::Bound(device.id, Some(0))
        ],
        "taken once connected, given back once unbound"
    );
}

#[test]
fn any_mouse_leaving_hands_its_buttons_back() {
    let back = musubi_core::any_mouse::BACK;
    let mut config = Config::default();
    config.set_binding(
        musubi_devices::ANY_MOUSE,
        back,
        Some(&Binding::Hold(PLAY_PAUSE)),
    );
    let agent = Agent::start(config, Options::default());
    agent.device(DeviceEvent::Connected(musubi_devices::any_mouse()));
    agent.wait(30);
    agent.device(DeviceEvent::Disconnected(
        musubi_devices::ANY_MOUSE.to_owned(),
    ));
    let (_, calls) = agent.finish();
    let any = musubi_devices::ANY_MOUSE.to_owned();
    let bound: Vec<&Call> = calls
        .iter()
        .filter(|call| matches!(call, Call::Bound(id, _) if *id == any))
        .collect();
    assert_eq!(
        bound,
        [
            &Call::Bound(any.clone(), Some(back)),
            &Call::Bound(any, None)
        ]
    );
}

#[test]
fn an_unbound_control_a_mouse_hands_over_does_its_own_job_through_musubi() {
    let mut device = md301();
    device.id = "Logitech:MX Master 3S".into();
    let back = device.controls[0].bit;
    device.controls[0].native = Some(Action::Click(MouseButton::Back));
    let agent = Agent::start(Config::default(), Options::default());
    agent.device(DeviceEvent::Connected(device.clone()));
    agent.device(DeviceEvent::Buttons(device.id.clone(), back));
    agent.wait(30);
    agent.device(DeviceEvent::Buttons(device.id, 0));
    let (_, calls) = agent.finish();
    assert_eq!(
        executed(&calls),
        Action::Click(MouseButton::Back).tap(),
        "pressed and released as the button itself would be"
    );
}

const EDITOR: &str = "/Applications/Editor.app/Contents/MacOS/Editor";
const TERMINAL: &str = "/Applications/Terminal.app/Contents/MacOS/Terminal";
const EDITOR_ID: &str = "com.example.editor";

/// Back plays or pauses everywhere, and turns the volume up in the editor.
fn with_editor_profile(bindings: &[(u16, InApp)]) -> Config {
    let mut config = config(&[(BACK, Binding::Hold(PLAY_PAUSE))]);
    let editor = App {
        name: "Editor".into(),
        path: EDITOR.into(),
        bundle: Some(EDITOR_ID.into()),
    };
    for (bit, what) in bindings {
        config.set_in_app(&editor, &md301().id, *bit, *what);
    }
    config
}

#[test]
fn an_apps_profile_applies_while_the_app_is_in_front() {
    let agent = Agent::start(
        with_editor_profile(&[(BACK, InApp::Bound(Binding::Hold(VOLUME_UP)))]),
        Options::default(),
    );
    agent.bring_to_front(TERMINAL);
    agent.press(BACK);
    agent.press(0);
    agent.bring_to_front(EDITOR);
    agent.press(BACK);
    agent.press(0);
    agent.bring_to_front(TERMINAL);
    agent.press(BACK);
    agent.press(0);
    let (_, calls) = agent.finish();
    assert_eq!(
        executed(&calls),
        [PLAY_PAUSE.tap(), VOLUME_UP.tap(), PLAY_PAUSE.tap()].concat(),
        "a press straight after switching gets the new app's binding"
    );
}

#[test]
fn a_held_control_keeps_its_binding_when_the_app_changes() {
    let agent = Agent::start(
        with_editor_profile(&[(BACK, InApp::Bound(Binding::Hold(VOLUME_UP)))]),
        Options::default(),
    );
    agent.bring_to_front(EDITOR);
    agent.press(BACK);
    agent.bring_to_front(TERMINAL);
    agent.wait(300);
    agent.press(0);
    let (_, calls) = agent.finish();
    assert_eq!(
        executed(&calls),
        VOLUME_UP.tap(),
        "let go of what was pressed"
    );
}

#[test]
fn a_control_given_back_in_an_app_does_nothing_there_and_is_not_taken() {
    let agent = Agent::start(
        with_editor_profile(&[(BACK, InApp::Own)]),
        Options::default(),
    );
    agent.bring_to_front(EDITOR);
    agent.wait(300);
    agent.press(BACK);
    agent.press(0);
    let (_, calls) = agent.finish();
    assert!(executed(&calls).is_empty());
    let last_bound = calls.iter().rev().find_map(|call| match call {
        Call::Bound(device, bound) if *device == md301().id => Some(*bound),
        _ => None,
    });
    assert_eq!(
        last_bound,
        Some(Some(0)),
        "the editor gets Back as the mouse sends it"
    );
}

#[test]
fn the_profile_in_use_is_reported_and_musubis_own_window_keeps_it() {
    let agent = Agent::start(
        with_editor_profile(&[(BACK, InApp::Bound(Binding::Hold(VOLUME_UP)))]),
        Options::default(),
    );
    agent.bring_to_front(EDITOR);
    agent.wait(300);
    agent.bring_musubi_to_front();
    agent.wait(300);
    agent.press(BACK);
    agent.press(0);
    agent.bring_to_front(TERMINAL);
    agent.wait(300);
    let (events, calls) = agent.finish();
    let reported: Vec<Option<String>> = events
        .iter()
        .filter_map(|event| match event {
            Event::ProfileInUse(app) => Some(app.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(reported, [Some(EDITOR.to_owned()), None]);
    assert_eq!(
        executed(&calls),
        VOLUME_UP.tap(),
        "pressed from Musubi's window, still the editor's"
    );
}

#[test]
fn a_switch_the_system_reports_applies_at_once_and_a_moved_app_keeps_its_profile() {
    let agent = Agent::start(
        with_editor_profile(&[(BACK, InApp::Bound(Binding::Hold(VOLUME_UP)))]),
        Options::default(),
    );
    agent.switch(Some(App {
        name: "Editor".into(),
        path: "/Users/me/Applications/Editor.app/Contents/MacOS/Editor".into(),
        bundle: Some(EDITOR_ID.into()),
    }));
    let (events, _) = agent.finish();
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::ProfileInUse(Some(path)) if path == EDITOR)),
        "switched without waiting for a look"
    );
}

#[test]
fn every_app_in_a_profile_switches_to_it() {
    let mut config = with_editor_profile(&[(BACK, InApp::Bound(Binding::Hold(VOLUME_UP)))]);
    let notes = App {
        name: "Notes".into(),
        path: "/Applications/Notes.app/Contents/MacOS/Notes".into(),
        bundle: Some("com.example.notes".into()),
    };
    config.add_to(EDITOR, &notes);
    let agent = Agent::start(config, Options::default());
    agent.switch(Some(notes));
    agent.press(BACK);
    agent.press(0);
    let (_, calls) = agent.finish();
    assert_eq!(
        executed(&calls),
        VOLUME_UP.tap(),
        "the editor's profile, in Notes"
    );
}

/// The MD301 as Bluetooth gives it: only Back, read through the system as any mouse's.
fn md301_on_bluetooth() -> DeviceInfo {
    let mut info = md301();
    info.controls.retain(|control| control.bit == BACK);
    info.limits = None;
    info.through_system = vec![(musubi_core::any_mouse::BACK, BACK)];
    info
}

#[test]
fn a_button_a_mouse_read_through_the_system_binds_is_not_any_mouses_as_well() {
    let mut config = config(&[(BACK, Binding::Hold(PLAY_PAUSE))]);
    config.set_binding(
        musubi_devices::ANY_MOUSE,
        musubi_core::any_mouse::BACK,
        Some(&Binding::Hold(VOLUME_UP)),
    );
    let agent = Agent::start(config, Options::default());
    agent.device(DeviceEvent::Connected(musubi_devices::any_mouse()));
    agent.device(DeviceEvent::Connected(md301_on_bluetooth()));
    agent.wait(30);
    agent
        .inputs
        .send(Input::Any(musubi_core::any_mouse::BACK))
        .unwrap();
    agent.wait(30);
    agent.inputs.send(Input::Any(0)).unwrap();
    let (_, calls) = agent.finish();
    assert_eq!(
        executed(&calls),
        PLAY_PAUSE.tap(),
        "the MD301's Back alone: the system cannot tell the two mice apart"
    );
}

#[test]
fn a_mouse_read_through_the_system_gets_its_own_bindings_for_the_systems_buttons() {
    let agent = Agent::start(
        config(&[(BACK, Binding::Hold(PLAY_PAUSE))]),
        Options::default(),
    );
    agent.device(DeviceEvent::Connected(md301_on_bluetooth()));
    agent.wait(30);
    agent
        .inputs
        .send(Input::Any(musubi_core::any_mouse::BACK))
        .unwrap();
    agent.wait(30);
    agent.inputs.send(Input::Any(0)).unwrap();
    agent.device(DeviceEvent::Connected(md301()));
    let (_, calls) = agent.finish();
    assert_eq!(
        executed(&calls),
        PLAY_PAUSE.tap(),
        "the MD301's Back binding"
    );
    let bound: Vec<&Call> = calls
        .iter()
        .filter(|call| matches!(call, Call::Bound(device, _) if *device == md301().id))
        .collect();
    assert!(
        bound.contains(&&Call::Bound(
            md301().id,
            Some(musubi_core::any_mouse::BACK)
        )),
        "Back taken from the system as any mouse's Back: {bound:?}"
    );
    assert!(
        bound.contains(&&Call::Bound(md301().id, None)),
        "let go on the system once back on its receiver"
    );
}

const G_DPI: u16 = 1 << 10;

/// A G203 on its cable: its DPI button reaches Musubi once its memory sends F16.
fn g203(written: u16) -> DeviceInfo {
    DeviceInfo {
        models: Vec::new(),
        id: "Logitech:G203".into(),
        name: "G203".into(),
        controls: vec![musubi_devices::Control {
            name: "DPI",
            bit: G_DPI,
            step: false,
            native: None,
        }],
        limits: None,
        through_system: vec![(musubi_core::any_mouse::KEY_F16, G_DPI)],
        bluetooth: false,
        memory: musubi_devices::Memory {
            needs: G_DPI,
            written,
        },
    }
}

/// Binds the G203's DPI button only while a game is in front.
fn dpi_in_a_game(allowed: bool) -> Config {
    let mut config = Config::default();
    let game = App {
        name: "Game".into(),
        path: "/games/game".into(),
        bundle: None,
    };
    config.add_app(&game);
    config.set_in_app(
        &game,
        &g203(0).id,
        G_DPI,
        InApp::Bound(Binding::Hold(PLAY_PAUSE)),
    );
    if allowed {
        config.mouse_memory.insert(g203(0).id);
    }
    config
}

fn bound_to_device(calls: &[Call], device: &str) -> Vec<Option<u16>> {
    calls
        .iter()
        .filter_map(|call| match call {
            Call::Bound(id, bound) if id == device => Some(*bound),
            _ => None,
        })
        .collect()
}

#[test]
fn a_control_kept_in_memory_stays_bound_in_apps_that_leave_it_be() {
    let agent = Agent::start(dpi_in_a_game(true), Options::default());
    agent.device(DeviceEvent::Connected(g203(0)));
    agent.bring_to_front("/games/game");
    agent.bring_to_front("/elsewhere");
    let (_, calls) = agent.finish();
    let bound = bound_to_device(&calls, &g203(0).id);
    let dpi = G_DPI | musubi_core::any_mouse::KEY_F16;
    assert!(
        !bound.is_empty()
            && bound
                .iter()
                .all(|bound| bound.is_some_and(|b| b & dpi != 0)),
        "never unbound, so the mouse is never written on a switch: {bound:?}"
    );
}

#[test]
fn without_leave_a_control_kept_in_memory_is_never_bound() {
    let agent = Agent::start(dpi_in_a_game(false), Options::default());
    agent.device(DeviceEvent::Connected(g203(0)));
    agent.bring_to_front("/games/game");
    let (_, calls) = agent.finish();
    let bound = bound_to_device(&calls, &g203(0).id);
    assert!(bound.iter().all(|bound| *bound == Some(0)), "{bound:?}");
}

#[test]
fn a_written_control_unbound_here_asks_the_mouse_for_its_own_job() {
    let agent = Agent::start(dpi_in_a_game(true), Options::default());
    agent.device(DeviceEvent::Connected(g203(G_DPI)));
    agent.wait(20);
    agent
        .inputs
        .send(Input::Any(musubi_core::any_mouse::KEY_F16))
        .unwrap();
    agent.wait(20);
    agent.inputs.send(Input::Any(0)).unwrap();
    let (events, calls) = agent.finish();
    assert!(
        calls.contains(&Call::Change(g203(0).id, Change::OwnJob(G_DPI))),
        "{calls:?}"
    );
    assert!(steps(&events).is_empty(), "nothing pressed for it");
}

#[test]
fn quitting_lets_go_of_a_held_key() {
    let agent = Agent::start(
        config(&[(BACK, Binding::Hold(SPACE_NEXT))]),
        Options::default(),
    );
    agent.press(BACK);
    let (done, released) = mpsc::channel();
    agent.inputs.send(Input::Release(done)).unwrap();
    released
        .recv_timeout(Duration::from_secs(1))
        .expect("said done");
    let (events, _) = agent.finish();
    assert_eq!(
        steps(&events),
        [
            (Step::Press(SPACE_NEXT), true),
            (Step::Release(SPACE_NEXT), true)
        ]
    );
}

#[test]
fn a_dry_run_binds_simulated_mice_but_nothing_in_the_system() {
    let options = Options {
        dry_run: true,
        simulated: true,
    };
    let agent = Agent::start(dpi_in_a_game(true), options);
    agent.device(DeviceEvent::Connected(g203(0)));
    let (_, calls) = agent.finish();
    assert_eq!(
        bound_to_device(&calls, &g203(0).id),
        [Some(G_DPI)],
        "the mouse's own bit, and not the system's"
    );
    assert!(!calls.iter().any(|call| matches!(call, Call::Execute(_))));
}

#[test]
fn a_gesture_left_on_shows_as_held_and_ends_when_another_app_comes_forward() {
    let stick = Gesture::new(None)
        .with_swipe(
            Direction::Up,
            Swipe {
                action: SPACE_NEXT,
                repeat: false,
                hold: true,
                back: None,
            },
        )
        .with_latch(Latch::Tap);
    let agent = Agent::start(
        config(&[(DPI, Binding::Gesture(stick))]),
        Options::default(),
    );
    agent.bring_to_front("/games/game");
    agent.press(DPI);
    agent.press(0);
    // Left on, it measures from where the pointer is when next looked at: here, before it moves.
    agent.host.move_to((500.0, 500.0));
    agent.wait(0);
    agent.host.move_to((500.0, 400.0));
    agent.wait(60);
    agent.bring_musubi_to_front();
    agent.bring_to_front("/elsewhere");
    let (events, _) = agent.finish();
    assert_eq!(
        steps(&events),
        [
            (Step::Press(SPACE_NEXT), true),
            (Step::Release(SPACE_NEXT), true)
        ]
    );
    let masks: Vec<u16> = events
        .iter()
        .filter_map(|event| match event {
            Event::Buttons(_, mask) => Some(*mask),
            _ => None,
        })
        .collect();
    assert_eq!(masks, [DPI, DPI, 0], "on with its button let go, then off");
}
