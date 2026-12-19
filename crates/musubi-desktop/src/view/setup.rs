//! The first steps, after the opening: an onigiri is made while a button is set. The heap of
//! rice the opening left is packed, the onigiri wakes once Musubi may press keys, and the thread
//! from the first button ties round it. Each step can be put off, none of it left: it carries on
//! where it was the next time the window opens.

use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, ClickEvent, Context, FontWeight, InteractiveElement as _, IntoElement as _,
    MouseButton, ParentElement as _, PathBuilder, Pixels, Point, Rgba, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, fill, point,
    prelude::FluentBuilder as _, px, rgb, size, transparent_black,
};
use musubi_core::{Action, Binding, Direction, Gesture};

use super::{
    ControlState, LOCKED, MusubiWindow, Tagged as _, frame,
    frame::TitleBar as _,
    ideas::{IDEAS, Idea},
    onigiri::{self, Expression},
    updates,
};
use crate::{
    assets::{Icon, icon},
    i18n::{Msg, msg},
    layout,
    login::AtLogin,
    motion::mix,
    motion::{self, Curve, EASE_OUT, SOFT_OUT, Timing},
    prefs::{Look, Setup},
    rice::{self, HEAP, Stage, Tone},
};

/// The steps, by the number kept in `Setup::Step`.
const RICE: u8 = 0;
const MOUSE: u8 = 1;
const ALLOW: u8 = 2;
const BUTTON: u8 = 3;
const TRY: u8 = 4;
pub(super) const DONE: u8 = 5;

/// The round each step came in. Steps a version adds get the next round, and whoever went
/// through the earlier rounds is shown only those (`Prefs::steps_round`).
const ROUNDS: [u8; 6] = [1; 6];
pub(crate) const STEPS_ROUND: u8 = newest(&ROUNDS);

const fn newest(rounds: &[u8]) -> u8 {
    let (mut i, mut most) = (0, 0);
    while i < rounds.len() {
        if rounds[i] > most {
            most = rounds[i];
        }
        i += 1;
    }
    most
}

/// The step to start at where `round` was gone through, if any is due.
pub(crate) fn first_step_due(round: u8) -> Option<u8> {
    (RICE..=DONE).find(|&step| ROUNDS[usize::from(step)] > round)
}

/// The step to begin at after the opening, which makes the onigiri the rice step would.
pub(crate) fn after_opening(step: u8) -> u8 {
    if step == RICE { MOUSE } else { step }
}

/// The ideas offered for a first button, by their place in `IDEAS`: media, workspaces, tabs.
const OFFERED: [usize; 3] = [1, 0, 2];
/// Directions to try before it counts as working.
const ENOUGH: usize = 2;

const PACKING: f32 = 1.5;
const THREADING: f32 = 0.65;
const TYING: f32 = 0.45;
const BOWING: f32 = 0.4;
const HOPPING: f32 = 0.6;
const BURSTING: f32 = 1.1;
const SAYING: Duration = Duration::from_millis(1400);
const BLINKS_EVERY: f32 = 3.6;
/// What is said once a thing is done, before the next step.
const PAUSE: Duration = Duration::from_millis(900);
const GLIDES: Timing = Timing::new(700, EASE_OUT);
const ROLL: Curve = Curve::new(0.65, 0.0, 0.35, 1.0);
const THREAD: u32 = 0x2f8dff;

/// Where the onigiri stands at each step, on the stage: its middle and its size.
const STANDS: [(f32, f32, f32); 6] = [
    (700.0, 430.0, 250.0),
    (822.0, 452.0, 190.0),
    (700.0, 430.0, 250.0),
    (862.0, 480.0, 150.0),
    (856.0, 478.0, 156.0),
    (700.0, 425.0, 262.0),
];
/// Where the mouse is, at the steps that show it.
const MICE: [Option<(f32, f32, f32)>; 6] = [
    None,
    Some((575.0, 275.0, 300.0)),
    None,
    Some((650.0, 262.0, 390.0)),
    Some((640.0, 258.0, 370.0)),
    None,
];

pub(super) struct FirstSteps {
    /// When this step was first drawn.
    since: Instant,
    /// The last step drawn, to tell a new one.
    drawn: Option<u8>,
    /// When the heap began to be packed.
    packed: Option<Instant>,
    button: Option<&'static str>,
    idea: Option<usize>,
    tied: Option<Instant>,
    tried: Vec<Direction>,
    /// What a tried direction did, and when.
    said: Option<(SharedString, Instant)>,
    hopped: Option<Instant>,
    face: Option<(Expression, Instant)>,
    burst: Option<((f32, f32), Instant)>,
    /// The model's count of actions at the last frame (`Model::fired`).
    fired: u64,
    at_login: bool,
    /// On to the next step at this moment.
    next_at: Option<(u8, Instant)>,
    /// The step these began at, shown even where an earlier round holds it: the rice after the
    /// opening.
    from: Option<u8>,
}

impl FirstSteps {
    pub(super) fn new() -> Self {
        #[cfg(debug_assertions)]
        if let Some(button) = super::scene::first_button() {
            let long_ago = Instant::now().checked_sub(Duration::from_secs(9));
            return Self {
                button: Some(button),
                idea: Some(OFFERED[0]),
                tied: long_ago,
                ..Self::start()
            };
        }
        Self::start()
    }

    fn start() -> Self {
        Self {
            since: Instant::now(),
            drawn: None,
            packed: None,
            button: None,
            idea: None,
            tied: None,
            tried: Vec::new(),
            said: None,
            hopped: None,
            face: None,
            burst: None,
            fired: 0,
            at_login: true,
            next_at: None,
            from: None,
        }
    }
}

fn seconds(since: Option<Instant>) -> f32 {
    since.map_or(f32::MAX, |since| since.elapsed().as_secs_f32())
}

