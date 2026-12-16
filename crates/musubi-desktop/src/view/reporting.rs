//! The sheet that makes a report of a button Musubi misses: it listens while the person
//! presses it, shows the whole report, and copies it or opens an issue with it.

use std::time::Instant;

use futures::{StreamExt as _, channel::mpsc};
use gpui::{
    AnyElement, ClickEvent, ClipboardItem, Context, FontWeight, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _, px,
};

use super::{MusubiWindow, Overlay, scroll::Scroll};
use crate::{
    i18n::msg,
    report::{self, Heard},
};

const WIDTH: f32 = 560.0;
const PREVIEW_HEIGHT: f32 = 190.0;

pub(super) struct Reporting {
    /// This computer and its mice, once the system has said.
    gathered: Option<String>,
    /// The mouse's controls as Musubi shows them when the sheet opened.
    shown: String,
    heard: Heard,
    copied: bool,
    scroll: Scroll,
    /// The makers' channels, closed when dropped; `None` once the sheet closes.
    listening: Option<musubi_devices::report::Listening>,
}

#[cfg(test)]
impl Reporting {
    /// A report of a made-up mouse, with nothing listening.
    pub(super) fn of(gathered: &str, heard: Heard) -> Self {
        Self {
            gathered: Some(gathered.to_owned()),
            shown: "- Controls: Middle".to_owned(),
            heard,
            copied: false,
            scroll: Scroll::default(),
            listening: None,
        }
    }
}

impl MusubiWindow {
    pub(super) fn open_report(&mut self, cx: &mut Context<Self>) {
        let started = Instant::now();
        let (sender, mut lines) = mpsc::unbounded();
        let system = sender.clone();
        musubi_platform::record(Some(Box::new(move |line| {
            let _ = system.unbounded_send((started.elapsed(), line));
        })));
        let listening = musubi_devices::report::listen_to_makers(move |line| {
            let _ = sender.unbounded_send((started.elapsed(), line));
        });
        self.reporting = Some(Reporting {
            gathered: None,
            shown: self.controls_shown(cx),
            heard: Vec::new(),
            copied: false,
            scroll: Scroll::default(),
            listening: Some(listening),
        });
        // Ends when both senders are gone, as the sheet closes.
        cx.spawn(async move |this, cx| {
            while let Some(line) = lines.next().await {
                let heard = this.update(cx, |this, cx| {
                    if let Some(reporting) = &mut this.reporting {
                        reporting.heard.push(line);
                        reporting.copied = false;
                        cx.notify();
                    }
                });
                if heard.is_err() {
                    return;
                }
            }
        })
        .detach();
        let gathered = cx.background_executor().spawn(async { report::gather() });
        cx.spawn(async move |this, cx| {
            let gathered = gathered.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(reporting) = &mut this.reporting {
                    reporting.gathered = Some(gathered);
                    cx.notify();
                }
            });
        })
        .detach();
        self.set_overlay(Overlay::Report, cx);
    }

    /// Stops listening; the report stays drawn while the sheet fades out.
    pub(super) fn end_report(&mut self) {
        if let Some(reporting) = &mut self.reporting
            && reporting.listening.take().is_some()
        {
            musubi_platform::record(None);
        }
    }

    /// The mouse shown and what Musubi offers on it, in English whatever the window's
    /// language.
    fn controls_shown(&self, cx: &Context<Self>) -> String {
        let name = self.model.read(cx).current().name.clone();
        let controls = self.controls(cx);
        let names = |unavailable: bool| {
            let names: Vec<&str> = controls
                .iter()
                .filter(|control| control.unavailable() == unavailable)
                .map(|control| control.spot.name)
                .collect();
            if names.is_empty() {
                "none".to_owned()
            } else {
                names.join(", ")
            }
        };
        format!(
            "- Mouse shown: {name}\n- Controls: {}\n- Known but not reported: {}",
            names(false),
            names(true)
        )
    }

    pub(super) fn report_sheet(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let Some(reporting) = &self.reporting else {
            return div().into_any_element();
        };
        let count = reporting.heard.len();
        let last = reporting.heard.last().map(|(_, line)| line.clone());
        let full = reporting
            .gathered
            .as_ref()
            .map(|gathered| report::text(gathered, &reporting.shown, &reporting.heard));
        let ready = full.is_some();
        let preview = full
            .clone()
            .unwrap_or_else(|| l.t(msg::REPORT_GATHERING).to_owned());
        let status = div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .p(px(12.0))
            .rounded(px(p.radius_card))
            .bg(p.card)
            .border_1()
            .border_color(if count > 0 { p.ok } else { p.border })
            .child(
                div()
                    .size(px(8.0))
                    .flex_none()
                    .rounded_full()
                    .bg(if count > 0 { p.ok } else { p.accent }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_size(px(13.0)).child(if count > 0 {
                        l.fill(msg::REPORT_HEARD, &[&count])
                    } else {
                        l.t(msg::REPORT_LISTENING).to_owned()
                    }))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(p.muted)
                            .when(last.is_some(), gpui::Styled::truncate)
                            .child(last.unwrap_or_else(|| l.t(msg::REPORT_NOTHING_YET).to_owned())),
                    ),
            );
        let for_issue = full.clone();
        self.panel()
            .w(px(WIDTH))
            .max_h(px(self.panel_room()))
            .gap(px(14.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(17.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(l.t(msg::REPORT_TITLE)),
                    )
                    .child(
                        div()
                            .text_size(px(13.0))
                            .line_height(px(18.0))
                            .text_color(p.muted)
                            .child(l.t(msg::REPORT_DETAIL)),
                    ),
            )
            .child(status)
            .child(
                div()
                    .h(px(PREVIEW_HEIGHT))
                    .min_h(px(80.0))
                    .rounded(px(p.radius_card))
                    .border_1()
                    .border_color(p.border)
                    .overflow_hidden()
                    .child(
                        reporting.scroll.area(
                            "report-preview",
                            p,
                            div()
                                .p(px(12.0))
                                .text_size(px(11.0))
                                .line_height(px(15.0))
                                .text_color(p.muted)
                                .child(preview),
                        ),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(p.muted)
                    .child(l.t(msg::REPORT_PRIVACY)),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .justify_end()
                    .gap(px(8.0))
                    .child(
                        self.quiet_button("report-close", l.t(msg::CANCEL))
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.set_overlay(Overlay::None, cx);
                            })),
                    )
                    .child(
                        self.quiet_button(
                            "report-copy",
                            l.t(if reporting.copied {
                                msg::REPORT_COPIED
                            } else {
                                msg::REPORT_COPY
                            }),
                        )
                        .when(!ready, |button| button.opacity(0.5))
                        .when_some(full, |button, full| {
                            button.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.copy_report(&full, cx);
                            }))
                        }),
                    )
                    .child(
                        self.accent_button("report-issue", l.t(msg::REPORT_OPEN_ISSUE), true)
                            .when(!ready, |button| button.opacity(0.5))
                            .when_some(for_issue, |button, full| {
                                button.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.copy_report(&full, cx);
                                    cx.open_url(&report::issue_link(&full));
                                }))
                            }),
                    ),
            )
            .into_any_element()
    }

    fn copy_report(&mut self, text: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
        if let Some(reporting) = &mut self.reporting {
            reporting.copied = true;
        }
        cx.notify();
    }
}
