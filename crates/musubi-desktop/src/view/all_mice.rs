//! The Scrolling page: how every mouse's wheel scrolls, everywhere or in one app.

use crate::i18n::msg;
use std::{cell::RefCell, collections::HashMap, rc::Rc};

use gpui::{
    AnyElement, Bounds, ClickEvent, Context, FontWeight, InteractiveElement as _, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels,
    StatefulInteractiveElement as _, Styled as _, canvas, div, prelude::FluentBuilder as _, px,
    relative, rgba,
};
use musubi_core::{AppScrolling, Feel, Hold, Scrolling};
use musubi_platform::App;

use super::{MusubiWindow, Tagged as _, chip, icon_chip, note, settings::section};
use crate::assets::{Icon, icon};

/// What the page reads off the system, and which app it is setting.
#[derive(Default)]
pub(super) struct AllMice {
    /// The app being set, by executable; `None` for every app.
    pub scope: Option<String>,
    /// The running apps to add one from, while picking.
    pub picking: Option<Vec<App>>,
    /// The scrolling app whose settings can be imported is running.
    pub other_running: bool,
    /// That app's settings on this computer, to bring across.
    pub importable: Option<Scrolling>,
    /// Each slider's track as last drawn, to turn a click into a value.
    pub tracks: Rc<RefCell<HashMap<&'static str, Bounds<Pixels>>>>,
    /// The slider being dragged: the pointer may cross the next one on its way.
    pub sliding: Option<&'static str>,
}

/// A number on a slider: its range, the steps it moves in, and how to read and set it.
#[derive(Clone, Copy)]
struct Number {
    id: &'static str,
    range: (f64, f64),
    quantum: f64,
    get: fn(&Feel) -> f64,
    set: fn(&mut Feel, f64),
    show: fn(f64) -> String,
}

const STEP: Number = Number {
    id: "step",
    range: Feel::STEP,
    quantum: 0.5,
    get: |feel| feel.step,
    set: |feel, value| feel.step = value,
    show: |value| format!("{value:.1} px"),
};
const GAIN: Number = Number {
    id: "gain",
    range: Feel::GAIN,
    quantum: 0.1,
    get: |feel| feel.gain,
    set: |feel, value| feel.gain = value,
    show: |value| format!("{value:.1}×"),
};
const DURATION: Number = Number {
    id: "duration",
    range: Feel::DURATION,
    quantum: 0.05,
    get: |feel| feel.duration,
    set: |feel, value| feel.duration = value,
    show: |value| format!("{value:.2}"),
};

