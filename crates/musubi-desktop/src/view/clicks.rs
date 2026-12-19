//! The window drawn and clicked without a screen, with every supported mouse simulated: each
//! page draws for each mouse, and what a click changes is read back from the settings file
//! or the mouse. Text has no real font here, so its width is a stand-in.

use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

use gpui::{
    AppContext as _, Bounds, Entity, Modifiers, MouseButton, Pixels, TestAppContext,
    VisualTestContext, WindowBounds, WindowOptions, point, px, size,
};
use musubi_agent::Event;
use musubi_core::{Action, Config, Step, store};
use serde_json::{Value, json};

use super::{
    Kind, Mode, MusubiWindow, Overlay, Page, Section, Slot,
    reporting::Reporting,
    settings::Tab,
    teleport::{self, Seat},
};
use crate::{
    i18n::Language,
    install::Staged,
    model::{Delivery, Model, UpdateState},
    prefs::Setup,
    update::{Release, Version},
};

/// The mice answer from threads of their own, in real time.
const PATIENCE: Duration = Duration::from_secs(15);
const SMALLEST: (f32, f32) = (super::MIN_WIDTH, super::MIN_HEIGHT);
/// The smallest window with the sidebar beside the page, where most of these tests run.
const DOCKED: (f32, f32) = (super::plan::SIDEBAR_FITS, 620.0);
const OPENING: (f32, f32) = (1360.0, 800.0);
/// Tall enough for the whole of the Customize… sheet, which scrolls in a smaller one.
const ROOMY: (f32, f32) = (1360.0, 1200.0);
const MD301: &str = "ASUS:ProArt Mouse MD301";
const MX_3S: &str = "Logitech:MX Master 3S";
const G203: &str = "Logitech:G203 Prodigy Gaming Mouse";
const GESTURE: &str = "8";
const DPI: &str = "1024";

struct Bench {
    cx: VisualTestContext,
    app: TestAppContext,
    view: Entity<MusubiWindow>,
    model: Entity<Model>,
    events: Receiver<Event>,
    folder: PathBuf,
}

impl Drop for Bench {
    fn drop(&mut self) {
        self.app.quit();
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Bench {
    fn new(kind: Kind, (width, height): (f32, f32), config: &Value) -> Self {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let folder = std::env::temp_dir().join(format!(
            "musubi-clicks-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let path = folder.join("config.json");
        let config: Config = serde_json::from_value(config.clone()).expect("a configuration");
        store::save(&path, &config).expect("saved");
        let (sender, events) = mpsc::channel();
        let agent = musubi_agent::spawn_simulated(config.clone(), move |event| {
            let _ = sender.send(event);
        });
        let mut app = TestAppContext::single();
        let model = app.new(|_| Model::new(config, path, agent, true, true));
        model.update(&mut app, |model, cx| model.set_setup(Setup::Done, cx));
        let shown = model.clone();
        let window = app.update(|cx| {
            let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(width), px(height)));
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..WindowOptions::default()
            };
            cx.open_window(options, |window, cx| {
                cx.new(|cx| MusubiWindow::new(shown, kind, window, cx))
            })
            .expect("a window")
        });
        let view = window.root(&mut app).expect("its view");
        let mut cx = VisualTestContext::from_window(window.into(), &app);
        cx.update(|window, _| window.activate_window());
        let mut bench = Self {
            cx,
            app,
            view,
            model,
            events,
            folder,
        };
        bench.wait("every mouse to connect and be read", |bench| {
            bench.model.read_with(&bench.cx, |model, _| {
                model.devices.len() == 11
                    && model.devices.iter().all(|entry| {
                        entry.connected
                            && (entry.info.id == musubi_devices::ANY_MOUSE
                                || entry.mouse.settings.is_some())
                    })
            })
        });
        bench
    }

    /// Hands the window what the mice said, and draws.
    fn turn(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            self.model
                .update(&mut self.cx, |model, cx| model.apply(event, cx));
        }
        self.view.update(&mut self.cx, |_, cx| cx.notify());
        self.cx.run_until_parked();
    }