/// The onigiri's hop `t` of the way: across, down and up, as shares of its size.
fn hop(t: f32) -> (f32, f32, f32) {
    const KEYS: [(f32, (f32, f32, f32)); 5] = [
        (0.0, (1.0, 1.0, 0.0)),
        (0.2, (1.13, 0.85, 0.0)),
        (0.5, (0.92, 1.1, 0.15)),
        (0.78, (1.1, 0.88, 0.0)),
        (1.0, (1.0, 1.0, 0.0)),
    ];
    if !(0.0..1.0).contains(&t) {
        return KEYS[0].1;
    }
    let next = KEYS.iter().position(|(at, _)| *at > t).unwrap_or(4);
    let ((a, from), (b, to)) = (KEYS[next - 1], KEYS[next]);
    let e = EASE_OUT.at((t - a) / (b - a));
    (
        mix(from.0, to.0, e),
        mix(from.1, to.1, e),
        mix(from.2, to.2, e),
    )
}

/// What the canvas under the words draws: all of it read before, so painting only paints.
struct Scene {
    stage: Stage,
    /// The onigiri's middle and size, on the stage.
    stands: (f32, f32, f32),
    /// Seconds into packing the heap; `None` leaves the heap as it lies.
    packing: Option<f32>,
    ball: bool,
    hop: (f32, f32, f32),
    face: Option<Option<(Expression, f32)>>,
    /// Where the thread starts, how much of it is out, of the band and of the bow.
    thread: Option<((f32, f32), f32)>,
    band: f32,
    bow: f32,
    burst: Option<((f32, f32), f32)>,
    dark: bool,
}

