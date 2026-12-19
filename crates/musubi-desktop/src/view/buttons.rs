//! The Buttons page: the photo over the list of controls, and the chosen control's editor
//! with its presets, the pie of directions and the action library.

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{
    Animation, AnimationExt as _, AnyElement, ClickEvent, Context, ElementId, FontWeight, Hsla,
    InteractiveElement as _, IntoElement, Keystroke, ParentElement as _, PathBuilder, Pixels, Rgba,
    SharedString, StatefulInteractiveElement as _, Styled as _, canvas, div, img, point,
    prelude::FluentBuilder as _, px, rgb,
};
use musubi_core::{
    Action, Back, Binding, Command, Direction, Gesture, Latch, MouseButton as Button, SystemAction,
};

use super::{
    BROWSING, CLICKS, ControlState, DOT_GROW, EDITING, EDITOR_SETTLE, LOCKED, MEDIA, Mode,
    MusubiWindow, Overlay, PRESS_PULSE, SYSTEM, Slot, Tagged as _, chip,
    frame::Choice,
    gesture_pad::{heading, unit},
    ideas::{self, Idea},
    mix, note,
    plan::Geometry,
};
use crate::{
    assets::{Icon, icon},
    i18n::{Msg, msg},
    layout,
    motion::{self, EASE_IN_OUT, EASE_OUT, Timing},
    palette::{Palette, Tabs},
};

const ROW: f32 = 28.0;
pub(super) const PHOTO_LARGEST: f32 = 460.0;
const PHOTO_SMALLEST: f32 = 140.0;
const STAGE_PADDING: f32 = 14.0;
const STAGE_SIDE: f32 = 22.0;
const GAP: f32 = 12.0;
const SWITCH_HEIGHT: f32 = 34.0;
const HINT_HEIGHT: f32 = 16.0;
const DOT: f32 = 11.0;
/// The list folds into two columns when the stage is at least this wide.
const STAGE_TWO_COLUMNS: f32 = 320.0;
/// A column of the list keeps each control's summary when it is at least this wide.
const COLUMN_WITH_SUMMARY: f32 = 250.0;
/// The editor's width: narrow, so the photo gets the room.
const EDITOR_WIDTH: f32 = 340.0;
const PRESET_HEIGHT: f32 = 46.0;
/// The pie's outer radius at most; a narrower editor shrinks it.
const PIE_RADIUS: f32 = 132.0;
/// Big enough for the tap's action on two lines under the ball.
const PAD_RADIUS: f32 = 50.0;
/// The gap between the quarters, and between them and the pad: one width all round.
const PIE_GAP: f32 = 4.0;
const BALL: f32 = 20.0;
/// The quarters a preset fills flash one after another, so the eye sees what it filled.
const PRESET_FLASH: Duration = Duration::from_millis(420);
const PRESET_STAGGER: Duration = Duration::from_millis(90);
/// The action library, docked as a third column while a slot is being filled.
const LIBRARY_WIDTH: f32 = 300.0;
/// The stage narrower than this gives its room to the library.
const STAGE_LEAST: f32 = 160.0;
/// It travels across the window, so it eases in and out (DESIGN.md, Motion &
/// Micro-interaction).
const LIBRARY_SLIDE: Timing = Timing::new(240, EASE_IN_OUT);
/// The ball trails the hand a little, so it glides instead of jittering, and glides home.
const BALL_GLIDE: Timing = Timing::new(110, EASE_OUT);
const SHEET_WIDTH: f32 = 560.0;

/// Where a control's earlier bindings are kept: per device, app profile and control.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct ControlKey {
    device: String,
    /// The app profile's path; `None` for every app.
    app: Option<String>,
    control: &'static str,
}

struct Quarter {
    outline: Vec<(f32, f32)>,
    fill: Hsla,
    highlight: Option<Hsla>,
    edge: Hsla,
}

/// What the action palette offers, one row each.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Item {
    Pick(Action),
    Record,
    /// Types the shortcut by its keys' names, for one another app would catch first.
    Compose,
}

const VOLUME_UP: Action = Action::Media(0xe9);
const VOLUME_DOWN: Action = Action::Media(0xea);
const PLAY_PAUSE: Action = Action::Media(0xcd);

/// The first few actions offered for a slot, before the full groups.
fn suggested(slot: Option<Slot>) -> [Action; 4] {
    match slot {
        Some(Slot::Swipe(Direction::Up)) => [
            Action::System(SystemAction::Overview),
            VOLUME_UP,
            Action::Command(Command::ZoomIn),
            Action::Command(Command::NewTab),
        ],
        Some(Slot::Swipe(Direction::Down)) => [
            Action::System(SystemAction::AppWindows),
            VOLUME_DOWN,
            Action::Command(Command::ZoomOut),
            Action::Command(Command::CloseTab),
        ],
        Some(Slot::Swipe(Direction::Left)) => [
            Action::System(SystemAction::PreviousDesktop),
            Action::Click(Button::Back),
            Action::Command(Command::PreviousTab),
            Action::Command(Command::Undo),
        ],
        Some(Slot::Swipe(Direction::Right)) => [
            Action::System(SystemAction::NextDesktop),
            Action::Click(Button::Forward),
            Action::Command(Command::NextTab),
            Action::Command(Command::Redo),
        ],
        Some(Slot::Tap) => [
            PLAY_PAUSE,
            Action::System(SystemAction::Overview),
            Action::Click(Button::Middle),
            Action::System(SystemAction::ShowDesktop),
        ],
        Some(Slot::Back(_)) | None => [
            Action::Click(Button::Back),
            Action::Click(Button::Forward),
            Action::System(SystemAction::Overview),
            PLAY_PAUSE,
        ],
    }
}

/// The mouse's own clicks lead: a button most often gives back another button's job.
const GROUPS: [(Msg, Icon, &[Action]); 5] = [
    (msg::MOUSE, Icon::Click, &CLICKS),
    (msg::MEDIA, Icon::Music, &MEDIA),
    (msg::SYSTEM, Icon::Grid, &SYSTEM),
    (msg::EDITING, Icon::Copy, &EDITING),
    (msg::BROWSING, Icon::Globe, &BROWSING),
];

/// A surface one step above the content it floats over: lighter in the dark, where a
/// shadow barely shows.
pub(super) fn float(p: Palette) -> Rgba {
    let page = p.solid(p.content);
    if p.dark {
        mix(page, rgb(0xffffff), 0.06)
    } else {
        page
    }
}

/// A page narrower than this shows the mouse or the editor, not both: beside the editor the
/// mouse would be too small to point at its buttons.
pub(super) const ONE_PANE: f32 = 640.0;

/// The stage's width beside the editor while the library is closed.
pub(super) fn stage_width(content: f32) -> f32 {
    (content - EDITOR_WIDTH).max(0.0)
}

/// What a control the connection does not report says: in a line, then in full. Over
/// Bluetooth the receiver or cable would bring it.
fn unavailable(bluetooth: bool) -> (Msg, Msg) {
    if bluetooth {
        (
            msg::NOT_ON_THIS_CONNECTION,
            msg::NOT_ON_THIS_CONNECTION_DETAIL,
        )
    } else {
        (
            msg::NOT_REPORTED_TO_MUSUBI,
            msg::THE_MOUSE_DOESN_T_TELL_MUSUBI_3EA7,
        )
    }
}

