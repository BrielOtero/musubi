//! Updates in the window: About and updates in Settings, the opening after an update (a
//! light rising through the window, then a card at the foot of the sidebar), and What's new
//! (DESIGN.md, Updates).

use std::time::{Duration, Instant};

use gpui::{
    Animation, AnimationExt as _, AnyElement, Bounds, ClickEvent, Context, FontWeight, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, PathBuilder, Pixels, Point, Rgba,
    SharedString, StatefulInteractiveElement as _, Styled as _, Transformation, Window, canvas,
    div, fill, linear_color_stop, linear_gradient, percentage, point, prelude::FluentBuilder as _,
    px,
};

use super::{
    MusubiWindow, Overlay, Tagged as _,
    frame::Choice,
    onigiri::{Expression, Play, Stretch},
};
use crate::{
    assets::{Icon, icon},
    i18n::{Lang, Msg, msg},
    model::{Delivery, UpdateState},
    motion::{self, EASE_OUT, OVERSHOOT, SOFT_OUT, SPRING_SETTLES},
    palette::Palette,
    prefs::{Look, Prefs, Updates},
    update::{self, Channel, Highlight, Release},
};

/// The light rises from the window's foot past its top in this time.
const SWEEP: Duration = Duration::from_millis(350);
/// The window's edge lights this long behind the band.
const EDGE_BEHIND: Duration = Duration::from_millis(80);
/// The sidebar's onigiri goes Happy as the light reaches it.
const FACE_AT: Duration = Duration::from_millis(330);
/// The card waits for the light to pass and the window to settle.
const CARD_IN_AT: Duration = Duration::from_secs(1);
/// It fades in and out this fast, while a quick spring carries it up `CARD_RISE` points and,
/// on its way out, down `CARD_DROP` points.
const CARD_FADE: Duration = Duration::from_millis(300);
const CARD_RISE: f32 = 50.0;
const CARD_DROP: f32 = 10.0;
/// Once in, the card stays this long while its bar empties, then leaves by itself; the
/// time the pointer rests on it does not count.
const CARD_FOR: Duration = Duration::from_secs(15);
/// The bar still empties smoothly redrawn this often; every frame for all of `CARD_FOR` would
/// be waste.
const BAR_REDRAW: Duration = Duration::from_millis(50);
const EDGE_WIDTH: f32 = 4.0;
/// The light waits this long after the window first draws, so it runs on a window that has
/// finished loading rather than through its first heavy frames.
pub(super) const OPENING_SETTLE: Duration = Duration::from_millis(600);
const CARD_MARK: f32 = 22.0;
/// A panel over the window keeps this much of the window showing above and below it.
const PANEL_MARGIN: f32 = 16.0;

/// What's new's sizes in points and timeline in milliseconds from its opening (DESIGN.md, Updates).
mod popup {
    pub const WIDTH: f32 = 400.0;
    pub const HOP_AT: f32 = 240.0;
    pub const HOP: f32 = 560.0;
    pub const FACE_AT: f32 = 300.0;
    pub const GRAINS: usize = 12;
    pub const GRAIN_AT: f32 = 380.0;
    /// Grains leave in four waves this far apart.
    pub const GRAIN_STAGGER: f32 = 25.0;
    pub const GRAIN_FLIGHT: f32 = 900.0;
    pub const ROLL_AT: f32 = 520.0;
    pub const ROLL: f32 = 520.0;
    pub const ROLL_HEIGHT: f32 = 18.0;
    pub const ITEMS_AT: f32 = 700.0;
    pub const ITEM_STAGGER: f32 = 60.0;
    pub const ITEM_IN: f32 = 320.0;
    pub const ACTIONS_AT: f32 = 920.0;
    pub const ACTIONS_IN: f32 = 300.0;
    /// Everything has come to rest by now, the face included.
    pub const SETTLED: f32 = 1700.0;
}

/// The opening after an update: when it started, and when its card was closed.
pub(super) struct Opening {
    from: String,
    started: Instant,
    /// When the card came in, from `started`: `CARD_IN_AT`, or later if it waited for the
    /// sidebar to be shown.
    card_in: Option<Duration>,
    /// The card was due while the sidebar was hidden.
    waited: bool,
    closed: Option<Instant>,
    /// Closed or timed out, and on its way out.
    leaving: bool,
    /// Since when the pointer has rested on the card, and how long it rested before.
    held_since: Option<Instant>,
    held_for: Duration,
}

impl Opening {
    fn new(from: String, started: Instant) -> Self {
        Self {
            from,
            started,
            card_in: None,
            waited: false,
            closed: None,
            leaving: false,
            held_since: None,
            held_for: Duration::ZERO,
        }
    }

    fn held(&self, now: Instant) -> Duration {
        self.held_for
            + self
                .held_since
                .map_or(Duration::ZERO, |since| now.saturating_duration_since(since))
    }

    fn hover(&mut self, hovered: bool, now: Instant) {
        if hovered {
            self.held_since.get_or_insert(now);
        } else {
            self.let_go(now);
        }
    }

    /// Brings the card in `t` into the opening once it is due and the sidebar shows; a card
    /// that waited comes in when the sidebar does, so it is not missed.
    fn arrive(&mut self, sidebar: bool, t: Duration) {
        if self.card_in.is_some() || t < CARD_IN_AT {
            return;
        }
        if sidebar {
            self.card_in = Some(if self.waited { t } else { CARD_IN_AT });
        } else {
            self.waited = true;
        }
    }

    pub(super) fn card_waiting(&self) -> bool {
        self.waited && self.card_in.is_none()
    }

    /// Ends a rest on the card, so its time counts down again. A card that is not drawn
    /// hears no pointer leave, so it is let go too, or it would stay for good.
    fn let_go(&mut self, now: Instant) {
        if let Some(since) = self.held_since.take() {
            self.held_for += now.saturating_duration_since(since);
        }
    }
}

