//! The tabs for what the mouse keeps itself: DPI, polling rate, button response, profile,
//! its wheels, sleep and battery.

use crate::i18n::msg;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, AnyElement, ClickEvent, Context, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, div, prelude::FluentBuilder as _, px, rgba,
};
use musubi_devices::{
    ActionGroup, Change, DEVICE_ACTION_DISABLED, Limits, Settings, Sleep, SmartShift,
    device_action_label,
};

use super::{MusubiWindow, Tagged as _, chip, icon_chip, mix, note};
use crate::{
    assets::{Icon, icon},
    i18n::Lang,
    motion::{self, EASE_IN_OUT, EASE_OUT, Timing},
    palette::Palette,
};

/// A run of + and − clicks waits this long before going to the mouse, so it makes one
/// write to the mouse's memory instead of one per click.
pub(super) const DPI_SETTLE: Duration = Duration::from_millis(700);

/// A DPI shown before it is sent, and which of the nudges it came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PendingDpi {
    dpi: u16,
    generation: u64,
}

const DPI_PICKS: [u16; 8] = [400, 800, 1200, 1600, 2400, 3200, 4000, 6400];
/// Switching tabs is occasional, so the page may settle in: a fade and a short rise.
const TAB_SETTLE: Duration = Duration::from_millis(200);
/// The knob travels, so it eases in and out.
const SWITCH: Timing = Timing::new(180, EASE_IN_OUT);
const SWITCH_WIDTH: f32 = 36.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tab {
    Buttons,
    Performance,
    Wheel,
    Power,
}

impl Tab {
    /// Every tab, for the translations' check.
    #[cfg(test)]
    pub(super) const ALL: [Tab; 4] = [Tab::Buttons, Tab::Performance, Tab::Wheel, Tab::Power];

    pub(super) fn label(self) -> &'static str {
        match self {
            Tab::Buttons => "Buttons",
            Tab::Performance => "Pointer",
            Tab::Wheel => "Wheel",
            Tab::Power => "Battery",
        }
    }
}

/// One of SmartShift's choices. A higher threshold takes a faster turn.
struct Flick {
    label: crate::i18n::Msg,
    writes: u8,
    shown_up_to: u8,
}

const FLICKS: [Flick; 3] = [
    Flick {
        label: msg::LIGHT_FLICK,
        writes: 10,
        shown_up_to: 19,
    },
    Flick {
        label: msg::MEDIUM,
        writes: 30,
        shown_up_to: 39,
    },
    Flick {
        label: msg::FIRM_FLICK,
        writes: 45,
        shown_up_to: SmartShift::MAX_THRESHOLD,
    },
];

/// What the settings tabs show, read from the model once per frame.
struct DeviceState {
    limits: Option<Limits>,
    settings: Option<Settings>,
    busy: bool,
    /// Why the last change failed.
    error: Option<String>,
    /// Why the mouse could not be read.
    read_error: Option<String>,
    connected: bool,
}

impl MusubiWindow {
    fn device_state(&self, cx: &Context<Self>) -> DeviceState {
        let model = self.model.read(cx);
        DeviceState {
            limits: model.current().limits.clone(),
            settings: model.entry().mouse.settings.clone(),
            busy: model.entry().mouse.busy,
            error: model.entry().mouse.error.clone(),
            read_error: model.entry().mouse.read_error.clone(),
            connected: model.entry().connected,
        }
    }

    fn change(&mut self, change: Change, cx: &mut Context<Self>) {
        self.model
            .update(cx, |model, cx| model.change_device(change, cx));
    }