/// A ring segment from `from` to `to` radians around (`centre`, `centre`); each straight edge
/// sits `gap / 2` in at every radius, so gaps stay one width wide, not wedges.
fn ring_segment(
    centre: f32,
    inner: f32,
    outer: f32,
    from: f32,
    to: f32,
    gap: f32,
) -> Vec<(f32, f32)> {
    const STEPS: usize = 24;
    let arc = move |radius: f32, start: f32, end: f32| {
        (0..=STEPS).map(move |step| {
            let angle = start + (end - start) * step as f32 / STEPS as f32;
            (centre + radius * angle.cos(), centre + radius * angle.sin())
        })
    };
    let inset = |radius: f32| (gap / 2.0 / radius).asin();
    arc(outer, from + inset(outer), to - inset(outer))
        .chain(arc(inner, to - inset(inner), from + inset(inner)))
        .collect()
}

/// The quarter of the pie at `(dx, dy)` from its centre, by angle; `None` on the pad, in its
/// gap, or past the rim.
fn quarter_at((dx, dy): (f32, f32), outer: f32) -> Option<Direction> {
    let radius = dx.hypot(dy);
    if radius < PAD_RADIUS + PIE_GAP || radius > outer {
        return None;
    }
    Some(heading((f64::from(dx), f64::from(dy))).0)
}

/// What `binding` does in `slot`, or as its one action without a slot.
fn slot_action(binding: Option<Binding>, slot: Option<Slot>) -> Option<Action> {
    match (binding?, slot) {
        (Binding::Hold(action) | Binding::Settle { action, .. }, None) => Some(action),
        (Binding::Hold(_) | Binding::Settle { .. }, Some(_)) | (Binding::Gesture(_), None) => None,
        (Binding::Gesture(gesture), Some(Slot::Tap)) => gesture.tap,
        (Binding::Gesture(gesture), Some(Slot::Swipe(direction))) => {
            gesture.swipe(direction).map(|swipe| swipe.action)
        }
        (Binding::Gesture(gesture), Some(Slot::Back(direction))) => {
            match gesture.swipe(direction)?.back? {
                Back::Action(action) => Some(action),
                Back::Again => None,
            }
        }
    }
}