/// What What's new shows: the version running, or one available to download.
pub(super) struct WhatsNew {
    version: String,
    /// The version it was updated from, for the version line to roll from.
    from: Option<String>,
    available: bool,
    highlights: Vec<Highlight>,
    opened: Instant,
}

impl WhatsNew {
    fn running(from: Option<String>) -> Self {
        Self {
            version: update::running().to_owned(),
            from,
            available: false,
            highlights: update::running_highlights(),
            opened: Instant::now(),
        }
    }

    fn available(release: &Release) -> Self {
        Self {
            version: release.version.to_string(),
            from: None,
            available: true,
            highlights: update::feed_highlights(release),
            opened: Instant::now(),
        }
    }
}

/// The light's colour and strength. White would vanish on a light window: there it takes
/// the accent, fainter across the window and stronger on the edge.
#[derive(Clone, Copy)]
struct Light {
    tint: Rgba,
    band: f32,
    edge: f32,
}

impl Light {
    fn of(p: Palette) -> Self {
        if p.dark {
            Self {
                tint: gpui::white().into(),
                band: 0.5,
                edge: 0.5,
            }
        } else {
            Self {
                tint: p.accent,
                band: 0.16,
                edge: 0.6,
            }
        }
    }
}

impl MusubiWindow {
    /// Time since `started`. A scene's `at=<ms>` holds every update moment there, for a still.
    fn since(&self, started: Instant) -> Duration {
        #[cfg(debug_assertions)]
        if let Some(ms) = super::scene::get("at").and_then(|ms| ms.parse().ok()) {
            return Duration::from_millis(ms);
        }
        started.elapsed()
    }

    /// The tallest a panel over the window may be before it scrolls.
    pub(super) fn panel_room(&self) -> f32 {
        self.window_height - 2.0 * PANEL_MARGIN
    }