    fn wait(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let started = Instant::now();
        loop {
            self.turn();
            if done(self) {
                return;
            }
            assert!(started.elapsed() < PATIENCE, "waited for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Draws until nothing moves, so what is found is where it will stay.
    fn rest(&mut self) {
        self.wait("the window to rest", |bench| {
            bench
                .view
                .read_with(&bench.cx, |view, _| !view.motions.borrow().is_busy())
        });
    }

    fn show(&mut self, change: impl FnOnce(&mut MusubiWindow, &mut gpui::Context<MusubiWindow>)) {
        self.view.update(&mut self.cx, change);
        self.turn();
    }

    fn find(&mut self, name: &str) -> Option<Bounds<Pixels>> {
        // `debug_bounds` takes a name for the whole program's life.
        self.cx.debug_bounds(String::from(name).leak())
    }

    fn click(&mut self, name: &str) {
        self.rest();
        let at = self
            .find(name)
            .unwrap_or_else(|| panic!("no {name} to click"));
        self.cx.simulate_click(at.center(), Modifiers::none());
        self.turn();
    }

    /// Nothing of `name` lies outside the window, where it could not be clicked.
    fn assert_inside(&mut self, name: &str, (width, height): (f32, f32), when: &str) {
        self.rest();
        let at = self
            .find(name)
            .unwrap_or_else(|| panic!("no {name}: {when}"));
        assert!(
            at.left() >= px(0.0)
                && at.top() >= px(0.0)
                && at.right() <= px(width)
                && at.bottom() <= px(height),
            "{name} is cut at {at:?}: {when}"
        );
    }

    /// The Buttons page of `device`, on `control`.
    fn open(&mut self, device: &str, control: &str) {
        self.show(|view, cx| {
            view.model.update(cx, |model, cx| {
                let index = model
                    .devices
                    .iter()
                    .position(|entry| entry.info.id == device)
                    .expect("that mouse");
                model.select(index, cx);
            });
            view.page = Page::Mouse;
            view.tab = Tab::Buttons;
        });
        self.show(|view, cx| {
            let index = view
                .controls(cx)
                .iter()
                .position(|found| found.spot.name == control)
                .expect("that control");
            view.select(index, cx);
        });
        self.rest();
    }

    fn feel(&mut self) {
        self.show(|view, cx| view.set_overlay(Overlay::Feel, cx));
        self.rest();
    }

    /// What the settings file holds for a control.
    fn saved(&self, device: &str, bit: &str) -> Value {
        let text = std::fs::read_to_string(self.folder.join("config.json")).expect("the file");
        let config: Value = serde_json::from_str(&text).expect("JSON");
        config["devices"][device][bit].clone()
    }

    fn written(&self, device: &str) -> bool {
        self.model.read_with(&self.cx, |model, _| {
            model
                .devices
                .iter()
                .any(|entry| entry.info.id == device && entry.info.memory.written != 0)
        })
    }
}

fn nothing_set() -> Value {
    json!({"version": 1, "devices": {}})
}

fn with(device: &str, bit: &str, gesture: &Value) -> Value {
    json!({"version": 1, "devices": {device: {bit: {"gesture": gesture}}}})
}

fn volume() -> Value {
    json!({
        "up": {"consumer": 233},
        "down": {"consumer": 234},
        "left": {"consumer": 182},
    })
}

/// Everything the window can show of each mouse, at both ends of its sizes and in the
/// language with the longest words.
#[test]
fn every_page_draws_for_every_mouse() {
    for (size, language) in [(OPENING, "en-US"), (SMALLEST, "es")] {
        let mut bench = Bench::new(Kind::Main, size, &nothing_set());
        bench.model.update(&mut bench.cx, |model, cx| {
            let mut prefs = model.prefs;
            prefs.language = Language::from_tag(language);
            model.set_prefs(prefs, cx);
        });
        for index in 0..10 {
            bench.show(|view, cx| {
                view.model.update(cx, |model, cx| model.select(index, cx));
                view.page = Page::Home;
            });
            for tab in Tab::ALL {
                bench.show(|view, _| {
                    view.page = Page::Mouse;
                    view.tab = tab;
                });
            }
            bench.show(|view, _| view.tab = Tab::Buttons);
            let count = bench
                .view
                .read_with(&bench.cx, |view, cx| view.spots(cx).len());
            assert!(count > 0, "mouse {index} shows its buttons");
            for control in 0..count {
                bench.show(|view, cx| view.select(control, cx));
                for mode in [Mode::Action, Mode::Gestures] {
                    bench.show(|view, _| view.pending_mode = Some(mode));
                }
            }
            bench.show(|view, cx| view.open_palette(Some(Slot::Tap), cx));
            bench.show(|view, cx| view.close_palette(cx));
        }
        bench.show(|view, cx| {
            view.open_all_mice(cx);
            view.page = Page::AllMice;
        });
        for (overlay, way_out) in [
            (Overlay::Feel, "done"),
            (Overlay::AddDevice, "done"),
            (Overlay::MouseMemory(Mode::Gestures), "memory-allow"),
        ] {
            bench.show(|view, cx| view.set_overlay(overlay, cx));
            bench.assert_inside(way_out, size, &format!("{overlay:?} at {size:?}"));
        }
    }
}

#[test]
fn on_home_the_mouse_in_hand_keeps_its_words_out_of_the_next() {
    for (size, beside) in [(OPENING, true), (SMALLEST, false)] {
        let mut bench = Bench::new(Kind::Main, size, &nothing_set());
        bench.show(|view, _| view.page = Page::Home);
        bench.rest();
        let words = bench.find("in-hand-text").expect("what its buttons do");
        let next = bench.find("beside-1").expect("the next mouse");
        if beside {
            assert!(words.right() <= next.left(), "{words:?} runs into {next:?}");
        } else {
            assert!(
                words.bottom() <= next.top(),
                "{next:?} is not under {words:?}"
            );
            assert!(
                next.right() <= px(size.0),
                "{next:?} runs out of the window"
            );
        }
        assert!(words.size.width > px(100.0), "squeezed to {words:?}");
        let shown = (1..10)
            .filter(|index| bench.find(&format!("beside-{index}")).is_some())
            .count();
        assert_eq!(shown, 3, "every other mouse at {size:?}");
    }
}

#[test]
fn an_update_is_offered_in_the_sidebar_once_it_can_be_installed() {
    let mut bench = Bench::new(Kind::Main, DOCKED, &nothing_set());
    let offer = |bench: &mut Bench, version: &str, delivery: Delivery| {
        let release = Release {
            version: Version::parse(version).expect("a version"),
            ..Release::default()
        };
        bench.model.update(&mut bench.cx, |model, cx| {
            model.update_state = UpdateState::Available(release, delivery);
            cx.notify();
        });
        bench.view.update(&mut bench.cx, |view, _| {
            view.offer_shown = Version::parse(version)
        });
        bench.rest();
    };
    offer(&mut bench, "9.0.0", Delivery::Downloading);
    assert!(bench.find("offer-card").is_none(), "still downloading");

    offer(&mut bench, "9.0.0", Delivery::Ready(Staged::default()));
    bench.assert_inside("offer-install", DOCKED, "the smallest window");
    let seat = |bench: &mut Bench| {
        bench
            .view
            .read_with(&bench.cx, |view, cx| view.seat(true, cx))
    };
    assert_eq!(
        seat(&mut bench),
        Seat::Card,
        "the only onigiri goes to the card"
    );
    bench.click("offer-whats-new");
    assert_eq!(seat(&mut bench), Seat::WhatsNew);
    bench.show(|view, cx| view.close_whats_new(cx));
    // Nothing is unpacked behind it, so it cannot go in and is left to be downloaded.
    bench.click("offer-install");
    bench.wait("the installation to give up", |bench| {
        bench.find("offer-download").is_some()
    });
    assert!(bench.find("offer-install").is_none());

    bench.click("offer-close");
    bench.cx.executor().advance_clock(Duration::from_secs(1));
    bench.wait("the card to leave", |bench| {
        bench.find("offer-card").is_none()
    });
    offer(&mut bench, "9.0.0", Delivery::ByHand);
    assert!(bench.find("offer-card").is_none(), "the same version");
    offer(&mut bench, "9.0.1", Delivery::ByHand);
    assert!(bench.find("offer-card").is_some(), "a newer one");
}

/// The window with its one onigiri, held at any moment of its trips.
impl Bench {
    /// Ends the trip under way, makes `change`, and draws the start of the next.
    fn send(&mut self, change: impl FnOnce(&mut MusubiWindow, &mut gpui::Context<MusubiWindow>)) {
        self.hold(10_000.0);
        self.show(|view, cx| {
            change(view, cx);
            view.held_at = Some(Duration::ZERO);
        });
    }

    fn hold(&mut self, ms: f32) {
        self.show(|view, _| view.held_at = Some(Duration::from_secs_f32(ms / 1000.0)));
    }

    /// Where onigiris are drawn, by seat.
    fn onigiris(&mut self) -> Vec<Seat> {
        [Seat::Home, Seat::Card, Seat::WhatsNew, Seat::Toolbar]
            .into_iter()
            .filter(|seat| self.find(&format!("onigiri-{seat:?}")).is_some())
            .collect()
    }

    /// Follows a whole trip: one onigiri at most, first `from`, then nowhere, then `to`.
    fn assert_travels(&mut self, from: Option<Seat>, to: Seat) {
        let mut seen: Vec<Option<Seat>> = Vec::new();
        for step in 0..60 {
            self.hold(teleport::OVER * step as f32 / 59.0);
            let shown = self.onigiris();
            assert!(shown.len() <= 1, "two at once: {shown:?}");
            let shown = shown.first().copied();
            if seen.last() != Some(&shown) {
                seen.push(shown);
            }
        }
        let expected = match from {
            Some(from) => vec![Some(from), None, Some(to)],
            None => vec![Some(to)],
        };
        assert_eq!(seen, expected);
    }

    /// A newer version, offered as it is once the window has been looked at for a moment.
    fn offer(&mut self) {
        self.find_update();
        self.view.update(&mut self.cx, |view, _| {
            view.offer_shown = Version::parse("9.0.0");
        });
    }

    /// A newer version ready to install, as the model finds it.
    fn find_update(&mut self) {
        self.model.update(&mut self.cx, |model, cx| {
            let version = Version::parse("9.0.0").expect("a version");
            model.update_state = UpdateState::Available(
                Release {
                    version,
                    ..Release::default()
                },
                Delivery::Ready(Staged::default()),
            );
            cx.notify();
        });
    }
}

#[test]
fn one_onigiri_goes_to_the_card_to_what_s_new_and_back() {
    let mut bench = Bench::new(Kind::Main, DOCKED, &nothing_set());
    bench.hold(10_000.0);
    assert_eq!(bench.onigiris(), [Seat::Home]);
    bench.offer();
    bench.hold(0.0);
    bench.assert_travels(Some(Seat::Home), Seat::Card);
    bench.send(|view, cx| view.open_whats_new_running(None, cx));
    bench.assert_travels(Some(Seat::Card), Seat::WhatsNew);
    bench.send(|view, cx| view.close_whats_new(cx));
    bench.assert_travels(Some(Seat::WhatsNew), Seat::Card);
    bench.send(|view, _| view.offer_closed = Some(Instant::now()));
    bench.assert_travels(Some(Seat::Card), Seat::Home);
}

#[test]
fn hiding_the_sidebar_sends_the_onigiri_to_the_toolbar_and_back() {
    let mut bench = Bench::new(Kind::Main, DOCKED, &nothing_set());
    bench.hold(10_000.0);
    assert_eq!(bench.onigiris(), [Seat::Home]);
    bench.send(|view, cx| view.toggle_sidebar(cx));
    bench.hold(0.0);
    bench.assert_travels(Some(Seat::Home), Seat::Toolbar);
    bench.send(|view, cx| view.toggle_sidebar(cx));
    bench.hold(0.0);
    bench.assert_travels(Some(Seat::Toolbar), Seat::Home);
}

#[test]
fn settings_hides_its_list_of_sections_and_brings_it_back_on_its_own() {
    let mut bench = Bench::new(
        Kind::Settings(Section::General),
        super::SETTINGS_SIZE,
        &nothing_set(),
    );
    bench.hold(10_000.0);
    let width = |bench: &mut Bench| bench.find("settings-list").map(|list| list.size.width);
    assert!(
        width(&mut bench).is_some_and(|w| w > px(100.0)),
        "listed at first"
    );
    bench.send(|view, cx| view.toggle_sidebar(cx));
    bench.rest();
    assert_eq!(width(&mut bench), None, "hidden");
    let prefs = bench.model.read_with(&bench.cx, |model, _| model.prefs);
    assert!(
        !prefs.settings_sidebar && prefs.sidebar,
        "the main window's sidebar stays"
    );
    bench.send(|view, cx| view.toggle_sidebar(cx));
    bench.rest();
    assert!(width(&mut bench).is_some_and(|w| w > px(100.0)), "back");
}

#[test]
fn welcome_again_plays_the_opening_and_the_first_steps_from_the_start() {
    let mut bench = Bench::new(
        Kind::Settings(Section::General),
        super::SETTINGS_LEAST,
        &nothing_set(),
    );
    bench.model.update(&mut bench.cx, |model, cx| {
        model.saw_opening(cx);
        model.finish_steps(cx);
        model.welcome_again(cx);
        assert!(!model.prefs.opening_seen, "the opening is due");
        model.take_first_opening(cx);
        assert_eq!(model.prefs.setup, Setup::Step(0), "as on the first day");
        model.take_steps_due(true, cx);
        assert_eq!(
            model.prefs.setup,
            crate::prefs::Setup::Step(super::after_opening(0))
        );
    });
}

#[test]
fn a_narrow_settings_window_brings_its_list_over_the_page() {
    let mut bench = Bench::new(
        Kind::Settings(Section::General),
        super::SETTINGS_LEAST,
        &nothing_set(),
    );
    bench.rest();
    assert!(
        bench.find("settings-list").is_none(),
        "no room beside the page"
    );
    bench.send(|view, cx| view.toggle_sidebar(cx));
    bench.rest();
    assert!(bench.find("settings-list").is_some(), "over the page");
    bench.click("peek-scrim");
    bench.rest();
    assert!(bench.find("settings-list").is_none(), "put away");
    let prefs = bench.model.read_with(&bench.cx, |model, _| model.prefs);
    assert!(
        prefs.settings_sidebar,
        "the saved choice stays for a wider window"
    );
}

#[test]
fn in_settings_the_onigiri_lands_in_about_and_goes_to_what_s_new() {
    let mut bench = Bench::new(
        Kind::Settings(Section::General),
        super::SETTINGS_LEAST,
        &nothing_set(),
    );
    bench.hold(10_000.0);
    assert!(bench.onigiris().is_empty(), "General has none");
    bench.send(|view, cx| view.show_section(Section::About, cx));
    bench.assert_travels(None, Seat::Home);
    bench.send(|view, cx| view.open_whats_new_running(None, cx));
    bench.assert_travels(Some(Seat::Home), Seat::WhatsNew);
    bench.send(|view, cx| view.close_whats_new(cx));
    bench.assert_travels(Some(Seat::WhatsNew), Seat::Home);
}

#[test]
fn leaving_about_takes_the_onigiri_away_at_once_with_no_rice_on_the_next_page() {
    let mut bench = Bench::new(
        Kind::Settings(Section::About),
        super::SETTINGS_LEAST,
        &nothing_set(),
    );
    bench.hold(10_000.0);
    assert_eq!(bench.onigiris(), [Seat::Home]);
    bench.send(|view, cx| view.show_section(Section::General, cx));
    bench.hold(0.0);
    assert!(bench.onigiris().is_empty());
    let flying = bench
        .view
        .read_with(&bench.cx, |view, _| view.onigiri_trip().is_some());
    assert!(!flying, "no burst of rice where it no longer is");
    assert!(
        bench
            .model
            .read_with(&bench.cx, |model, _| !model.onigiri_in_settings),
        "given back to the main window"
    );
}

#[test]
fn the_main_window_has_no_onigiri_while_settings_shows_it() {
    let mut bench = Bench::new(Kind::Main, DOCKED, &nothing_set());
    bench.hold(10_000.0);
    assert_eq!(bench.onigiris(), [Seat::Home]);
    bench.model.update(&mut bench.cx, |model, cx| {
        model.hold_onigiri_in_settings(true, cx);
    });
    bench.hold(0.0);
    assert!(bench.onigiris().is_empty(), "one in all");
    bench.model.update(&mut bench.cx, |model, cx| {
        model.hold_onigiri_in_settings(false, cx);
    });
    bench.hold(0.0);
    bench.assert_travels(None, Seat::Home);
}

#[test]
fn the_onigiri_travels_back_to_the_main_window_behind_settings_once_settings_lets_it_go() {
    let mut bench = Bench::new(Kind::Main, DOCKED, &nothing_set());
    bench.hold(10_000.0);
    bench.model.update(&mut bench.cx, |model, cx| {
        model.hold_onigiri_in_settings(true, cx);
    });
    bench.hold(0.0);
    bench.cx.deactivate_window();
    bench.model.update(&mut bench.cx, |model, cx| {
        model.hold_onigiri_in_settings(false, cx);
    });
    bench.hold(0.0);
    let flying = bench
        .view
        .read_with(&bench.cx, |view, _| view.onigiri_trip().is_some());
    assert!(flying, "it travels in, not just there");
    bench.assert_travels(None, Seat::Home);
}

#[test]
fn the_onigiri_waits_for_the_window_to_be_in_front_to_travel() {
    let mut bench = Bench::new(Kind::Main, DOCKED, &nothing_set());
    bench.hold(10_000.0);
    bench.cx.deactivate_window();
    bench.offer();
    for ms in [0.0, teleport::LANDS, 10_000.0] {
        bench.hold(ms);
        assert_eq!(
            bench.onigiris(),
            [Seat::Home],
            "{ms} ms, behind another window"
        );
    }
    bench.cx.update(|window, _| window.activate_window());
    bench.hold(0.0);
    bench.assert_travels(Some(Seat::Home), Seat::Card);
}

#[test]
fn an_update_found_behind_another_window_is_offered_a_moment_after_it_comes_to_the_front() {
    let mut bench = Bench::new(Kind::Main, DOCKED, &nothing_set());
    bench.cx.deactivate_window();
    bench.find_update();
    std::thread::sleep(Duration::from_secs(1));
    bench.turn();
    assert!(bench.find("offer-card").is_none(), "nobody is looking");
    assert_eq!(bench.onigiris(), [Seat::Home]);

    bench.cx.update(|window, _| window.activate_window());
    bench.turn();
    assert!(bench.find("offer-card").is_none(), "not at once");
    let came = Instant::now();
    bench.wait("the card", |bench| bench.find("offer-card").is_some());
    assert!(came.elapsed() > Duration::from_millis(400), "time to look");
    bench.wait("the onigiri on it", |bench| {
        bench.onigiris() == [Seat::Card]
    });

    bench.cx.deactivate_window();
    bench.turn();
    assert!(bench.find("offer-card").is_some(), "it stays, once offered");
}

#[test]
fn the_onigiri_lands_flat_bounces_tall_and_never_sinks_below_its_place() {
    let mut bench = Bench::new(Kind::Main, DOCKED, &nothing_set());
    bench.hold(10_000.0);
    bench.offer();
    bench.hold(0.0);
    let (mut flattest, mut tallest) = (f32::MAX, 0.0_f32);
    for step in 0..=40 {
        bench.hold(teleport::LANDS + (teleport::RESTS - teleport::LANDS) * step as f32 / 40.0);
        let rice = bench.find("onigiri-Card").expect("it landed");
        let place = bench.find("place-Card").expect("its place");
        assert!(
            rice.bottom() <= place.bottom() + px(1.0),
            "over what is under it: {rice:?} in {place:?}"
        );
        let shape = rice.size.height / rice.size.width;
        (flattest, tallest) = (flattest.min(shape), tallest.max(shape));
    }
    assert!(flattest < 0.6, "flattened on landing: {flattest}");
    assert!(tallest > 2.0, "down as a streak: {tallest}");
    let (rice, place) = (bench.find("onigiri-Card"), bench.find("place-Card"));
    assert_eq!(rice, place, "at rest it fills its place");
}

#[test]
fn the_flight_stays_inside_the_smallest_window_with_the_sidebar() {
    let mut bench = Bench::new(Kind::Main, DOCKED, &nothing_set());
    bench.hold(10_000.0);
    bench.offer();
    bench.hold(0.0);
    let from = bench.find("place-Home").expect("the head of the sidebar");
    let to = bench.find("place-Card").expect("the card");
    for step in 0..=20 {
        let at = teleport::along(from.center(), to.center(), step as f32 / 20.0);
        assert!(
            at.x > px(0.0) && at.x < px(DOCKED.0) && at.y > px(0.0) && at.y < px(DOCKED.1),
            "{at:?}"
        );
    }
}

/// The window at the first of the first steps, with the ProArt shown.
fn first_time() -> Bench {
    let mut bench = Bench::new(Kind::Main, DOCKED, &nothing_set());
    bench.model.update(&mut bench.cx, |model, cx| {
        let index = model
            .devices
            .iter()
            .position(|entry| entry.info.id == MD301)
            .expect("that mouse");
        model.select(index, cx);
        model.set_setup(Setup::New, cx);
        model.take_first_opening(cx);
        assert_eq!(model.prefs.setup, Setup::Step(0), "the first time");
        model.take_first_opening(cx);
        assert_eq!(model.prefs.setup, Setup::Step(0), "and only once");
    });
    bench.turn();
    bench
}

impl Bench {
    fn step(&self) -> Setup {
        self.model.read_with(&self.cx, |model, _| model.prefs.setup)
    }

    /// Clicks, then waits for the first steps to come to `step`.
    fn click_to(&mut self, name: &str, step: u8) {
        self.click(name);
        self.wait(&format!("step {step} after {name}"), |bench| {
            bench.step() == Setup::Step(step)
        });
    }

    /// What the mouse would set off.
    fn fire(&mut self, action: Action) {
        let step = Step::Press(action);
        self.model.update(&mut self.cx, |model, cx| {
            model.apply(
                Event::Step {
                    step,
                    carried_out: false,
                },
                cx,
            );
        });
        self.turn();
    }
}

#[test]
fn the_first_steps_set_a_button_and_end_at_home() {
    let mut bench = first_time();
    bench.click("first-next");
    assert_eq!(
        bench.step(),
        Setup::Step(0),
        "the onigiri is made where the heap lay before it moves on"
    );
    bench.wait("the next step once it is made", |bench| {
        bench.step() == Setup::Step(1)
    });
    bench.assert_inside("first-next", DOCKED, "the smallest window");
    // The permission is only asked for where it is missing.
    bench.click_to("first-next", 3);
    bench.click("first-Back-0");
    bench.click("first-idea-1");
    bench.wait("the thread to be tied", |bench| {
        bench.step() == Setup::Step(4)
    });
    let saved = bench.saved(MD301, &back_bit(&bench));
    assert!(
        saved.is_object(),
        "the gesture is the button's for good: {saved}"
    );

    assert!(bench.find("first-next").is_none(), "nothing tried yet");
    bench.fire(Action::Media(0xe9));
    assert!(bench.find("first-said").is_some(), "what it did is said");
    bench.fire(Action::Media(0xe9));
    assert!(bench.find("first-next").is_none(), "one direction, twice");
    bench.fire(Action::Media(0xb5));
    bench.assert_inside("first-next", DOCKED, "two directions work");
    bench.click_to("first-next", 5);
    bench.click("first-finish");
    bench.wait("Home", |bench| {
        bench.find("settings").is_some() || bench.step() == Setup::Done
    });
    assert_eq!(bench.step(), Setup::Done);
    assert!(bench.saved(MD301, &back_bit(&bench)).is_object());
}

fn back_bit(bench: &Bench) -> String {
    bench.model.read_with(&bench.cx, |model, _| {
        model.bit("Back").expect("a Back button").to_string()
    })
}

#[test]
fn going_back_takes_the_choice_back_and_can_choose_again() {
    let mut bench = first_time();
    bench.click_to("first-next", 1);
    bench.click_to("first-next", 3);
    bench.click("first-Back-0");
    bench.click("first-idea-1");
    bench.wait("the thread to be tied", |bench| {
        bench.step() == Setup::Step(4)
    });
    bench.click_to("first-back", 3);
    assert!(
        bench.saved(MD301, &back_bit(&bench)).is_null(),
        "the button is its own again"
    );
    bench.assert_inside("first-idea-0", DOCKED, "another action to choose");
    bench.click("first-back");
    assert!(
        bench.find("first-idea-0").is_none(),
        "another button to choose"
    );
    bench.click_to("first-back", 1);
    bench.click_to("first-back", 0);
    assert!(bench.find("first-back").is_none(), "nowhere further back");
}

#[test]
fn the_first_steps_never_draw_a_mouse_that_is_not_here() {
    let mut bench = first_time();
    bench.model.update(&mut bench.cx, |model, cx| {
        model.apply(Event::Disconnected(MD301.into()), cx);
    });
    bench.wait("any mouse to stand in", |bench| {
        bench.model.read_with(&bench.cx, |model, _| {
            model.current().id == musubi_devices::ANY_MOUSE
        })
    });
}

#[test]
fn putting_the_button_off_leaves_the_mouse_as_it_was() {
    let mut bench = first_time();
    bench.click_to("first-next", 1);
    bench.click_to("first-next", 3);
    bench.click("first-Back-0");
    bench.click_to("first-later", 5);
    assert!(bench.saved(MD301, &back_bit(&bench)).is_null());
    bench.assert_inside("first-finish", DOCKED, "the way on");
}

#[test]
fn the_first_steps_carry_on_where_they_were() {
    let mut bench = first_time();
    for step in [1, 3, 5] {
        bench.model.update(&mut bench.cx, |model, cx| {
            model.set_setup(Setup::Step(step), cx);
        });
        bench.show(|view, _| view.first = super::setup::FirstSteps::new());
        bench.rest();
        assert_eq!(bench.step(), Setup::Step(step));
        assert!(bench.find("first-title").is_some());
    }
    // Trying needs the button, which starting again forgot: it is chosen again.
    bench.model.update(&mut bench.cx, |model, cx| {
        model.set_setup(Setup::Step(4), cx);
    });
    bench.show(|view, _| view.first = super::setup::FirstSteps::new());
    bench.wait("the choice again", |bench| bench.step() == Setup::Step(3));
}

#[test]
fn the_opening_makes_the_onigiri_so_a_first_launch_starts_at_the_mouse() {
    let mut bench = Bench::new(Kind::Main, DOCKED, &nothing_set());
    bench.model.update(&mut bench.cx, |model, cx| {
        let prefs = model.prefs;
        model.set_prefs(
            crate::prefs::Prefs {
                steps_round: super::STEPS_ROUND,
                ..prefs
            },
            cx,
        );
        model.take_steps_due(true, cx);
        assert_eq!(
            model.prefs.setup,
            Setup::Done,
            "nothing new for one who went through"
        );
        model.set_setup(Setup::New, cx);
        model.take_first_opening(cx);
        model.take_steps_due(true, cx);
        assert_eq!(model.prefs.setup, Setup::Step(1), "past the rice");
    });
}

#[test]
fn a_newer_round_of_steps_starts_where_it_begins() {
    assert_eq!(super::first_step_due(super::STEPS_ROUND), None);
    assert_eq!(super::first_step_due(0), Some(0));
    assert_eq!(super::after_opening(0), 1);
    assert_eq!(super::after_opening(3), 3);
}

#[test]
fn every_section_of_settings_draws() {
    for section in Section::SHOWN {
        let mut bench = Bench::new(
            Kind::Settings(*section),
            super::SETTINGS_LEAST,
            &nothing_set(),
        );
        bench.rest();
    }
}

#[test]
fn the_joystick_holds_every_direction_that_goes_on_and_lets_them_go() {
    let mut bench = Bench::new(Kind::Main, OPENING, &with(MX_3S, GESTURE, &volume()));
    bench.open(MX_3S, "Gesture");
    bench.feel();
    bench.click("joystick");
    let saved = bench.saved(MX_3S, GESTURE);
    assert_eq!(saved["gesture"]["up"]["hold"], json!(true));
    assert_eq!(saved["gesture"]["down"]["hold"], json!(true));
    assert!(
        saved["gesture"]["left"].get("hold").is_none(),
        "skipping tracks over and over is no joystick: {saved}"
    );
    bench.click("diagonals");
    assert_eq!(
        bench.saved(MX_3S, GESTURE)["gesture"]["diagonals"],
        json!(true)
    );
    bench.click("diagonals");
    bench.click("joystick");
    assert_eq!(
        bench.saved(MX_3S, GESTURE)["gesture"],
        volume(),
        "as it was"
    );
}

#[test]
fn sensitivity_is_set_for_all_or_for_each_side_and_the_other_does_nothing() {
    let mut bench = Bench::new(Kind::Main, OPENING, &with(MX_3S, GESTURE, &volume()));
    bench.open(MX_3S, "Gesture");
    bench.feel();
    let up = "step-0-more";
    bench.click(up);
    assert_eq!(
        bench.saved(MX_3S, GESTURE)["gesture"],
        volume(),
        "a side is off while one serves them all"
    );
    bench.click("step-all-more");
    assert_eq!(bench.saved(MX_3S, GESTURE)["gesture"]["step"], json!(40));
    bench.click("same-sensitivity");
    bench.click(up);
    let saved = bench.saved(MX_3S, GESTURE);
    assert_eq!(saved["gesture"]["steps"]["up"], json!(20));
    assert_eq!(saved["gesture"]["steps"]["down"], json!(40));
    bench.click("step-all-less");
    assert_eq!(bench.saved(MX_3S, GESTURE), saved, "and now the shared one");
    bench.click("same-sensitivity");
    assert!(
        bench.saved(MX_3S, GESTURE)["gesture"]
            .get("steps")
            .is_none()
    );
    bench.click("same-sensitivity");
    assert_eq!(bench.saved(MX_3S, GESTURE), saved, "each side's is kept");
}

#[test]
fn what_leaves_a_gesture_on_is_saved() {
    let mut bench = Bench::new(Kind::Main, ROOMY, &with(MX_3S, GESTURE, &volume()));
    bench.open(MX_3S, "Gesture");
    bench.feel();
    for (choice, latch) in [("latch-1", "tap"), ("latch-2", "long-press")] {
        bench.click(choice);
        assert_eq!(
            bench.saved(MX_3S, GESTURE)["gesture"]["latch"],
            json!(latch)
        );
    }
    bench.click("latch-0");
    assert_eq!(bench.saved(MX_3S, GESTURE)["gesture"], volume());
}

#[test]
fn one_direction_is_held_from_its_own_options() {
    let mut bench = Bench::new(Kind::Main, OPENING, &with(MX_3S, GESTURE, &volume()));
    bench.open(MX_3S, "Gesture");
    bench.show(|view, cx| {
        view.open_palette(Some(Slot::Swipe(musubi_core::Direction::Up)), cx);
    });
    bench.click("hold");
    let saved = bench.saved(MX_3S, GESTURE);
    assert_eq!(saved["gesture"]["up"]["hold"], json!(true));
    assert!(saved["gesture"]["down"].get("hold").is_none(), "{saved}");
}

#[test]
fn a_step_saved_by_a_newer_version_shows_the_last_step_here() {
    let mut bench = Bench::new(Kind::Main, DOCKED, &nothing_set());
    bench.model.update(&mut bench.cx, |model, cx| {
        model.set_setup(crate::prefs::Setup::Step(super::setup::DONE + 3), cx);
    });
    bench.hold(10_000.0);
    assert!(
        bench.find("first-finish").is_some(),
        "the last step, not a crash"
    );
}

#[test]
fn a_narrow_window_brings_the_sidebar_over_the_page_and_a_click_puts_it_away() {
    let mut bench = Bench::new(Kind::Main, SMALLEST, &nothing_set());
    bench.hold(10_000.0);
    assert!(
        bench.find("sidebar-top").is_none(),
        "no room beside the page"
    );
    assert_eq!(bench.onigiris(), [Seat::Toolbar]);
    bench.send(|view, cx| view.toggle_sidebar(cx));
    bench.hold(0.0);
    bench.assert_travels(Some(Seat::Toolbar), Seat::Home);
    bench.hold(10_000.0);
    bench.rest();
    assert!(bench.find("sidebar-top").is_some(), "over the page");
    let prefs = bench.model.read_with(&bench.cx, |model, _| model.prefs);
    assert!(prefs.sidebar, "the saved choice stays for a wider window");
    bench.click("peek-scrim");
    bench.hold(10_000.0);
    bench.rest();
    assert!(bench.find("sidebar-top").is_none(), "put away");
}

#[test]
fn a_narrow_window_shows_the_mouse_or_the_editor_one_at_a_time() {
    let mut bench = Bench::new(Kind::Main, SMALLEST, &nothing_set());
    bench.open(MX_3S, "Gesture");
    bench.show(|view, cx| view.back_to_the_mouse(cx));
    bench.rest();
    assert!(bench.find("control-0").is_some(), "the mouse's controls");
    assert!(bench.find("mode-2").is_none(), "no editor beside them");
    let gesture = bench.view.update(&mut bench.cx, |view, cx| {
        let controls = view.controls(cx);
        controls
            .iter()
            .position(|found| found.spot.name == "Gesture")
    });
    bench.click(&format!("control-{}", gesture.expect("Gesture")));
    bench.rest();
    assert!(
        bench.find("control-0").is_none(),
        "the editor in place of the mouse"
    );
    bench.assert_inside("mode-2", SMALLEST, "the editor");
    bench.assert_inside("back", SMALLEST, "the way back");
    bench.click("back");
    bench.rest();
    assert!(bench.find("control-0").is_some(), "the mouse again");
    assert!(bench.find("back").is_none());
    bench.click(&format!("control-{}", gesture.expect("Gesture")));
    bench.show(|view, cx| view.show_device(0, cx));
    bench.rest();
    assert!(
        bench.find("back").is_none(),
        "another mouse starts at its picture"
    );
}

/// From the question to the mouse's own memory and back, through the agent.
#[test]
fn a_mouses_memory_changes_only_once_agreed_and_is_given_back() {
    let mut bench = Bench::new(Kind::Main, DOCKED, &nothing_set());
    bench.open(G203, "DPI");
    bench.click("mode-2");
    bench.assert_inside("memory-cancel", DOCKED, "asked first");
    bench.click("memory-cancel");
    bench.rest();
    assert!(!bench.written(G203));
    assert_eq!(bench.saved(G203, DPI), Value::Null);

    bench.click("mode-2");
    bench.click("memory-allow");
    bench.rest();
    assert!(
        !bench.written(G203),
        "agreed, and still nothing to write for"
    );
    bench.click("preset-1");
    bench.wait("the mouse to be written", |bench| bench.written(G203));
    assert!(bench.saved(G203, DPI).get("gesture").is_some());
    bench.assert_inside("restore-mouse", DOCKED, "the way back shows");
    bench.assert_inside("memory-warning", DOCKED, "all of what it says");
    bench.click("restore-mouse");
    bench.wait("the mouse to be given back", |bench| !bench.written(G203));
    assert_eq!(bench.saved(G203, DPI), Value::Null);
}

#[test]
fn a_settings_file_that_could_not_be_read_is_kept_by_the_first_change() {
    let mut bench = Bench::new(Kind::Main, DOCKED, &nothing_set());
    let file = bench.folder.join("config.json");
    let kept = bench.folder.join("config.broken.json");
    std::fs::write(&file, "{ broken").expect("broken");
    bench
        .model
        .update(&mut bench.cx, |model, _| model.config_unreadable = true);
    bench.open(MX_3S, "Gesture");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ broken");

    bench.click("mode-2");
    bench.click("preset-1");
    bench.rest();
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), "{ broken");
    assert!(bench.saved(MX_3S, GESTURE).get("gesture").is_some());
    assert!(store::load(&file).is_ok());
}

#[test]
fn a_settings_file_that_cannot_be_kept_is_never_written_over() {
    let mut bench = Bench::new(Kind::Main, DOCKED, &nothing_set());
    // A file where the folder was, so nothing in it can be moved or written.
    std::fs::remove_dir_all(&bench.folder).expect("removed");
    std::fs::write(&bench.folder, "in the way").expect("blocked");
    bench
        .model
        .update(&mut bench.cx, |model, _| model.config_unreadable = true);
    bench.open(MX_3S, "Gesture");
    bench.click("mode-2");
    bench.click("preset-1");
    bench.rest();
    bench.model.read_with(&bench.cx, |model, _| {
        assert!(model.save_error.is_some(), "the window says so");
        // Windows says the settings file is gone, not that its folder is no folder.
        if cfg!(unix) {
            assert!(model.config_unreadable, "and the next change tries again");
        }
    });
    std::fs::remove_file(&bench.folder).expect("removed");
}

#[test]
fn a_broken_settings_file_deleted_meanwhile_does_not_stop_saving() {
    let mut bench = Bench::new(Kind::Main, DOCKED, &nothing_set());
    std::fs::remove_file(bench.folder.join("config.json")).expect("removed");
    bench
        .model
        .update(&mut bench.cx, |model, _| model.config_unreadable = true);
    bench.open(MX_3S, "Gesture");
    bench.click("mode-2");
    bench.click("preset-1");
    bench.rest();
    assert!(bench.saved(MX_3S, GESTURE).get("gesture").is_some());
    bench.model.read_with(&bench.cx, |model, _| {
        assert!(model.save_error.is_none() && model.config_kept.is_none());
    });
}

#[test]
fn an_appearance_file_that_could_not_be_read_is_kept_by_the_next_choice() {
    let mut bench = Bench::new(
        Kind::Settings(Section::General),
        super::SETTINGS_SIZE,
        &nothing_set(),
    );
    let file = bench.folder.join("appearance.json");
    std::fs::write(&file, "{ broken").expect("broken");
    bench
        .model
        .update(&mut bench.cx, |model, _| model.prefs_unreadable = true);
    bench.click("download-pictures");
    let kept = std::fs::read_to_string(bench.folder.join("appearance.broken.json"));
    assert_eq!(kept.expect("kept"), "{ broken");
    let saved = std::fs::read_to_string(&file).expect("saved");
    assert!(serde_json::from_str::<Value>(&saved).is_ok(), "{saved}");
}

#[test]
fn a_slider_dragged_over_another_moves_only_itself() {
    let mut config = nothing_set();
    config["scrolling"] = json!({ "smoothVertical": true });
    let mut bench = Bench::new(Kind::Main, OPENING, &config);
    bench.show(|view, _| view.page = Page::AllMice);
    bench.rest();
    let step = bench.find("step").expect("the step's slider");
    let gain = bench.find("gain").expect("the speed's slider");
    let feel = |bench: &Bench| {
        bench
            .model
            .read_with(&bench.cx, |model, _| model.scrolling().feel)
    };
    let before = feel(&bench);
    let left = Some(MouseButton::Left);
    let none = Modifiers::none();
    bench
        .cx
        .simulate_mouse_down(step.center(), MouseButton::Left, none);
    let pressed = feel(&bench);
    assert_ne!(pressed.step, before.step, "it goes where it is pressed");
    bench.cx.simulate_mouse_move(gain.center(), left, none);
    bench
        .cx
        .simulate_mouse_up(gain.center(), MouseButton::Left, none);
    assert_eq!(feel(&bench).gain, before.gain, "only crossed");
    assert_eq!(feel(&bench).step, pressed.step);

    bench.cx.simulate_mouse_move(step.center(), left, none);
    assert_eq!(
        feel(&bench).step,
        pressed.step,
        "a drag from elsewhere moves nothing"
    );
}

#[test]
fn two_presets_nudged_at_once_are_both_sent_and_a_pick_wins() {
    let mut bench = Bench::new(Kind::Main, OPENING, &nothing_set());
    bench.open(MD301, "DPI");
    let presets = |bench: &Bench| {
        bench.model.read_with(&bench.cx, |model, _| {
            let mouse = &model.entry().mouse;
            mouse.settings.as_ref().expect("read").dpi_presets.clone()
        })
    };
    bench.show(|view, cx| {
        view.nudge_dpi(0, 1250, cx);
        view.nudge_dpi(1, 1650, cx);
        view.nudge_dpi(2, 2450, cx);
        view.pick_dpi(2, 3200, cx);
    });
    bench
        .cx
        .executor()
        .advance_clock(super::settings::DPI_SETTLE);
    bench.wait("every preset to be written", |bench| {
        presets(bench) == [1250, 1650, 3200]
    });
}

#[test]
fn a_nudge_goes_to_the_mouse_it_was_made_on() {
    let mut bench = Bench::new(Kind::Main, OPENING, &nothing_set());
    bench.open(MD301, "DPI");
    bench.show(|view, cx| view.nudge_dpi(0, 1250, cx));
    bench.open(MX_3S, "Gesture");
    bench
        .cx
        .executor()
        .advance_clock(super::settings::DPI_SETTLE);
    bench.wait("the first mouse to be written", |bench| {
        bench.model.read_with(&bench.cx, |model, _| {
            let entry = model.devices.iter().find(|entry| entry.info.id == MD301);
            let settings = entry.and_then(|entry| entry.mouse.settings.as_ref());
            settings.is_some_and(|settings| settings.dpi_presets[0] == 1250)
        })
    });
}

/// The app's own icon is no file of this repository's, so macOS's Calendar stands for any.
#[cfg(target_os = "macos")]
#[test]
fn an_apps_icon_loads_after_the_frame_that_asked_for_it() {
    const CALENDAR: &str = "/System/Applications/Calendar.app/Contents/MacOS/Calendar";
    let mut bench = Bench::new(Kind::Main, DOCKED, &nothing_set());
    let icon = |bench: &Bench| {
        bench
            .view
            .read_with(&bench.cx, |view, _| view.app_icon(CALENDAR))
    };
    assert!(icon(&bench).is_none(), "drawing does not wait for it");
    bench.wait("the icon", |bench| icon(bench).is_some());
}

#[test]
fn restoring_the_mice_gives_back_every_one() {
    let mut config = with(G203, DPI, &volume());
    config["mouse_memory"] = json!([G203]);
    let mut bench = Bench::new(
        Kind::Settings(Section::General),
        super::SETTINGS_SIZE,
        &config,
    );
    bench.wait("the mouse to be written", |bench| bench.written(G203));
    bench.click("restore-mice");
    bench.wait("the mouse to be given back", |bench| !bench.written(G203));
    assert_eq!(bench.saved(G203, DPI), Value::Null);
    assert_eq!(bench.saved(MD301, DPI), Value::Null);
}

/// The report is only as useful as what the person can send, so it is copied whole.
#[test]
fn a_report_fits_the_smallest_window_and_is_copied_whole() {
    let mut bench = Bench::new(Kind::Main, DOCKED, &nothing_set());
    let heard = vec![
        (
            Duration::from_millis(1_500),
            "mouse button 9 down".to_owned()
        );
        40
    ];
    bench.show(|view, cx| {
        view.reporting = Some(Reporting::of("- A Mouse (1a2c:0e24)", heard));
        view.set_overlay(Overlay::Report, cx);
    });
    for button in ["report-close", "report-copy", "report-issue"] {
        bench.assert_inside(button, DOCKED, "the report");
    }
    bench.click("report-copy");
    let copied = bench
        .app
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("copied");
    assert!(copied.contains("1a2c:0e24"), "{copied}");
    assert_eq!(copied.matches("- 1.5 s, mouse button 9 down").count(), 40);
}