impl MusubiWindow {
    /// The whole window while the first steps last.
    pub(super) fn first_steps(
        &mut self,
        step: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // A newer version may have saved a step this one does not have.
        let step = self.step_on(step.min(DONE), cx);
        self.stand_in_for_a_missing_mouse(cx);
        let p = self.palette;
        let viewport = window.viewport_size();
        self.window_height = viewport.height.as_f32();
        let stage = Stage::within(viewport.width.as_f32(), viewport.height.as_f32());
        let buttons = self.first_buttons(cx);
        self.hear(step, &buttons, &stage, cx);
        let (x, y, across) = STANDS[usize::from(step.min(DONE))];
        let stands = (
            self.follow(("first-x", 0), x, &GLIDES),
            self.follow(("first-y", 0), y, &GLIDES),
            self.follow(("first-size", 0), across, &GLIDES),
        );
        let scene = self.first_scene(step, stage, stands, cx);
        let middle = stage.at(stands.0, stands.1);
        let side = stands.2 * stage.unit;
        let mouse = MICE[usize::from(step.min(DONE))]
            .map(|place| self.first_mouse(step, place, &stage, &buttons, cx));
        let said = self
            .first
            .said
            .as_ref()
            .filter(|(_, at)| at.elapsed() < SAYING)
            .map(|(said, _)| said.clone());
        if said.is_some() {
            self.redraw_in(SAYING, cx);
        }
        let places = self.places.clone();
        let chrome = self.chrome("Musubi", None, cx);
        let font = self.font.as_ref().and_then(|(_, font)| font.clone());
        let at = |(x, y): (f32, f32)| {
            let (left, top) = stage.at(x, y);
            div().absolute().left(px(left)).top(px(top))
        };
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.content)
            .text_color(p.text)
            .when_some(font, |root, font| root.font_family(font))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .children(chrome)
            .child(div().id("first-top").h(px(52.0)).flex_none().drags_window())
            .children(mouse)
            .child(
                canvas(
                    move |_, _, _| {
                        // For the onigiri to leave from when the steps are over.
                        let mut seats = places.get();
                        seats[super::seats::Seat::Steps as usize] = Some(Bounds::centered_at(
                            point(px(middle.0), px(middle.1)),
                            size(px(side), px(side)),
                        ));
                        places.set(seats);
                    },
                    move |_, (), window, _| scene.paint(window),
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .child(
                at((
                    76.0,
                    if step == BUTTON && self.first.button.is_some() {
                        118.0
                    } else {
                        172.0
                    },
                ))
                .w(px(380.0 * stage.unit.min(1.15)))
                .child(self.first_words(step, cx)),
            )
            .when(self.goes_back(step, cx), |root| {
                root.child(self.first_back(step, window, cx))
            })
            .children(said.map(|said| {
                at((640.0, 500.0)).child(
                    div()
                        .tagged("first-said")
                        .px(px(16.0))
                        .py(px(10.0))
                        .rounded(px(p.radius_card))
                        .bg(super::buttons::float(p))
                        .border_1()
                        .border_color(p.control_border)
                        .shadow_lg()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(said),
                )
            }))
            .children(self.corner_lights(cx))
            .into_any_element()
    }

    /// Passes over a step that has nothing to ask, and notes when a new one starts.
    fn step_on(&mut self, step: u8, cx: &mut Context<Self>) -> u8 {
        let mut step = step;
        self.first.from.get_or_insert(step);
        if let Some((next, at)) = self.first.next_at {
            if at <= Instant::now() {
                self.first.next_at = None;
                step = self.go_to(next, step, cx);
            } else {
                self.redraw_in(at - Instant::now(), cx);
            }
        }
        if step == ALLOW && !self.asks_to_allow(cx) {
            step = self.go_to(BUTTON, step, cx);
        }
        // Started again here, past the button it was about.
        if step == TRY && self.first.button.is_none() {
            step = self.go_to(BUTTON, step, cx);
        }
        if self.first.drawn != Some(step) {
            self.first.drawn = Some(step);
            self.first.since = Instant::now();
            self.first.fired = self.model.read(cx).fired().0;
            if step > RICE && self.first.packed.is_none() {
                // Opened again past the first step: the onigiri is made already.
                self.first.packed = Instant::now().checked_sub(Duration::from_secs(9));
            }
            let face = match step {
                DONE => Some(Expression::Happy),
                _ => None,
            };
            if let Some(face) = face {
                self.first.face = Some((face, Instant::now()));
                self.first.hopped = Some(Instant::now());
            }
        }
        step
    }

    /// Picks Any mouse while the chosen one is not connected: its picture would pass for the
    /// mouse on the desk.
    fn stand_in_for_a_missing_mouse(&self, cx: &mut Context<Self>) {
        let any = {
            let model = self.model.read(cx);
            if model.entry().connected {
                return;
            }
            model
                .devices
                .iter()
                .position(|entry| entry.info.id == musubi_devices::ANY_MOUSE && entry.connected)
        };
        if let Some(index) = any {
            let model = self.model.clone();
            // Not while drawing the model.
            cx.defer(move |cx| model.update(cx, |model, cx| model.select(index, cx)));
        }
    }

    fn asks_to_allow(&self, cx: &Context<Self>) -> bool {
        cfg!(target_os = "macos") && !self.access(cx).0
    }

    /// Whether this step is shown here: one of a round not gone through, or the one begun at.
    fn shows(&self, step: u8, cx: &gpui::App) -> bool {
        let round = self.prefs(cx).steps_round;
        ROUNDS
            .get(usize::from(step))
            .is_some_and(|due| *due > round)
            || self.first.from == Some(step)
    }

    /// The first step from `step` on that is shown here.
    fn onward_from(&self, step: u8, cx: &gpui::App) -> Option<u8> {
        (step..=DONE).find(|&step| self.shows(step, cx))
    }

    /// The nearest step shown here before `step`.
    fn shown_before(&self, step: u8, cx: &gpui::App) -> Option<u8> {
        (RICE..step).rev().find(|&step| self.shows(step, cx))
    }

    /// Moves on to `step`, or the next one shown, while drawing `drawn`; past the last, the
    /// steps are over. Returns the step to draw now.
    fn go_to(&mut self, step: u8, drawn: u8, cx: &mut Context<Self>) -> u8 {
        let model = self.model.clone();
        let Some(step) = self.onward_from(step, cx) else {
            let this = cx.entity();
            cx.defer(move |cx| this.update(cx, |this, cx| this.finish_steps(cx)));
            return drawn;
        };
        #[cfg(debug_assertions)]
        super::scene::stepped(step);
        // Not while drawing the model.
        cx.defer(move |cx| {
            model.update(cx, |model, cx| model.set_setup(Setup::Step(step), cx));
        });
        step
    }

    /// Goes to `step`, or the next one shown; past the last, the steps are over.
    fn step_to(&mut self, step: u8, cx: &mut Context<Self>) {
        self.first.next_at = None;
        let Some(step) = self.onward_from(step, cx) else {
            self.finish_steps(cx);
            return;
        };
        #[cfg(debug_assertions)]
        super::scene::stepped(step);
        self.model
            .update(cx, |model, cx| model.set_setup(Setup::Step(step), cx));
        cx.notify();
    }

    /// Goes back to `step`, or the nearest one shown before it.
    fn step_back_to(&mut self, step: u8, cx: &mut Context<Self>) {
        let back = if self.shows(step, cx) {
            Some(step)
        } else {
            self.shown_before(step, cx)
        };
        if let Some(back) = back {
            self.step_to(back, cx);
        }
    }

    /// The buttons a first gesture can go on: not clicks, not wheels, and none that would need
    /// the mouse's own memory changed.
    fn first_buttons(&self, cx: &Context<Self>) -> Vec<ControlState> {
        let model = self.model.read(cx);
        let info = model.current();
        let spots = layout::spots(&info.id, layout::View::Angled);
        self.controls(cx)
            .into_iter()
            .filter(|control| {
                !LOCKED.contains(&control.spot.name)
                    && !control.step
                    && control.bit.is_some_and(|bit| info.memory.needs & bit == 0)
                    && spots.iter().any(|spot| spot.name == control.spot.name)
            })
            .collect()
    }

    /// Follows the real mouse: the one whose button is pressed, the button, then the gesture.
    fn hear(&mut self, step: u8, buttons: &[ControlState], stage: &Stage, cx: &mut Context<Self>) {
        if step == MOUSE
            && let Some(index) = self.model.read(cx).pressing()
        {
            let model = self.model.clone();
            cx.defer(move |cx| model.update(cx, |model, cx| model.select(index, cx)));
        }
        if step == BUTTON
            && self.first.idea.is_none()
            && let Some(pressed) = buttons.iter().find(|control| control.pressed)
            && self.first.button != Some(pressed.spot.name)
        {
            self.choose_button(pressed.spot.name, stage, cx);
        }
        let (fired, action) = self.model.read(cx).fired();
        if fired == self.first.fired {
            return;
        }
        self.first.fired = fired;
        if step != TRY {
            return;
        }
        let (Some(gesture), Some(action)) = (self.first_gesture(), action) else {
            return;
        };
        let towards = Direction::ALL
            .into_iter()
            .find(|towards| gesture.swipe(*towards).is_some_and(|s| s.action == action));
        if let Some(towards) = towards {
            self.tried(towards, action, stage);
        }
    }

    fn tried(&mut self, towards: Direction, action: Action, stage: &Stage) {
        let now = Instant::now();
        let (x, y, _) = STANDS[usize::from(TRY)];
        self.first.said = Some((self.lang.action(action).into(), now));
        self.first.face = Some((Expression::Happy, now));
        self.first.hopped = Some(now);
        if !self.first.tried.contains(&towards) {
            self.first.tried.push(towards);
            if self.first.tried.len() == ENOUGH {
                self.first.burst = Some((stage.at(x, y), now));
            }
        }
    }

    fn first_gesture(&self) -> Option<Gesture> {
        let idea: &Idea = &IDEAS[self.first.idea?];
        Some(idea.gesture(self.first.button?))
    }

    fn choose_button(&mut self, name: &'static str, stage: &Stage, cx: &mut Context<Self>) {
        self.first.button = Some(name);
        if let Some(at) = self.spot_on_stage(name, BUTTON, cx) {
            let now = Instant::now();
            self.first.burst = Some((stage.at(at.0, at.1), now));
            self.first.face = Some((Expression::Wow, now));
            self.first.hopped = Some(now);
        }
        cx.notify();
    }

    fn choose_idea(&mut self, idea: usize, cx: &mut Context<Self>) {
        let Some(name) = self.first.button.filter(|_| self.first.idea.is_none()) else {
            return;
        };
        self.first.idea = Some(idea);
        self.first.tied = Some(Instant::now());
        self.first.tried.clear();
        let gesture = IDEAS[idea].gesture(name);
        self.model.update(cx, |model, cx| {
            model.set_binding(name, Some(Binding::Gesture(gesture)), cx);
        });
        let ties = Duration::from_secs_f32(THREADING + TYING + BOWING) + PAUSE;
        // Without permission nothing it does would show.
        let next = if self.asks_to_allow(cx) { DONE } else { TRY };
        self.first.next_at = Some((next, Instant::now() + ties));
        cx.notify();
    }

    /// Takes back what the button was given, so another choice starts clean.
    fn untie(&mut self, cx: &mut Context<Self>) {
        self.first.next_at = None;
        self.first.tied = None;
        self.first.tried.clear();
        self.first.said = None;
        if let (Some(_), Some(name)) = (self.first.idea.take(), self.first.button) {
            self.model
                .update(cx, |model, cx| model.set_binding(name, None, cx));
        }
    }

    fn back(&mut self, step: u8, cx: &mut Context<Self>) {
        match step {
            DONE if self.first.idea.is_some() && !self.asks_to_allow(cx) => {
                self.step_back_to(TRY, cx);
            }
            TRY | DONE => {
                self.untie(cx);
                self.step_back_to(BUTTON, cx);
            }
            BUTTON if self.first.button.is_some() => {
                self.untie(cx);
                self.first.button = None;
                cx.notify();
            }
            BUTTON if !self.asks_to_allow(cx) => self.step_back_to(MOUSE, cx),
            RICE => {}
            MOUSE => {
                if self.shows(RICE, cx) {
                    self.first.packed = None;
                }
                self.step_back_to(RICE, cx);
            }
            _ => self.step_back_to(step - 1, cx),
        }
    }

    fn goes_back(&self, step: u8, cx: &gpui::App) -> bool {
        (step == BUTTON && self.first.button.is_some()) || self.shown_before(step, cx).is_some()
    }

    fn finish_steps(&mut self, cx: &mut Context<Self>) {
        #[cfg(debug_assertions)]
        super::scene::stepped(u8::MAX);
        let at_login = self.first.at_login;
        // Asked only on the last step: without it, login stays as it was.
        let asked = self.first.drawn == Some(DONE);
        self.model.update(cx, |model, cx| {
            if asked && !model.dry_run && !matches!(model.open_at_login, AtLogin::Unavailable(_)) {
                model.set_open_at_login(at_login, cx);
            }
            model.finish_steps(cx);
        });
        self.first = FirstSteps::start();
        cx.notify();
    }

    /// Where a control is on the stage, on the mouse as `step` shows it.
    fn spot_on_stage(&self, name: &str, step: u8, cx: &gpui::App) -> Option<(f32, f32)> {
        let (x, y, side) = MICE[usize::from(step)]?;
        let id = &self.model.read(cx).current().id;
        let spot = layout::spots(id, layout::View::Angled)
            .into_iter()
            .find(|spot| spot.name == name)?;
        Some((x + (spot.x - 0.5) * side, y + (spot.y - 0.5) * side))
    }

    fn first_scene(
        &mut self,
        step: u8,
        stage: Stage,
        stands: (f32, f32, f32),
        cx: &mut Context<Self>,
    ) -> Scene {
        let reduced = motion::reduced();
        // With reduced motion every moment is at its end.
        let since = |at: Option<Instant>| {
            if reduced && at.is_some() {
                99.0
            } else {
                seconds(at)
            }
        };
        let packing = self.first.packed.map(|at| since(Some(at)));
        let ball = packing.is_some_and(|t| t >= PACKING);
        let hopping = since(self.first.hopped) / HOPPING;
        let bursting = since(self.first.burst.map(|(_, at)| at));
        let tying = since(self.first.tied);
        let tied = self.first.tied.is_some();
        let awake = step > ALLOW;
        let age = self.first.since.elapsed().as_secs_f32();
        let blink = age % BLINKS_EVERY;
        let played = self.first.face.and_then(|(face, at)| {
            let lasting = face == Expression::Happy && step == DONE;
            let amount = if lasting {
                Some(1.0)
            } else {
                face.amount(at.elapsed())
            };
            amount.map(|amount| (face, amount))
        });
        let face = match step {
            RICE => None,
            // Asleep until it may press keys.
            ALLOW => Some(Some((Expression::Blink, 1.0))),
            _ if reduced => Some(played),
            _ => Some(played.or_else(|| {
                Expression::Blink
                    .amount(Duration::from_secs_f32(blink))
                    .map(|amount| (Expression::Blink, amount))
            })),
        };
        let from = self
            .first
            .button
            .filter(|_| tied && step != DONE)
            .and_then(|name| self.spot_on_stage(name, step.clamp(BUTTON, TRY), cx));
        let landing = packing.map_or(f32::MAX, |t| (t - PACKING) / HOPPING);
        if packing.is_some_and(|t| t < PACKING + HOPPING)
            || hopping < 1.0
            || bursting < BURSTING
            || (tied && tying < THREADING + TYING + BOWING)
            || played.is_some_and(|(_, amount)| amount < 1.0)
        {
            self.motions.borrow_mut().keep_busy();
        } else if awake && !reduced {
            // Still between blinks, so a window left open costs nothing.
            if blink < 0.25 {
                self.motions.borrow_mut().keep_busy();
            } else {
                self.redraw_in(Duration::from_secs_f32(BLINKS_EVERY - blink), cx);
            }
        }
        if played.is_some() && step != DONE {
            self.redraw_in(Duration::from_millis(60), cx);
        }
        Scene {
            stage,
            stands,
            packing,
            ball,
            hop: if (0.0..1.0).contains(&landing) {
                hop(0.6 + landing * 0.4)
            } else {
                hop(hopping)
            },
            face: face.filter(|_| ball),
            thread: from.map(|from| (from, ROLL.at((tying / THREADING).min(1.0)))),
            band: if tied {
                ROLL.at(((tying - THREADING) / TYING).clamp(0.0, 1.0))
            } else {
                0.0
            },
            bow: if tied {
                ((tying - THREADING - TYING) / BOWING).clamp(0.0, 1.0)
            } else {
                0.0
            },
            burst: self
                .first
                .burst
                .map(|(at, _)| (at, bursting * 1000.0))
                .or_else(|| {
                    // As it is packed.
                    let t = packing?;
                    (t > PACKING).then(|| (stage.at(stands.0, stands.1), (t - PACKING) * 1000.0))
                }),
            dark: self.palette.dark,
        }
    }

    fn first_mouse(
        &self,
        step: u8,
        (x, y, across): (f32, f32, f32),
        stage: &Stage,
        buttons: &[ControlState],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let x = self.follow(("first-mouse-x", 0), x, &GLIDES);
        let y = self.follow(("first-mouse-y", 0), y, &GLIDES);
        let side = self.follow(("first-mouse", 0), across, &GLIDES) * stage.unit;
        let (left, top) = stage.at(x, y);
        let (index, id, live) = {
            let model = self.model.read(cx);
            (
                model.selected,
                model.current().id.clone(),
                model.entry().connected,
            )
        };
        let picture = self.mouse_picture(layout::Picture::of(&id), side, side, index, cx);
        let spots = layout::spots(&id, layout::View::Angled);
        let chosen = self.first.button;
        let dots: Vec<AnyElement> = if step == MOUSE {
            Vec::new()
        } else {
            buttons
                .iter()
                .filter(|control| step == BUTTON || chosen == Some(control.spot.name))
                .filter(|control| self.first.idea.is_none() || chosen == Some(control.spot.name))
                .filter_map(|control| {
                    let name = control.spot.name;
                    let spot = spots.iter().find(|spot| spot.name == name)?;
                    let is_chosen = chosen == Some(name);
                    let dot = if is_chosen { 18.0 } else { 14.0 };
                    const REACH: f32 = 36.0;
                    let stage = *stage;
                    Some(
                        div()
                            .tagged((SharedString::from(format!("first-{name}")), 0usize))
                            .absolute()
                            .left(px(spot.x * side - REACH / 2.0))
                            .top(px(spot.y * side - REACH / 2.0))
                            .size(px(REACH))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(step == BUTTON && self.first.idea.is_none(), |dot| {
                                dot.cursor_pointer().on_click(cx.listener(
                                    move |this, _: &ClickEvent, _, cx| {
                                        this.choose_button(name, &stage, cx);
                                    },
                                ))
                            })
                            .child(
                                div()
                                    .size(px(dot))
                                    .rounded_full()
                                    .bg(p.accent)
                                    .border_2()
                                    .border_color(rgb(0xffffff))
                                    .when(chosen.is_some() && !is_chosen, |dot| dot.opacity(0.5)),
                            )
                            .into_any_element(),
                    )
                })
                .collect()
        };
        div()
            .absolute()
            .left(px(left - side / 2.0))
            .top(px(top - side / 2.0))
            .size(px(side))
            .when(step == MOUSE && !live, |mouse| mouse.opacity(0.6))
            .child(picture)
            .children(dots)
            .into_any_element()
    }

    fn first_back(&self, step: u8, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let left = self.window_buttons_end(window).max(8.0) + 10.0;
        let top = if self.framed_by_system {
            0.0
        } else {
            frame::chrome_height(p.look)
        };
        div()
            .tagged("first-back")
            .absolute()
            .left(px(if p.look == Look::Mac { left } else { 14.0 }))
            .top(px(top + 10.0))
            .flex()
            .items_center()
            .gap(px(3.0))
            .px(px(8.0))
            .py(px(5.0))
            .rounded(px(p.radius_control))
            .text_size(px(13.0))
            .text_color(p.muted)
            .cursor_pointer()
            .hover(move |back| back.bg(p.card_hover).text_color(p.text))
            .active(|back| back.opacity(0.7))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.back(step, cx)))
            .child(icon(Icon::ChevronLeft, 14.0, p.muted))
            .child(self.lang.t(msg::FIRST_BACK))
            .into_any_element()
    }

    fn later(&self, to: u8, unties: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        div()
            .tagged("first-later")
            .px(px(10.0))
            .py(px(8.0))
            .rounded(px(p.radius_control))
            .text_size(px(13.5))
            .text_color(p.muted)
            .cursor_pointer()
            .hover(move |later| later.text_color(p.text))
            .active(|later| later.opacity(0.7))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if unties {
                    this.untie(cx);
                    this.first.button = None;
                }
                this.step_to(to, cx);
            }))
            .child(self.lang.t(msg::FIRST_LATER))
            .into_any_element()
    }

    fn go_on(&self, label: Msg, to: u8, cx: &mut Context<Self>) -> AnyElement {
        self.accent_button("first-next", self.lang.t(label), false)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if this.first.next_at.is_some() {
                    return;
                }
                if to == MOUSE {
                    // Made where the heap lay before it moves on, to the next step or the
                    // sidebar: moved at once, it would be made in one place and appear in another.
                    this.first.packed = Some(Instant::now());
                    let made = Duration::from_secs_f32(PACKING + HOPPING);
                    this.first.next_at = Some((MOUSE, Instant::now() + made));
                    cx.notify();
                    return;
                }
                this.step_to(to, cx);
            }))
            .into_any_element()
    }

    fn first_words(&self, step: u8, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let (known, name) = {
            let model = self.model.read(cx);
            let id = &model.current().id;
            (
                model.entry().connected && id != musubi_devices::ANY_MOUSE,
                super::short_name(&model.current().name),
            )
        };
        let button = self.first.button.map(|button| l.name(button));
        let (title, detail, body): (String, String, Vec<AnyElement>) = match step {
            RICE => (
                l.t(msg::FIRST_RICE).into(),
                l.t(msg::FIRST_RICE_DETAIL).into(),
                vec![self.go_on(msg::FIRST_RICE_GO, MOUSE, cx)],
            ),
            MOUSE if known => (
                l.t(msg::FIRST_MOUSE).into(),
                l.fill(msg::FIRST_MOUSE_DETAIL, &[&name]),
                vec![self.go_on(msg::FIRST_MOUSE_GO, ALLOW, cx)],
            ),
            MOUSE => (
                l.t(msg::FIRST_ANY).into(),
                l.t(msg::FIRST_ANY_DETAIL).into(),
                vec![self.go_on(msg::FIRST_ANY_GO, ALLOW, cx)],
            ),
            ALLOW => (
                l.t(msg::FIRST_ALLOW).into(),
                l.t(msg::FIRST_ALLOW_DETAIL).into(),
                vec![
                    self.accent_button("first-allow", l.t(msg::ALLOW_IN_SYSTEM_SETTINGS), false)
                        .on_click(|_: &ClickEvent, _, cx| crate::allow_keys(cx))
                        .into_any_element(),
                    self.later(BUTTON, false, cx),
                ],
            ),
            BUTTON => match &button {
                Some(button) => (
                    l.fill(msg::FIRST_IDEA, &[button]),
                    l.t(msg::FIRST_IDEA_DETAIL).into(),
                    vec![self.first_ideas(cx), self.later(DONE, true, cx)],
                ),
                None => (
                    l.t(msg::FIRST_BUTTON).into(),
                    l.t(msg::FIRST_BUTTON_DETAIL).into(),
                    vec![self.later(DONE, true, cx)],
                ),
            },
            TRY => (
                l.fill(msg::FIRST_TRY, &[button.as_ref().unwrap_or(&String::new())]),
                l.t(msg::FIRST_TRY_DETAIL).into(),
                vec![self.first_pad(), self.first_try_end(cx)],
            ),
            _ => (
                l.t(if button.is_some() {
                    msg::FIRST_DONE
                } else {
                    msg::FIRST_DONE_UNTIED
                })
                .into(),
                l.t(if button.is_some() {
                    msg::FIRST_DONE_DETAIL
                } else {
                    msg::FIRST_DONE_UNTIED_DETAIL
                })
                .into(),
                vec![self.first_login(cx), self.first_finish(cx)],
            ),
        };
        let actions_in_a_row = matches!(step, RICE | MOUSE | ALLOW);
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .debug_selector(|| "first-title".into())
                    .text_size(px(31.0))
                    .line_height(px(36.0))
                    .font_weight(FontWeight::BOLD)
                    .child(title),
            )
            .child(
                div()
                    .mt(px(10.0))
                    .mb(px(20.0))
                    .text_size(px(15.0))
                    .line_height(px(22.0))
                    .text_color(p.muted)
                    .child(detail),
            )
            .child(
                div()
                    .flex()
                    .map(|body| {
                        if actions_in_a_row {
                            body.items_center().gap(px(8.0))
                        } else {
                            body.flex_col().items_start().gap(px(10.0))
                        }
                    })
                    .children(body),
            )
            .into_any_element()
    }

    fn first_ideas(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let picked = self.first.idea;
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .children(OFFERED.map(|index| {
                let idea = &IDEAS[index];
                div()
                    .tagged(("first-idea", index))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(13.0))
                    .px(px(15.0))
                    .py(px(10.0))
                    .rounded(px(p.radius_card))
                    .bg(p.card)
                    .border_1()
                    .border_color(if picked == Some(index) {
                        p.accent
                    } else {
                        p.border
                    })
                    .when(picked.is_some_and(|picked| picked != index), |idea| {
                        idea.opacity(0.4)
                    })
                    .when(picked.is_none(), |idea| {
                        idea.cursor_pointer()
                            .hover(move |idea| idea.bg(p.card_hover))
                            .active(|idea| idea.opacity(0.8))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.choose_idea(index, cx);
                            }))
                    })
                    .child(icon(idea.icon, 20.0, p.accent))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(l.t(idea.title)),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .line_height(px(17.0))
                                    .text_color(p.muted)
                                    .child(l.t(idea.detail)),
                            ),
                    )
            }))
            .into_any_element()
    }

    /// What each direction does, around a point; a tick by those tried.
    fn first_pad(&self) -> AnyElement {
        let p = self.palette;
        let Some(gesture) = self.first_gesture() else {
            return div().into_any_element();
        };
        let side = |towards: Direction| {
            let tried = self.first.tried.contains(&towards);
            let name = gesture
                .swipe(towards)
                .map_or_else(String::new, |swipe| self.lang.action(swipe.action));
            div()
                .flex()
                .items_center()
                .gap(px(5.0))
                .text_size(px(13.5))
                .text_color(if tried { p.text } else { p.muted })
                .when(tried, |side| side.font_weight(FontWeight::SEMIBOLD))
                .child(name)
                .when(tried, |side| side.child(icon(Icon::Check, 13.0, p.ok)))
        };
        div()
            .debug_selector(|| "first-pad".into())
            .flex()
            .flex_col()
            .items_center()
            .gap(px(7.0))
            .mb(px(8.0))
            .child(side(Direction::Up))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.0))
                    .child(side(Direction::Left))
                    .child(
                        div()
                            .size(px(30.0))
                            .rounded_full()
                            .border_2()
                            .border_color(p.control_border),
                    )
                    .child(side(Direction::Right)),
            )
            .child(side(Direction::Down))
            .into_any_element()
    }

    fn first_try_end(&self, cx: &mut Context<Self>) -> AnyElement {
        let works = self.first.tried.len() >= ENOUGH;
        let label = self.lang.t(msg::FIRST_TRY_GO);
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(if works {
                self.go_on(msg::FIRST_TRY_GO, DONE, cx)
            } else {
                self.accent_button("first-waits", label, false)
                    .opacity(0.35)
                    .cursor_default()
                    .into_any_element()
            })
            .when(!works, |end| end.child(self.later(DONE, false, cx)))
            .into_any_element()
    }

    fn first_login(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        if matches!(self.model.read(cx).open_at_login, AtLogin::Unavailable(_)) {
            return div().into_any_element();
        }
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .px(px(15.0))
            .py(px(11.0))
            .mb(px(6.0))
            .rounded(px(p.radius_card))
            .bg(p.card)
            .border_1()
            .border_color(p.border)
            .text_size(px(14.0))
            .font_weight(FontWeight::MEDIUM)
            .child(self.lang.t(msg::OPEN_AT_LOGIN))
            .child(self.switch_knob(
                "first-login",
                self.first.at_login,
                cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.first.at_login = !this.first.at_login;
                    cx.notify();
                }),
            ))
            .into_any_element()
    }

    fn first_finish(&self, cx: &mut Context<Self>) -> AnyElement {
        self.accent_button("first-finish", self.lang.t(msg::FIRST_DONE_GO), false)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.finish_steps(cx)))
            .into_any_element()
    }
}