impl MusubiWindow {
    /// The profile bar over the stage and the editor, with the library docked beside them all.
    pub(super) fn buttons_page(
        &self,
        controls: &[ControlState],
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shown = self.follow(
            ("library", 0),
            if self.palette_open { 1.0 } else { 0.0 },
            &LIBRARY_SLIDE,
        );
        let one_pane = width < ONE_PANE;
        // One at a time, the library comes over the whole page.
        let docked = if one_pane { width } else { LIBRARY_WIDTH };
        let library = docked * shown;
        let (stage, editor) = if one_pane {
            if self.editor_alone {
                (0.0, width - library)
            } else {
                (width, 0.0)
            }
        } else {
            let closed = stage_width(width);
            // Open, the library takes the stage's room first, so the editor keeps its width.
            let open = width - LIBRARY_WIDTH - EDITOR_WIDTH;
            let open = if open < STAGE_LEAST { 0.0 } else { open };
            let stage = closed + (open - closed) * shown;
            (stage, width - stage - library)
        };
        let body = height - super::profiles::SUMMARY_HEIGHT;
        // The library runs the page's full height beside everything else, profile bar
        // included, so it reads as a panel of its own.
        div()
            .relative()
            .size_full()
            .flex()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(self.profile_summary(cx))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .when(stage >= 1.0, |row| {
                                row.child(self.stage(controls, stage, body, cx))
                            })
                            .when_some(
                                controls
                                    .get(self.selected)
                                    .copied()
                                    .filter(|_| editor >= 1.0),
                                |row, control| row.child(self.editor(control, editor, cx)),
                            ),
                    ),
            )
            .when(library >= 1.0, |page| {
                page.child(self.action_library(library, docked, shown, cx))
            })
            .children(self.app_list(cx))
            .into_any_element()
    }

    fn stage(
        &self,
        controls: &[ControlState],
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let device = self.model.read(cx).current().id.clone();
        let picture = layout::Picture::of(&device);
        let views = picture.views();
        let reported =
            picture == layout::Picture::Generic && self.model.read(cx).reports_controls();
        let columns = if width >= STAGE_TWO_COLUMNS { 2 } else { 1 };
        let list = controls.len().div_ceil(columns) as f32 * ROW + 8.0;
        let switch = if views.len() > 1 { SWITCH_HEIGHT } else { 0.0 };
        let photo = (height - 2.0 * STAGE_PADDING - list - switch - HINT_HEIGHT - 3.0 * GAP)
            .min(width - 2.0 * STAGE_SIDE)
            .clamp(PHOTO_SMALLEST, PHOTO_LARGEST);
        div()
            .w(px(width))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .overflow_hidden()
            .py(px(STAGE_PADDING))
            .px(px(STAGE_SIDE))
            .child(
                div()
                    .flex()
                    .justify_center()
                    .child(self.photo(controls, &device, photo, cx)),
            )
            .when(views.len() > 1, |stage| {
                let shown = layout::view_of(&device, self.view);
                let choices = views
                    .iter()
                    .map(|view| Choice {
                        label: l.name(view.label()).into(),
                        value: *view,
                        selected: *view == shown,
                    })
                    .collect();
                stage.child(div().flex().justify_center().child(self.tabs(
                    "views",
                    Tabs::Capsule,
                    None,
                    choices,
                    cx,
                    |this, view, cx| this.show_from(view, cx),
                )))
            })
            .child(self.control_list(
                controls,
                columns,
                (width - 2.0 * STAGE_SIDE - 8.0 * (columns as f32 - 1.0)) / columns as f32,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .justify_center()
                    .gap(px(8.0))
                    .text_size(px(11.0))
                    .text_color(p.muted)
                    .child(if reported {
                        l.t(msg::BUTTONS_AS_REPORTED)
                    } else {
                        l.t(msg::PRESS_TO_SELECT)
                    })
                    .child(
                        self.link("report-button", l.t(msg::REPORT_LINK), 11.0)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.open_report(cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    /// The photo with a dot on each control this side shows clearly.
    fn photo(
        &self,
        controls: &[ControlState],
        device: &str,
        size: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let picture = layout::Picture::of(device);
        let view = layout::view_of(device, self.view);
        let g = Geometry::square(size);
        let art = if picture == layout::Picture::Generic {
            self.generic_mouse(&g, controls)
        } else {
            match crate::renders::load(picture, view) {
                Some(render) => img(render.sized(size).to_path_buf())
                    .absolute()
                    .size(px(size))
                    .into_any_element(),
                // No render here yet: still downloading, offline, or downloads off (`renders`).
                None => div()
                    .absolute()
                    .left(px(size * 0.25))
                    .top(px(size * 0.06))
                    .w(px(size * 0.5))
                    .h(px(size * 0.88))
                    .rounded(px(size * 0.2))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.card)
                    .into_any_element(),
            }
        };
        let mut marks: Vec<AnyElement> = Vec::new();
        for spot in layout::spots(device, view) {
            let Some(index) = controls
                .iter()
                .position(|control| control.spot.name == spot.name)
            else {
                continue;
            };
            let control = controls[index];
            let (x, y) = g.at(spot.x, spot.y);
            let chosen = self.follow(
                ("dot", index),
                if index == self.selected { 1.0 } else { 0.0 },
                &DOT_GROW,
            );
            if chosen > 0.01 && !control.pressed {
                let halo = DOT + 12.0 * chosen;
                marks.push(
                    div()
                        .absolute()
                        .left(px(x - halo / 2.0))
                        .top(px(y - halo / 2.0))
                        .size(px(halo))
                        .rounded_full()
                        .bg(Rgba {
                            a: 0.3 * chosen,
                            ..p.accent
                        })
                        .into_any_element(),
                );
            }
            if control.pressed && !motion::reduced() {
                marks.push(
                    div()
                        .absolute()
                        .rounded_full()
                        .border_2()
                        .border_color(p.ok)
                        .with_animation(
                            ("pulse", index),
                            Animation::new(PRESS_PULSE).with_easing(|t| EASE_OUT.at(t)),
                            move |ring, t| {
                                let ring_size = DOT + 22.0 * t;
                                ring.left(px(x - ring_size / 2.0))
                                    .top(px(y - ring_size / 2.0))
                                    .size(px(ring_size))
                                    .opacity(1.0 - t)
                            },
                        )
                        .into_any_element(),
                );
            }
            let dot = if control.pressed {
                DOT + 3.0
            } else {
                DOT + 2.0 * chosen
            };
            let set = control.binding.is_some();
            let (fill, border) = if control.pressed {
                (p.ok, p.ok)
            } else {
                (
                    mix(
                        if set { p.dot_border } else { p.dot_fill },
                        p.accent,
                        chosen,
                    ),
                    mix(p.dot_border, rgb(0xffffff), chosen),
                )
            };
            marks.push(
                div()
                    .id(("dot", index))
                    .absolute()
                    .left(px(x - dot / 2.0))
                    .top(px(y - dot / 2.0))
                    .size(px(dot))
                    .rounded_full()
                    .border_1()
                    .border_color(border)
                    .bg(fill)
                    .cursor_pointer()
                    .on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| this.select(index, cx)),
                    )
                    .into_any_element(),
            );
        }
        div()
            .relative()
            .size(px(size))
            .flex_none()
            .child(art)
            .children(marks)
            .into_any_element()
    }

    /// What each control does, in one line, selectable like the photo.
    fn control_list(
        &self,
        controls: &[ControlState],
        columns: usize,
        column_width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let compact = column_width < COLUMN_WITH_SUMMARY;
        let p = self.palette;
        let l = self.lang;
        let bluetooth = self.model.read(cx).current().bluetooth;
        let rows = controls.iter().enumerate().map(|(index, control)| {
            let summary = self.summary(control, bluetooth);
            let set = control.binding.is_some();
            let chosen = index == self.selected;
            div()
                .tagged(("control", index))
                .h(px(ROW))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(10.0))
                .px(px(10.0))
                .rounded(px((p.radius_card - 4.0).max(3.0)))
                .cursor_pointer()
                .map(|row| {
                    if control.pressed {
                        row.bg(Rgba { a: 0.16, ..p.ok })
                    } else if chosen {
                        row.bg(p.accent_soft)
                    } else {
                        row.hover(move |style| style.bg(p.card_hover))
                    }
                })
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select(index, cx)))
                .child(div().size(px(6.0)).flex_none().rounded_full().map(|dot| {
                    if chosen || control.changed == Some(true) {
                        dot.bg(p.accent)
                    } else if set {
                        dot.bg(p.text)
                    } else {
                        dot.border_1().border_color(p.muted)
                    }
                }))
                .child(
                    div()
                        .flex_none()
                        .text_size(px(13.0))
                        .child(l.name(control.spot.name)),
                )
                .when(!compact, |row| {
                    row.child(
                        div().flex_1().min_w_0().flex().justify_end().child(
                            div()
                                .truncate()
                                .text_size(px(12.0))
                                .text_color(if set {
                                    p.muted
                                } else {
                                    Rgba { a: 0.7, ..p.muted }
                                })
                                .child(summary),
                        ),
                    )
                })
        });
        let mut rows: Vec<AnyElement> = rows.map(IntoElement::into_any_element).collect();
        let second = rows.split_off(rows.len().div_ceil(columns));
        let column = |rows: Vec<AnyElement>| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .p(px(4.0))
                .rounded(px(p.radius_card))
                .bg(p.card)
                .border_1()
                .border_color(p.border)
                .children(rows)
        };
        div()
            .flex_none()
            .flex()
            .gap(px(8.0))
            .items_start()
            .child(column(rows))
            .when(!second.is_empty(), |list| list.child(column(second)))
            .into_any_element()
    }

    /// For a control whose memory sends Musubi a key now, a warning saying so, with the way
    /// back.
    fn memory_notice(&self, control: ControlState, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette;
        let l = self.lang;
        let info = self.model.read(cx).current();
        let bit = control.bit?;
        if info.memory.written & bit == 0 {
            return None;
        }
        let device = info.id.clone();
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .p(px(12.0))
                .rounded(px(p.radius_card))
                .bg(p.card)
                .border_1()
                .border_color(p.warn)
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(10.0))
                        .child(icon(Icon::Alert, 16.0, p.warn))
                        .child(
                            div()
                                .debug_selector(|| "memory-warning".into())
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.5))
                                .line_height(px(17.0))
                                .child(l.t(msg::SAVED_IN_THE_MOUSE_THIS_BUTTON_9F6E)),
                        ),
                )
                .child(
                    div().flex().justify_end().child(
                        self.quiet_button("restore-mouse", l.t(msg::RESTORE_THE_MOUSE))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.model
                                    .update(cx, |model, cx| model.restore_memory(&device, cx));
                            })),
                    ),
                )
                .into_any_element(),
        )
    }

    /// A control's job in a few words, for its row in the list.
    fn summary(&self, control: &ControlState, bluetooth: bool) -> SharedString {
        let l = self.lang;
        if control.changed == Some(false) {
            return l.t(msg::SAME_AS_EVERY_APP).into();
        }
        match control.binding {
            None if control.unavailable() => l.t(unavailable(bluetooth).0).into(),
            None if LOCKED.contains(&control.spot.name) => l.t(msg::KEPT_ON_THE_MOUSE).into(),
            None => l.t(msg::MOUSE_DEFAULT).into(),
            Some(binding) => self.binding_text(control.spot.name, binding),
        }
    }

    /// What a control set to `binding` does, in a few words.
    pub(super) fn binding_text(&self, control: &str, binding: Binding) -> SharedString {
        let l = self.lang;
        match binding {
            Binding::Hold(action) | Binding::Settle { action, .. } => l.action(action).into(),
            Binding::Gesture(gesture) => {
                if let Some(idea) = ideas::preset_of(gesture, control) {
                    return l.fill(msg::PRESET_GESTURES, &[&l.t(idea.title)]).into();
                }
                let actions: Vec<Action> = Direction::ALL
                    .iter()
                    .filter_map(|direction| gesture.swipe(*direction).map(|swipe| swipe.action))
                    .chain(gesture.tap)
                    .collect();
                match actions.as_slice() {
                    [] => l.t(msg::GESTURES).into(),
                    [only] => l.action(*only).into(),
                    [first, rest @ ..] => l
                        .fill(msg::GESTURES_AND_MORE, &[&l.action(*first), &rest.len()])
                        .into(),
                }
            }
        }
    }

    /// The pane on the right for the chosen control.
    fn editor(&self, control: ControlState, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let name = control.spot.name;
        let mode = self.mode(control.binding);
        let locked = LOCKED.contains(&name) || control.unavailable();
        let inner = (width - 48.0).max(240.0);
        let gesture = match control.binding {
            Some(Binding::Gesture(gesture)) => Some(gesture),
            _ => None,
        };
        let preset = gesture.and_then(|gesture| ideas::preset_of(gesture, name));
        let (unavailable_line, unavailable_detail) =
            unavailable(self.model.read(cx).current().bluetooth);
        let line: SharedString = if control.unavailable() {
            l.t(unavailable_line).into()
        } else if locked {
            l.t(msg::KEPT_ON_THE_MOUSE).into()
        } else if let Some(idea) = preset {
            l.t(idea.detail).into()
        } else {
            match mode {
                Mode::Default => l.t(msg::MOUSE_DEFAULT).into(),
                Mode::Action => slot_action(control.binding, None).map_or_else(
                    || l.t(msg::ONE_ACTION).into(),
                    |action| l.action(action).into(),
                ),
                Mode::Gestures => l.t(msg::TAP_AND_FOUR_DIRECTIONS).into(),
            }
        };
        let mut body: Vec<AnyElement> = self.in_app_line(name, locked, cx).into_iter().collect();
        if control.unavailable() {
            body.push(note(p, l.t(unavailable_detail)));
        } else if locked {
            body.push(note(p, l.t(msg::CLICKING_AND_SCROLLING_STAY_WITH_THE_7701)));
        } else {
            body.push(self.mode_switch(mode, control.step, inner, cx));
            body.extend(self.memory_notice(control, cx));
            match mode {
                Mode::Default => body.push(note(p, l.t(msg::THE_MOUSE_DOES_ITS_OWN_ACTION_49F7))),
                Mode::Action => body.push(self.action_section(control, cx)),
                Mode::Gestures => {
                    let gesture = gesture.unwrap_or_else(|| Gesture::new(None));
                    body.push(self.presets(name, preset, gesture, inner, cx));
                    body.push(self.pie(name, gesture, inner, cx));
                    body.push(self.feel_row(gesture, cx));
                }
            }
        }
        if let Some(section) = self.on_the_mouse(name, !locked && control.binding.is_some(), cx) {
            body.push(section);
        }
        let content = div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .pt(px(20.0))
            .pb(px(24.0))
            .pl(px(22.0))
            .pr(px(18.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(
                        div()
                            .text_size(px(20.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(l.name(name)),
                    )
                    .child(div().text_size(px(12.0)).text_color(p.muted).child(line)),
            )
            .children(body)
            .with_animation(
                ("editor", self.selected),
                Animation::new(EDITOR_SETTLE).with_easing(|t| EASE_OUT.at(t)),
                |content, t| content.opacity(0.5 + 0.5 * t),
            );
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .border_l_1()
            .border_color(p.border)
            .child(self.editor_scroll.area("editor", p, content))
            .into_any_element()
    }

    fn label_line(&self, title: &'static str, end: Option<AnyElement>) -> AnyElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .pt(px(6.0))
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(self.palette.muted)
                    .child(title),
            )
            .children(end)
            .into_any_element()
    }

    /// One action: the action chosen, which opens the palette, and a few to pick at once.
    fn action_section(&self, control: ControlState, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let current = slot_action(control.binding, None).filter(|_| self.pending_mode.is_none());
        let field = div()
            .id("action-field")
            .flex()
            .items_center()
            .gap(px(12.0))
            .px(px(14.0))
            .py(px(12.0))
            .rounded(px(p.radius_card))
            .bg(p.card)
            .border_1()
            .border_color(if self.palette_open {
                p.accent
            } else {
                p.control_border
            })
            .cursor_pointer()
            .hover(move |style| style.bg(p.card_hover))
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                window.focus(&this.focus, cx);
                this.open_palette(None, cx);
            }))
            .child(
                div()
                    .size(px(30.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(p.radius_control))
                    .bg(p.control)
                    .child(icon(current.map_or(Icon::Search, group_icon), 16.0, p.text)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(current.map_or_else(
                                || l.t(msg::PICK_AN_ACTION_BELOW).into(),
                                |action| SharedString::from(l.action(action)),
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(p.muted)
                            .child(l.t(msg::ACTION_FIELD_HINT)),
                    ),
            )
            .child(icon(Icon::ChevronDown, 14.0, p.muted));
        let quick = suggested(None)
            .into_iter()
            .enumerate()
            .map(|(index, action)| {
                chip(
                    p,
                    ("quick", index),
                    l.action(action),
                    current == Some(action),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.assign(action, cx)))
            });
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(field)
            .child(self.label_line(l.t(msg::SUGGESTED), None))
            .child(div().flex().flex_wrap().gap(px(6.0)).children(quick))
            .into_any_element()
    }

    /// The presets as cards, then Custom and Clear: one click fills or empties every direction.
    fn presets(
        &self,
        name: &'static str,
        current: Option<&'static Idea>,
        gesture: Gesture,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let card_width = ((width - 3.0 * 6.0) / 4.0).floor();
        let card = |id: ElementId, glyph: Icon, title: &'static str, picked: bool| {
            div()
                .tagged(id)
                .w(px(card_width))
                .h(px(PRESET_HEIGHT))
                .flex_none()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(4.0))
                .rounded(px(p.radius_card))
                .border_1()
                .border_color(if picked { p.accent } else { p.border })
                .bg(if picked { p.accent_soft } else { p.card })
                .px(px(2.0))
                .text_size(px(10.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text)
                .cursor_pointer()
                .when(!picked, |card| {
                    card.hover(move |style| style.bg(p.card_hover))
                })
                .child(icon(glyph, 16.0, if picked { p.accent } else { p.text }))
                .child(div().max_w_full().truncate().child(title))
        };
        let custom = !gesture.is_empty() && current.is_none();
        let kept = self.kept_custom.get(&self.control_key(name, cx)).copied();
        let cards = ideas::IDEAS
            .iter()
            .enumerate()
            .map(|(index, idea)| {
                card(
                    ("preset", index).into(),
                    idea.icon,
                    l.t(idea.title),
                    current.is_some_and(|current| std::ptr::eq(current, idea)),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.keep_custom(name, gesture, cx);
                    this.preset_at = Some(Instant::now());
                    this.pending_mode = None;
                    let chosen = idea.gesture(name).with_latch(gesture.latch);
                    this.save(Some(Binding::Gesture(chosen)), cx);
                }))
                .into_any_element()
            })
            .chain([
                // Custom brings back the directions a preset or Clear replaced; with
                // nothing kept, it only shows that the directions are the person's own.
                card(
                    "preset-custom".into(),
                    Icon::Pencil,
                    l.t(msg::CUSTOM),
                    custom,
                )
                .when(!custom && kept.is_none(), |card| {
                    card.opacity(0.5).cursor_default()
                })
                .when_some(kept.filter(|_| !custom), |card, kept| {
                    card.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.pending_mode = None;
                        this.save(Some(Binding::Gesture(kept)), cx);
                    }))
                })
                .into_any_element(),
                card("preset-clear".into(), Icon::Clear, l.t(msg::CLEAR), false)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.keep_custom(name, gesture, cx);
                        this.pending_mode = Some(Mode::Gestures);
                        this.save(None, cx);
                    }))
                    .into_any_element(),
            ]);
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(self.label_line(l.t(msg::START_FROM), None))
            .child(div().flex().flex_wrap().gap(px(6.0)).children(cards))
            .into_any_element()
    }

    /// The gesture pie (DESIGN.md, Components, Pie): a quarter opens the library, and the ball
    /// follows the held hand.
    fn pie(
        &self,
        name: &'static str,
        gesture: Gesture,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let held = self
            .model
            .read(cx)
            .bit(name)
            .is_some_and(|bit| self.model.read(cx).held(bit));
        let hand = self.hand(gesture, held);
        let firing = hand.fired;
        let outer = (width / 2.0 - 4.0).min(PIE_RADIUS);
        let size = 2.0 * (outer + 4.0);
        let centre = size / 2.0;
        let open = self.palette_open.then_some(self.slot);
        let opened = |direction: Direction| {
            open == Some(Slot::Swipe(direction)) || open == Some(Slot::Back(direction))
        };
        // One step of the gesture takes the ball to the quarter's outer band, where it fires.
        let reach = outer - BALL / 2.0 - 10.0;
        let free = gesture.diagonals;
        // The nearest direction, and where the ball goes: along it, or wherever the hand is.
        let aim = hand.at.and_then(|(at, _)| {
            let (direction, distance) = heading(at);
            let step = f64::from(gesture.step_of(direction));
            let along = (distance / step).min(1.0) as f32 * reach;
            let (x, y) = if free {
                let length = at.0.hypot(at.1);
                ((at.0 / length) as f32, (at.1 / length) as f32)
            } else {
                unit(direction)
            };
            (distance >= step * 0.15).then_some((direction, (x * along, y * along)))
        });
        let (ball_x, ball_y) = aim.map_or((0.0, 0.0), |(_, offset)| offset);
        let ball = (
            centre + self.follow(("ball", 0), ball_x, &BALL_GLIDE),
            centre + self.follow(("ball", 1), ball_y, &BALL_GLIDE),
        );
        let flash = |order: u32| -> f32 {
            let Some(at) = self.preset_at.filter(|_| !motion::reduced()) else {
                return 0.0;
            };
            let since = at
                .elapsed()
                .saturating_sub(PRESET_STAGGER * order)
                .as_secs_f32();
            let x = since / PRESET_FLASH.as_secs_f32();
            if x < 1.0 {
                self.motions.borrow_mut().keep_busy();
            }
            if since <= 0.0 {
                0.0
            } else {
                1.0 - EASE_OUT.at(x.min(1.0))
            }
        };
        let quarter_turn = std::f32::consts::FRAC_PI_2;
        let directions = [
            (Direction::Up, -quarter_turn),
            (Direction::Right, 0.0),
            (Direction::Down, quarter_turn),
            (Direction::Left, 2.0 * quarter_turn),
        ];
        let quarters: Vec<Quarter> = directions
            .iter()
            .zip(0u32..)
            .map(|(&(direction, angle), order)| {
                let outline = ring_segment(
                    centre,
                    PAD_RADIUS + PIE_GAP,
                    outer,
                    angle - quarter_turn / 2.0,
                    angle + quarter_turn / 2.0,
                    PIE_GAP,
                );
                let lit = firing == Some(Slot::Swipe(direction)) || opened(direction);
                let toward = aim.is_some_and(|(nearest, (x, y))| {
                    let (unit_x, unit_y) = unit(direction);
                    // Both quarters beside a diagonal: within 67.5 degrees, as the engine.
                    let close = x * unit_x + y * unit_y > 0.383 * x.hypot(y);
                    if free { close } else { nearest == direction }
                });
                let flashing = if gesture.swipe(direction).is_some() {
                    flash(order)
                } else {
                    0.0
                };
                let highlight = if lit {
                    Some(Hsla::from(p.accent_soft))
                } else if flashing > 0.01 {
                    Some(Hsla::from(Rgba {
                        a: p.accent_soft.a * flashing,
                        ..p.accent_soft
                    }))
                } else {
                    None
                };
                let edge = if lit || toward { p.accent } else { p.border };
                Quarter {
                    outline,
                    fill: Hsla::from(p.card),
                    highlight,
                    edge: Hsla::from(edge),
                }
            })
            .collect();
        let origin: Rc<Cell<Option<gpui::Point<Pixels>>>> = Rc::default();
        let clicks = div()
            .id("pie-quarters")
            .absolute()
            .size_full()
            .cursor_pointer()
            .on_click({
                let origin = origin.clone();
                cx.listener(move |this, event: &ClickEvent, window, cx| {
                    let Some(origin) = origin.get() else {
                        return;
                    };
                    let at = event.position() - origin;
                    let from_centre = (f32::from(at.x) - centre, f32::from(at.y) - centre);
                    if let Some(direction) = quarter_at(from_centre, outer) {
                        window.focus(&this.focus, cx);
                        this.open_palette(Some(Slot::Swipe(direction)), cx);
                    }
                })
            });
        let middle = (PAD_RADIUS + outer) / 2.0 + 2.0;
        let label_width = (outer - PAD_RADIUS) * 1.3;
        let mut parts: Vec<AnyElement> = Vec::new();
        for &(direction, _) in &directions {
            // The side quarters are narrow at the middle, so their labels wrap onto two lines
            // between the pad and the rim instead of running into the pad.
            let side = matches!(direction, Direction::Left | Direction::Right);
            let label = if side {
                outer - PAD_RADIUS - 16.0
            } else {
                label_width
            };
            let (x, y) = match direction {
                Direction::Up => (centre, centre - middle),
                Direction::Down => (centre, centre + middle),
                Direction::Left => (centre - PAD_RADIUS - 8.0 - label / 2.0, centre),
                Direction::Right => (centre + PAD_RADIUS + 8.0 + label / 2.0, centre),
            };
            let action = gesture.swipe(direction).map(|swipe| swipe.action);
            parts.push(
                div()
                    .absolute()
                    .left(px(x - label / 2.0))
                    .top(px(y - 27.0))
                    .w(px(label))
                    .h(px(54.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .text_size(px(10.0))
                            .text_color(p.muted)
                            .child(icon(super::arrow(direction), 10.0, p.muted))
                            .child(super::direction_name(l, direction)),
                    )
                    .child(
                        div()
                            .max_w_full()
                            .when(side, |text| text.whitespace_normal().text_center())
                            .when(!side, |text| text.truncate())
                            .text_size(px(11.5))
                            .font_weight(if action.is_some() {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if action.is_some() { p.text } else { p.muted })
                            .child(action.map_or_else(
                                || l.t(msg::NOT_SET).into(),
                                |action| SharedString::from(compact_keys(action, l.action(action))),
                            )),
                    )
                    .into_any_element(),
            );
        }
        let tap_lit = firing == Some(Slot::Tap) || open == Some(Slot::Tap);
        let tap: SharedString = match gesture.tap {
            _ if gesture.latch == Latch::Tap => l.t(msg::TURNS_IT_ON_AND_OFF).into(),
            Some(action) => l.action(action).into(),
            None => l.t(msg::NOT_SET).into(),
        };
        parts.push(
            div()
                .id("pie-pad")
                .absolute()
                .left(px(centre - PAD_RADIUS))
                .top(px(centre - PAD_RADIUS))
                .size(px(2.0 * PAD_RADIUS))
                .rounded_full()
                .border_1()
                .border_color(if tap_lit { p.accent } else { p.border })
                .bg(if tap_lit { p.accent_soft } else { p.card })
                .cursor_pointer()
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.open_palette(Some(Slot::Tap), cx);
                }))
                .child(
                    div()
                        .absolute()
                        .left(px(10.0))
                        .right(px(10.0))
                        .top(px(PAD_RADIUS + BALL / 2.0 + 6.0))
                        .h(px(PAD_RADIUS - BALL / 2.0 - 10.0))
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .whitespace_normal()
                                .text_center()
                                .text_size(px(10.0))
                                .text_color(if gesture.tap.is_some() {
                                    p.text
                                } else {
                                    p.muted
                                })
                                .child(tap),
                        ),
                )
                .into_any_element(),
        );
        parts.push(
            div()
                .absolute()
                .left(px(ball.0 - BALL / 2.0 - 5.0))
                .top(px(ball.1 - BALL / 2.0 - 5.0))
                .size(px(BALL + 10.0))
                .rounded_full()
                .bg(p.accent_soft)
                .flex()
                .items_center()
                .justify_center()
                .child(div().size(px(BALL)).rounded_full().bg(p.accent))
                .into_any_element(),
        );
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                self.label_line(
                    l.t(msg::DIRECTIONS),
                    Some(
                        div()
                            .text_size(px(11.0))
                            .text_color(p.muted)
                            .child(l.fill(msg::HOLD_TO_TRY, &[&l.name(name)]))
                            .into_any_element(),
                    ),
                ),
            )
            .child(
                div().flex().justify_center().child(
                    div()
                        .relative()
                        .size(px(size))
                        .child(
                            canvas(
                                move |bounds, _, _| {
                                    origin.set(Some(bounds.origin));
                                    quarters
                                },
                                move |bounds, quarters, window, _| {
                                    for Quarter {
                                        outline,
                                        fill,
                                        highlight,
                                        edge,
                                    } in quarters
                                    {
                                        let at: Vec<_> = outline
                                            .iter()
                                            .map(|(x, y)| bounds.origin + point(px(*x), px(*y)))
                                            .collect();
                                        for color in std::iter::once(fill).chain(highlight) {
                                            let mut path = PathBuilder::fill();
                                            path.add_polygon(&at, true);
                                            if let Ok(path) = path.build() {
                                                window.paint_path(path, color);
                                            }
                                        }
                                        let mut line = PathBuilder::stroke(px(1.0));
                                        line.add_polygon(&at, true);
                                        if let Ok(line) = line.build() {
                                            window.paint_path(line, edge);
                                        }
                                    }
                                },
                            )
                            .absolute()
                            .size_full(),
                        )
                        .child(clicks)
                        .children(parts),
                ),
            )
            .into_any_element()
    }

    pub(super) fn control_key(&self, name: &'static str, cx: &gpui::App) -> ControlKey {
        ControlKey {
            device: self.model.read(cx).current().id.clone(),
            app: self.app.as_ref().map(|app| app.path.clone()),
            control: name,
        }
    }

    fn keep_custom(&mut self, name: &'static str, gesture: Gesture, cx: &gpui::App) {
        if !gesture.is_empty() && ideas::preset_of(gesture, name).is_none() {
            let key = self.control_key(name, cx);
            self.kept_custom.insert(key, gesture);
        }
    }

    /// How the gesture feels, in one row; the rest is in the Customize… sheet.
    fn feel_row(&self, gesture: Gesture, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let sensitivity = l.t(if gesture.has_own_steps() {
            msg::SENSITIVITY_BY_DIRECTION
        } else {
            ideas::sensitivity_name(gesture.step).unwrap_or(msg::CUSTOM)
        });
        let detail = if gesture.steers() {
            l.fill(msg::FEEL_JOYSTICK, &[&sensitivity])
        } else if gesture.follow && ideas::opens_a_view(gesture) {
            l.fill(msg::FEEL_FOLLOWS, &[&sensitivity])
        } else {
            l.fill(msg::FEEL_SENSITIVITY, &[&sensitivity])
        };
        let detail = match gesture.latch {
            Latch::Held => detail,
            Latch::Tap | Latch::LongPress => l.fill(msg::FEEL_STAYS_ON, &[&detail]),
        };
        div()
            .flex()
            .items_center()
            .gap(px(14.0))
            .min_h(px(52.0))
            .px(px(14.0))
            .rounded(px(p.radius_card))
            .bg(p.card)
            .border_1()
            .border_color(p.border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .py(px(8.0))
                    .child(div().text_size(px(13.0)).child(l.t(msg::FEEL)))
                    .child(div().text_size(px(12.0)).text_color(p.muted).child(detail)),
            )
            .child(
                chip(p, "customize", l.t(msg::CUSTOMIZE), false).on_click(cx.listener(
                    |this, _: &ClickEvent, _, cx| {
                        this.close_palette(cx);
                        // What it sets is every direction's until one is chosen there.
                        this.slot = Slot::Tap;
                        this.set_overlay(Overlay::Feel, cx);
                    },
                )),
            )
            .into_any_element()
    }

    /// Every change applies as it is made, so the sheet has Done and no Cancel.
    pub(super) fn feel_sheet(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let controls = self.controls(cx);
        let Some(control) = controls.get(self.selected).copied() else {
            return div().into_any_element();
        };
        let gesture = match control.binding {
            Some(Binding::Gesture(gesture)) => gesture,
            _ => Gesture::new(None),
        };
        let held = self
            .model
            .read(cx)
            .bit(control.spot.name)
            .is_some_and(|bit| self.model.read(cx).held(bit));
        self.panel()
            .w(px(SHEET_WIDTH))
            .max_h(px(self.panel_room()))
            .gap(px(16.0))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::MEDIUM)
                            .child(l.fill(msg::GESTURE_FEEL, &[&l.name(control.spot.name)])),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(p.muted)
                            .child(l.t(msg::GESTURE_FEEL_DETAIL)),
                    ),
            )
            .child(
                // The scrollbar runs in the sheet's margin, clear of what it scrolls.
                div().mr(px(-18.0)).min_h_0().flex().flex_col().child(
                    self.feel_scroll.fitting(
                        "feel",
                        p,
                        div()
                            .pr(px(18.0))
                            .flex()
                            .flex_col()
                            .gap(px(16.0))
                            .child(self.gesture_pad(gesture, held, SHEET_WIDTH - 48.0, cx))
                            .child(self.sensitivity(gesture, cx))
                            .child(self.joystick(gesture, cx))
                            .child(self.latching(gesture, cx))
                            .children(self.following(gesture, cx)),
                    ),
                ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .justify_end()
                    .child(self.done_button(cx)),
            )
            .into_any_element()
    }

    pub(super) fn open_palette(&mut self, slot: Option<Slot>, cx: &mut Context<Self>) {
        if let Some(slot) = slot {
            self.slot = slot;
        }
        self.palette_open = true;
        self.palette_query.clear();
        self.palette_row = 0;
        self.recording = false;
        self.composer = None;
        cx.notify();
    }

    pub(super) fn close_palette(&mut self, cx: &mut Context<Self>) {
        self.palette_open = false;
        self.recording = false;
        self.composer = None;
        cx.notify();
    }

    /// The rows the palette offers for what is typed, by group.
    fn palette_groups(&self) -> Vec<(SharedString, Icon, Vec<Item>)> {
        let l = self.lang;
        let query = self.palette_query.trim().to_lowercase();
        let group = |&(title, glyph, actions): &(Msg, Icon, &[Action])| {
            let title = l.t(title);
            let whole = query.is_empty() || title.to_lowercase().contains(&query);
            let items: Vec<Item> = actions
                .iter()
                .filter(|action| whole || l.action(**action).to_lowercase().contains(&query))
                .copied()
                .map(Item::Pick)
                .collect();
            (!items.is_empty()).then(|| (SharedString::from(title), glyph, items))
        };
        let keyboard = || {
            (
                l.t(msg::KEYBOARD).into(),
                Icon::Keyboard,
                vec![Item::Record, Item::Compose],
            )
        };
        let [first, rest @ ..] = &GROUPS;
        let mut groups: Vec<_> = group(first).into_iter().collect();
        if query.is_empty() {
            groups.push((
                l.t(msg::SUGGESTED).into(),
                Icon::Check,
                suggested(self.palette_slot())
                    .into_iter()
                    .map(Item::Pick)
                    .collect(),
            ));
            groups.push(keyboard());
        }
        groups.extend(rest.iter().filter_map(group));
        if !query.is_empty() {
            groups.push(keyboard());
        }
        groups
    }

    /// The slot the palette fills, or `None` for the control's one action.
    fn palette_slot(&self) -> Option<Slot> {
        (self.mode(self.selected_binding_now()) == Mode::Gestures).then_some(self.slot)
    }

    fn selected_binding_now(&self) -> Option<Binding> {
        self.current_binding
    }

    fn activate(&mut self, item: Item, window: &mut gpui::Window, cx: &mut Context<Self>) {
        match item {
            Item::Pick(action) => self.assign(action, cx),
            Item::Record => {
                self.recording = !self.recording;
                self.composer = None;
                if self.recording {
                    window.focus(&self.focus, cx);
                }
                cx.notify();
            }
            Item::Compose => {
                self.recording = false;
                self.open_composer(window, cx);
            }
        }
    }

    /// Typing while the palette is open searches it; arrows and Return pick, Escape closes.
    pub(super) fn palette_key(
        &mut self,
        keystroke: &Keystroke,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // Only while the library is on screen: hidden behind another page or a dialog, a
        // key must not choose an action for a control nobody is looking at.
        let shown = self.page == super::Page::Mouse
            && self.tab == super::settings::Tab::Buttons
            && self.overlay == Overlay::None;
        if !self.palette_open || !shown || self.recording || self.composer.is_some() {
            return false;
        }
        let items: Vec<Item> = self
            .palette_groups()
            .into_iter()
            .flat_map(|(_, _, items)| items)
            .collect();
        let total = items.len();
        match keystroke.key.as_str() {
            "escape" => self.palette_open = false,
            "backspace" => {
                self.palette_query.pop();
                self.palette_row = 0;
            }
            "down" => self.palette_row = (self.palette_row + 1) % total.max(1),
            "up" => self.palette_row = (self.palette_row + total.max(1) - 1) % total.max(1),
            "enter" => {
                if let Some(item) = items.get(self.palette_row).copied() {
                    self.activate(item, window, cx);
                }
            }
            _ => {
                let plain = !keystroke.modifiers.platform && !keystroke.modifiers.control;
                match keystroke.key_char.as_ref().filter(|_| plain) {
                    Some(typed) => {
                        self.palette_query.push_str(typed);
                        self.palette_row = 0;
                    }
                    None => return false,
                }
            }
        }
        cx.notify();
        true
    }

    /// The action library (DESIGN.md, Components, Library), `width` of it showing as it slides
    /// in to be `full` wide; `shown` is how far it has slid open, 0 to 1.
    fn action_library(
        &self,
        width: f32,
        full: f32,
        shown: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let groups = self.palette_groups();
        let current = slot_action(self.current_binding, self.palette_slot());
        let mut row = 0usize;
        let mut list: Vec<AnyElement> = Vec::new();
        for (title, glyph, items) in &groups {
            list.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(9.0))
                    .pt(px(9.0))
                    .pb(px(4.0))
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.muted)
                    .child(icon(*glyph, 11.0, p.muted))
                    .child(title.clone())
                    .into_any_element(),
            );
            for item in items {
                let item = *item;
                let index = row;
                row += 1;
                let lit = index == self.palette_row;
                let (label, chosen): (SharedString, bool) = match item {
                    Item::Pick(action) => (l.action(action).into(), current == Some(action)),
                    Item::Record if self.recording => {
                        (l.t(msg::PRESS_A_SHORTCUT_ESC_CANCELS).into(), false)
                    }
                    Item::Record => (
                        current
                            .filter(|action| matches!(action, Action::Key { .. }))
                            .map_or_else(
                                || l.t(msg::RECORD_A_SHORTCUT).into(),
                                |action| l.fill(msg::SHORTCUT_IS, &[&action.label()]).into(),
                            ),
                        false,
                    ),
                    Item::Compose => (l.t(msg::WRITE_A_SHORTCUT_INSTEAD).into(), false),
                };
                let glyph = match item {
                    Item::Pick(action) => group_icon(action),
                    Item::Record => Icon::Keyboard,
                    Item::Compose => Icon::Pencil,
                };
                let text = if lit { p.on_accent } else { p.text };
                list.push(
                    div()
                        .id(("palette-item", index))
                        .h(px(30.0))
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .px(px(9.0))
                        .rounded(px(p.radius_control))
                        .cursor_pointer()
                        .when(lit, |item| item.bg(p.accent))
                        .when(!lit, |item| item.hover(move |style| style.bg(p.card_hover)))
                        .text_size(px(13.0))
                        .text_color(text)
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.palette_row = index;
                            this.activate(item, window, cx);
                        }))
                        .child(icon(glyph, 14.0, if lit { p.on_accent } else { p.muted }))
                        .child(div().flex_1().min_w_0().truncate().child(label))
                        .when(item == Item::Record && self.recording, |row| {
                            row.child(div().size(px(8.0)).rounded_full().bg(gpui::rgb(0xff453a)))
                        })
                        .when(chosen, |row| {
                            row.child(icon(
                                Icon::Check,
                                13.0,
                                if lit { p.on_accent } else { p.accent },
                            ))
                        })
                        .into_any_element(),
                );
            }
        }
        if row == 0 {
            list.push(
                div()
                    .px(px(12.0))
                    .py(px(16.0))
                    .text_size(px(12.0))
                    .text_color(p.muted)
                    .child(l.t(msg::NO_ACTION_MATCHES))
                    .into_any_element(),
            );
        }
        let search = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .h(px(32.0))
            .px(px(10.0))
            .rounded(px(p.radius_control))
            .bg(Rgba {
                a: if p.dark { 0.22 } else { 0.04 },
                ..Rgba::default()
            })
            .border_1()
            .border_color(p.accent)
            .child(icon(Icon::Search, 14.0, p.muted))
            .child(if self.palette_query.is_empty() {
                div()
                    .text_size(px(13.0))
                    .text_color(p.muted)
                    .child(l.t(msg::SEARCH_ACTIONS))
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .items_center()
                    .text_size(px(13.0))
                    .child(self.palette_query.clone())
                    .child(div().w(px(1.0)).h(px(15.0)).ml(px(1.0)).bg(p.accent))
                    .into_any_element()
            });
        let tools = match (self.current_binding, self.palette_slot()) {
            (Some(Binding::Gesture(gesture)), Some(_)) => Some(self.slot_tools(gesture, cx)),
            _ => None,
        };
        let footer = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .px(px(14.0))
            .py(px(10.0))
            .border_t_1()
            .border_color(p.border)
            .children(tools)
            .when_some(self.composer.as_ref(), |footer, composer| {
                footer.child(self.shortcut_composer(composer, cx))
            })
            .when(self.recording || self.composer.is_some(), |footer| {
                footer.child(note(p, l.t(msg::A_SHORTCUT_ANOTHER_APP_ALREADY_USES_EFCF)))
            })
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(p.muted)
                    .child(l.t(msg::PALETTE_KEYS)),
            );
        let control = self.selected_name.unwrap_or_default();
        let (title, subtitle) = match self.palette_slot() {
            Some(Slot::Swipe(direction) | Slot::Back(direction)) => (
                l.fill(
                    msg::SLOT_ON,
                    &[&super::direction_name(l, direction), &l.name(control)],
                ),
                Some(super::hold_and_move(l, direction)),
            ),
            Some(Slot::Tap) => (
                l.fill(msg::SLOT_ON, &[&l.t(msg::TAP), &l.name(control)]),
                None,
            ),
            None => (l.name(control), Some(l.t(msg::ONE_ACTION))),
        };
        let header = div()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(12.0))
            .px(px(16.0))
            .pt(px(16.0))
            .pb(px(10.0))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .children(subtitle.map(|subtitle| {
                        div()
                            .text_size(px(11.5))
                            .text_color(p.muted)
                            .child(subtitle)
                    })),
            )
            .child(
                super::icon_chip(p, "library-close", Icon::Close, l.t(msg::CLOSE))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_palette(cx))),
            );
        div()
            .id("library")
            .relative()
            .w(px(width))
            .h_full()
            .flex_none()
            .overflow_hidden()
            .border_l_1()
            .border_color(p.border)
            .bg(p.canvas)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .w(px(full))
                    .flex()
                    .flex_col()
                    .opacity(shown)
                    .child(header)
                    .child(div().px(px(12.0)).pb(px(6.0)).child(search))
                    .child(
                        div()
                            .id("library-list")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .px(px(7.0))
                            .pb(px(6.0))
                            .children(list),
                    )
                    .child(footer),
            )
            .into_any_element()
    }
}

