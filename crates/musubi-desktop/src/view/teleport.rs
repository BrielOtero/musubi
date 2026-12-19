//! One onigiri to a window: to the next place it shows it goes by shooting up in a burst of
//! rice, crossing the window as a comet and bouncing as it lands, so two are never on screen
//! (DESIGN.md, The mark).

use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, InteractiveElement as _, IntoElement as _, ParentElement as _, Pixels,
    Point, Rgba, Styled as _, Window, canvas, div, fill, point, px, size, transparent_black,
};

use super::{
    Marks, MusubiWindow,
    onigiri::{Expression, Stretch},
    updates::{self, Grain},
};
use crate::motion::{self, Curve, EASE_OUT, SOFT_OUT};

/// A trip's moments in milliseconds from its start, before `Trip::pace`.
pub(super) const GONE: f32 = 480.0;
pub(super) const LANDS: f32 = 1100.0;
pub(super) const RESTS: f32 = 1850.0;
/// The landing's first touch, when the rice bursts again.
const TOUCHES: f32 = LANDS + 90.0;
pub(super) const OVER: f32 = TOUCHES + updates::GRAINS_LAST;

/// Slow to start and to stop, so the eye can follow it.
const FLIGHT: Curve = Curve::new(0.45, 0.0, 0.4, 1.0);
/// Each piece of the tail is where the head was this much of the flight before.
const TAIL_STEP: f32 = 0.011;
const TAIL: usize = 24;
/// How far the flight bends aside, as a share of its length.
const BEND: f32 = 0.3;
const SHED: usize = 9;
const SHED_FALLS: f32 = 650.0;
const RING: f32 = 520.0;

const fn key(at: f32, across: f32, down: f32, lift: f32) -> (f32, Stretch) {
    (at, Stretch { across, down, lift })
}

/// It gathers itself twice, deeper the second time, then shoots up thin.
const LEAVING: [(f32, Stretch); 5] = [
    key(0.0, 1.0, 1.0, 0.0),
    key(0.3, 1.18, 0.78, 0.0),
    key(0.48, 0.92, 1.12, 3.0),
    key(0.78, 1.34, 0.58, 0.0),
    key(1.0, 0.14, 2.2, 12.0),
];
/// It comes down thin, flattens, and bounces until it rests.
const LANDING: [(f32, Stretch); 6] = [
    key(0.0, 0.14, 2.2, 12.0),
    key(0.14, 1.42, 0.55, 0.0),
    key(0.4, 0.86, 1.18, 13.0),
    key(0.62, 1.18, 0.82, 0.0),
    key(0.82, 0.96, 1.05, 3.0),
    key(1.0, 1.0, 1.0, 0.0),
];

/// Where a window's onigiri can be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Seat {
    /// Nowhere, as in the sections of Settings that do not show it.
    Away,
    /// At the head of the sidebar, or in About in Settings.
    Home,
    /// On the card at the foot of the sidebar.
    Card,
    WhatsNew,
    /// Where the first steps made it (`setup`), which draw it themselves.
    Steps,
    /// Beside the sidebar's button in the toolbar, while the sidebar is hidden. Kept last:
    /// `Places` counts the seats up to it.
    Toolbar,
}

/// Where each seat was last drawn, by `Seat as usize`.
/// Where each seat was last laid out, by `Seat as usize`: as many as there are seats, the
/// last of which is `Toolbar`.
pub(super) type Places = [Option<Bounds<Pixels>>; Seat::Toolbar as usize + 1];

/// The way from one seat to the next, or the seat it rests in when both are the same.
#[derive(Clone, Copy, Debug)]
pub(super) struct Trip {
    from: Seat,
    to: Seat,
    started: Instant,
}

impl Trip {
    pub(super) fn resting(seat: Seat) -> Self {
        Self {
            from: seat,
            to: seat,
            started: Instant::now(),
        }
    }

    /// On its way from the first steps to its place in the window, already in the air: their
    /// page is gone.
    pub(super) fn from_steps() -> Self {
        let mut trip = Self {
            from: Seat::Steps,
            to: Seat::Home,
            started: Instant::now(),
        };
        let gone = Duration::from_secs_f32(GONE * trip.pace() / 1000.0);
        trip.started = trip.started.checked_sub(gone).unwrap_or(trip.started);
        trip
    }