    /// The panel for the current tab, or `None` on the Buttons tab.
    pub(super) fn settings_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let panel = match self.tab {
            Tab::Buttons => return None,
            Tab::Performance => self.performance(cx),
            Tab::Wheel => self.wheel(cx),
            Tab::Power => self.power(cx),
        };
        Some(self.panel_column(self.tab as usize + 2, panel))
    }

    /// A settings page's column, settling in when it first shows, in the scrolling area.
    pub(super) fn panel_column(&self, key: usize, panel: AnyElement) -> AnyElement {
        let rise = !motion::reduced();
        let column = div()
            .w_full()
            .max_w(px(720.0))
            .px(px(28.0))
            .pt(px(24.0))
            .pb(px(32.0))
            .flex()
            .flex_col()
            .gap_4()
            .child(panel)
            .with_animation(
                ("tab", key),
                Animation::new(TAB_SETTLE).with_easing(|t| EASE_OUT.at(t)),
                move |column, t| {
                    let column = column.opacity(t);
                    if rise {
                        column.relative().top(px((1.0 - t) * 8.0))
                    } else {
                        column
                    }
                },
            );
        self.settings_scroll.area(
            "settings",
            self.palette,
            div().w_full().flex().justify_center().child(column),
        )
    }

    /// The device's limits and settings, or a placeholder saying why there are none.
    fn device_or_placeholder(
        &self,
        cx: &Context<Self>,
    ) -> Result<(Limits, Settings, DeviceState), AnyElement> {
        let p = self.palette;
        let l = self.lang;
        let state = self.device_state(cx);
        let Some(limits) = state.limits.clone() else {
            return Err(placeholder(
                p,
                l.t(msg::THIS_MOUSE_KEEPS_NO_SETTINGS_MUSUBI_70BB),
            ));
        };
        if !state.connected {
            return Err(placeholder(
                p,
                l.t(msg::CONNECT_THE_MOUSE_TO_SEE_ITS_SETTINGS),
            ));
        }
        let Some(settings) = state.settings.clone() else {
            let text = match &state.read_error {
                Some(error) => l.fill(msg::READ_FAILED, &[error]),
                None => l.t(msg::READING_THE_MOUSE_CLICK_OR_SCROLL_C497).to_owned(),
            };
            return Err(placeholder(p, text));
        };
        Ok((limits, settings, state))
    }

    fn performance(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let (limits, settings, state) = match self.device_or_placeholder(cx) {
            Ok(found) => found,
            Err(placeholder) => return placeholder,
        };
        let presets = (0..limits.presets)
            .map(|preset| self.dpi_card(preset, &limits, &settings, cx))
            .collect::<Vec<_>>();
        let polling = choices(
            p,
            "polling",
            limits.polling.iter().map(|hz| {
                let hz = *hz;
                (
                    format!("{hz} Hz"),
                    settings.polling_hz == hz,
                    Change::PollingRate(hz),
                )
            }),
            cx,
        );
        let profiles = choices(
            p,
            "profile",
            (1..=limits.profiles).map(|profile| {
                (
                    l.fill(msg::PROFILE_NUMBER, &[&profile]),
                    settings.profile == profile,
                    Change::Profile(profile),
                )
            }),
            cx,
        );
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(status(p, l, &state))
            .child(section(
                p,
                l.t(msg::SENSITIVITY),
                if limits.presets > 1 {
                    l.t(msg::THE_DPI_BUTTON_SWITCHES_BETWEEN_THESE_6D22)
                } else {
                    l.t(msg::HOW_FAR_THE_POINTER_MOVES_FOR_8710)
                },
                div().flex().gap_3().children(presets).into_any_element(),
            ))
            .when(!limits.polling.is_empty(), |column| {
                column.child(section(
                    p,
                    l.t(msg::POLLING_RATE),
                    l.t(msg::HOW_OFTEN_THE_MOUSE_REPORTS_ITS_5BDB),
                    polling,
                ))
            })
            .when(!limits.debounce.is_empty(), |column| {
                let unknown = settings.debounce_ms.is_none();
                let response = choices(
                    p,
                    "debounce",
                    limits.debounce.iter().map(|ms| {
                        let ms = *ms;
                        (
                            format!("{ms} ms"),
                            settings.debounce_ms == Some(ms),
                            Change::Debounce(ms),
                        )
                    }),
                    cx,
                );
                column.child(section(
                    p,
                    l.t(msg::BUTTON_RESPONSE),
                    if unknown {
                        l.t(msg::HOW_LONG_A_CLICK_MUST_SETTLE_6E15)
                    } else {
                        l.t(msg::HOW_LONG_A_CLICK_MUST_SETTLE_4159)
                    },
                    response,
                ))
            })
            .when(limits.profiles > 1, |column| {
                column.child(section(
                    p,
                    l.t(msg::ONBOARD_PROFILE),
                    l.t(msg::EACH_PROFILE_KEEPS_ITS_OWN_PRESETS_CCE1),
                    profiles,
                ))
            })
            .into_any_element()
    }

    fn dpi_card(
        &self,
        preset: usize,
        limits: &Limits,
        settings: &Settings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let active = settings.active_preset == preset;
        let stored = settings
            .dpi_presets
            .get(preset)
            .copied()
            .unwrap_or(limits.dpi_min);
        let shown = self
            .pending_dpi
            .get(&self.preset_key(preset, cx))
            .map(|pending| pending.dpi)
            .unwrap_or(stored);
        let step = limits.dpi_step;
        let (min, max) = (limits.dpi_min, limits.dpi_max);
        div()
            .flex_1()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded(px(p.radius_card))
            .border_1()
            .map(|card| {
                if active {
                    card.bg(p.accent_soft).border_color(p.accent)
                } else {
                    card.bg(p.card).border_color(p.border)
                }
            })
            .when(limits.presets > 1, |card| {
                card.child(
                    div()
                        .flex()
                        .justify_between()
                        .items_center()
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.muted)
                                .child(l.fill(msg::PRESET_NUMBER, &[&(preset + 1)])),
                        )
                        .child(if active {
                            div()
                                .text_xs()
                                .text_color(p.accent)
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .child(icon(Icon::Check, 12.0, p.accent))
                                .child(l.t(msg::ACTIVE))
                                .into_any_element()
                        } else {
                            chip(p, ("use", preset), l.t(msg::USE), false)
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.change(Change::ActivePreset(preset), cx);
                                }))
                                .into_any_element()
                        }),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(chip(p, ("less", preset), "−", false).on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| {
                            this.nudge_dpi(preset, shown.saturating_sub(step).max(min), cx);
                        },
                    )))
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap_1()
                            .child(
                                div()
                                    .text_2xl()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(shown.to_string()),
                            )
                            .child(div().text_xs().text_color(p.muted).child("DPI")),
                    )
                    .child(chip(p, ("more", preset), "+", false).on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| {
                            this.nudge_dpi(preset, (shown + step).min(max), cx);
                        },
                    ))),
            )
            .child(
                div().flex().flex_wrap().gap_1().children(
                    DPI_PICKS
                        .iter()
                        .filter(|dpi| (min..=max).contains(*dpi))
                        .map(|dpi| {
                            let dpi = *dpi;
                            chip(
                                p,
                                ("pick", usize::from(dpi) * 4 + preset),
                                dpi.to_string(),
                                shown == dpi,
                            )
                            .on_click(cx.listener(
                                move |this, _: &ClickEvent, _, cx| {
                                    this.pick_dpi(preset, dpi, cx);
                                },
                            ))
                        }),
                ),
            )
            .into_any_element()
    }

    /// A switch with its label beside it.
    pub(super) fn toggle(
        &self,
        id: &'static str,
        label: &'static str,
        on: bool,
        on_click: impl Fn(&ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> AnyElement {
        div()
            .id(id)
            .flex()
            .items_center()
            .gap_3()
            .cursor_pointer()
            .on_click(on_click)
            .child(self.knob(id, on))
            .child(div().text_sm().child(label))
            .into_any_element()
    }

    /// A switch alone, for a row whose title says what it does.
    pub(super) fn switch_knob(
        &self,
        id: &'static str,
        on: bool,
        on_click: impl Fn(&ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> AnyElement {
        div()
            .tagged(id)
            .flex_none()
            .cursor_pointer()
            .on_click(on_click)
            .child(self.knob(id, on))
            .into_any_element()
    }

    /// The switch itself, whose knob glides across as it changes.
    pub(super) fn knob(&self, id: &'static str, on: bool) -> gpui::Div {
        let p = self.palette;
        let t = self.follow((id, 0), if on { 1.0 } else { 0.0 }, &SWITCH);
        let off = if p.dark {
            rgba(0xffffff29)
        } else {
            rgba(0x00000024)
        };
        div()
            .relative()
            .flex_none()
            .w(px(SWITCH_WIDTH))
            .h(px(20.0))
            .rounded_full()
            .bg(mix(off, p.accent, t))
            .child(
                div()
                    .absolute()
                    .top(px(2.0))
                    .left(px(2.0 + (SWITCH_WIDTH - 20.0) * t))
                    .size(px(16.0))
                    .rounded_full()
                    .bg(gpui::white())
                    .shadow_sm(),
            )
    }

    /// The mouse shown and one of its presets.
    fn preset_key(&self, preset: usize, cx: &gpui::App) -> (String, usize) {
        (self.model.read(cx).current().id.clone(), preset)
    }

    /// Sends a value at once, in place of one still waiting for its clicks to stop.
    pub(super) fn pick_dpi(&mut self, preset: usize, dpi: u16, cx: &mut Context<Self>) {
        self.pending_dpi.remove(&self.preset_key(preset, cx));
        self.change(Change::DpiPreset { preset, dpi }, cx);
    }

    /// Shows the new value at once and sends it once the clicks stop, to the mouse it was set
    /// on, whichever is shown by then.
    pub(super) fn nudge_dpi(&mut self, preset: usize, dpi: u16, cx: &mut Context<Self>) {
        let key = self.preset_key(preset, cx);
        self.dpi_generation += 1;
        let pending = PendingDpi {
            dpi,
            generation: self.dpi_generation,
        };
        self.pending_dpi.insert(key.clone(), pending);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DPI_SETTLE).await;
            let _ = this.update(cx, |this, cx| {
                if this.pending_dpi.get(&key) == Some(&pending) {
                    this.pending_dpi.remove(&key);
                    let change = Change::DpiPreset { preset, dpi };
                    this.model
                        .update(cx, |model, cx| model.change_device_of(key.0, change, cx));
                }
            });
        })
        .detach();
    }

    fn wheel(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let (limits, settings, state) = match self.device_or_placeholder(cx) {
            Ok(found) => found,
            Err(placeholder) => return placeholder,
        };
        let smart_shift = settings.wheel.and_then(|wheel| wheel.smart_shift);
        let thumb_reversed = settings.wheel.and_then(|wheel| wheel.thumb_reversed);
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(status(p, l, &state))
            .when(settings.wheel.is_none(), |column| {
                column.child(if limits.wheel_shifts_itself {
                    section(
                        p,
                        l.t(msg::SMARTSHIFT),
                        l.t(msg::ITS_WHEEL_SWITCHES_BETWEEN_NOTCHES_AND_F936),
                        None,
                    )
                } else {
                    section(
                        p,
                        l.t(msg::SCROLL_WHEEL),
                        l.t(msg::THIS_MOUSE_KEEPS_NO_WHEEL_SETTINGS_B212),
                        None,
                    )
                })
            })
            .when_some(smart_shift, |column, shift| {
                let modes =
                    [(msg::NOTCHES, true), (msg::FREE_SPIN, false)].map(|(label, ratchet)| {
                        (
                            l.t(label).to_owned(),
                            shift.ratchet == ratchet,
                            Change::Ratchet(ratchet),
                        )
                    });
                let shown = shift.threshold.and_then(|threshold| {
                    FLICKS
                        .iter()
                        .position(|flick| threshold <= flick.shown_up_to)
                });
                let flicks = std::iter::once((
                    l.t(msg::OFF).to_owned(),
                    shown.is_none(),
                    Change::SmartShift(None),
                ))
                .chain(FLICKS.iter().enumerate().map(|(index, flick)| {
                    (
                        l.t(flick.label).to_owned(),
                        shown == Some(index),
                        Change::SmartShift(Some(flick.writes)),
                    )
                }));
                column
                    .child(section(
                        p,
                        l.t(msg::SCROLL_WHEEL),
                        l.t(msg::TURNS_IN_NOTCHES_FOR_PRECISE_STEPS_9ADA),
                        // The mode shift button changes the mode behind the window's back, so
                        // the chosen mode can be sent again.
                        resending_choices(p, "ratchet", modes.into_iter(), cx),
                    ))
                    .child(section(
                        p,
                        l.t(msg::SMARTSHIFT),
                        l.t(msg::FLICK_THE_NOTCHED_WHEEL_AND_IT_8AB9),
                        choices(p, "smart-shift", flicks, cx),
                    ))
            })
            .when_some(thumb_reversed, |column, reversed| {
                column.child(section(
                    p,
                    l.t(msg::THUMB_WHEEL),
                    l.t(msg::THE_MOUSE_ITSELF_TURNS_IT_AROUND_6B23),
                    self.toggle(
                        "thumb-reversed",
                        l.t(msg::REVERSE_DIRECTION),
                        reversed,
                        cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.change(Change::ThumbReversed(!reversed), cx);
                        }),
                    ),
                ))
            })
            .when(super::smooths_scrolling(), |column| {
                column.child(section(
                    p,
                    l.t(msg::SCROLLING),
                    l.t(msg::SPEED_SMOOTHNESS_AND_DIRECTION_APPLY_TO_3D88),
                    div()
                        .flex()
                        .child(
                            icon_chip(p, "open-scrolling", Icon::Scroll, l.t(msg::OPEN_SCROLLING))
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.open_all_mice(cx);
                                    this.page = super::Page::AllMice;
                                    cx.notify();
                                })),
                        )
                        .into_any_element(),
                ))
            })
            .into_any_element()
    }

    fn power(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let (limits, settings, state) = match self.device_or_placeholder(cx) {
            Ok(found) => found,
            Err(placeholder) => return placeholder,
        };
        let battery = match settings.battery {
            Some(battery) => div()
                .flex()
                .items_center()
                .gap_4()
                .child(icon(
                    match (battery.charging, battery.percent) {
                        (true, _) => Icon::BatteryCharging,
                        (false, 0..=20) => Icon::BatteryLow,
                        (false, 21..=70) => Icon::BatteryMedium,
                        (false, _) => Icon::BatteryFull,
                    },
                    26.0,
                    if battery.percent <= 20 {
                        p.warn
                    } else {
                        p.text
                    },
                ))
                .child(
                    div()
                        .text_2xl()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!("{}%", battery.percent)),
                )
                .child(meter(p, battery.percent))
                .child(
                    div()
                        .text_sm()
                        .text_color(p.muted)
                        .child(if battery.charging {
                            l.t(msg::CHARGING)
                        } else {
                            l.t(msg::ON_BATTERY)
                        }),
                )
                .into_any_element(),
            None => note(p, l.t(msg::THIS_MOUSE_DOES_NOT_REPORT_ITS_BATTERY)),
        };
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(status(p, l, &state))
            .child(section(
                p,
                l.t(msg::BATTERY),
                l.t(msg::READ_FROM_THE_MOUSE_EVERY_MINUTE_5BD1),
                battery,
            ))
            .when(!limits.sleep.is_empty(), |column| {
                let sleep = choices(
                    p,
                    "sleep",
                    limits.sleep.iter().map(|sleep| {
                        let label = match sleep {
                            Sleep::Minutes(1) => l.t(msg::M_1_MINUTE).to_owned(),
                            Sleep::Minutes(minutes) => l.fill(msg::MINUTES_COUNT, &[minutes]),
                            Sleep::Never => l.t(msg::NEVER).to_owned(),
                        };
                        (label, settings.sleep == Some(*sleep), Change::Sleep(*sleep))
                    }),
                    cx,
                );
                column.child(section(
                    p,
                    l.t(msg::SLEEP),
                    l.t(msg::THE_MOUSE_SLEEPS_AFTER_THIS_LONG_6A27),
                    sleep,
                ))
            })
            .into_any_element()
    }

    /// What the mouse itself does for `control`, and the choices to change it.
    pub(super) fn on_the_mouse(
        &self,
        control: &str,
        has_action: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.palette;
        let l = self.lang;
        let state = self.device_state(cx);
        let limits = state.limits.as_ref()?;
        let control = *limits.remappable.iter().find(|name| **name == control)?;
        let Some(settings) = &state.settings else {
            return Some(note(p, l.t(msg::ON_THE_MOUSE_READING_CLICK_OR_9CBE)));
        };
        let current = settings.binding(control)?;
        let spare = limits
            .spare_keys
            .iter()
            .any(|&(name, key)| name == control && key == current);
        let groups = [
            (ActionGroup::Mouse, l.t(msg::MOUSE)),
            (ActionGroup::Dpi, l.t(msg::DPI)),
            (ActionGroup::Scroll, l.t(msg::SCROLL)),
            (ActionGroup::Media, l.t(msg::MEDIA)),
            (ActionGroup::Off, l.t(msg::OFF)),
        ];
        let actions = limits.actions;
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .pt_3()
                .border_t_1()
                .border_color(p.border)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(l.t(msg::ON_THE_MOUSE)),
                        )
                        .child(div().text_xs().text_color(p.muted).child(l.fill(
                            if spare {
                                msg::SENDS_SPARE_KEY
                            } else {
                                msg::KEPT_IN_MOUSE
                            },
                            &[&l.name(&device_action_label(current))],
                        ))),
                )
                .when(
                    has_action && current != DEVICE_ACTION_DISABLED && !spare,
                    |column| {
                        column.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(div().text_xs().text_color(p.warn).child(l.fill(
                                    msg::MOUSE_STILL_DOES,
                                    &[&l.name(&device_action_label(current))],
                                )))
                                .child(
                                    chip(
                                        p,
                                        "disable-on-mouse",
                                        l.t(msg::TURN_IT_OFF_ON_THE_MOUSE),
                                        true,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _: &ClickEvent, _, cx| {
                                            this.change(
                                                Change::Binding {
                                                    control,
                                                    action: DEVICE_ACTION_DISABLED,
                                                },
                                                cx,
                                            );
                                        },
                                    )),
                                ),
                        )
                    },
                )
                .child(
                    icon_chip(
                        p,
                        "mouse-choices",
                        if self.mouse_choices {
                            Icon::ChevronUp
                        } else {
                            Icon::ChevronDown
                        },
                        if self.mouse_choices {
                            l.t(msg::HIDE_THE_MOUSES_OWN_CHOICES)
                        } else {
                            l.t(msg::CHANGE_IT_IN_THE_MOUSE)
                        },
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.mouse_choices = !this.mouse_choices;
                        cx.notify();
                    })),
                )
                .when(self.mouse_choices, |column| {
                    column.children(groups.into_iter().map(|(group, title)| {
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_xs().text_color(p.muted).child(title))
                            .child(div().flex().flex_wrap().gap_1().children(
                                actions.iter().filter(|action| action.group == group).map(
                                    |action| {
                                        let code = action.code;
                                        chip(
                                            p,
                                            ("device", usize::from(code)),
                                            l.name(action.label),
                                            current == code,
                                        )
                                        .on_click(
                                            cx.listener(move |this, _: &ClickEvent, _, cx| {
                                                this.change(
                                                    Change::Binding {
                                                        control,
                                                        action: code,
                                                    },
                                                    cx,
                                                );
                                            }),
                                        )
                                    },
                                ),
                            ))
                            .into_any_element()
                    }))
                })
                .child(status(p, l, &state))
                .when(self.mouse_choices, |column| {
                    column.child(
                        icon_chip(
                            p,
                            "factory",
                            Icon::Reset,
                            l.t(msg::RESTORE_EVERY_BUTTON_ON_THE_MOUSE),
                        )
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, _, cx| this.change(Change::ResetBindings, cx),
                        )),
                    )
                })
                .into_any_element(),
        )
    }
}