    /// Draws again after `wait`, however many frames ask meanwhile, unless a redraw is
    /// already due sooner.
    pub(super) fn redraw_in(&self, wait: Duration, cx: &mut Context<Self>) {
        let due = Instant::now() + wait;
        if self.redraw_at.get().is_some_and(|at| at <= due) {
            return;
        }
        self.redraw_at.set(Some(due));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                if this.redraw_at.get().is_some_and(|at| at <= Instant::now()) {
                    this.redraw_at.set(None);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Starts the opening after an update from `from`; the onigiri goes Happy as the light
    /// passes it.
    pub(super) fn start_opening(&mut self, from: String) {
        let started = Instant::now();
        self.sidebar_face = Some(Play::at(Expression::Happy, started + FACE_AT));
        self.opening = Some(Opening::new(from, started));
    }

    /// Asks for the frames the opening needs, and lets it go once its card has left. With
    /// reduced motion the card comes and goes without moving, so a redraw at each is enough.
    pub(super) fn keep_opening(&mut self, sidebar: bool, cx: &mut Context<Self>) {
        let Some(started) = self.opening.as_ref().map(|opening| opening.started) else {
            return;
        };
        let t = self.since(started);
        let now = Instant::now();
        let reduced = motion::reduced();
        let Some(opening) = self.opening.as_mut() else {
            return;
        };
        opening.arrive(sidebar, t);
        if !sidebar {
            opening.let_go(now);
        }
        let Some(card_in) = opening.card_in else {
            // Past `CARD_IN_AT` the card waits for the sidebar, and showing it draws again.
            if t < CARD_IN_AT && reduced {
                self.redraw_in(CARD_IN_AT - t, cx);
            } else if t < CARD_IN_AT {
                self.motions.borrow_mut().keep_busy();
            }
            return;
        };
        let leaves_at = card_in + SPRING_SETTLES + CARD_FOR + opening.held(now);
        let leaving = opening
            .closed
            .map(|closed| closed.elapsed())
            .or_else(|| t.checked_sub(leaves_at));
        opening.leaving = leaving.is_some();
        match leaving {
            Some(left) if reduced || left >= SPRING_SETTLES => self.opening = None,
            Some(_) => self.motions.borrow_mut().keep_busy(),
            None if !reduced && t < card_in + SPRING_SETTLES => {
                self.motions.borrow_mut().keep_busy();
            }
            // No bar drawn to empty: one redraw for the card to leave.
            None if reduced || !sidebar => self.redraw_in(leaves_at - t, cx),
            None => self.redraw_in(BAR_REDRAW, cx),
        }
    }

    /// The light over the whole window, while it runs; nothing with reduced motion.
    pub(super) fn opening_light(&self) -> Option<AnyElement> {
        let opening = self.opening.as_ref()?;
        let t = self.since(opening.started);
        if motion::reduced() || t >= EDGE_BEHIND + SWEEP {
            return None;
        }
        let light = Light::of(self.palette);
        Some(
            canvas(
                |_, _, _| {},
                move |bounds, (), window, _| paint_light(bounds, t, light, window),
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element(),
        )
    }

    /// The card at the foot of the sidebar after an update, once `Opening::arrive` brings it.
    pub(super) fn update_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let opening = self.opening.as_ref()?;
        let card_in = opening.card_in?;
        let t = self.since(opening.started);
        let p = self.palette;
        let l = self.lang;
        let reduced = motion::reduced();
        let since_in = t.saturating_sub(card_in);
        let entered = if reduced {
            1.0
        } else {
            SOFT_OUT.at(share(since_in, CARD_FADE))
        };
        let staying = since_in
            .saturating_sub(SPRING_SETTLES)
            .saturating_sub(opening.held(Instant::now()));
        let left = opening
            .closed
            .map(|closed| closed.elapsed())
            .or_else(|| staying.checked_sub(CARD_FOR));
        let faded = left.map_or(0.0, |left| {
            if reduced {
                1.0
            } else {
                SOFT_OUT.at(share(left, CARD_FADE))
            }
        });
        let shown = entered * (1.0 - faded);
        if shown < 0.01 {
            return None;
        }
        let rise = if reduced {
            0.0
        } else {
            let up = CARD_RISE * (1.0 - motion::quick_spring(since_in.as_secs_f32()));
            let down = left.map_or(0.0, |left| {
                CARD_DROP * motion::quick_spring(left.as_secs_f32())
            });
            up + down
        };
        let left_of_bar = 1.0 - share(staying, CARD_FOR);
        Some(
            self.foot_note("update-card")
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    if let Some(opening) = this.opening.as_mut() {
                        opening.hover(*hovered, Instant::now());
                        cx.notify();
                    }
                }))
                .top(px(rise))
                .opacity(shown)
                .child(
                    self.foot_note_head(l.t(msg::MUSUBI_UPDATED), None).child(
                        self.foot_note_close("update-card-close").on_click(
                            cx.listener(|this, _: &ClickEvent, _, cx| this.close_card(cx)),
                        ),
                    ),
                )
                .child(
                    self.foot_note_whats_new(
                        "update-card-whats-new",
                        l.fill(msg::WHATS_NEW_IN, &[&update::running()]).into(),
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        let from = this.opening.as_ref().map(|opening| opening.from.clone());
                        this.close_card(cx);
                        this.open_whats_new(WhatsNew::running(from), cx);
                    })),
                )
                .when(!reduced, |card| {
                    card.child(
                        div()
                            .mt(px(6.0))
                            .mx(px(2.0))
                            .h(px(2.0))
                            .rounded(px(1.0))
                            .bg(p.control)
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(left_of_bar))
                                    .rounded(px(1.0))
                                    .bg(Rgba { a: 0.45, ..p.muted }),
                            ),
                    )
                })
                .into_any_element(),
        )
    }

    /// The card at the foot of the sidebar while a newer version waits: what it brings, and
    /// the one step left.
    pub(super) fn offer_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let l = self.lang;
        let (release, delivery) = self.model.read(cx).offer()?;
        let title = l.t(match delivery {
            Delivery::Ready(_) => msg::OFFER_READY,
            Delivery::Downloading | Delivery::Installing => msg::OFFER_INSTALLING,
            Delivery::ByHand => msg::OFFER_AVAILABLE,
            Delivery::Failed => msg::OFFER_NOT_INSTALLED,
        });
        let version = release.version.to_string();
        let download = release.download_url().to_owned();
        let installing = *delivery == Delivery::Installing;
        let step = match delivery {
            Delivery::Downloading | Delivery::Installing => None,
            Delivery::Ready(_) => Some(self.install_button("offer-install", cx)),
            Delivery::ByHand | Delivery::Failed => {
                Some(self.download_button("offer-download", download))
            }
        };
        let card =
            self.foot_note("offer-card")
                .child(self.foot_note_head(title, Some(version)).map(|head| {
                    if installing {
                        head.child(self.spinner())
                    } else {
                        head.child(self.foot_note_close("offer-close").on_click(
                            cx.listener(|this, _: &ClickEvent, _, cx| this.close_offer(cx)),
                        ))
                    }
                }))
                .child(
                    self.foot_note_whats_new("offer-whats-new", l.t(msg::WHATS_NEW).into())
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.open_whats_new_offered(cx);
                        })),
                )
                .children(step.map(|button| button.mt(px(6.0)).mb(px(2.0)).text_center()));
        if motion::reduced() {
            return Some(card.into_any_element());
        }
        let left = self.offer_closed.map(|closed| closed.elapsed());
        if left.is_some() {
            self.motions.borrow_mut().keep_busy();
        }
        let (faded, dropped) = left.map_or((0.0, 0.0), |left| {
            (
                SOFT_OUT.at(share(left, CARD_FADE)),
                CARD_DROP * motion::quick_spring(left.as_secs_f32()),
            )
        });
        Some(
            card.with_animation(
                "offer-in",
                Animation::new(SPRING_SETTLES),
                move |card, t| {
                    let since = SPRING_SETTLES.as_secs_f32() * t;
                    card.opacity(SOFT_OUT.at(since / CARD_FADE.as_secs_f32()) * (1.0 - faded))
                        .top(px(CARD_RISE * (1.0 - motion::quick_spring(since)) + dropped))
                },
            )
            .into_any_element(),
        )
    }

    fn close_offer(&mut self, cx: &mut Context<Self>) {
        if self.offer_closed.is_some() {
            return;
        }
        self.offer_closed = Some(Instant::now());
        cx.notify();
        let fades = if motion::reduced() {
            Duration::ZERO
        } else {
            CARD_FADE
        };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(fades).await;
            let _ = this.update(cx, |this, cx| {
                this.offer_closed = None;
                this.model.update(cx, |model, cx| model.close_offer(cx));
            });
        })
        .detach();
    }

    fn foot_note(&self, id: &'static str) -> gpui::Stateful<gpui::Div> {
        let p = self.palette;
        div()
            .tagged(id)
            .relative()
            .mb(px(6.0))
            .flex()
            .flex_col()
            .pt(px(12.0))
            .px(px(10.0))
            .pb(px(8.0))
            .rounded(px(p.radius_card))
            .bg(super::buttons::float(p))
            .border_1()
            .border_color(p.control_border)
            .shadow_lg()
    }

    fn foot_note_head(&self, title: &'static str, detail: Option<String>) -> gpui::Div {
        div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .px(px(2.0))
            .mb(px(6.0))
            .child(self.onigiri_drawn(
                &self.marks,
                CARD_MARK,
                Some((Expression::Happy, 1.0)),
                Stretch::NONE,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .whitespace_normal()
                    .text_size(px(13.0))
                    .line_height(px(17.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title)
                    .children(detail.map(|detail| {
                        div()
                            .truncate()
                            .text_size(px(11.5))
                            .line_height(px(15.5))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(self.palette.muted)
                            .child(detail)
                    })),
            )
    }

    fn foot_note_close(&self, id: &'static str) -> gpui::Stateful<gpui::Div> {
        let p = self.palette;
        div()
            .tagged(id)
            .flex_none()
            .p(px(3.0))
            .rounded(px(4.0))
            .cursor_pointer()
            .hover(move |style| style.bg(p.card_hover))
            .child(icon(Icon::Close, 13.0, p.muted))
    }

    fn foot_note_whats_new(
        &self,
        id: &'static str,
        label: SharedString,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette;
        div()
            .tagged(id)
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(6.0))
            .py(px(5.0))
            .rounded(px(p.radius_control - 2.0))
            .text_size(px(12.5))
            .text_color(p.accent)
            .font_weight(FontWeight(550.0))
            .cursor_pointer()
            .hover(move |style| style.bg(p.card_hover))
            .child(icon(Icon::Sparkles, 14.0, p.accent))
            .child(div().min_w_0().truncate().child(label))
    }

    fn install_button(
        &self,
        id: &'static str,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        self.accent_button(id, self.lang.t(msg::INSTALL_AND_RESTART), true)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.model.update(cx, |model, cx| model.install_update(cx));
            }))
    }

    fn download_button(&self, id: &'static str, url: String) -> gpui::Stateful<gpui::Div> {
        self.accent_button(id, self.lang.t(msg::DOWNLOAD), true)
            .on_click(move |_: &ClickEvent, _, cx| cx.open_url(&url))
    }

    fn open_whats_new_offered(&mut self, cx: &mut Context<Self>) {
        let offered = match &self.model.read(cx).update_state {
            UpdateState::Available(release, _) => Some(WhatsNew::available(release)),
            _ => None,
        };
        if let Some(whats_new) = offered {
            self.open_whats_new(whats_new, cx);
        }
    }

    fn close_card(&mut self, cx: &mut Context<Self>) {
        if let Some(opening) = &mut self.opening {
            opening.closed.get_or_insert_with(Instant::now);
        }
        cx.notify();
    }

    /// Opens What's new over this window, the main one or Settings.
    fn open_whats_new(&mut self, whats_new: WhatsNew, cx: &mut Context<Self>) {
        self.whats_new = Some(whats_new);
        self.set_overlay(Overlay::WhatsNew, cx);
    }

    pub(super) fn close_whats_new(&mut self, cx: &mut Context<Self>) {
        self.set_overlay(Overlay::None, cx);
    }

    /// Opens What's new for the version running, as Settings' link does.
    #[cfg(debug_assertions)]
    pub(super) fn open_whats_new_running(&mut self, from: Option<String>, cx: &mut Context<Self>) {
        self.open_whats_new(WhatsNew::running(from), cx);
    }

    /// Opens What's new for a release not installed yet.
    #[cfg(debug_assertions)]
    pub(super) fn open_whats_new_available(&mut self, release: &Release, cx: &mut Context<Self>) {
        self.open_whats_new(WhatsNew::available(release), cx);
    }

    /// What's new: the onigiri hops and goes Happy as rice bursts from it, the version rolls
    /// in, then the highlights one after another. With reduced motion it simply appears.
    pub(super) fn whats_new_popup(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(whats_new) = &self.whats_new else {
            return div().into_any_element();
        };
        let p = self.palette;
        let l = self.lang;
        let reduced = motion::reduced();
        let t = if reduced {
            popup::SETTLED
        } else {
            ms(self.since(whats_new.opened))
        };
        if t < popup::SETTLED {
            self.motions.borrow_mut().keep_busy();
        }
        let face = (t >= popup::FACE_AT && !reduced)
            .then(|| {
                Expression::Happy.amount(Duration::from_secs_f32((t - popup::FACE_AT) / 1000.0))
            })
            .flatten()
            .map(|amount| (Expression::Happy, amount));
        let rice = p.rice;
        let grains: Vec<Grain> = (0..popup::GRAINS)
            .filter_map(|index| grain(index, t))
            .collect();
        let mark = div().flex().justify_center().mb(px(10.0)).child(
            div()
                .relative()
                .size(px(super::Marks::POPUP_POINTS))
                .child(self.onigiri_drawn(
                    &self.popup_marks,
                    super::Marks::POPUP_POINTS,
                    face,
                    hop(t),
                ))
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, (), window, _| {
                            for grain in &grains {
                                paint_grain(bounds.center(), grain, rice, window);
                            }
                        },
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                ),
        );
        let line = match (&whats_new.from, whats_new.available) {
            (Some(from), _) => self.rolling_version(msg::UPDATED_TO, from, &whats_new.version, t),
            (None, true) => l
                .fill(msg::UPDATE_AVAILABLE, &[&whats_new.version])
                .into_any_element(),
            (None, false) => l
                .fill(msg::VERSION_NUMBER, &[&whats_new.version])
                .into_any_element(),
        };
        let items: Vec<AnyElement> = if whats_new.highlights.is_empty() {
            vec![
                div()
                    .py(px(8.0))
                    .text_size(px(13.0))
                    .text_color(p.muted)
                    .child(l.t(msg::FIXES_AND_SMALLER_CHANGES))
                    .into_any_element(),
            ]
        } else {
            whats_new
                .highlights
                .iter()
                .enumerate()
                .map(|(index, highlight)| {
                    let shown = EASE_OUT
                        .at((t - popup::ITEMS_AT - index as f32 * popup::ITEM_STAGGER)
                            / popup::ITEM_IN);
                    div()
                        .relative()
                        .top(px(6.0 * (1.0 - shown)))
                        .opacity(shown)
                        .flex()
                        .gap(px(10.0))
                        .py(px(8.0))
                        .when(index > 0, |item| item.border_t_1().border_color(p.border))
                        .child(
                            div()
                                .flex_none()
                                .mt(px(6.0))
                                .size(px(6.0))
                                .rounded_full()
                                .bg(p.accent),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(1.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight(550.0))
                                        .line_clamp(2)
                                        .text_ellipsis()
                                        .child(highlight.title.clone()),
                                )
                                .children(highlight.detail.clone().map(|detail| {
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(p.muted)
                                        .line_clamp(2)
                                        .text_ellipsis()
                                        .child(detail)
                                })),
                        )
                        .into_any_element()
                })
                .collect()
        };
        let actions = EASE_OUT.at((t - popup::ACTIONS_AT) / popup::ACTIONS_IN);
        div()
            .id("whats-new")
            .occlude()
            .w(px(popup::WIDTH))
            .max_h(px(self.panel_room()))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .px(px(26.0))
            .pt(px(24.0))
            .pb(px(20.0))
            .rounded(px(p.radius_card))
            .bg(super::buttons::float(p))
            .border_1()
            .border_color(p.control_border)
            .shadow_lg()
            .text_color(p.text)
            .child(mark)
            .child(
                div()
                    .flex()
                    .justify_center()
                    .text_size(px(17.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(l.t(msg::WHATS_NEW_IN_MUSUBI)),
            )
            .child(
                div()
                    .flex()
                    .justify_center()
                    .mt(px(2.0))
                    .mb(px(14.0))
                    .h(px(popup::ROLL_HEIGHT))
                    .line_height(px(popup::ROLL_HEIGHT))
                    .text_size(px(12.5))
                    .text_color(p.muted)
                    .child(line),
            )
            .child(div().flex().flex_col().mb(px(14.0)).children(items))
            .child(
                div()
                    .opacity(actions)
                    .flex()
                    .items_center()
                    .justify_end()
                    .child(
                        self.accent_button("whats-new-continue", l.t(msg::CONTINUE), false)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.close_whats_new(cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    /// `message` with its version rolling up from `from` to `to`, `t` ms in.
    fn rolling_version(&self, message: Msg, from: &str, to: &str, t: f32) -> AnyElement {
        let (before, after) = around(self.lang, message);
        let rolled = EASE_OUT.at((t - popup::ROLL_AT) / popup::ROLL);
        div()
            .flex()
            .child(before)
            .child(
                div().h(px(popup::ROLL_HEIGHT)).overflow_hidden().child(
                    div()
                        .relative()
                        .top(px(-popup::ROLL_HEIGHT * rolled))
                        .flex()
                        .flex_col()
                        .child(div().h(px(popup::ROLL_HEIGHT)).child(from.to_owned()))
                        .child(div().h(px(popup::ROLL_HEIGHT)).child(to.to_owned())),
                ),
            )
            .child(after)
            .into_any_element()
    }

    /// About and updates in Settings (DESIGN.md, Updates).
    pub(super) fn about_updates(&self, prefs: &Prefs, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let check = |id: &'static str, label: &'static str, cx: &mut Context<Self>| {
            self.quiet_button(id, label)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.model
                        .update(cx, |model, cx| model.check_for_updates(cx));
                }))
                .into_any_element()
        };
        let state_line = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .text_size(px(12.0))
            .text_color(p.muted);
        let (state, actions): (Option<gpui::Div>, Vec<AnyElement>) =
            match &self.model.read(cx).update_state {
                UpdateState::Idle => (None, vec![check("check-now", l.t(msg::CHECK_NOW), cx)]),
                UpdateState::Checking => (
                    Some(
                        state_line
                            .child(self.spinner())
                            .child(l.t(msg::CHECKING_FOR_UPDATES)),
                    ),
                    Vec::new(),
                ),
                UpdateState::UpToDate => (
                    Some(state_line.child(l.t(msg::UP_TO_DATE))),
                    vec![check("check-now", l.t(msg::CHECK_NOW), cx)],
                ),
                UpdateState::Failed => (
                    Some(
                        state_line
                            .text_color(p.warn)
                            .child(l.t(msg::UPDATE_CHECK_FAILED)),
                    ),
                    vec![check("try-again", l.t(msg::TRY_AGAIN), cx)],
                ),
                UpdateState::Available(release, delivery) => {
                    let title = l.fill(delivery_title(delivery), &[&release.version]);
                    let waits = matches!(delivery, Delivery::Downloading | Delivery::Installing);
                    let line = if waits {
                        state_line.child(self.spinner()).child(title)
                    } else {
                        state_line
                            .text_color(p.text)
                            .font_weight(FontWeight(550.0))
                            .child(div().size(px(7.0)).flex_none().rounded_full().bg(p.accent))
                            .child(title)
                    };
                    let step = match delivery {
                        Delivery::Downloading | Delivery::Installing => None,
                        Delivery::Ready(_) => Some(self.install_button("install", cx)),
                        Delivery::ByHand | Delivery::Failed => Some(
                            self.download_button("download", release.download_url().to_owned()),
                        ),
                    };
                    let whats_new = self
                        .quiet_button("available-whats-new", l.t(msg::WHATS_NEW))
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.open_whats_new_offered(cx);
                        }))
                        .into_any_element();
                    let actions = std::iter::once(whats_new)
                        .chain(step.map(gpui::IntoElement::into_any_element))
                        .collect();
                    (Some(line), actions)
                }
            };
        let head = div()
            .flex()
            .items_center()
            .gap(px(14.0))
            .min_h(px(80.0))
            .p(px(16.0))
            .child(self.onigiri(&self.marks, super::Marks::ABOUT_POINTS, None))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Musubi"),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(p.muted)
                            .child(l.fill(msg::VERSION_NUMBER, &[&update::running()])),
                    )
                    .children(state),
            )
            .child(div().flex().items_center().gap(px(8.0)).children(actions));
        let updates = prefs.updates;
        let channels = Channel::ALL
            .into_iter()
            .map(|channel| Choice {
                label: l
                    .t(match channel {
                        Channel::Stable => msg::CHANNEL_STABLE,
                        Channel::Dev => msg::CHANNEL_DEV,
                    })
                    .into(),
                value: channel,
                selected: channel == updates.channel,
            })
            .collect();
        let channel = self.setting_row(
            l.t(msg::CHANNEL),
            Some(l.t(msg::UPDATES_DETAIL).into()),
            self.tabs(
                "channel",
                p.tabs,
                None,
                channels,
                cx,
                |this, channel, cx| {
                    this.change_updates(|updates| updates.channel = channel, cx);
                },
            ),
        );
        let after_update = self.setting_row(
            l.t(msg::SHOW_WHATS_NEW_AFTER_UPDATE),
            Some(l.t(msg::SHOW_WHATS_NEW_AFTER_UPDATE_DETAIL).into()),
            self.switch_knob(
                "show-after-update",
                updates.show_after_update,
                cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.change_updates(
                        |updates| updates.show_after_update = !updates.show_after_update,
                        cx,
                    );
                }),
            ),
        );
        let links = div()
            .flex()
            .items_center()
            .gap(px(20.0))
            .min_h(px(44.0))
            .px(px(16.0))
            .child(
                self.link(
                    "whats-new-running",
                    l.fill(msg::WHATS_NEW_IN, &[&update::running()]),
                    12.0,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.open_whats_new(WhatsNew::running(None), cx);
                })),
            );
        self.settings_card(vec![
            head.into_any_element(),
            channel,
            after_update,
            links.into_any_element(),
        ])
    }

    fn change_updates(&mut self, change: impl FnOnce(&mut Updates), cx: &mut Context<Self>) {
        self.model.update(cx, |model, cx| {
            let mut updates = model.prefs.updates;
            change(&mut updates);
            model.set_updates(updates, cx);
        });
    }

    /// Turns while a check runs; holds still with reduced motion, since nothing loops then.
    fn spinner(&self) -> AnyElement {
        let glyph = icon(Icon::Loader, 14.0, self.palette.muted);
        if motion::reduced() {
            return glyph.into_any_element();
        }
        glyph
            .with_animation(
                "update-spinner",
                Animation::new(Duration::from_millis(800)).repeat(),
                |glyph, turned| {
                    glyph.with_transformation(Transformation::rotate(percentage(turned)))
                },
            )
            .into_any_element()
    }

    pub(super) fn link(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        size: f32,
    ) -> gpui::Stateful<gpui::Div> {
        div()
            .id(id)
            .text_size(px(size))
            .text_color(self.palette.accent)
            .cursor_pointer()
            .hover(|style| style.opacity(0.8))
            .active(|style| style.opacity(0.6))
            .child(label.into())
    }

    /// The one accent button of a panel; `small` beside other text, as Download is.
    pub(super) fn accent_button(
        &self,
        id: &'static str,
        label: &'static str,
        small: bool,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette;
        self.button_shape(id, label, small)
            .bg(p.accent)
            .border_color(p.accent)
            .text_color(p.on_accent)
            .font_weight(FontWeight::SEMIBOLD)
            .hover(|style| style.opacity(0.92))
    }

    /// A small button beside the accent one, of the same shape.
    pub(super) fn quiet_button(
        &self,
        id: &'static str,
        label: &'static str,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette;
        self.button_shape(id, label, true)
            .bg(p.control)
            .border_color(p.control_border)
            .font_weight(FontWeight::MEDIUM)
            .hover(move |style| style.bg(p.card_hover))
    }

    fn button_shape(
        &self,
        id: &'static str,
        label: &'static str,
        small: bool,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette;
        div()
            .tagged(id)
            .px(px(if small { 12.0 } else { 18.0 }))
            .py(px(if small { 4.0 } else { 7.0 }))
            .border_1()
            .rounded(px(if p.look == Look::Mac {
                999.0
            } else {
                p.radius_control
            }))
            .text_size(px(if small { 12.5 } else { 13.0 }))
            .cursor_pointer()
            .active(|style| style.opacity(0.8))
            .child(label)
    }
}