impl MusubiWindow {
    /// Reads the other scrolling app's state off the main thread: its preferences take a
    /// dozen `plutil` runs.
    pub(super) fn open_all_mice(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let (running, importable) = cx
                .background_executor()
                .spawn(async {
                    (
                        musubi_platform::other_scroller_running(),
                        musubi_platform::imported_scrolling(),
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.all_mice.other_running = running;
                this.all_mice.importable = importable;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn all_mice_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let scrolling = self.model.read(cx).scrolling();
        let app = self
            .all_mice
            .scope
            .as_ref()
            .and_then(|path| scrolling.apps.iter().find(|app| &app.path == path));
        let feel = match app {
            Some(app) => app.feel,
            None => Some(scrolling.feel),
        };
        let mut column = div().flex().flex_col().gap_4();
        if self.all_mice.other_running {
            column = column.child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .p_4()
                    .rounded(px(p.radius_card))
                    .bg(p.card)
                    .border_1()
                    .border_color(p.warn)
                    .child(icon(Icon::Alert, 18.0, p.warn))
                    .child(
                        div()
                            .text_sm()
                            .child(l.t(msg::MOS_IS_RUNNING_AND_CHANGES_THE_BBF2)),
                    ),
            );
        }
        column = column.child(section(
            p,
            l.t(msg::WHERE),
            l.t(msg::EVERY_APP_SCROLLS_THE_SAME_WAY_59AA),
            self.scope_picker(&scrolling, app, cx),
        ));
        if let Some(feel) = feel {
            column = column
                .child(section(
                    p,
                    l.t(msg::DIRECTION),
                    l.t(msg::TURN_A_WHEEL_AROUND_WITHOUT_CHANGING_EBBB),
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(self.switch(
                            "reverse-vertical",
                            l.t(msg::REVERSE_VERTICAL_SCROLLING),
                            feel.reverse_vertical,
                            |feel| feel.reverse_vertical = !feel.reverse_vertical,
                            cx,
                        ))
                        .child(self.switch(
                            "reverse-horizontal",
                            l.t(msg::REVERSE_HORIZONTAL_SCROLLING),
                            feel.reverse_horizontal,
                            |feel| feel.reverse_horizontal = !feel.reverse_horizontal,
                            cx,
                        ))
                        .into_any_element(),
                ))
                .child(self.smoothing(&feel, cx))
                .child(section(
                    p,
                    l.t(msg::KEYS_HELD_WHILE_SCROLLING),
                    l.t(msg::HOLD_ONE_OF_THESE_WHILE_TURNING_F9B8),
                    div()
                        .flex()
                        .flex_col()
                        .gap_4()
                        .child(self.hold_row(
                            "dash",
                            l.t(msg::FASTER),
                            l.t(msg::SMOOTHED_NOTCHES_GO_FIVE_TIMES_AS_FAR),
                            feel.dash,
                            |feel, hold| feel.dash = hold,
                            cx,
                        ))
                        .child(self.hold_row(
                            "toggle",
                            l.t(msg::SIDEWAYS),
                            l.t(msg::THE_WHEEL_SCROLLS_LEFT_AND_RIGHT),
                            feel.toggle,
                            |feel, hold| feel.toggle = hold,
                            cx,
                        ))
                        .child(self.hold_row(
                            "block",
                            l.t(msg::WITHOUT_SMOOTHING),
                            l.t(msg::EACH_NOTCH_JUMPS_FOR_PRECISE_STEPS),
                            feel.block,
                            |feel, hold| feel.block = hold,
                            cx,
                        ))
                        .into_any_element(),
                ));
        }
        let mut actions = div().flex().flex_wrap().gap_2();
        if let Some(imported) = self.all_mice.importable.clone() {
            actions = actions.child(
                icon_chip(
                    p,
                    "scroll-import",
                    Icon::Reset,
                    l.t(msg::BRING_ACROSS_MOS_S_SETTINGS),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.all_mice.scope = None;
                    let imported = imported.clone();
                    this.model
                        .update(cx, |model, cx| model.set_scrolling(imported, cx));
                })),
            );
        }
        if !scrolling.is_default() {
            actions = actions.child(
                icon_chip(
                    p,
                    "scroll-reset",
                    Icon::Reset,
                    l.t(msg::BACK_TO_THE_SYSTEM_S_SCROLLING),
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.all_mice.scope = None;
                    this.model.update(cx, |model, cx| {
                        model.set_scrolling(Scrolling::default(), cx)
                    });
                })),
            );
        }
        column
            .child(note(p, l.t(msg::APPLIES_TO_EVERY_MOUSE_WHEEL_FROM_3114)))
            .child(actions)
            .into_any_element()
    }

    fn scope_picker(
        &self,
        scrolling: &Scrolling,
        app: Option<&AppScrolling>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let scopes = div()
            .flex()
            .flex_wrap()
            .gap_1()
            .child(
                chip(p, "scope-every", l.t(msg::EVERY_APP), app.is_none()).on_click(cx.listener(
                    |this, _: &ClickEvent, _, cx| {
                        this.all_mice.scope = None;
                        this.all_mice.picking = None;
                        cx.notify();
                    },
                )),
            )
            .children(scrolling.apps.iter().enumerate().map(|(index, listed)| {
                let path = listed.path.clone();
                chip(
                    p,
                    ("scope-app", index),
                    listed.name.clone(),
                    app.is_some_and(|app| app.path == listed.path),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.all_mice.scope = Some(path.clone());
                    this.all_mice.picking = None;
                    cx.notify();
                }))
            }))
            .child(
                icon_chip(p, "scope-add", Icon::Plus, l.t(msg::ADD_AN_APP)).on_click(cx.listener(
                    |this, _: &ClickEvent, _, cx| {
                        this.pick_running(cx);
                    },
                )),
            );
        let picking = self.all_mice.picking.as_ref().map(|running| {
            let listed: Vec<&str> = scrolling.apps.iter().map(|app| app.path.as_str()).collect();
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .text_color(p.muted)
                        .child(l.t(msg::RUNNING_NOW)),
                )
                .child(
                    div().flex().flex_wrap().gap_1().children(
                        running
                            .iter()
                            .filter(|running| !listed.contains(&running.path.as_str()))
                            .filter(|running| running.name != "Musubi")
                            .enumerate()
                            .map(|(index, running)| {
                                let running = running.clone();
                                chip(p, ("scope-pick", index), running.name.clone(), false)
                                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                        this.add_app(&running, cx);
                                    }))
                            }),
                    ),
                )
        });
        let own = app.map(|app| {
            let path = app.path.clone();
            let remove = path.clone();
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1()
                .child(
                    chip(
                        p,
                        "scope-own",
                        l.t(msg::ITS_OWN_SETTINGS),
                        app.feel.is_some(),
                    )
                    .on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| {
                            this.edit_app(
                                &path,
                                |app, every| {
                                    app.feel = app.feel.or(Some(every));
                                },
                                cx,
                            );
                        },
                    )),
                )
                .child({
                    let path = app.path.clone();
                    chip(
                        p,
                        "scope-alone",
                        l.t(msg::LEFT_TO_THE_SYSTEM),
                        app.feel.is_none(),
                    )
                    .on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| {
                            this.edit_app(&path, |app, _| app.feel = None, cx);
                        },
                    ))
                })
                .child(
                    icon_chip(p, "scope-remove", Icon::Close, l.t(msg::REMOVE)).on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| {
                            let mut next = this.model.read(cx).scrolling();
                            next.apps.retain(|app| app.path != remove);
                            this.all_mice.scope = None;
                            this.model
                                .update(cx, |model, cx| model.set_scrolling(next, cx));
                        }),
                    ),
                )
        });
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(scopes)
            .children(picking)
            .children(own)
            .into_any_element()
    }

    fn smoothing(&self, feel: &Feel, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let smooth = feel.smooth_vertical || feel.smooth_horizontal;
        section(
            p,
            l.t(msg::SMOOTHING),
            l.t(msg::EACH_NOTCH_MOVES_AT_LEAST_THE_3D7C),
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(self.switch(
                    "smooth-vertical",
                    l.t(msg::SMOOTH_VERTICAL_SCROLLING),
                    feel.smooth_vertical,
                    |feel| feel.smooth_vertical = !feel.smooth_vertical,
                    cx,
                ))
                .child(self.switch(
                    "smooth-horizontal",
                    l.t(msg::SMOOTH_HORIZONTAL_SCROLLING),
                    feel.smooth_horizontal,
                    |feel| feel.smooth_horizontal = !feel.smooth_horizontal,
                    cx,
                ))
                .when(smooth, |column| {
                    column
                        .child(self.slider(l.t(msg::STEP), STEP, feel, cx))
                        .child(self.slider(l.t(msg::SPEED), GAIN, feel, cx))
                        .child(self.slider(l.t(msg::DURATION), DURATION, feel, cx))
                })
                .into_any_element(),
        )
    }

    fn switch(
        &self,
        id: &'static str,
        label: &'static str,
        on: bool,
        flip: fn(&mut Feel),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.toggle(
            id,
            label,
            on,
            cx.listener(move |this, _: &ClickEvent, _, cx| this.edit_feel(flip, cx)),
        )
    }

    fn hold_row(
        &self,
        id: &'static str,
        name: &'static str,
        detail: &'static str,
        held: Hold,
        set: fn(&mut Feel, Hold),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(name))
            .child(div().text_xs().text_color(p.muted).child(detail))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .pt_1()
                    .children(Hold::ALL.into_iter().map(|hold| {
                        chip(p, (id, hold as usize), l.name(hold.label()), held == hold).on_click(
                            cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.edit_feel(|feel| set(feel, hold), cx);
                            }),
                        )
                    })),
            )
            .into_any_element()
    }

    /// A track to click or drag along, with the value beside it.
    fn slider(
        &self,
        name: &'static str,
        number: Number,
        feel: &Feel,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let value = (number.get)(feel);
        let (low, high) = number.range;
        let share = ((value - low) / (high - low)).clamp(0.0, 1.0) as f32;
        let off = if p.dark {
            rgba(0xffffff29)
        } else {
            rgba(0x00000024)
        };
        let tracks = Rc::clone(&self.all_mice.tracks);
        let track = div()
            .tagged(number.id)
            .relative()
            .flex_1()
            .h(px(20.0))
            .cursor_pointer()
            .child(
                canvas(
                    move |bounds, _, _| {
                        tracks.borrow_mut().insert(number.id, bounds);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .child(
                div()
                    .absolute()
                    .top(px(8.0))
                    .left_0()
                    .right_0()
                    .h(px(4.0))
                    .rounded_full()
                    .bg(off),
            )
            .child(
                div()
                    .absolute()
                    .top(px(8.0))
                    .left_0()
                    .w(relative(share))
                    .h(px(4.0))
                    .rounded_full()
                    .bg(p.accent),
            )
            .child(
                div()
                    .absolute()
                    .top(px(1.0))
                    .left(relative(share))
                    .ml(px(-9.0))
                    .size(px(18.0))
                    .rounded_full()
                    .bg(gpui::white())
                    .border_1()
                    .border_color(p.border)
                    .shadow_sm(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.all_mice.sliding = Some(number.id);
                    this.slide(number, event.position.x, cx);
                }),
            )
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left)
                    && this.all_mice.sliding == Some(number.id)
                {
                    this.slide(number, event.position.x, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, _| this.all_mice.sliding = None),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, _| this.all_mice.sliding = None),
            );
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(div().w(px(84.0)).flex_none().text_sm().child(name))
            .child(track)
            .child(
                div()
                    .w(px(64.0))
                    .flex_none()
                    .text_sm()
                    .text_color(p.muted)
                    .child((number.show)(value)),
            )
            .into_any_element()
    }

    /// Opens or closes the running apps to add one from. Listing them reads files on some
    /// systems, so not on the thread that draws.
    fn pick_running(&mut self, cx: &mut Context<Self>) {
        self.all_mice.picking = match self.all_mice.picking {
            Some(_) => None,
            None => Some(Vec::new()),
        };
        cx.notify();
        if self.all_mice.picking.is_none() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let running = cx
                .background_executor()
                .spawn(async { musubi_platform::running_apps() })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(picking) = this.all_mice.picking.as_mut() {
                    *picking = running;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn slide(&mut self, number: Number, x: Pixels, cx: &mut Context<Self>) {
        let Some(bounds) = self.all_mice.tracks.borrow().get(number.id).copied() else {
            return;
        };
        let share = f64::from(((x - bounds.left()) / bounds.size.width).clamp(0.0, 1.0));
        let (low, high) = number.range;
        let value = ((low + share * (high - low)) / number.quantum).round() * number.quantum;
        self.edit_feel(
            |feel| {
                if ((number.get)(feel) - value).abs() >= number.quantum / 2.0 {
                    (number.set)(feel, value);
                }
            },
            cx,
        );
    }

    /// Changes the feel being set, for every app or the chosen one; saved only on a change.
    fn edit_feel(&mut self, change: impl FnOnce(&mut Feel), cx: &mut Context<Self>) {
        let mut next = self.model.read(cx).scrolling();
        let feel = match &self.all_mice.scope {
            Some(path) => next
                .apps
                .iter_mut()
                .find(|app| &app.path == path)
                .and_then(|app| app.feel.as_mut()),
            None => Some(&mut next.feel),
        };
        let Some(feel) = feel else {
            return;
        };
        let before = *feel;
        change(feel);
        if *feel != before {
            self.model
                .update(cx, |model, cx| model.set_scrolling(next, cx));
        }
    }

    fn edit_app(
        &mut self,
        path: &str,
        change: impl FnOnce(&mut AppScrolling, Feel),
        cx: &mut Context<Self>,
    ) {
        let mut next = self.model.read(cx).scrolling();
        let every = next.feel;
        if let Some(app) = next.apps.iter_mut().find(|app| app.path == path) {
            change(app, every);
            self.model
                .update(cx, |model, cx| model.set_scrolling(next, cx));
        }
    }

    /// Lists an app with its own settings, starting from every app's.
    fn add_app(&mut self, running: &App, cx: &mut Context<Self>) {
        let mut next = self.model.read(cx).scrolling();
        next.apps.push(AppScrolling {
            path: running.path.clone(),
            name: running.name.clone(),
            feel: Some(next.feel),
        });
        self.all_mice.scope = Some(running.path.clone());
        self.all_mice.picking = None;
        self.model
            .update(cx, |model, cx| model.set_scrolling(next, cx));
    }
}