impl Scene {
    fn paint(&self, window: &mut Window) {
        let whole = Bounds::new(Point::default(), window.viewport_size());
        let tone = if self.dark {
            Tone::Plain
        } else {
            Tone::Toasted
        };
        if let Some((from, out)) = self.thread {
            self.paint_thread(from, out, window);
        }
        if self.ball {
            self.paint_ball(window);
        } else {
            window.paint_layer(whole, |window| self.paint_heap(tone, window));
        }
        if let Some((at, since)) = self.burst
            && since < BURSTING * 1000.0
        {
            let light = if self.dark {
                gpui::white().into()
            } else {
                rgb(THREAD)
            };
            window.paint_layer(whole, |window| {
                paint_ring(point(px(at.0), px(at.1)), since, light, window);
                for grain in (0..updates::GRAINS).filter_map(|i| updates::grain(i, since)) {
                    let place = (at.0 + grain.x * 1.5, at.1 + grain.y * 1.5);
                    let half = 6.0 * grain.opacity * self.stage.unit;
                    rice::rice().paint(place, grain.turn, half, tone, 0, window);
                }
            });
        }
    }

    /// The heap, or its grains on their way into the onigiri.
    fn paint_heap(&self, tone: Tone, window: &mut Window) {
        let rice = rice::rice();
        let unit = self.stage.unit;
        // Into the onigiri where it stands now, so the grains never pack into one place while
        // it is drawn in another.
        let (x, y, across) = self.stands;
        let scale = across / crate::icon::BOX as f32;
        let middle = crate::icon::MIDDLE as f32;
        for (i, loose) in rice::heap().iter().enumerate() {
            let from = self.stage.at(loose.x, loose.y);
            let Some(t) = self.packing else {
                rice.paint(
                    from,
                    loose.turn,
                    loose.half * unit,
                    tone,
                    loose.shade,
                    window,
                );
                continue;
            };
            let packed = &rice.packed[i];
            // Each sets off a little after the one before, in no order the eye finds.
            let lag = (i * 37 % HEAP) as f32 / HEAP as f32;
            let q = ((t - lag * 0.45) / 1.05).clamp(0.0, 1.0);
            let e = ROLL.at(q);
            let to = self.stage.at(
                x + (packed.x - middle) * scale,
                y + (packed.y - middle) * scale,
            );
            let aside = (q * std::f32::consts::PI).sin();
            let angle = lag * 40.0 + q * 7.0;
            let wide = aside * (70.0 + lag * 130.0) * unit;
            let at = (
                mix(from.0, to.0, e) + angle.cos() * wide,
                mix(from.1, to.1, e) + angle.sin() * wide * 0.55 - aside * 60.0 * unit,
            );
            rice.paint(
                at,
                mix(loose.turn, packed.turn, e) + aside * 5.0,
                mix(loose.half, 3.04 * scale, e) * unit,
                tone,
                packed.shade,
                window,
            );
        }
    }

