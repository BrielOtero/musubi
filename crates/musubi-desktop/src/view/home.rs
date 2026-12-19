//! Home: every mouse, app profile and recent change at a glance, each a way into its page.

use std::time::Instant;

use gpui::{
    AnyElement, ClickEvent, Context, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, PathBuilder, SharedString, StatefulInteractiveElement as _, Styled as _,
    canvas, div, img, point, prelude::FluentBuilder as _, px,
};

use super::{
    MusubiWindow, Page,
    frame::{DeviceRow, Status},
    icon_chip,
    settings::Tab,
};
use crate::{
    assets::{Icon, icon},
    i18n::msg,
    layout,
};

/// Past this width Home's column only adds empty space.
const MAX_WIDTH: f32 = 1040.0;
/// How many of a mouse's set controls the shelf names; the rest wait on its Buttons page.
const LISTED: usize = 5;
const RECENT: usize = 6;
/// The other mice beside the one in hand, at most, and how wide each is.
const BESIDE: usize = 3;
const BESIDE_WIDTH: f32 = 190.0;
/// The mouse in hand keeps this much for its photo and its words: fewer go beside it in a
/// narrow window.
const IN_HAND_LEAST: f32 = 410.0;
const SIDES: f32 = 28.0;

/// How many mice fit beside the one in hand on a page this wide.
fn beside(page: f32) -> usize {
    let room = page.min(MAX_WIDTH) - 2.0 * SIDES - IN_HAND_LEAST;
    ((room / BESIDE_WIDTH).floor().max(0.0) as usize).min(BESIDE)
}
/// The square the photo of the mouse in hand is drawn in: its dots sit at fractions of it,
/// as on the Buttons page.
pub(super) const PHOTO: f32 = 180.0;
const LINE_HEIGHT: f32 = 22.0;
const LINE_GAP: f32 = 6.0;
/// The room the threads cross between the photo and the lines.
const TIE_GAP: f32 = 56.0;
const KNOT: f32 = 3.5;

impl MusubiWindow {
    pub(super) fn home_page(
        &self,
        status: &Status,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let lower = div()
            .flex()
            .gap(px(32.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(18.0))
                    .child(self.profiles_section(cx))
                    .children(self.scrolling_section(cx)),
            )
            .child(div().flex_1().min_w_0().child(self.changes_section(cx)));
        let column = div()
            .w_full()
            .max_w(px(MAX_WIDTH))
            .px(px(SIDES))
            .pt(px(20.0))
            .pb(px(32.0))
            .flex()
            .flex_col()
            .gap(px(22.0))
            .child(self.greeting(status))
            .children(self.shelf(status, beside(width), cx))
            .child(lower)
            .child(self.home_footer(status, cx));
        self.home_scroll.area(
            "home",
            self.palette,
            div().w_full().flex().justify_center().child(column),
        )
    }