fn delivery_title(delivery: &Delivery) -> Msg {
    match delivery {
        Delivery::Downloading => msg::UPDATE_DOWNLOADING,
        Delivery::Ready(_) => msg::UPDATE_READY,
        Delivery::Installing => msg::UPDATE_INSTALLING,
        Delivery::ByHand => msg::UPDATE_AVAILABLE,
        Delivery::Failed => msg::UPDATE_NOT_INSTALLED,
    }
}

/// `message`'s words before and after its one value, for a value drawn on its own.
fn around(l: Lang, message: Msg) -> (String, String) {
    const MARK: char = '\u{1}';
    let text = l.fill(message, &[&MARK]);
    match text.split_once(MARK) {
        Some((before, after)) => (before.to_owned(), after.to_owned()),
        None => (text, String::new()),
    }
}

fn ms(duration: Duration) -> f32 {
    duration.as_secs_f32() * 1000.0
}

/// How far `part` is through `whole`, from 0 to 1.
fn share(part: Duration, whole: Duration) -> f32 {
    (part.as_secs_f32() / whole.as_secs_f32()).clamp(0.0, 1.0)
}

/// The mark's hop `t` ms into What's new: it squashes, jumps with a stretch, and lands.
fn hop(t: f32) -> Stretch {
    const KEYS: [(f32, Stretch); 4] = [
        (0.0, Stretch::NONE),
        (
            0.25,
            Stretch {
                across: 1.08,
                down: 0.9,
                lift: 0.0,
            },
        ),
        (
            0.6,
            Stretch {
                across: 0.97,
                down: 1.04,
                lift: 10.0,
            },
        ),
        (1.0, Stretch::NONE),
    ];
    let x = (t - popup::HOP_AT) / popup::HOP;
    if !(0.0..1.0).contains(&x) {
        return Stretch::NONE;
    }
    let index = KEYS[..KEYS.len() - 1]
        .iter()
        .rposition(|(at, _)| *at <= x)
        .unwrap_or(0);
    let ((from_at, from), (to_at, to)) = (KEYS[index], KEYS[index + 1]);
    let eased = OVERSHOOT.at((x - from_at) / (to_at - from_at));
    let mix = |a: f32, b: f32| a + (b - a) * eased;
    Stretch {
        across: mix(from.across, to.across),
        down: mix(from.down, to.down),
        lift: mix(from.lift, to.lift),
    }
}