    /// The onigiri's bounds as it hops, standing on its foot.
    fn ball_bounds(&self) -> Bounds<Pixels> {
        let (x, y, across) = self.stands;
        let (wide, tall, up) = self.hop;
        let side = across * self.stage.unit;
        let (cx, cy) = self.stage.at(x, y);
        let foot = cy + side / 2.0 - up * side;
        Bounds::new(
            point(px(cx - side * wide / 2.0), px(foot - side * tall)),
            size(px(side * wide), px(side * tall)),
        )
    }

    fn paint_ball(&self, window: &mut Window) {
        let bounds = self.ball_bounds();
        rice::paint_picture(&rice::rice().ball, bounds, window);
        if self.band > 0.0 {
            self.paint_band(bounds, window);
        }
        if let Some(face) = self.face {
            onigiri::paint_expression(bounds, self.stands.2, face, window);
        }
    }

    /// `(x, y)` in the mark's units, on the onigiri as it stands now.
    fn on_ball(bounds: Bounds<Pixels>, (x, y): (f32, f32)) -> Point<Pixels> {
        let (start, across) = (crate::icon::BOX_START as f32, crate::icon::BOX as f32);
        bounds.origin
            + point(
                bounds.size.width * ((x - start) / across),
                bounds.size.height * ((y - start) / across),
            )
    }