    /// How much longer than written it takes: whole to a card, which nobody waits for, and
    /// quicker where the person just asked for what it goes to.
    fn pace(self) -> f32 {
        if self.to == Seat::Card { 1.0 } else { 0.6 }
    }

    /// Its clock `t` after it started. With nowhere to leave from it starts by landing.
    fn clock(self, t: Duration) -> f32 {
        let ms = t.as_secs_f32() * 1000.0 / self.pace();
        if self.from == Seat::Away {
            ms + LANDS
        } else {
            ms
        }
    }

    fn going(self, t: Duration) -> bool {
        self.from != self.to && self.clock(t) < OVER
    }

    /// Whether `seat` is part of this trip `t` into it: where it rests or is going, or where it
    /// is still leaving from.
    fn touches(self, seat: Seat, t: Duration) -> bool {
        self.to == seat || (self.from == seat && self.going(t))
    }

    /// Sends it to `to`, `t` into this trip. One that has not left yet only changes its mind,
    /// and one in flight lands first: asked again each frame, it leaves then.
    fn head_for(&mut self, to: Seat, t: Duration) {
        if to == self.to {
            return;
        }
        let clock = self.clock(t);
        if self.from == self.to || clock >= RESTS {
            *self = Self {
                from: self.to,
                to,
                started: Instant::now(),
            };
        } else if clock < GONE {
            self.to = to;
        }
    }

    /// How it is stretched in `seat` `t` into the trip; `None` while it is not there.
    fn seen(self, seat: Seat, t: Duration) -> Option<Stretch> {
        let clock = self.clock(t);
        if self.from == self.to || clock >= RESTS {
            (seat == self.to).then_some(Stretch::NONE)
        } else if clock < GONE {
            (seat == self.from).then(|| Stretch::along(&LEAVING, clock / GONE, EASE_OUT))
        } else if clock < LANDS {
            None
        } else {
            let x = (clock - LANDS) / (RESTS - LANDS);
            (seat == self.to).then(|| Stretch::along(&LANDING, x, EASE_OUT))
        }
    }
}

impl MusubiWindow {
    /// Sends this window's onigiri to `seat`, and asks for the frames it takes. Behind other
    /// windows it waits to be seen, unless it has no place here yet.
    pub(super) fn send_onigiri(&mut self, seat: Seat, window: &Window) {
        // Gone at once, never seen leaving: its page went with it, or another window has it,
        // and either way there is nowhere left here to leave from.
        if motion::reduced() || seat == Seat::Away {
            self.trip = Trip::resting(seat);
            return;
        }
        if !self.trip.going(self.since(self.trip.started)) {
            self.trip = Trip::resting(self.trip.to);
        }
        // Given back by another window, it comes at once even to a window behind: the other
        // window just let it go in sight of this one, and waiting would leave no onigiri at all.
        if in_front(window) || self.trip.to == Seat::Away {
            self.trip.head_for(seat, self.since(self.trip.started));
        }
        if self.trip.going(self.since(self.trip.started)) {
            self.motions.borrow_mut().keep_busy();
        }
    }

    /// Whether `seat` needs its room now: the onigiri is there, on its way there, or leaving it.
    pub(super) fn onigiri_room(&self, seat: Seat) -> bool {
        self.trip.touches(seat, self.since(self.trip.started))
    }

