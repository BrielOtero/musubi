//! Ready-made gestures for a control, put on with one click. They name what to do, not which
//! keys, so each system carries them out its own way; every part changes after.

use gpui::{
    AnyElement, ClickEvent, Context, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, div,
    prelude::FluentBuilder as _, px,
};
use musubi_core::{
    Action, Binding, Command, Direction, Gesture, Latch, MouseButton, ScrollDirection, Swipe,
    SystemAction,
};

use super::{MusubiWindow, Slot, chip};
use crate::{
    assets::{Icon, icon},
    i18n::{Msg, msg},
};

const PLAY_PAUSE: Action = Action::Media(0xcd);
const NEXT_TRACK: Action = Action::Media(0xb5);
const PREVIOUS_TRACK: Action = Action::Media(0xb6);
const VOLUME_UP: Action = Action::Media(0xe9);
const VOLUME_DOWN: Action = Action::Media(0xea);

/// The sensitivities offered, as each step's travel in points. The pointer's acceleration
/// carries a quick flick over hundreds of points, so the low ones are long.
const SENSITIVITIES: [(Msg, u16); 5] = [
    (msg::SENSITIVITY_VERY_HIGH, 20),
    (msg::SENSITIVITY_HIGH, 40),
    (msg::SENSITIVITY_NORMAL, Gesture::STEP),
    (msg::SENSITIVITY_LOW, 150),
    (msg::SENSITIVITY_VERY_LOW, 300),
];

/// Fits the longest sensitivity name in either language between its two buttons.
const STEPPER_WIDTH: f32 = 122.0;

/// The next sensitivity up from `step`, which may lie between two; `None` at the top.
fn more_sensitive(step: u16) -> Option<u16> {
    let steps = SENSITIVITIES.iter().map(|(_, at)| *at);
    steps.filter(|at| *at < step).max()
}

fn less_sensitive(step: u16) -> Option<u16> {
    let steps = SENSITIVITIES.iter().map(|(_, at)| *at);
    steps.filter(|at| *at > step).min()
}

pub(super) struct Idea {
    pub title: Msg,
    pub detail: Msg,
    pub icon: Icon,
    /// The gesture, given the control's own job for a quick press.
    build: fn(Option<Action>) -> Gesture,
}

pub(super) static IDEAS: [Idea; 6] = [
    Idea {
        title: msg::IDEA_WORKSPACES,
        detail: msg::IDEA_WORKSPACES_DETAIL,
        icon: Icon::Grid,
        build: workspaces,
    },
    Idea {
        title: msg::IDEA_MEDIA,
        detail: msg::IDEA_MEDIA_DETAIL,
        icon: Icon::Music,
        build: media,
    },
    Idea {
        title: msg::IDEA_TABS,
        detail: msg::IDEA_TABS_DETAIL,
        icon: Icon::Globe,
        build: tabs,
    },
    Idea {
        title: msg::IDEA_ZOOM,
        detail: msg::IDEA_ZOOM_DETAIL,
        icon: Icon::ZoomIn,
        build: zoom,
    },
    Idea {
        title: msg::IDEA_SCROLL,
        detail: msg::IDEA_SCROLL_DETAIL,
        icon: Icon::Scroll,
        build: scroll,
    },
    Idea {
        title: msg::IDEA_EDIT,
        detail: msg::IDEA_EDIT_DETAIL,
        icon: Icon::Copy,
        build: edit,
    },
];

fn swipe(action: Action, repeat: bool) -> Swipe {
    Swipe {
        action,
        repeat,
        hold: false,
        back: None,
    }
}

fn command(command: Command, repeat: bool) -> Swipe {
    swipe(Action::Command(command), repeat)
}

fn system(action: SystemAction, repeat: bool) -> Swipe {
    swipe(Action::System(action), repeat)
}

/// A long step, so each change of desktop is deliberate.
fn workspaces(own: Option<Action>) -> Gesture {
    Gesture::new(own)
        .with_swipe(Direction::Left, system(SystemAction::PreviousDesktop, true))
        .with_swipe(Direction::Right, system(SystemAction::NextDesktop, true))
        .with_swipe(Direction::Up, system(SystemAction::Overview, false))
        .with_swipe(Direction::Down, system(SystemAction::AppWindows, false))
        .with_step(150)
}