/// A grain of rice in flight: where it is from the mark's centre, in points, its turn in
/// radians, and how much it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Grain {
    x: f32,
    y: f32,
    turn: f32,
    opacity: f32,
}

/// Grain `index` `t` ms into What's new: a fan from up-left round to down-left, each flying
/// out, turning, then dropping as it fades.
fn grain(index: usize, t: f32) -> Option<Grain> {
    let wave = (index % 4) as f32;
    let x = (t - popup::GRAIN_AT - wave * popup::GRAIN_STAGGER) / popup::GRAIN_FLIGHT;
    if !(0.0..1.0).contains(&x) {
        return None;
    }
    let heading = (-160.0 + index as f32 * 26.0_f32).to_radians();
    let reach = 46.0 + (index % 3) as f32 * 14.0;
    let (out_x, out_y) = (heading.cos() * reach, heading.sin() * reach - 10.0);
    let start_turn = index as f32 * 37.0;
    const OUT: f32 = 0.7;
    let opacity = if x < 0.1 {
        EASE_OUT.at(x / 0.1)
    } else if x < OUT {
        1.0
    } else {
        1.0 - EASE_OUT.at((x - OUT) / (1.0 - OUT))
    };
    let (flown, turn, drop) = if x < OUT {
        let e = EASE_OUT.at(x / OUT);
        (e, start_turn + 120.0 * e, 0.0)
    } else {
        let e = EASE_OUT.at((x - OUT) / (1.0 - OUT));
        (1.0, start_turn + 120.0 + 40.0 * e, 26.0 * e)
    };
    Some(Grain {
        x: out_x * flown,
        y: out_y * flown + drop,
        turn: turn.to_radians(),
        opacity,
    })
}