    /// The onigiri in `seat`, or its room left empty while it is elsewhere.
    pub(super) fn onigiri_in(
        &self,
        seat: Seat,
        rice: &Marks,
        points: f32,
        face: Option<(Expression, f32)>,
        stretch: Stretch,
    ) -> AnyElement {
        let places = self.places.clone();
        let travel = self.trip.seen(seat, self.since(self.trip.started));
        div()
            .debug_selector(move || format!("place-{seat:?}"))
            .relative()
            .flex_none()
            .size(px(points))
            .child(
                canvas(
                    move |bounds, _, _| {
                        let mut seats = places.get();
                        seats[seat as usize] = Some(bounds);
                        places.set(seats);
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .children(
                travel.map(|travel| {
                    self.onigiri_drawn(seat, rice, points, face, stretch.with(travel))
                }),
            )
            .into_any_element()
    }

    /// The trip over the whole window: the rice bursting at both ends and the comet between.
    pub(super) fn onigiri_trip(&self) -> Option<AnyElement> {
        let t = self.since(self.trip.started);
        if motion::reduced() || !self.trip.going(t) {
            return None;
        }
        let trip = self.trip;
        let clock = trip.clock(t);
        let places = self.places.clone();
        let p = self.palette;
        // White would vanish on a light window.
        let light: Rgba = if p.dark {
            gpui::white().into()
        } else {
            p.accent
        };
        let rice = p.rice;
        Some(
            canvas(
                |_, _, _| {},
                move |_, (), window, _| {
                    let at = |seat: Seat| places.get()[seat as usize].map(|place| place.center());
                    let (from, to) = (at(trip.from), at(trip.to));
                    if let Some(from) = from.filter(|_| trip.from != Seat::Away) {
                        paint_burst(from, clock - GONE, light, rice, window);
                        if let Some(to) = to {
                            let x = (clock - GONE) / (LANDS - GONE);
                            paint_shed(from, to, x, rice, window);
                            paint_comet(from, to, x, light, window);
                        }
                    }
                    if let Some(to) = to {
                        paint_burst(to, clock - TOUCHES, light, rice, window);
                    }
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element(),
        )
    }
}

/// Whether the person can be looking at the window. A scene held at a moment is a still,
/// taken wherever its window is.
pub(super) fn in_front(window: &Window) -> bool {
    #[cfg(debug_assertions)]
    if super::scene::get("at").is_some() {
        return true;
    }
    window.is_window_active()
}

/// Where the flight is, `x` of its time in: a curve that bends to the right going down, over
/// the page rather than along the sidebar.
pub(super) fn along(from: Point<Pixels>, to: Point<Pixels>, x: f32) -> Point<Pixels> {
    let s = FLIGHT.at(x.clamp(0.0, 1.0));
    let (dx, dy) = (f32::from(to.x - from.x), f32::from(to.y - from.y));
    let aside = dx.hypot(dy) * BEND;
    let middle = point(px(dx / 2.0 + aside), px(dy / 2.0));
    let weight = 2.0 * s * (1.0 - s);
    point(
        from.x + middle.x * weight + px(dx) * (s * s),
        from.y + middle.y * weight + px(dy) * (s * s),
    )
}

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

fn paint_comet(from: Point<Pixels>, to: Point<Pixels>, x: f32, light: Rgba, window: &mut Window) {
    if x < 0.0 {
        return;
    }
    for piece in (0..TAIL).rev() {
        let then = x - piece as f32 * TAIL_STEP;
        // Past its end the tail runs into the landing.
        if !(0.0..1.0).contains(&then) {
            continue;
        }
        let left = 1.0 - piece as f32 / TAIL as f32;
        paint_disc(
            along(from, to, then),
            1.0 + 5.5 * left,
            with_alpha(light, 0.5 * left * left),
            window,
        );
    }
    if x < 1.0 {
        let head = along(from, to, x);
        for (radius, alpha) in [(34.0, 0.06), (22.0, 0.14), (13.0, 0.35), (6.5, 1.0)] {
            paint_disc(head, radius, with_alpha(light, alpha), window);
        }
    }
}

/// Grains the comet drops on its way, falling as they fade.
fn paint_shed(from: Point<Pixels>, to: Point<Pixels>, x: f32, rice: Rgba, window: &mut Window) {
    for index in 0..SHED {
        let dropped = (index as f32 + 1.0) / (SHED as f32 + 1.0);
        let age = (x - dropped) * (LANDS - GONE) / SHED_FALLS;
        if !(0.0..1.0).contains(&age) {
            continue;
        }
        let side = if index % 2 == 0 { 1.0 } else { -1.0 };
        let grain = Grain {
            x: side * 16.0 * EASE_OUT.at(age),
            y: 70.0 * age * age,
            turn: (index as f32 * 47.0 + 200.0 * age).to_radians(),
            opacity: 1.0 - age,
        };
        updates::paint_grain(along(from, to, dropped), &grain, rice, window);
    }
}

/// A flash, a ring running outwards and a fan of rice, `since` ms after it goes off.
fn paint_burst(centre: Point<Pixels>, since: f32, light: Rgba, rice: Rgba, window: &mut Window) {
    paint_ring(centre, since, light, window);
    for grain in (0..updates::GRAINS).filter_map(|index| updates::grain(index, since)) {
        updates::paint_grain(centre, &grain, rice, window);
    }
}

/// The burst's flash and ring, `since` ms after it goes off.
pub(super) fn paint_ring(centre: Point<Pixels>, since: f32, light: Rgba, window: &mut Window) {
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

    const SEATS: [Seat; 5] = [
        Seat::Away,
        Seat::Home,
        Seat::Card,
        Seat::WhatsNew,
        Seat::Steps,
    ];

    fn ms(ms: f32) -> Duration {
        Duration::from_secs_f32(ms / 1000.0)
    }

    fn places(trip: Trip, at: f32) -> Vec<Seat> {
        SEATS
            .into_iter()
            .filter(|seat| trip.seen(*seat, ms(at)).is_some())
            .collect()
    }

    fn sent(from: Seat, to: Seat) -> Trip {
        let mut trip = Trip::resting(from);
        trip.head_for(to, Duration::ZERO);
        trip
    }

    #[test]
    fn it_leaves_one_place_before_it_lands_in_the_next() {
        assert_eq!(places(Trip::resting(Seat::Home), 0.0), [Seat::Home]);
        let trip = sent(Seat::Home, Seat::Card);
        assert_eq!(places(trip, GONE - 1.0), [Seat::Home]);
        assert_eq!(places(trip, GONE + 1.0), [], "in flight");
        assert_eq!(places(trip, LANDS - 1.0), []);
        assert_eq!(places(trip, LANDS + 1.0), [Seat::Card]);
        assert_eq!(trip.seen(Seat::Card, ms(RESTS + 1.0)), Some(Stretch::NONE));
        assert!(trip.going(ms(OVER - 1.0)), "the rice is still falling");
        assert!(!trip.going(ms(OVER + 1.0)));
    }

    #[test]
    fn called_back_it_stays_if_it_has_not_left_and_else_lands_first() {
        let mut stays = sent(Seat::Home, Seat::Card);
        stays.head_for(Seat::Home, ms(GONE / 2.0));
        assert_eq!(places(stays, GONE / 2.0), [Seat::Home]);
        assert!(!stays.going(ms(GONE / 2.0)));

        let mut trip = sent(Seat::Home, Seat::Card);
        trip.head_for(Seat::Home, ms(GONE + 1.0));
        assert_eq!(places(trip, LANDS + 1.0), [Seat::Card]);
        trip.head_for(Seat::Home, ms(RESTS + 1.0));
        assert_eq!(places(trip, 0.0), [Seat::Card]);
        assert_eq!(places(trip, RESTS), [Seat::Home]);
    }

    #[test]
    fn its_shapes_run_on_from_each_other_and_end_at_rest() {
        for keys in [&LEAVING[..], &LANDING[..]] {
            assert_eq!((keys[0].0, keys[keys.len() - 1].0), (0.0, 1.0));
            assert!(
                keys.windows(2).all(|pair| pair[0].0 < pair[1].0),
                "in order"
            );
        }
        assert_eq!(LEAVING[0].1, Stretch::NONE, "from rest");
        assert_eq!(
            LEAVING[LEAVING.len() - 1].1,
            LANDING[0].1,
            "it comes down as thin as it went up"
        );
        assert_eq!(LANDING[LANDING.len() - 1].1, Stretch::NONE, "to rest");
    }

    #[test]
    fn going_to_a_card_is_slow_enough_to_see() {
        let trip = sent(Seat::Home, Seat::Card);
        assert_eq!(places(trip, 400.0), [Seat::Home], "gathering itself");
        assert!(trip.going(ms(1500.0)));
        assert!(!trip.going(ms(2500.0)), "and then it is over");
    }

    #[test]
    fn from_nowhere_it_lands_at_once() {
        assert_eq!(places(sent(Seat::Away, Seat::Home), 0.0), [Seat::Home]);
    }

    #[test]
    fn the_flight_runs_from_one_seat_to_the_other_and_bends_between() {
        let (from, to) = (point(px(30.0), px(70.0)), point(px(30.0), px(690.0)));
        assert_eq!(along(from, to, 0.0), from);
        assert_eq!(along(from, to, 1.0), to);
        assert!(along(from, to, 0.5).x > px(80.0));
    }
}