fn placeholder(p: Palette, text: impl Into<gpui::SharedString>) -> AnyElement {
    div()
        .p_6()
        .rounded(px(p.radius_card))
        .bg(p.card)
        .border_1()
        .border_color(p.border)
        .text_sm()
        .text_color(p.muted)
        .child(text.into())
        .into_any_element()
}

pub(super) fn section(
    p: Palette,
    title: &'static str,
    description: &'static str,
    content: impl Into<Option<AnyElement>>,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded(px(p.radius_card))
        .bg(p.card)
        .border_1()
        .border_color(p.border)
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(div().text_xs().text_color(p.muted).child(description)),
        )
        .children(content.into())
        .into_any_element()
}

/// Saving or a failure, said once above the settings it concerns.
fn status(p: Palette, l: Lang, state: &DeviceState) -> AnyElement {
    match (&state.error, state.busy) {
        (_, true) => div()
            .text_xs()
            .text_color(p.muted)
            .child(l.t(msg::SAVING_TO_THE_MOUSE))
            .into_any_element(),
        (Some(error), false) => div()
            .text_xs()
            .text_color(p.warn)
            .child(l.fill(msg::NOT_CHANGED, &[error]))
            .into_any_element(),
        (None, false) => div().into_any_element(),
    }
}

/// A row of choices, each a change to the mouse.
fn choices(
    p: Palette,
    id: &'static str,
    options: impl Iterator<Item = (String, bool, Change)>,
    cx: &mut Context<MusubiWindow>,
) -> AnyElement {
    choice_row(p, id, options, false, cx)
}