fn media(_: Option<Action>) -> Gesture {
    Gesture::new(Some(PLAY_PAUSE))
        .with_swipe(Direction::Up, swipe(VOLUME_UP, true))
        .with_swipe(Direction::Down, swipe(VOLUME_DOWN, true))
        .with_swipe(Direction::Left, swipe(PREVIOUS_TRACK, false))
        .with_swipe(Direction::Right, swipe(NEXT_TRACK, false))
        .with_step(40)
}

fn tabs(own: Option<Action>) -> Gesture {
    Gesture::new(own)
        .with_swipe(Direction::Left, command(Command::PreviousTab, true))
        .with_swipe(Direction::Right, command(Command::NextTab, true))
        .with_swipe(Direction::Up, command(Command::NewTab, false))
        .with_swipe(Direction::Down, command(Command::CloseTab, false))
        .with_step(100)
}

fn zoom(_: Option<Action>) -> Gesture {
    Gesture::new(Some(Action::Command(Command::ActualSize)))
        .with_swipe(Direction::Up, command(Command::ZoomIn, true))
        .with_swipe(Direction::Down, command(Command::ZoomOut, true))
        .with_step(40)
}

/// Scrolls the way the hand moves, sideways too, for a mouse without a second wheel.
fn scroll(own: Option<Action>) -> Gesture {
    [
        (Direction::Up, ScrollDirection::Up),
        (Direction::Down, ScrollDirection::Down),
        (Direction::Left, ScrollDirection::Left),
        (Direction::Right, ScrollDirection::Right),
    ]
    .into_iter()
    .fold(Gesture::new(own), |gesture, (direction, scroll)| {
        gesture.with_swipe(direction, swipe(Action::Scroll(scroll), true))
    })
    .with_step(20)
}

fn edit(own: Option<Action>) -> Gesture {
    Gesture::new(own)
        .with_swipe(Direction::Left, command(Command::Undo, true))
        .with_swipe(Direction::Right, command(Command::Redo, true))
        .with_swipe(Direction::Up, command(Command::Copy, false))
        .with_swipe(Direction::Down, command(Command::Paste, false))
        .with_step(Gesture::STEP)
}

impl Idea {
    /// Its gesture for `control`, whose quick press keeps its own job.
    pub(super) fn gesture(&self, control: &str) -> Gesture {
        (self.build)(own_job(control))
    }
}

/// The preset a gesture is, whatever its feel: that is tuned after.
pub(super) fn preset_of(gesture: Gesture, control: &str) -> Option<&'static Idea> {
    IDEAS.iter().find(|idea| {
        let steps = Direction::ALL
            .into_iter()
            .fold(idea.gesture(control), |idea, towards| {
                idea.with_own_step(towards, gesture.own_step(towards))
            });
        steps
            .with_step(gesture.step)
            .with_follow(gesture.follow)
            .with_latch(gesture.latch)
            .with_diagonals(gesture.diagonals)
            == gesture
    })
}

pub(super) fn sensitivity_name(step: u16) -> Option<Msg> {
    SENSITIVITIES
        .into_iter()
        .find(|(_, at)| *at == step)
        .map(|(name, _)| name)
}

/// Whether a direction opens a view that can follow the hand.
pub(super) fn opens_a_view(gesture: Gesture) -> bool {
    Direction::ALL.iter().any(|direction| {
        gesture
            .swipe(*direction)
            .is_some_and(|swipe| musubi_core::GlideAxis::of(swipe.action).is_some())
    })
}

/// What a control does on its own, kept for a quick press.
pub(super) fn own_job(control: &str) -> Option<Action> {
    match control {
        "Back" => Some(Action::Click(MouseButton::Back)),
        "Forward" => Some(Action::Click(MouseButton::Forward)),
        "Middle" => Some(Action::Click(MouseButton::Middle)),
        _ => None,
    }
}