/// A shortcut written short enough for a quarter of the pie: the Mac's symbols, as in
/// running text (DESIGN.md, Voice & Content Strategy), or the names without spaces elsewhere.
fn compact_keys(action: Action, label: String) -> String {
    if !matches!(action, Action::Key { .. }) {
        return label;
    }
    if cfg!(target_os = "macos") {
        [
            ("Ctrl + ", "⌃"),
            ("Control + ", "⌃"),
            ("Alt + ", "⌥"),
            ("Option + ", "⌥"),
            ("Shift + ", "⇧"),
            ("Cmd + ", "⌘"),
            ("Command + ", "⌘"),
        ]
        .into_iter()
        .fold(label, |label, (name, symbol)| label.replace(name, symbol))
    } else {
        label.replace(" + ", "+")
    }
}

/// An action's icon: its group's, except zoom and scrolling, which have their own.
fn group_icon(action: Action) -> Icon {
    match action {
        Action::Command(Command::ZoomIn | Command::ZoomOut | Command::ActualSize) => Icon::ZoomIn,
        Action::Scroll(_) => Icon::Scroll,
        Action::Key { .. } => Icon::Keyboard,
        Action::Media(_) | Action::Click(_) | Action::System(_) | Action::Command(_) => {
            // A media key the groups do not list goes with the media keys they do.
            let kind = std::mem::discriminant(&action);
            GROUPS
                .iter()
                .find(|(_, _, actions)| actions.contains(&action))
                .or_else(|| {
                    GROUPS.iter().find(|(_, _, actions)| {
                        actions
                            .iter()
                            .any(|other| std::mem::discriminant(other) == kind)
                    })
                })
                .map_or(Icon::Keyboard, |(_, glyph, _)| *glyph)
        }
    }
}

