//! The sidebar's device switcher and pages, and the header's app profile menu; both menus,
//! like Settings' own, float over the window and close on a click outside them.

use std::time::{Duration, Instant};

use gpui::{
    Animation, AnimationExt as _, AnyElement, ClickEvent, Context, FontWeight,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, canvas, div, img, prelude::FluentBuilder as _,
    px,
};
use musubi_core::{App, AppProfile};

use super::{
    MusubiWindow, Overlay, Page,
    frame::{DeviceRow, Status},
    plan,
    settings::Tab,
};
use crate::{
    assets::{Icon, icon},
    i18n::msg,
    motion::{self, EASE_OUT},
};

const MENU_WIDTH: f32 = 264.0;
/// The device switcher's picture, in points.
pub(super) const THUMBNAIL: f32 = 32.0;
const POPOVER: Duration = Duration::from_millis(160);
const ROW: f32 = 30.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Menu {
    Devices,
    Profiles,
    /// Settings' choice of style.
    Style,
    /// Settings' choice of language.
    Language,
}

/// Which edge of the window a menu keeps its distance from.
pub(super) enum Edge {
    Left(f32),
    Right(f32),
}

/// Where a page row leads.
#[derive(Clone, Copy, PartialEq)]
enum Target {
    Home,
    Tab(Tab),
    AllMice,
}

impl MusubiWindow {
    pub(super) fn toggle_menu(&mut self, menu: Menu, cx: &mut Context<Self>) {
        // The press that closed this menu from outside it ends here, on its button.
        let just_closed = self.menu_closed.take().is_some_and(|(closed, at)| {
            closed == menu && at.elapsed() < Duration::from_millis(500)
        });
        self.menu = if self.menu == Some(menu) || just_closed {
            None
        } else {
            Some(menu)
        };
        self.close_palette(cx);
    }

    /// The shown mouse with its battery and connection; a click opens the device menu.
    pub(super) fn device_switcher(&self, status: &Status, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let current = status
            .devices
            .iter()
            .find(|row| row.index == status.selected)
            .or_else(|| status.devices.first());
        let open = self.menu == Some(Menu::Devices);
        let drawn_at = self.switcher_at.clone();
        div()
            .id("device-switcher")
            .relative()
            .flex()
            .items_center()
            .gap(px(10.0))
            .h(px(48.0))
            .px(px(8.0))
            .rounded(px(p.radius_control))
            .cursor_pointer()
            .when(open, |row| row.bg(p.selected))
            .when(!open, |row| row.hover(move |style| style.bg(p.card_hover)))
            .active(|style| style.opacity(0.85))
            .child(
                canvas(
                    move |bounds, _, _| drawn_at.set(Some(bounds)),
                    |_, (), _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.toggle_menu(Menu::Devices, cx);
            }))
            .children(current.map(|row| self.thumbnail(row.art, THUMBNAIL)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .children(current.map(|device| {
                        div()
                            .truncate()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(super::short_name(&device.name))
                    }))
                    .children(current.map(|device| detail_line(self, device))),
            )
            .child(icon(Icon::UpDown, 14.0, p.muted))
            .into_any_element()
    }