    fn greeting(&self, status: &Status) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let any_on = status.devices.iter().any(|device| device.live);
        div()
            .flex()
            .items_center()
            .gap(px(12.0))
            .child(
                div()
                    .text_size(px(17.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(!any_on, |line| {
                        line.font_weight(FontWeight::NORMAL).text_color(p.muted)
                    })
                    .child(l.t(if any_on {
                        msg::TIED_AND_READY
                    } else {
                        msg::NO_MOUSE_ON
                    })),
            )
            .into_any_element()
    }

    /// The mouse in hand, large, with what its buttons do; the others beside it.
    fn shelf(&self, status: &Status, beside: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette;
        let main = status
            .devices
            .iter()
            .find(|device| device.index == status.selected && device.live)
            .or_else(|| status.devices.iter().find(|device| device.live))
            .or_else(|| status.devices.first())?;
        let in_hand = self.mouse_in_hand(main, cx);
        // None fits beside it on a narrow page: they go under it, one to a row.
        let under = beside == 0;
        let others: Vec<AnyElement> = status
            .devices
            .iter()
            .filter(|device| device.index != main.index)
            .take(if under { BESIDE } else { beside })
            .map(|device| self.mouse_beside(device, under, cx))
            .collect();
        Some(
            div()
                .flex()
                .when(under, |shelf| shelf.flex_col())
                .rounded(px(p.radius_card))
                .border_1()
                .border_color(p.border)
                .bg(p.card)
                .overflow_hidden()
                .child(in_hand)
                .children(others)
                .into_any_element(),
        )
    }

    fn mouse_in_hand(&self, device: &DeviceRow, cx: &mut Context<Self>) -> AnyElement {
        let header = div()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(super::short_name(&device.name)),
                    )
                    .child(self.state_line(device)),
            )
            .child(self.buttons_link(device.index, cx));
        div()
            .flex_1()
            .min_w_0()
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(header)
            .child(self.tied_photo(device.index, device.art, cx))
            .into_any_element()
    }

    /// Another mouse: a column beside the one in hand, or a row `under` it.
    fn mouse_beside(&self, device: &DeviceRow, under: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let set = self.set_controls(device.index, cx).len();
        let line = if set == 0 {
            l.t(msg::EVERY_BUTTON_OWN).to_owned()
        } else {
            l.fill(msg::BUTTONS_CHANGED, &[&set])
        };
        let words = div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .when(!under, |words| words.items_center())
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(super::short_name(&device.name)),
            )
            .child(self.state_line(device))
            .child(div().text_size(px(12.0)).text_color(p.muted).child(line));
        let mouse = div()
            .debug_selector(|| format!("beside-{}", device.index))
            .flex_none()
            .border_color(p.border)
            .flex()
            .gap(px(6.0))
            .when(!device.live, |mouse| mouse.opacity(0.7));
        if under {
            mouse
                .w_full()
                .border_t_1()
                .px(px(20.0))
                .py(px(12.0))
                .items_center()
                .gap(px(16.0))
                .child(self.mouse_picture(device.art, 72.0, 56.0, device.index, cx))
                .child(words.flex_1())
                .child(self.buttons_link(device.index, cx))
                .into_any_element()
        } else {
            mouse
                .w(px(BESIDE_WIDTH))
                .border_l_1()
                .p(px(16.0))
                .flex_col()
                .items_center()
                .text_center()
                .child(self.mouse_picture(device.art, 120.0, 96.0, device.index, cx))
                .child(words)
                .child(self.buttons_link(device.index, cx))
                .into_any_element()
        }
    }

    fn state_line(&self, device: &DeviceRow) -> AnyElement {
        let p = self.palette;
        div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .min_w_0()
            .text_size(px(12.5))
            .text_color(p.muted)
            .child(
                div()
                    .size(px(7.0))
                    .flex_none()
                    .rounded_full()
                    .when(device.live, |dot| dot.bg(p.ok))
                    .when(!device.live, |dot| dot.border_1().border_color(p.muted)),
            )
            .child(div().min_w_0().truncate().child(device.detail.clone()))
            .into_any_element()
    }

    /// What a mouse is called on Home, by its id.
    fn device_label(&self, id: &str, cx: &Context<Self>) -> String {
        if id == musubi_devices::ANY_MOUSE {
            return self.lang.t(msg::ANY_MOUSE).to_owned();
        }
        self.model
            .read(cx)
            .devices
            .iter()
            .find(|entry| entry.info.id == id)
            .map_or_else(
                || id.to_owned(),
                |entry| super::short_name(&entry.info.name),
            )
    }

    /// The angled photo where the mouse has one, fitted into `width` by `height`; any mouse
    /// gets Musubi's own drawing, which its dots are placed on.
    pub(super) fn mouse_picture(
        &self,
        art: layout::Picture,
        width: f32,
        height: f32,
        index: usize,
        cx: &Context<Self>,
    ) -> AnyElement {
        let view = if art.views().contains(&layout::View::Angled) {
            layout::View::Angled
        } else {
            art.first_view()
        };
        let frame = div()
            .w(px(width))
            .h(px(height))
            .flex_none()
            .flex()
            .items_center()
            .justify_center();
        if art == layout::Picture::Generic {
            let side = width.min(height);
            let controls = if index == self.model.read(cx).selected {
                self.controls(cx)
            } else {
                Vec::new()
            };
            return frame
                .child(
                    div()
                        .relative()
                        .size(px(side))
                        .child(self.generic_mouse(&super::plan::Geometry::square(side), &controls)),
                )
                .into_any_element();
        }
        match crate::renders::load(art, view) {
            Some(render) => {
                let (w, h) = if render.aspect > width / height {
                    (width, width / render.aspect)
                } else {
                    (height * render.aspect, height)
                };
                frame
                    .child(img(render.sized(w.max(h)).to_path_buf()).w(px(w)).h(px(h)))
                    .into_any_element()
            }
            None => frame
                .child(icon(Icon::Mouse, height * 0.5, self.palette.muted))
                .into_any_element(),
        }
    }

    /// Each set control of the mouse at `index` and what it does, in the mouse's order.
    fn set_controls(&self, index: usize, cx: &Context<Self>) -> Vec<(&'static str, SharedString)> {
        let model = self.model.read(cx);
        let Some(entry) = model.devices.get(index) else {
            return Vec::new();
        };
        let bindings = model.bindings_of(&entry.info.id);
        entry
            .info
            .controls
            .iter()
            .filter_map(|control| {
                let binding = bindings.get(&control.bit)?;
                Some((control.name, self.binding_text(control.name, *binding)))
            })
            .collect()
    }

    /// The photo of the mouse in hand, a line for each set control, and a thread tying
    /// each control's dot on the photo to its line.
    fn tied_photo(&self, index: usize, art: layout::Picture, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let Some(id) = self
            .model
            .read(cx)
            .devices
            .get(index)
            .map(|entry| entry.info.id.clone())
        else {
            return div().into_any_element();
        };
        let set = self.set_controls(index, cx);
        if set.is_empty() {
            return div()
                .flex()
                .items_center()
                .gap(px(22.0))
                .child(self.mouse_picture(art, PHOTO, PHOTO, index, cx))
                .child(
                    div()
                        .debug_selector(|| "in-hand-text".into())
                        .flex_1()
                        .min_w_0()
                        .text_size(px(13.0))
                        .text_color(p.muted)
                        .child(l.t(msg::EVERY_BUTTON_OWN)),
                )
                .into_any_element();
        }
        let spots = layout::spots(&id, layout::View::Angled);
        let height_of = |name: &str| {
            spots
                .iter()
                .find(|spot| spot.name == name)
                .map_or(f32::MAX, |spot| spot.y)
        };
        let mut lines: Vec<_> = set.into_iter().take(LISTED).collect();
        // In the order of their dots, top to bottom, so no two threads cross.
        lines.sort_by(|(a, _), (b, _)| height_of(a).total_cmp(&height_of(b)));
        let count = lines.len() as f32;
        let rows_height = count * LINE_HEIGHT + (count - 1.0) * LINE_GAP;
        let height = PHOTO.max(rows_height);
        let photo_top = (height - PHOTO) / 2.0;
        let rows_top = (height - rows_height) / 2.0;
        let rows_left = PHOTO + TIE_GAP;
        let ties: Vec<((f32, f32), (f32, f32))> = lines
            .iter()
            .zip(0u8..)
            .filter_map(|((name, _), order)| {
                let spot = spots.iter().find(|spot| spot.name == *name)?;
                let row = rows_top + f32::from(order) * (LINE_HEIGHT + LINE_GAP);
                Some((
                    (spot.x * PHOTO, photo_top + spot.y * PHOTO),
                    (rows_left - 10.0, row + LINE_HEIGHT / 2.0),
                ))
            })
            .collect();
        let photo = self.mouse_picture(art, PHOTO, PHOTO, index, cx);
        let accent = p.accent;
        let rows = lines.into_iter().map(|(name, text)| {
            div()
                .h(px(LINE_HEIGHT))
                .flex()
                .items_center()
                .gap(px(14.0))
                .text_size(px(13.0))
                .child(
                    div()
                        .w(px(100.0))
                        .flex_none()
                        .font_weight(FontWeight::MEDIUM)
                        .child(l.name(name)),
                )
                .child(div().min_w_0().truncate().text_color(p.muted).child(text))
        });
        div()
            .relative()
            .w_full()
            .h(px(height))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(photo_top))
                    .size(px(PHOTO))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(photo),
            )
            .child(
                canvas(
                    move |_, _, _| ties,
                    move |bounds, ties, window, _| {
                        for (from, to) in ties {
                            paint_tie(bounds.origin, (from, to), accent, window);
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .child(
                div()
                    .absolute()
                    .left(px(rows_left))
                    .right_0()
                    .top(px(rows_top))
                    .flex()
                    .flex_col()
                    .gap(px(LINE_GAP))
                    .children(rows),
            )
            .into_any_element()
    }

    fn buttons_link(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        div()
            .id(("home-buttons", index))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.0))
            .text_size(px(12.5))
            .text_color(p.muted)
            .cursor_pointer()
            .hover(move |style| style.text_color(p.text))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.tab = Tab::Buttons;
                this.show_device(index, cx);
            }))
            .child(self.lang.name("Buttons"))
            .child(icon(Icon::ChevronRight, 12.0, p.muted))
            .into_any_element()
    }

    fn section_title(&self, title: &'static str, end: Option<&'static str>) -> AnyElement {
        let p = self.palette;
        div()
            .flex()
            .items_center()
            .justify_between()
            .mb(px(4.0))
            .text_size(px(13.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.muted)
            .child(title)
            .children(end.map(|end| div().font_weight(FontWeight::NORMAL).child(end)))
            .into_any_element()
    }

    fn home_row(
        &self,
        id: impl Into<gpui::ElementId>,
        picture: AnyElement,
        title: impl Into<SharedString>,
        detail: impl Into<SharedString>,
        end: Option<AnyElement>,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette;
        div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(12.0))
            .py(px(8.0))
            .px(px(8.0))
            .mx(px(-8.0))
            .rounded(px(p.radius_control))
            .cursor_pointer()
            .hover(move |style| style.bg(p.card_hover))
            .child(picture)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .child(div().text_size(px(13.5)).child(title.into()))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(p.muted)
                            .truncate()
                            .child(detail.into()),
                    ),
            )
            .children(end)
    }

    fn tile(&self, glyph: Icon) -> AnyElement {
        let p = self.palette;
        div()
            .size(px(30.0))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(p.radius_control))
            .bg(p.control)
            .border_1()
            .border_color(p.control_border)
            .child(icon(glyph, 15.0, p.text))
            .into_any_element()
    }

    fn in_use_mark(&self) -> AnyElement {
        let p = self.palette;
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.0))
            .text_size(px(12.0))
            .text_color(p.muted)
            .child(div().size(px(7.0)).rounded_full().bg(p.ok))
            .child(self.lang.t(msg::IN_USE_NOW_SHORT))
            .into_any_element()
    }

    fn profiles_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = self.lang;
        let model = self.model.read(cx);
        let in_use = model.in_use_profile().map(|profile| profile.path.clone());
        let profiles: Vec<(String, String, usize)> = model
            .apps()
            .iter()
            .map(|profile| {
                let changed = profile
                    .devices
                    .values()
                    .map(|controls| controls.len())
                    .sum();
                (profile.label().to_owned(), profile.path.clone(), changed)
            })
            .collect();
        let every_app = self
            .home_row(
                "home-every-app",
                self.tile(Icon::Layers),
                l.t(msg::EVERY_APP),
                l.t(msg::BASE_ON_EVERY_MOUSE),
                in_use.is_none().then(|| self.in_use_mark()),
            )
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.pick_app(None, cx);
                this.open_buttons(cx);
            }));
        let rows = profiles
            .into_iter()
            .enumerate()
            .map(|(index, (label, path, changed))| {
                let picture = match self.app_icon(&path) {
                    Some(image) => img(image).size(px(30.0)).flex_none().into_any_element(),
                    None => self.tile(Icon::Layers),
                };
                let used = in_use.as_deref() == Some(path.as_str());
                self.home_row(
                    ("home-profile", index),
                    picture,
                    label,
                    if changed == 0 {
                        l.t(msg::SAME_AS_EVERY_APP).to_owned()
                    } else {
                        l.fill(msg::BUTTONS_CHANGED, &[&changed])
                    },
                    used.then(|| self.in_use_mark()),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    let app = this
                        .model
                        .read(cx)
                        .apps()
                        .iter()
                        .find(|profile| profile.path == path)
                        .and_then(|profile| profile.members().next());
                    this.pick_app(app, cx);
                    this.open_buttons(cx);
                }))
            });
        div()
            .flex()
            .flex_col()
            .child(self.section_title(l.t(msg::APP_PROFILES), None))
            .child(every_app)
            .children(rows)
            .into_any_element()
    }

    fn scrolling_section(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !super::smooths_scrolling() {
            return None;
        }
        let l = self.lang;
        let feel = self.model.read(cx).scrolling().feel;
        let smooth = feel.smooth_vertical || feel.smooth_horizontal;
        let reversed = feel.reverse_vertical || feel.reverse_horizontal;
        let summary = match (smooth, reversed) {
            (true, true) => msg::SCROLL_SMOOTH_REVERSED,
            (true, false) => msg::SCROLL_SMOOTH,
            (false, true) => msg::SCROLL_REVERSED,
            (false, false) => msg::SCROLL_SYSTEM,
        };
        let row = self
            .home_row(
                "home-scrolling",
                self.tile(Icon::Scroll),
                l.t(msg::SCROLLING),
                l.t(summary),
                None,
            )
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.open_all_mice(cx);
                this.page = Page::AllMice;
                cx.notify();
            }));
        Some(
            div()
                .flex()
                .flex_col()
                .child(self.section_title(l.t(msg::ALL_MICE), None))
                .child(row)
                .into_any_element(),
        )
    }

    fn changes_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let changes: Vec<_> = self
            .model
            .read(cx)
            .changes()
            .iter()
            .rev()
            .take(RECENT)
            .cloned()
            .collect();
        let section = div().flex().flex_col().child(self.section_title(
            l.t(msg::RECENT_CHANGES),
            (!changes.is_empty()).then(|| l.t(msg::NEWEST_FIRST)),
        ));
        if changes.is_empty() {
            return section
                .child(
                    div()
                        .py(px(8.0))
                        .text_size(px(12.5))
                        .text_color(p.muted)
                        .child(l.t(msg::NO_CHANGES_YET)),
                )
                .into_any_element();
        }
        let rows = changes.into_iter().enumerate().map(|(order, (what, at))| {
            let place = match &what {
                crate::model::Changed::Control { device_id, .. } => {
                    self.device_label(device_id, cx)
                }
                crate::model::Changed::Apps => l.t(msg::APP_PROFILES).to_owned(),
                crate::model::Changed::Scrolling | crate::model::Changed::MouseMemory => {
                    l.t(msg::ALL_MICE).to_owned()
                }
            };
            let meta = l.fill(msg::CHANGE_META, &[&place, &self.ago(at)]);
            div()
                .flex()
                .items_center()
                .gap(px(12.0))
                .py(px(8.0))
                .when(order > 0, |row| row.border_t_1().border_color(p.border))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(1.0))
                        .child(div().text_size(px(13.5)).child(self.change_text(&what)))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(p.muted)
                                .truncate()
                                .child(meta),
                        ),
                )
                .when(order == 0, |row| {
                    // Undo goes newest first, so only the newest change offers it.
                    row.child(
                        icon_chip(p, "home-undo", Icon::Reset, l.name("Undo")).on_click(
                            cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.undo(cx);
                            }),
                        ),
                    )
                })
        });
        section.children(rows).into_any_element()
    }

    fn ago(&self, at: Instant) -> SharedString {
        let l = self.lang;
        let minutes = at.elapsed().as_secs() / 60;
        match minutes {
            0 => l.t(msg::JUST_NOW).into(),
            1..60 => l.fill(msg::MINUTES_AGO, &[&minutes]).into(),
            _ => l.fill(msg::HOURS_AGO, &[&(minutes / 60)]).into(),
        }
    }

    fn home_footer(&self, status: &Status, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let permitted = status.allowed || status.dry_run;
        div()
            .flex()
            .items_center()
            .gap(px(12.0))
            .pt(px(14.0))
            .border_t_1()
            .border_color(p.border)
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(12.5))
                    .text_color(p.muted)
                    .child(
                        div()
                            .size(px(7.0))
                            .flex_none()
                            .rounded_full()
                            .bg(if permitted { p.ok } else { p.warn }),
                    )
                    .child(l.t(if permitted {
                        msg::ALLOWED_TO_PRESS_KEYS
                    } else {
                        msg::NOT_ALLOWED_TO_PRESS_KEYS_YET
                    })),
            )
            .child(
                icon_chip(
                    p,
                    "home-add-profile",
                    Icon::Plus,
                    l.t(msg::ADD_AN_APP_PROFILE),
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.open_buttons(cx);
                    this.open_picker(None, cx);
                })),
            )
            .into_any_element()
    }

    fn open_buttons(&mut self, cx: &mut Context<Self>) {
        self.page = Page::Mouse;
        self.tab = Tab::Buttons;
        cx.notify();
    }
}

/// A thread from a control's dot on the photo to its line, with a knot at each end.
fn paint_tie(
    origin: gpui::Point<gpui::Pixels>,
    (from, to): ((f32, f32), (f32, f32)),
    colour: gpui::Rgba,
    window: &mut gpui::Window,
) {
    let at = |(x, y): (f32, f32)| origin + point(px(x), px(y));
    let bend = (to.0 - from.0) / 2.0;
    let mut thread = PathBuilder::stroke(px(1.5));
    thread.move_to(at(from));
    thread.cubic_bezier_to(at(to), at((from.0 + bend, from.1)), at((to.0 - bend, to.1)));
    if let Ok(thread) = thread.build() {
        window.paint_path(thread, colour);
    }
    for (x, y) in [from, to] {
        let ring: Vec<_> = (0u8..24)
            .map(|step| {
                let angle = f32::from(step) / 24.0 * std::f32::consts::TAU;
                at((x + KNOT * angle.cos(), y + KNOT * angle.sin()))
            })
            .collect();
        let mut knot = PathBuilder::fill();
        knot.add_polygon(&ring, true);
        if let Ok(knot) = knot.build() {
            window.paint_path(knot, colour);
        }
    }
}