/// A grain, 5 by 8 points, turned about its own centre.
fn paint_grain(centre: Point<Pixels>, grain: &Grain, rice: Rgba, window: &mut Window) {
    const STEPS: u8 = 16;
    let (sin, cos) = grain.turn.sin_cos();
    let outline: Vec<Point<Pixels>> = (0..STEPS)
        .map(|step| {
            let angle = f32::from(step) / f32::from(STEPS) * std::f32::consts::TAU;
            let (x, y) = (2.5 * angle.cos(), 4.0 * angle.sin());
            centre
                + point(
                    px(grain.x + x * cos - y * sin),
                    px(grain.y + x * sin + y * cos),
                )
        })
        .collect();
    let mut path = PathBuilder::fill();
    path.add_polygon(&outline, true);
    if let Ok(path) = path.build() {
        window.paint_path(
            path,
            Rgba {
                a: rice.a * grain.opacity,
                ..rice
            },
        );
    }
}

/// The light `t` into the opening: a soft band as tall as the window rising through it,
/// and the window's edge lighting behind it.
fn paint_light(bounds: Bounds<Pixels>, t: Duration, light: Light, window: &mut Window) {
    let height = f32::from(bounds.size.height);
    let strip = |top: f32, bottom: f32| {
        Bounds::from_corners(
            bounds.origin + point(px(0.0), px(top)),
            bounds.origin + point(bounds.size.width, px(bottom)),
        )
    };
    let tint = |alpha: f32| {
        Hsla::from(Rgba {
            a: alpha,
            ..light.tint
        })
    };
    let band = t.as_secs_f32() / SWEEP.as_secs_f32();
    if (0.0..1.0).contains(&band) {
        let risen = SOFT_OUT.at(band);
        // Its centre rises from the window's foot to half a window above its top.
        let centre = height * (1.0 - 1.5 * risen);
        let bright = tint(light.band * (0.5 + 0.5 * risen));
        let clear = tint(0.0);
        let (outer, core) = (height * 0.5, height * 0.1);
        // 180°: from the top of the strip down.
        window.paint_quad(fill(
            strip(centre - outer, centre - core),
            linear_gradient(
                180.0,
                linear_color_stop(clear, 0.0),
                linear_color_stop(bright, 1.0),
            ),
        ));
        window.paint_quad(fill(strip(centre - core, centre + core), bright));
        window.paint_quad(fill(
            strip(centre + core, centre + outer),
            linear_gradient(
                180.0,
                linear_color_stop(bright, 0.0),
                linear_color_stop(clear, 1.0),
            ),
        ));
    }
    let Some(behind) = t.checked_sub(EDGE_BEHIND) else {
        return;
    };
    let edge = behind.as_secs_f32() / SWEEP.as_secs_f32();
    if !(0.0..1.0).contains(&edge) {
        return;
    }
    // Its centre runs from half a window below the foot to half a window above the top.
    let at = height * (1.5 - 2.0 * SOFT_OUT.at(edge));
    let (full, gone) = (EDGE_FULL * height / 2.0, EDGE_GONE * height / 2.0);
    let bright = tint(light.edge);
    let clear = tint(0.0);
    let width = f32::from(bounds.size.width);
    // Three quads a side: drawing the edge in thin strips cost enough to make the light stutter.
    for x in [0.0, width - EDGE_WIDTH] {
        let side = |top: f32, bottom: f32| {
            Bounds::from_corners(
                bounds.origin + point(px(x), px(top)),
                bounds.origin + point(px(x + EDGE_WIDTH), px(bottom)),
            )
        };
        window.paint_quad(fill(
            side(at - gone, at - full),
            linear_gradient(
                180.0,
                linear_color_stop(clear, 0.0),
                linear_color_stop(bright, 1.0),
            ),
        ));
        window.paint_quad(fill(side(at - full, at + full), bright));
        window.paint_quad(fill(
            side(at + full, at + gone),
            linear_gradient(
                180.0,
                linear_color_stop(bright, 0.0),
                linear_color_stop(clear, 1.0),
            ),
        ));
    }
    for (top, y) in [(0.0, 0.0), (height - EDGE_WIDTH, height)] {
        let strength = edge_strength((y - at).abs() / (height / 2.0));
        if strength > 0.01 {
            window.paint_quad(fill(
                strip(top, top + EDGE_WIDTH),
                tint(light.edge * strength),
            ));
        }
    }
}