/// Choices whose chosen one is sent again when clicked, for a setting the mouse can change
/// by itself.
fn resending_choices(
    p: Palette,
    id: &'static str,
    options: impl Iterator<Item = (String, bool, Change)>,
    cx: &mut Context<MusubiWindow>,
) -> AnyElement {
    choice_row(p, id, options, true, cx)
}

fn choice_row(
    p: Palette,
    id: &'static str,
    options: impl Iterator<Item = (String, bool, Change)>,
    resend: bool,
    cx: &mut Context<MusubiWindow>,
) -> AnyElement {
    div()
        .flex()
        .flex_wrap()
        .gap_1()
        .children(
            options
                .enumerate()
                .map(|(index, (label, selected, change))| {
                    chip(p, (id, index), label, selected).on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| {
                            if resend || !selected {
                                this.change(change, cx);
                            }
                        },
                    ))
                }),
        )
        .into_any_element()
}

fn meter(p: Palette, percent: u8) -> AnyElement {
    let fill = f32::from(percent.min(100)) / 100.0;
    div()
        .w(px(160.0))
        .h(px(8.0))
        .rounded_full()
        .bg(p.border)
        .child(
            div()
                .h_full()
                .w(px(160.0 * fill))
                .rounded_full()
                .bg(if percent <= 20 { p.warn } else { p.ok }),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_flick_shows_what_it_writes_and_together_they_cover_every_threshold() {
        let mut from = 1;
        for flick in &FLICKS {
            assert!(
                (from..=flick.shown_up_to).contains(&flick.writes),
                "{} shows as another choice",
                flick.writes
            );
            from = flick.shown_up_to + 1;
        }
        assert_eq!(
            from,
            SmartShift::MAX_THRESHOLD + 1,
            "the last reaches the highest"
        );
    }
}