#[cfg(test)]
mod tests {
    use musubi_core::Swipe;

    use super::*;

    #[test]
    fn what_floats_is_solid_even_over_a_see_through_page() {
        use crate::prefs::Look;
        for look in [Look::Mac, Look::Windows, Look::Kde, Look::Gnome] {
            for dark in [false, true] {
                let mut p = Palette::new(look, dark, None);
                assert_eq!(float(p).a, 1.0, "{look:?}");
                assert_eq!(
                    p.solid(p.sidebar).a,
                    1.0,
                    "the sidebar over the page, {look:?}"
                );
                // As the page is over Mica.
                p.content = gpui::rgba(if dark { 0x3a3a3a4d } else { 0xffffff80 });
                let floating = float(p);
                assert_eq!(floating.a, 1.0, "{look:?} over Mica");
                assert_eq!(floating.r < 0.5, dark, "it keeps the theme");
            }
        }
    }

    #[test]
    fn a_click_opens_the_quarter_its_angle_falls_in() {
        assert_eq!(
            quarter_at((82.0, -78.0), PIE_RADIUS),
            Some(Direction::Right)
        );
        assert_eq!(quarter_at((78.0, -82.0), PIE_RADIUS), Some(Direction::Up));
        assert_eq!(quarter_at((-90.0, 20.0), PIE_RADIUS), Some(Direction::Left));
        assert_eq!(quarter_at((10.0, 10.0), PIE_RADIUS), None, "on the pad");
        assert_eq!(quarter_at((100.0, 100.0), PIE_RADIUS), None, "past the rim");
    }