    fn paint_thread(&self, from: (f32, f32), out: f32, window: &mut Window) {
        let start = self.stage.at(from.0, from.1);
        let end = Self::on_ball(self.ball_bounds(), (19.5, 88.0));
        let end = (end.x.as_f32(), end.y.as_f32());
        let unit = self.stage.unit;
        let (a, b) = (
            (start.0 + 14.0 * unit, start.1 + 130.0 * unit),
            (end.0 - 90.0 * unit, end.1 + 34.0 * unit),
        );
        let mut path = PathBuilder::stroke(px(3.5 * unit));
        const PIECES: usize = 48;
        for i in 0..=PIECES {
            let t = out * i as f32 / PIECES as f32;
            let s = 1.0 - t;
            let one = |from: f32, a: f32, b: f32, to: f32| {
                s * s * s * from + 3.0 * s * s * t * a + 3.0 * s * t * t * b + t * t * t * to
            };
            let at = point(
                px(one(start.0, a.0, b.0, end.0)),
                px(one(start.1, a.1, b.1, end.1)),
            );
            if i == 0 {
                path.move_to(at);
            } else {
                path.line_to(at);
            }
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, rgb(THREAD));
        }
    }

    fn paint_band(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let side = self.stands.2 * self.stage.unit / crate::icon::BOX as f32;
        let at = |x: f32, y: f32| Self::on_ball(bounds, (x, y));
        let mut band = PathBuilder::stroke(px(5.5 * side));
        for i in 0..=24 {
            let t = self.band * i as f32 / 24.0;
            let x = mix(18.8, 101.2, t);
            let place = at(x, 88.0 + 21.0 * t * (1.0 - t));
            if i == 0 {
                band.move_to(place);
            } else {
                band.line_to(place);
            }
        }
        if let Ok(band) = band.build() {
            window.paint_path(band, rgb(THREAD));
        }
        if self.bow <= 0.0 {
            return;
        }
        // It springs open past its size and settles.
        let open = if self.bow < 0.55 {
            EASE_OUT.at(self.bow / 0.55) * 1.35
        } else {
            mix(1.35, 1.0, EASE_OUT.at((self.bow - 0.55) / 0.45))
        };
        let knot = |x: f32, y: f32| at(60.0 + x * open, 93.5 + y * open);
        for way in [-1.0, 1.0] {
            let mut end = PathBuilder::stroke(px(4.0 * side));
            end.move_to(knot(0.0, 0.5));
            end.line_to(knot(way * 7.0, 11.5));
            if let Ok(end) = end.build() {
                window.paint_path(end, rgb(THREAD));
            }
            let mut wing = PathBuilder::fill();
            wing.move_to(knot(0.0, 0.0));
            wing.cubic_bezier_to(
                knot(way * 19.0, -2.5),
                knot(way * 8.0, -12.0),
                knot(way * 19.0, -11.0),
            );
            wing.cubic_bezier_to(knot(0.0, 0.0), knot(way * 19.0, 7.5), knot(way * 8.0, 6.5));
            wing.close();
            if let Ok(wing) = wing.build() {
                window.paint_path(wing, rgb(THREAD));
            }
        }
        let middle = px(6.6 * side * open);
        window.paint_quad(
            gpui::fill(
                Bounds::centered_at(knot(0.0, 0.0), size(middle, middle)),
                rgb(0x1b6fe0),
            )
            .corner_radii(middle / 2.0),
        );
    }
}