    pub(super) fn every_mouse_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let l = self.lang;
        let mut pages: Vec<(Target, Icon, SharedString)> =
            vec![(Target::Home, Icon::Home, l.t(msg::HOME).into())];
        if super::smooths_scrolling() {
            pages.push((Target::AllMice, Icon::Scroll, l.t(msg::SCROLLING).into()));
        }
        self.nav_rows("every-mouse-page", pages, cx)
    }

    /// The chosen mouse's pages.
    pub(super) fn page_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let settings = self.model.read(cx).current().limits.is_some();
        let battery = self.battery_icon(cx);
        let tab = |tab: Tab, glyph: Icon| {
            (
                Target::Tab(tab),
                glyph,
                SharedString::from(self.lang.name(tab.label())),
            )
        };
        let mut pages = vec![tab(Tab::Buttons, Icon::Mouse)];
        if settings {
            pages.push(tab(Tab::Performance, Icon::Pointer));
            pages.push(tab(Tab::Wheel, Icon::Wheel));
            pages.push(tab(Tab::Power, battery));
        }
        self.nav_rows("page", pages, cx)
    }

    fn nav_rows(
        &self,
        id: &'static str,
        pages: Vec<(Target, Icon, SharedString)>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = self.palette;
        pages
            .into_iter()
            .enumerate()
            .map(|(index, (target, glyph, label))| {
                let selected = match target {
                    Target::Home => self.page == Page::Home,
                    Target::AllMice => self.page == Page::AllMice,
                    Target::Tab(tab) => self.page == Page::Mouse && self.tab == tab,
                };
                div()
                    .id((id, index))
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .h(px(ROW))
                    .px(px(10.0))
                    .rounded(px(p.radius_control))
                    .text_size(px(13.0))
                    .text_color(if selected { p.text } else { p.muted })
                    .cursor_pointer()
                    .when(selected, |row| row.bg(p.selected))
                    .when(selected && p.selection_bar, |row| {
                        row.child(
                            div()
                                .absolute()
                                .left_0()
                                .top(px(7.0))
                                .w(px(3.0))
                                .h(px(16.0))
                                .rounded(px(2.0))
                                .bg(p.accent),
                        )
                    })
                    .when(!selected, |row| {
                        row.hover(move |style| style.bg(p.card_hover).text_color(p.text))
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.menu = None;
                        this.close_palette(cx);
                        match target {
                            Target::Home => this.page = Page::Home,
                            Target::AllMice => {
                                if this.page != Page::AllMice {
                                    this.open_all_mice(cx);
                                }
                                this.page = Page::AllMice;
                            }
                            Target::Tab(tab) => {
                                this.page = Page::Mouse;
                                this.tab = tab;
                                if tab != Tab::Buttons {
                                    this.model.update(cx, |model, _| model.read_device());
                                }
                            }
                        }
                        cx.notify();
                    }))
                    .child(icon(glyph, 16.0, if selected { p.accent } else { p.muted }))
                    .child(label)
                    .into_any_element()
            })
            .collect()
    }

    fn battery_icon(&self, cx: &Context<Self>) -> Icon {
        let percent = self
            .model
            .read(cx)
            .entry()
            .mouse
            .settings
            .as_ref()
            .and_then(|settings| settings.battery)
            .map(|battery| battery.percent);
        match percent {
            Some(percent) if percent >= 70 => Icon::BatteryFull,
            Some(percent) if percent >= 25 => Icon::BatteryMedium,
            Some(_) => Icon::BatteryLow,
            None => Icon::BatteryMedium,
        }
    }

    /// Which app's buttons the page sets: every app or a profile, with its apps' icons.
    pub(super) fn profile_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let profile = self.current_profile(cx);
        let label: SharedString = profile.map_or_else(
            || l.t(msg::EVERY_APP).into(),
            |profile| profile.label().to_owned().into(),
        );
        let icons: Vec<App> = profile
            .map(|profile| profile.members().take(3).collect())
            .unwrap_or_default();
        let open = self.menu == Some(Menu::Profiles);
        div()
            .id("profile-button")
            .flex()
            .items_center()
            .gap(px(7.0))
            .h(px(28.0))
            .pl(px(8.0))
            .pr(px(10.0))
            .rounded(px(p.radius_control))
            .border_1()
            .border_color(if open { p.accent } else { p.control_border })
            .bg(p.control)
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .hover(move |style| style.bg(p.card_hover))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.toggle_menu(Menu::Profiles, cx);
            }))
            .child(self.app_icons_row(&icons))
            .child(div().truncate().max_w(px(160.0)).child(label))
            .child(icon(Icon::ChevronDown, 12.0, p.muted))
            .into_any_element()
    }

    fn current_profile<'a>(&self, cx: &'a gpui::App) -> Option<&'a AppProfile> {
        let app = self.app.as_ref()?;
        self.model
            .read(cx)
            .apps()
            .iter()
            .find(|profile| profile.path == app.path)
    }

    /// Up to three app icons overlapping, or stacked layers for every app.
    fn app_icons_row(&self, apps: &[App]) -> AnyElement {
        let p = self.palette;
        if apps.is_empty() {
            return icon(Icon::Layers, 15.0, p.text).into_any_element();
        }
        div()
            .flex()
            .flex_none()
            .children(apps.iter().enumerate().filter_map(|(index, app)| {
                let image = self.app_icon(&app.path)?;
                Some(
                    img(image)
                        .size(px(16.0))
                        .flex_none()
                        .when(index > 0, |icon| icon.ml(px(-6.0))),
                )
            }))
            .into_any_element()
    }

    /// The open menu over the window, with a layer under it that closes it.
    pub(super) fn menu_layer(
        &self,
        menu: Menu,
        status: &Status,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.palette;
        let chrome = if self.framed_by_system {
            0.0
        } else {
            super::frame::chrome_height(p.look)
        };
        let switcher = self.switcher_at.get();
        // Kept inside the window while the sidebar slides in with the switcher.
        let left = switcher.map_or(10.0, |switcher| f32::from(switcher.left()).max(10.0));
        let (items, top, edge) = match (menu, switcher) {
            (Menu::Devices, Some(switcher)) => (
                self.device_menu(status, cx),
                f32::from(switcher.bottom()) + 6.0,
                Edge::Left(left),
            ),
            (Menu::Devices, None) => (
                self.device_menu(status, cx),
                chrome + plan::TOOLBAR,
                Edge::Left(left),
            ),
            (Menu::Profiles, _) => (
                self.profile_menu(cx),
                chrome + plan::TOOLBAR - 6.0,
                Edge::Right(16.0),
            ),
            (Menu::Style | Menu::Language, _) => return self.choice_menu(menu, cx),
        };
        Some(self.floating_menu(menu, MENU_WIDTH, top, edge, items, cx))
    }

    /// `items` in a menu `width` wide whose top is `top` down the window, over a layer that
    /// closes it on a click outside.
    pub(super) fn floating_menu(
        &self,
        menu: Menu,
        width: f32,
        top: f32,
        edge: Edge,
        items: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let panel = div()
            .id("menu")
            .occlude()
            .absolute()
            .top(px(top))
            .w(px(width))
            .map(|panel| match edge {
                Edge::Left(left) => panel.left(px(left)),
                Edge::Right(right) => panel.right(px(right)),
            })
            .flex()
            .flex_col()
            .p(px(5.0))
            .rounded(px(p.radius_card))
            .bg(super::buttons::float(p))
            .border_1()
            .border_color(p.control_border)
            .shadow_lg()
            .text_color(p.text)
            .children(items)
            .with_animation(
                ("menu-in", menu as usize),
                Animation::new(if motion::reduced() {
                    Duration::from_millis(1)
                } else {
                    POPOVER
                })
                .with_easing(|t| EASE_OUT.at(t)),
                |panel, t| panel.opacity(t).mt(px(-4.0 * (1.0 - t))),
            );
        div()
            .id("menu-layer")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.menu_closed = this.menu.take().map(|menu| (menu, Instant::now()));
                    cx.notify();
                }),
            )
            .child(panel)
            .into_any_element()
    }

    pub(super) fn menu_row(
        &self,
        id: impl Into<gpui::ElementId>,
        lead: AnyElement,
        title: SharedString,
        detail: Option<SharedString>,
        checked: bool,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette;
        div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(10.0))
            .min_h(px(ROW))
            .px(px(9.0))
            .py(px(4.0))
            .rounded(px((p.radius_card - 4.0).max(3.0)))
            .cursor_pointer()
            .hover(move |style| style.bg(p.card_hover))
            .child(lead)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().truncate().text_size(px(13.0)).child(title))
                    .children(detail.map(|detail| {
                        div()
                            .truncate()
                            .text_size(px(11.0))
                            .text_color(p.muted)
                            .child(detail)
                    })),
            )
            .when(checked, |row| row.child(icon(Icon::Check, 13.0, p.accent)))
    }

    fn separator(&self) -> AnyElement {
        div()
            .h(px(1.0))
            .mx(px(6.0))
            .my(px(4.0))
            .bg(self.palette.border)
            .into_any_element()
    }

    fn device_menu(&self, status: &Status, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.palette;
        let l = self.lang;
        let mut rows: Vec<AnyElement> = status
            .devices
            .iter()
            .map(|device| {
                let index = device.index;
                self.menu_row(
                    ("menu-device", index),
                    self.thumbnail(device.art, 26.0),
                    super::short_name(&device.name).into(),
                    Some(device.short.clone()),
                    index == status.selected,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.menu = None;
                    this.show_device(index, cx);
                }))
                .into_any_element()
            })
            .collect();
        rows.push(self.separator());
        rows.push(
            self.menu_row(
                "menu-add-device",
                icon(Icon::Plus, 16.0, p.accent).into_any_element(),
                l.t(msg::ADD_A_DEVICE).into(),
                None,
                false,
            )
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.menu = None;
                this.set_overlay(Overlay::AddDevice, cx);
            }))
            .into_any_element(),
        );
        rows
    }

    fn profile_menu(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.palette;
        let l = self.lang;
        let current = self.app.as_ref().map(|app| app.path.as_str());
        let mut rows = vec![
            self.menu_row(
                "menu-every-app",
                self.app_icons_row(&[]),
                l.t(msg::EVERY_APP).into(),
                None,
                current.is_none(),
            )
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.menu = None;
                this.pick_app(None, cx);
            }))
            .into_any_element(),
        ];
        let profiles = self.model.read(cx).apps();
        rows.extend(profiles.iter().enumerate().filter_map(|(index, profile)| {
            let members: Vec<App> = profile.members().take(3).collect();
            let picked = members.first()?.clone();
            Some(
                self.menu_row(
                    ("menu-profile", index),
                    self.app_icons_row(&members),
                    profile.label().to_owned().into(),
                    None,
                    current == Some(profile.path.as_str()),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.menu = None;
                    this.pick_app(Some(picked.clone()), cx);
                }))
                .into_any_element(),
            )
        }));
        rows.push(self.separator());
        rows.push(
            self.menu_row(
                "menu-add-app",
                icon(Icon::Plus, 16.0, p.accent).into_any_element(),
                l.t(msg::ADD_AN_APP).into(),
                None,
                false,
            )
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.menu = None;
                this.open_picker(None, cx);
            }))
            .into_any_element(),
        );
        rows
    }
}

/// A device's connection and battery, with a dot that is green while it is live.
fn detail_line(window: &MusubiWindow, device: &DeviceRow) -> AnyElement {
    let p = window.palette;
    div()
        .flex()
        .items_center()
        .gap(px(5.0))
        .min_w_0()
        .text_size(px(11.5))
        .text_color(p.muted)
        .child(
            div()
                .size(px(6.0))
                .flex_none()
                .rounded_full()
                .when(device.live, |dot| dot.bg(p.ok))
                .when(!device.live, |dot| dot.border_1().border_color(p.muted)),
        )
        .child(div().min_w_0().truncate().child(device.short.clone()))
        .into_any_element()
}