impl MusubiWindow {
    /// One sensitivity for every direction, or with the switch off, each direction's own,
    /// set beside it on the pad (`side_sensitivity`).
    pub(super) fn sensitivity(&self, gesture: Gesture, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let apart = gesture.has_own_steps();
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .child(l.t(msg::GESTURE_SENSITIVITY)),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(p.muted)
                    .child(l.t(msg::GESTURE_SENSITIVITY_DETAIL)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .pt(px(6.0))
                    .child(self.switch_knob(
                        "same-sensitivity",
                        !apart,
                        cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.set_apart(gesture, !apart, cx);
                        }),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(13.0))
                            .child(l.t(msg::SAME_IN_EVERY_DIRECTION)),
                    )
                    .child(
                        self.stepper("step-all", gesture.step, !apart, cx, move |step| {
                            (gesture.with_step(step), None)
                        }),
                    ),
            )
            .into_any_element()
    }

    /// The joystick's two switches: every direction that can go on does so while the hand stays
    /// there, and a diagonal acts as both its directions.
    pub(super) fn joystick(&self, gesture: Gesture, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let flowing: Vec<(Direction, Swipe)> = Direction::ALL
            .into_iter()
            .filter_map(|towards| Some((towards, gesture.swipe(towards)?)))
            .filter(|(_, swipe)| swipe.action.flows())
            .collect();
        let going = !flowing.is_empty()
            && flowing
                .iter()
                .all(|(_, swipe)| swipe.holding() || gesture.steers() && swipe.goes_on());
        let held = flowing.iter().fold(gesture, |changed, &(towards, swipe)| {
            changed.with_swipe(
                towards,
                Swipe {
                    hold: !going,
                    // With diagonals, one set to repeat would still go on.
                    repeat: swipe.repeat && !(going && gesture.diagonals),
                    ..swipe
                },
            )
        });
        let diagonals = gesture.with_diagonals(!gesture.diagonals);
        let row = |id, on, title, detail, changed: Option<Gesture>| {
            let usable = changed.is_some();
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .when(!usable, |row| row.opacity(0.4))
                .child(self.switch_knob(
                    id,
                    on,
                    cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if let Some(changed) = changed {
                            this.save(Some(Binding::Gesture(changed)), cx);
                        }
                    }),
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_size(px(13.0)).child(l.t(title)))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(p.muted)
                                .child(l.t(detail)),
                        ),
                )
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .child(l.t(msg::JOYSTICK)),
            )
            .child(row(
                "joystick",
                going,
                msg::JOYSTICK_GOES_ON,
                if flowing.is_empty() {
                    msg::JOYSTICK_NOTHING_FLOWS
                } else {
                    msg::JOYSTICK_GOES_ON_DETAIL
                },
                (!flowing.is_empty()).then_some(held),
            ))
            .child(row(
                "diagonals",
                gesture.diagonals,
                msg::DIAGONALS,
                msg::DIAGONALS_DETAIL,
                Some(diagonals),
            ))
            .into_any_element()
    }

    /// A direction's sensitivity, for its side of the pad: dimmed while one serves them all,
    /// and none for a direction that does nothing.
    pub(super) fn side_sensitivity(
        &self,
        gesture: Gesture,
        towards: Direction,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        gesture.swipe(towards)?;
        Some(self.stepper(
            ("step", towards as usize),
            gesture.step_of(towards),
            gesture.has_own_steps(),
            cx,
            move |step| (gesture.with_own_step(towards, Some(step)), Some(towards)),
        ))
    }

    /// Less, the sensitivity's name, and more. `change` gives the gesture with a new step
    /// and the direction to play on the pad.
    fn stepper(
        &self,
        id: impl Into<gpui::ElementId>,
        step: u16,
        enabled: bool,
        cx: &mut Context<Self>,
        change: impl Fn(u16) -> (Gesture, Option<Direction>) + Copy + 'static,
    ) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let name = sensitivity_name(step).map_or_else(
            || l.fill(msg::STEP_POINTS, &[&step]),
            |name| l.t(name).to_owned(),
        );
        let id = id.into();
        let of = id.clone();
        let button = |name: &'static str, glyph: Icon, to: Option<u16>| {
            let of = format!("{of}-{name}");
            let live = to.filter(|_| enabled);
            div()
                .debug_selector(move || of)
                .id(name)
                .size(px(24.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(p.radius_control))
                .child(icon(glyph, 12.0, p.text))
                .when(to.is_none(), |button| button.opacity(0.3))
                .when_some(live, |button, to| {
                    button
                        .cursor_pointer()
                        .hover(move |style| style.bg(p.card_hover))
                        .active(|style| style.opacity(0.7))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            let (changed, towards) = change(to);
                            this.slot = towards.map_or(Slot::Tap, Slot::Swipe);
                            this.save(Some(Binding::Gesture(changed)), cx);
                            this.play_slot(changed);
                        }))
                })
        };
        div()
            .id(id)
            .flex_none()
            .w(px(STEPPER_WIDTH))
            .flex()
            .items_center()
            .justify_between()
            .p(px(2.0))
            .rounded(px(p.radius_control + 2.0))
            .bg(p.control)
            .border_1()
            .border_color(p.control_border)
            .when(!enabled, |stepper| stepper.opacity(0.4))
            .child(button("less", Icon::Minus, less_sensitive(step)))
            .child(div().text_size(px(12.0)).child(name))
            .child(button("more", Icon::Plus, more_sensitive(step)))
            .into_any_element()
    }

    /// Gives each direction its own sensitivity, as it last had or from the shared one, or
    /// one to them all again.
    fn set_apart(&mut self, gesture: Gesture, apart: bool, cx: &mut Context<Self>) {
        let key = self.selected_name.map(|name| self.control_key(name, cx));
        let changed = if apart {
            let kept = self
                .kept_steps
                .take()
                .filter(|(of, _)| Some(of) == key.as_ref())
                .map(|(_, kept)| kept);
            Direction::ALL
                .into_iter()
                .fold(gesture, |changed, towards| {
                    let step = kept.map_or(gesture.step, |kept| kept.step_of(towards));
                    changed.with_own_step(towards, Some(step))
                })
        } else {
            self.kept_steps = key.map(|key| (key, gesture));
            Direction::ALL
                .into_iter()
                .fold(gesture, |changed, towards| {
                    changed.with_own_step(towards, None)
                })
        };
        self.slot = Slot::Tap;
        self.save(Some(Binding::Gesture(changed)), cx);
    }

    /// What leaves the gesture on without holding its control.
    pub(super) fn latching(&self, gesture: Gesture, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let choices = [
            (Latch::Held, msg::GESTURE_LATCH_HELD),
            (Latch::Tap, msg::GESTURE_LATCH_TAP),
            (Latch::LongPress, msg::GESTURE_LATCH_LONG_PRESS),
        ];
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .child(l.t(msg::GESTURE_LATCH)),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(p.muted)
                    .child(l.t(match gesture.latch {
                        Latch::Held => msg::GESTURE_LATCH_HELD_DETAIL,
                        Latch::Tap => msg::GESTURE_LATCH_TAP_DETAIL,
                        Latch::LongPress => msg::GESTURE_LATCH_LONG_PRESS_DETAIL,
                    })),
            )
            .child(
                div().flex().flex_wrap().gap_1().pt_1().children(
                    choices
                        .into_iter()
                        .zip(0usize..)
                        .map(|((latch, name), order)| {
                            chip(p, ("latch", order), l.t(name), gesture.latch == latch).on_click(
                                cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.save(
                                        Some(Binding::Gesture(gesture.with_latch(latch))),
                                        cx,
                                    );
                                }),
                            )
                        }),
                ),
            )
            .into_any_element()
    }

    /// Whether the gesture's views and desktops follow the movement: offered only for a
    /// gesture that opens one, and only where the system can animate them.
    pub(super) fn following(&self, gesture: Gesture, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !opens_a_view(gesture) || gesture.steers() || !musubi_platform::glides() {
            return None;
        }
        let p = self.palette;
        let l = self.lang;
        let choice = |follow: bool, name| {
            chip(
                p,
                ("follow", usize::from(follow)),
                l.t(name),
                gesture.follow == follow,
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.save(Some(Binding::Gesture(gesture.with_follow(follow))), cx);
            }))
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .child(l.t(msg::GESTURE_FOLLOW)),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(p.muted)
                        .child(l.t(msg::GESTURE_FOLLOW_DETAIL)),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .pt_1()
                        .child(choice(true, msg::GESTURE_FOLLOW_ON))
                        .child(choice(false, msg::GESTURE_FOLLOW_OFF)),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sensitivity_moves_one_name_at_a_time_and_from_between_two() {
        assert_eq!(more_sensitive(80), Some(40));
        assert_eq!(less_sensitive(80), Some(150));
        assert_eq!(more_sensitive(100), Some(80), "a preset's own step");
        assert_eq!(less_sensitive(100), Some(150));
        assert_eq!(more_sensitive(20), None);
        assert_eq!(less_sensitive(300), None);
    }

    #[test]
    fn the_workspaces_idea_keeps_backs_own_job_and_repeats_sideways() {
        let gesture = workspaces(own_job("Back"));
        assert_eq!(gesture.tap, Some(Action::Click(MouseButton::Back)));
        for direction in [Direction::Left, Direction::Right] {
            assert!(gesture.swipe(direction).is_some_and(|swipe| swipe.repeat));
        }
        assert!(
            gesture
                .swipe(Direction::Up)
                .is_some_and(|swipe| !swipe.repeat)
        );
    }

    #[test]
    fn every_idea_does_something_in_every_direction_it_names() {
        for idea in &IDEAS {
            assert!(!(idea.build)(None).is_empty());
        }
    }
}