/// How long the ring of light lasts where the mark lands, in milliseconds.
const RING: f32 = 520.0;

fn with_alpha(color: Rgba, alpha: f32) -> Rgba {
    Rgba {
        a: color.a * alpha,
        ..color
    }
}

fn circle(centre: Point<Pixels>, radius: f32) -> Bounds<Pixels> {
    Bounds::centered_at(centre, size(px(2.0 * radius), px(2.0 * radius)))
}

fn paint_disc(centre: Point<Pixels>, radius: f32, color: Rgba, window: &mut Window) {
    window.paint_quad(fill(circle(centre, radius), color).corner_radii(px(radius)));
}

/// The burst's flash and ring, `since` ms after it goes off.
fn paint_ring(centre: Point<Pixels>, since: f32, light: Rgba, window: &mut Window) {
    let x = since / RING;
    if (0.0..1.0).contains(&x) {
        let out = EASE_OUT.at(x);
        let faded = 1.0 - SOFT_OUT.at(x);
        paint_disc(
            centre,
            12.0 + 22.0 * out,
            with_alpha(light, 0.35 * faded),
            window,
        );
        let radius = 10.0 + 54.0 * out;
        window.paint_quad(
            fill(circle(centre, radius), transparent_black())
                .corner_radii(px(radius))
                .border_widths(px(0.5 + 3.0 * faded))
                .border_color(with_alpha(light, 0.8 * faded)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hop_starts_and_ends_standing() {
        assert_eq!(hop(0.0), (1.0, 1.0, 0.0));
        assert_eq!(hop(1.0), (1.0, 1.0, 0.0));
        assert!(hop(0.5).2 > 0.1, "up in the middle");
        assert_eq!(hop(f32::MAX), (1.0, 1.0, 0.0), "never asked to");
    }

    #[test]
    fn what_is_offered_first_is_there_and_goes_four_ways() {
        for index in OFFERED {
            let gesture = IDEAS[index].gesture("Back");
            assert!(
                Direction::ALL
                    .into_iter()
                    .all(|towards| gesture.swipe(towards).is_some()),
                "idea {index}"
            );
        }
    }
}