/// How bright the edge is at a distance from the light's centre, in half window heights. The
/// light is an ellipse with radii of the window's width and half its height, full to 80 % of
/// its reach; at the sides, half a radius out, that gives √(0.8² − 0.5²) and √(1 − 0.5²).
fn edge_strength(distance: f32) -> f32 {
    (1.0 - (distance - EDGE_FULL) / (EDGE_GONE - EDGE_FULL)).clamp(0.0, 1.0)
}

const EDGE_FULL: f32 = 0.62;
const EDGE_GONE: f32 = 0.87;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hop_squashes_jumps_and_lands_where_it_started() {
        assert_eq!(hop(0.0), Stretch::NONE, "before it");
        assert_eq!(hop(popup::HOP_AT + popup::HOP), Stretch::NONE, "after it");
        let squashed = hop(popup::HOP_AT + 0.25 * popup::HOP);
        assert!((squashed.across - 1.08).abs() < 1e-3 && (squashed.down - 0.9).abs() < 1e-3);
        let up = hop(popup::HOP_AT + 0.6 * popup::HOP);
        assert!((up.lift - 10.0).abs() < 1e-3, "{up:?}");
    }

    #[test]
    fn grains_burst_out_fall_and_fade() {
        for index in 0..popup::GRAINS {
            assert_eq!(grain(index, popup::GRAIN_AT - 1.0), None, "not yet");
            assert_eq!(
                grain(index, popup::GRAIN_AT + 100.0 + popup::GRAIN_FLIGHT),
                None,
                "gone"
            );
        }
        let early = grain(0, popup::GRAIN_AT + 30.0).unwrap();
        let out = grain(0, popup::GRAIN_AT + 0.69 * popup::GRAIN_FLIGHT).unwrap();
        let late = grain(0, popup::GRAIN_AT + 0.95 * popup::GRAIN_FLIGHT).unwrap();
        assert!(early.x.hypot(early.y) < out.x.hypot(out.y), "flies out");
        assert!(late.y > out.y, "drops");
        assert!(late.opacity < out.opacity, "fades");
        assert!(out.x < 0.0, "the first grain heads left");
    }

    #[test]
    fn the_edge_is_brightest_at_the_light_and_dark_past_its_reach() {
        assert_eq!(edge_strength(0.0), 1.0);
        assert_eq!(edge_strength(0.62), 1.0);
        assert!(edge_strength(0.75) > 0.0 && edge_strength(0.75) < 1.0);
        assert_eq!(edge_strength(0.9), 0.0);
    }

    #[test]
    fn a_rest_on_the_card_ends_when_the_card_is_not_drawn() {
        let start = Instant::now();
        let second = Duration::from_secs(1);
        let mut opening = Opening::new("0.1.0".into(), start);
        opening.hover(true, start + CARD_IN_AT);
        assert_eq!(opening.held(start + CARD_IN_AT + second), second, "resting");
        opening.let_go(start + CARD_IN_AT + second * 2);
        assert_eq!(
            opening.held(start + CARD_IN_AT + second * 60),
            second * 2,
            "the time stopped when the card went"
        );
        opening.hover(false, start + CARD_IN_AT + second * 61);
        assert_eq!(
            opening.held(start + CARD_IN_AT + second * 61),
            second * 2,
            "a leave heard late changes nothing"
        );
    }

    #[test]
    fn the_card_waits_for_a_hidden_sidebar() {
        let second = Duration::from_secs(1);
        let mut shown = Opening::new("0.1.0".into(), Instant::now());
        shown.arrive(true, CARD_IN_AT - second / 2);
        assert_eq!(shown.card_in, None, "before the light passed");
        shown.arrive(true, CARD_IN_AT + Duration::from_millis(16));
        assert_eq!(
            shown.card_in,
            Some(CARD_IN_AT),
            "on time, whenever the frame"
        );
        assert!(!shown.card_waiting());

        let mut hidden = Opening::new("0.1.0".into(), Instant::now());
        hidden.arrive(false, CARD_IN_AT + second * 5);
        assert_eq!(hidden.card_in, None);
        assert!(hidden.card_waiting(), "the sidebar's button says so");
        hidden.arrive(true, CARD_IN_AT + second * 90);
        assert_eq!(
            hidden.card_in,
            Some(CARD_IN_AT + second * 90),
            "in as the sidebar shows"
        );
        assert!(!hidden.card_waiting());
        hidden.arrive(false, CARD_IN_AT + second * 91);
        assert_eq!(
            hidden.card_in,
            Some(CARD_IN_AT + second * 90),
            "in once, hidden again or not"
        );
    }

    #[test]
    fn a_value_drawn_on_its_own_splits_its_message() {
        let (before, after) = around(Lang::ENGLISH, msg::UPDATED_TO);
        assert_eq!((before.as_str(), after.as_str()), ("Updated to ", ""));
    }
}