    #[test]
    fn the_library_ticks_the_action_of_every_slot_coming_back_included() {
        let (volume, play) = (Action::Media(0xe9), Action::Media(0xcd));
        let gesture = Gesture::new(Some(play)).with_swipe(
            Direction::Up,
            Swipe {
                action: volume,
                repeat: false,
                hold: false,
                back: Some(Back::Action(play)),
            },
        );
        let binding = Some(Binding::Gesture(gesture));
        assert_eq!(slot_action(binding, Some(Slot::Tap)), Some(play));
        assert_eq!(
            slot_action(binding, Some(Slot::Swipe(Direction::Up))),
            Some(volume)
        );
        assert_eq!(
            slot_action(binding, Some(Slot::Back(Direction::Up))),
            Some(play)
        );
        assert_eq!(
            slot_action(binding, Some(Slot::Back(Direction::Down))),
            None
        );
        assert_eq!(slot_action(binding, None), None, "no one action");
        assert_eq!(slot_action(Some(Binding::Hold(play)), None), Some(play));
    }

    #[test]
    fn an_action_takes_its_groups_icon() {
        assert_eq!(group_icon(Action::Command(Command::NewTab)), Icon::Globe);
        assert_eq!(group_icon(Action::Command(Command::Paste)), Icon::Copy);
        assert_eq!(group_icon(Action::Command(Command::ZoomOut)), Icon::ZoomIn);
        assert_eq!(
            group_icon(Action::Media(0xb7)),
            Icon::Music,
            "a media key not listed"
        );
        assert_eq!(group_icon(Action::Click(Button::Back)), Icon::Click);
        assert_eq!(
            group_icon(Action::Key {
                usage: 0x04,
                modifiers: 0
            }),
            Icon::Keyboard
        );
    }
}
