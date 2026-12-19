//! The frame around the content: each system's window controls, the sidebar, the toolbar,
//! and the panels shown over the window (adding a device, What's new). One layout for every
//! system; the palette carries each one's manners.

use crate::i18n::msg;
use gpui::{
    AnyElement, App, ClickEvent, Context, Decorations, FontWeight, Hsla, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, ParentElement as _, Rgba, SharedString,
    StatefulInteractiveElement as _, Styled as _, TextRun, Window, WindowControlArea, div, img,
    prelude::FluentBuilder as _, px, rgb, rgba,
};

use super::{Mode, MusubiWindow, Overlay, Page, Tagged as _, plan, settings::Tab};
use crate::{
    assets::{Icon, icon},
    motion::{self, EASE_IN_OUT, Timing},
    palette::Tabs,
    prefs::Look,
};

/// Room left at the top of the sidebar for macOS's own window buttons.
pub(super) const MAC_BUTTONS_HEIGHT: f32 = 52.0;
/// Where the window buttons Musubi draws for the macOS look elsewhere end: 18 pt in,
/// then three 12 pt buttons 8 pt apart.
pub(super) const DRAWN_BUTTONS_END: f32 = 18.0 + 3.0 * 12.0 + 2.0 * 8.0;
/// A tab's highlight travels to the chosen tab rather than jumping, so the eye follows it; the
/// sidebar slides away and back the same way.
pub(super) const SLIDE: Timing = Timing::new(240, EASE_IN_OUT);
const TAB_HEIGHT: f32 = 28.0;
const TAB_PADDING: f32 = 14.0;
const TAB_PADDING_TIGHTEST: f32 = 5.0;
/// A capsule's padding and border on both sides.
const CAPSULE_FRAME: f32 = 8.0;
const TAB_FONT: f32 = 13.0;

/// The title bar Musubi draws for a look, if any. macOS draws its own; GNOME expects the
/// toolbar to be the header bar; Windows' is 48 px, as for a title bar that holds controls
/// (Windows design guidance: Title bar).
pub(super) fn chrome_height(look: Look) -> f32 {
    match look {
        Look::Windows => 48.0,
        Look::Kde => 30.0,
        Look::Mac | Look::Gnome => 0.0,
    }
}

/// Whether the system draws the window's frame and buttons: KDE, sway and X11 window
/// managers do on Linux. GNOME draws none, and on Windows GPUI hides the system's title bar,
/// so there the look's own controls are the only ones.
pub(super) fn framed_by_system(window: &Window) -> bool {
    cfg!(target_os = "linux") && matches!(window.window_decorations(), Decorations::Server)
}

/// Title bars, and the buttons on them.
pub(super) trait TitleBar: InteractiveElement + Sized {
    /// Makes this the part of a title bar the window is moved by. macOS and Linux move it when
    /// asked on a press; Windows only from an area it was told is a title bar, which then takes
    /// every press on it, so a button on one must be `stays_put`.
    fn drags_window(self) -> Self {
        self.window_control_area(WindowControlArea::Drag)
            .on_mouse_down(MouseButton::Left, move_window)
    }

    /// Makes this a button on a title bar: pressed, it is pressed rather than moving the window.
    fn stays_put(self) -> Self {
        self.occlude().on_mouse_down(MouseButton::Left, keep_press)
    }
}

impl<E: InteractiveElement> TitleBar for E {}

/// Pressing an empty part of a title bar moves the window; a double press zooms it, as
/// each system does.
fn move_window(event: &MouseDownEvent, window: &mut Window, _: &mut App) {
    if event.click_count >= 2 {
        window.zoom_window();
    } else {
        window.start_window_move();
    }
}

/// Keeps a press on a button from also starting a window move underneath it.
fn keep_press(_: &MouseDownEvent, _: &mut Window, cx: &mut App) {
    cx.stop_propagation();
}

/// What the sidebar and Home show, read from the model once per frame.
pub(super) struct Status {
    /// Every device, in the order the menu and Home list them, and which one the window shows.
    pub devices: Vec<DeviceRow>,
    pub selected: usize,
    pub allowed: bool,
    pub dry_run: bool,
    /// A newer version waits that Settings has not shown yet.
    pub update_waiting: bool,
    /// The card after an update waits for the sidebar to be shown.
    pub card_waiting: bool,
}

impl Status {
    pub fn needs_access(&self) -> bool {
        cfg!(target_os = "macos") && !self.allowed && !self.dry_run
    }

    /// The sidebar button's dot while the sidebar is hidden, for what the sidebar would flag.
    pub fn dot(&self, p: crate::palette::Palette) -> Option<Rgba> {
        if self.needs_access() {
            Some(p.warn)
        } else if self.update_waiting || self.card_waiting {
            Some(p.accent)
        } else {
            None
        }
    }
}

/// A window lower than this, in points, sets its sheets closer.
const SHORT: f32 = 600.0;

#[derive(Clone, Copy)]
pub(super) struct SidebarButton {
    /// Room before it, clear of macOS's window buttons when they sit over the toolbar.
    pub start: f32,
    pub dot: Option<Rgba>,
    /// Keeps the onigiri's room beside it, where it goes while the sidebar is hidden.
    pub onigiri: bool,
}

pub(super) struct DeviceRow {
    /// Its place in the model's device list.
    pub index: usize,
    pub name: String,
    pub detail: SharedString,
    /// The state in a few words, for the device switcher and its menu: "Bluetooth, 37%".
    pub short: SharedString,
    pub live: bool,
    pub art: crate::layout::Picture,
}

/// One choice in a set of tabs or a segmented control.
pub(super) struct Choice<T> {
    pub label: SharedString,
    pub value: T,
    pub selected: bool,
}

impl MusubiWindow {
    /// A label's width in the window's font, so a tab's highlight can fit it exactly.
    fn text_width(&self, text: &str, size: f32, weight: FontWeight) -> f32 {
        let Some(system) = &self.text_system else {
            return text.chars().count() as f32 * size * 0.6;
        };
        let family = self
            .font
            .as_ref()
            .and_then(|(_, font)| font.clone())
            .unwrap_or_else(|| self.default_font.clone());
        let mut font = gpui::font(family);
        font.weight = weight;
        let run = TextRun {
            len: text.len(),
            font,
            color: Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        system
            .shape_line(SharedString::from(text.to_owned()), px(size), &[run], None)
            .width
            .as_f32()
    }

    /// The window controls for Windows and KDE, drawn by Musubi; `None` elsewhere. On Windows
    /// the title bar is the app's top row, as Windows 11's own apps have it: the main window's
    /// carries the sidebar's button and the mark, so they stay while the sidebar hides.
    pub(super) fn chrome(
        &self,
        title: &str,
        sidebar: Option<SidebarButton>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.palette;
        let height = chrome_height(p.look);
        if height == 0.0 || self.framed_by_system {
            return None;
        }
        let bar = div()
            .id("chrome")
            .h(px(height))
            .flex_none()
            .flex()
            .items_center()
            .bg(p.chrome)
            .text_size(px(12.0))
            .text_color(p.muted)
            .drags_window();
        Some(match p.look {
            Look::Windows => bar
                .child({
                    let titled = |before: f32| {
                        div()
                            .pl(px(before))
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(title.to_owned())
                            .into_any_element()
                    };
                    match sidebar {
                        Some(button) => div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .pl(px(8.0))
                            .child(self.sidebar_button(button.dot, cx))
                            .child(if self.kind == super::Kind::Main {
                                self.lockup(cx)
                            } else {
                                titled(4.0)
                            })
                            .into_any_element(),
                        None => titled(16.0),
                    }
                })
                .child(div().flex_1())
                .child(self.caption_buttons(cx))
                .into_any_element(),
            _ => bar
                .border_b_1()
                .border_color(p.border)
                .px(px(8.0))
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .justify_center()
                        .text_color(p.text)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title.to_owned()),
                )
                .child(self.kde_buttons(cx))
                .into_any_element(),
        })
    }

    /// Windows' minimise, maximise and close: full height, 46 px wide, close turning red.
    fn caption_buttons(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let button = |id: &'static str, glyph: Icon, size: f32| {
            div()
                .id(id)
                .w(px(46.0))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .stays_put()
                .child(icon(glyph, size, p.text))
        };
        div()
            .flex()
            .h_full()
            .child(
                button("minimise", Icon::Minus, 16.0)
                    .hover(move |style| style.bg(p.card_hover))
                    .on_click(cx.listener(|_, _: &ClickEvent, window, _| window.minimize_window())),
            )
            .child(
                button("maximise", Icon::Square, 13.0)
                    .hover(move |style| style.bg(p.card_hover))
                    .on_click(cx.listener(|_, _: &ClickEvent, window, _| window.zoom_window())),
            )
            .child(
                div()
                    .id("close")
                    .group("close")
                    .w(px(46.0))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|style| style.bg(rgb(0xc42b1c)))
                    .stays_put()
                    .on_click(cx.listener(|_, _: &ClickEvent, window, _| window.remove_window()))
                    .child(
                        icon(Icon::Close, 16.0, p.text)
                            .group_hover("close", |style| style.text_color(rgb(0xffffff))),
                    ),
            )
            .into_any_element()
    }

    /// Breeze's round title-bar buttons, close in red.
    fn kde_buttons(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let button = |id: &'static str, glyph: Icon, color: Rgba| {
            div()
                .id(id)
                .size(px(18.0))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .stays_put()
                .child(icon(glyph, 14.0, color))
        };
        div()
            .flex()
            .gap(px(6.0))
            .child(
                button("minimise", Icon::ChevronDown, p.text)
                    .hover(move |style| style.bg(p.card_hover))
                    .on_click(cx.listener(|_, _: &ClickEvent, window, _| window.minimize_window())),
            )
            .child(
                button("maximise", Icon::ChevronUp, p.text)
                    .hover(move |style| style.bg(p.card_hover))
                    .on_click(cx.listener(|_, _: &ClickEvent, window, _| window.zoom_window())),
            )
            .child(
                button("close", Icon::Close, rgb(0xffffff))
                    .bg(rgb(0xda4453))
                    .on_click(cx.listener(|_, _: &ClickEvent, window, _| window.remove_window())),
            )
            .into_any_element()
    }

    /// GNOME's single round close button, at the end of the header bar.
    fn gnome_close(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        div()
            .id("close")
            .size(px(24.0))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(p.control)
            .hover(move |style| style.bg(p.card_hover))
            .stays_put()
            .on_click(cx.listener(|_, _: &ClickEvent, window, _| window.remove_window()))
            .child(icon(Icon::Close, 14.0, p.text))
            .into_any_element()
    }

    /// The main window's drawn macOS buttons, at the window's corner where macOS keeps its
    /// own, so they stay put while the sidebar slides away under them.
    pub(super) fn corner_lights(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let drawn =
            self.palette.look == Look::Mac && !cfg!(target_os = "macos") && !self.framed_by_system;
        drawn.then(|| {
            div()
                .absolute()
                .top_0()
                .left(px(18.0))
                .h(px(MAC_BUTTONS_HEIGHT))
                .flex()
                .items_center()
                .child(self.drawn_traffic_lights(cx))
                .into_any_element()
        })
    }

    /// macOS's three buttons, drawn only where macOS is not there to draw them.
    pub(super) fn drawn_traffic_lights(&self, cx: &mut Context<Self>) -> AnyElement {
        let light = |id: &'static str, color: u32| {
            div()
                .id(id)
                .size(px(12.0))
                .rounded_full()
                .bg(rgb(color))
                .stays_put()
        };
        div()
            .flex()
            .gap(px(8.0))
            .child(
                light("close", 0xff5f57)
                    .on_click(cx.listener(|_, _: &ClickEvent, window, _| window.remove_window())),
            )
            .child(
                light("minimise", 0xfebc2e)
                    .on_click(cx.listener(|_, _: &ClickEvent, window, _| window.minimize_window())),
            )
            .child(
                light("zoom", 0x28c840)
                    .on_click(cx.listener(|_, _: &ClickEvent, window, _| window.zoom_window())),
            )
            .into_any_element()
    }

    pub(super) fn thumbnail(&self, art: crate::layout::Picture, size: f32) -> AnyElement {
        let p = self.palette;
        div()
            .size(px(size))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(size * 0.28))
            .bg(p.control)
            .border_1()
            .border_color(p.control_border)
            .child(match crate::renders::load(art, art.first_view()) {
                Some(render) => img(render.sized(size * 0.86).to_path_buf())
                    .size(px(size * 0.86))
                    .into_any_element(),
                None => icon(Icon::Mouse, size * 0.6, p.accent).into_any_element(),
            })
            .into_any_element()
    }

    /// The sidebar, `width` wide as it slides: drawn at its full width and cut, so it moves
    /// away rather than squeezing its rows.
    pub(super) fn sidebar(
        &self,
        status: &Status,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let top = div()
            .id("sidebar-top")
            .debug_selector(|| "sidebar-top".into())
            .flex_none()
            .when(p.look == Look::Mac, |top| {
                top.h(px(MAC_BUTTONS_HEIGHT)).drags_window()
            })
            .when(p.look == Look::Gnome, |top| {
                top.h(px(plan::TOOLBAR))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(14.0))
                    .font_weight(FontWeight::BOLD)
                    .drags_window()
                    .child(self.lockup(cx))
            })
            .when(matches!(p.look, Look::Windows | Look::Kde), |top| {
                top.h(px(8.0))
            });
        let full = div()
            .absolute()
            .top_0()
            .right_0()
            .w(px(plan::SIDEBAR))
            .h_full()
            .flex()
            .flex_col()
            .bg(p.sidebar)
            .when(p.look != Look::Windows, |side| {
                side.border_r_1().border_color(p.border)
            })
            .child(top)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .px(px(8.0))
                    // GNOME has it in the header bar, Windows in the title bar.
                    .when(!matches!(p.look, Look::Gnome | Look::Windows), |list| {
                        list.child(self.lockup(cx))
                    })
                    .children(self.every_mouse_rows(cx))
                    .child(div().my(px(10.0)).mx(px(10.0)).h(px(1.0)).bg(p.border))
                    .child(self.device_switcher(status, cx))
                    .child(div().h(px(8.0)))
                    .children(self.page_rows(cx))
                    .child(div().flex_1())
                    .children(self.update_card(cx).or_else(|| self.offer_card(cx)))
                    .children(self.foot_card(status, cx))
                    .child({
                        // The card says it already.
                        let flagged = status.update_waiting && self.offer_on_show(cx).is_none();
                        self.settings_row(flagged, cx)
                    })
                    .child(div().h(px(8.0))),
            );
        div()
            .relative()
            .w(px(width))
            .flex_none()
            .h_full()
            // Cut only while sliding, so the update card's shadow is whole at rest.
            .when(width < plan::SIDEBAR, |side| side.overflow_hidden())
            .child(full)
            .into_any_element()
    }

    /// What needs the person, as a whole sentence with its one step, above Settings;
    /// nothing while all is well.
    fn foot_card(&self, status: &Status, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette;
        let l = self.lang;
        let needs_access = status.needs_access();
        let (glyph, color, title, detail) = if needs_access {
            (
                Icon::Alert,
                p.warn,
                l.t(msg::NOT_ALLOWED_TO_PRESS_KEYS_YET),
                l.t(msg::ACTIONS_DO_NOTHING_UNTIL_THEN),
            )
        } else if status.dry_run {
            (
                Icon::Tap,
                p.muted,
                l.t(msg::DRY_RUN),
                l.t(msg::DRY_RUN_DETAIL),
            )
        } else {
            return None;
        };
        let allow = cx.listener(|_, _: &ClickEvent, _, cx| crate::allow_keys(cx));
        Some(
            div()
                .id("foot-card")
                .mb(px(8.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .p(px(10.0))
                .rounded(px(p.radius_control))
                .bg(p.card)
                .border_1()
                .border_color(p.border)
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(8.0))
                        .child(div().mt(px(1.0)).child(icon(glyph, 15.0, color)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(1.0))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .line_height(px(17.0))
                                        .font_weight(FontWeight(550.0))
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .line_height(px(15.5))
                                        .text_color(p.muted)
                                        .child(detail),
                                ),
                        ),
                )
                .when(needs_access, |card| {
                    // Centred and free to wrap: some languages' label is wider than the card.
                    card.child(
                        self.quiet_button("foot-allow", l.t(msg::ALLOW_IN_SYSTEM_SETTINGS))
                            .text_center()
                            .on_click(allow),
                    )
                })
                .into_any_element(),
        )
    }

    /// The mark and Musubi's name at the head of the sidebar.
    fn lockup(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("lockup")
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                let rested = this
                    .cat_at
                    .is_none_or(|at| at.elapsed() >= super::onigiri::CAT_EVERY);
                if *hovered && rested && !super::onigiri::Play::playing(this.sidebar_face) {
                    this.sidebar_face =
                        Some(super::onigiri::Play::now(super::onigiri::Expression::Cat));
                    this.cat_at = Some(std::time::Instant::now());
                    cx.notify();
                }
            }))
            .flex()
            .items_center()
            .gap(px(8.0))
            .h(px(34.0))
            .when(self.palette.look != Look::Windows, |lockup| {
                lockup.mb(px(4.0))
            })
            .px(px(10.0))
            .child(self.onigiri(
                &self.marks,
                // In Windows' title bar, beside icons of 17 points.
                if self.palette.look == Look::Windows {
                    18.0
                } else {
                    super::Marks::SIDEBAR_POINTS
                },
                self.sidebar_face,
            ))
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Musubi"),
            )
            .into_any_element()
    }

    /// Shows a device's page, by its place in the list.
    pub(super) fn show_device(&mut self, index: usize, cx: &mut Context<Self>) {
        let model = self.model.read(cx);
        if self.page != Page::Mouse || index != model.selected {
            // Each device has its own controls and pages: start from the first control,
            // and from Buttons if its page is not offered.
            self.selected = 0;
            self.selected_name = None;
            // A page too narrow for both shows the new mouse first, not an editor.
            self.editor_alone = false;
            self.reset_editing();
            let settings = model
                .devices
                .get(index)
                .is_some_and(|entry| entry.info.limits.is_some());
            if !Self::offers(settings, self.tab) {
                self.tab = Tab::Buttons;
            }
        }
        self.page = Page::Mouse;
        self.view = crate::layout::View::Angled;
        self.close_palette(cx);
        self.model.update(cx, |model, cx| model.select(index, cx));
        cx.notify();
    }

    /// Settings tabs only where this connection reaches the mouse's own settings; any
    /// mouse, read through the system, gets Buttons alone.
    fn offers(settings: bool, tab: Tab) -> bool {
        settings || tab == Tab::Buttons
    }

    /// Settings, opening its own window, with an accent dot while a newer version waits
    /// that Settings has not shown yet.
    fn settings_row(&self, update_waiting: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let dot = || div().size(px(7.0)).flex_none().rounded_full().bg(p.accent);
        div()
            .id("settings")
            .relative()
            .flex()
            .items_center()
            .gap(px(10.0))
            .min_h(px(40.0))
            .px(px(8.0))
            .py(px(5.0))
            .rounded(px(p.radius_control))
            .hover(move |style| style.bg(p.card_hover))
            .active(move |style| style.bg(p.selected))
            .cursor_pointer()
            .on_click(cx.listener(|_, _: &ClickEvent, _, cx| crate::open_settings(cx, None)))
            .child(
                div()
                    .min_w(px(30.0))
                    .flex()
                    .justify_center()
                    .flex_none()
                    .child(icon(Icon::Settings, 18.0, p.accent)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.0))
                    .child(self.lang.t(msg::SETTINGS)),
            )
            .when(update_waiting, |row| row.child(dot().mr(px(4.0))))
            .into_any_element()
    }

    /// `subtitle` is a line under the title and whether it is a warning. On GNOME the toolbar
    /// is the header bar, so it ends in the close button.
    pub(super) fn toolbar(
        &self,
        title: &str,
        subtitle: Option<(String, bool)>,
        sidebar: Option<SidebarButton>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        div()
            .id("toolbar")
            .h(px(plan::TOOLBAR))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(16.0))
            .pl(px(sidebar
                .as_ref()
                .map_or(plan::TOOLBAR_PADDING, |button| button.start)))
            .pr(px(plan::TOOLBAR_PADDING))
            // Windows 11 heads a page with its title, not a bar.
            .when(p.look != Look::Windows, |bar| {
                bar.border_b_1().border_color(p.border)
            })
            .when(matches!(p.look, Look::Mac | Look::Gnome), |bar| {
                bar.drags_window()
            })
            .when(self.editor_shown_alone(), |bar| {
                bar.child(
                    super::icon_chip(p, "back", Icon::ChevronLeft, self.lang.t(msg::BACK))
                        .stays_put()
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.back_to_the_mouse(cx);
                        })),
                )
            })
            .children(
                sidebar
                    .as_ref()
                    .filter(|_| !self.editor_shown_alone())
                    .map(|button| self.sidebar_button(button.dot, cx)),
            )
            .when(
                sidebar.as_ref().is_some_and(|button| button.onigiri) && !self.editor_shown_alone(),
                |bar| {
                    bar.child(self.onigiri_at(
                        super::teleport::Seat::Toolbar,
                        &self.marks,
                        super::Marks::SIDEBAR_POINTS,
                        self.sidebar_face,
                    ))
                },
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .when(p.look == Look::Gnome, |column| column.items_center())
                    .child(
                        div()
                            .truncate()
                            .text_size(px(if p.look == Look::Windows { 28.0 } else { 15.0 }))
                            .font_weight(if p.look == Look::Gnome {
                                FontWeight::BOLD
                            } else {
                                FontWeight::SEMIBOLD
                            })
                            .child(title.to_owned()),
                    )
                    .when_some(subtitle, |column, (text, warning)| {
                        column.child(
                            div()
                                .truncate()
                                .text_size(px(11.0))
                                .text_color(if warning { p.warn } else { p.muted })
                                .child(text),
                        )
                    }),
            )
            .when(
                self.kind == super::Kind::Main && self.model.read(cx).can_undo(),
                |bar| {
                    bar.child(
                        super::icon_chip(p, "undo", Icon::Reset, self.lang.name("Undo"))
                            .stays_put()
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.undo(cx);
                            })),
                    )
                },
            )
            .when(
                self.page == Page::Mouse && self.tab == Tab::Buttons,
                |bar| bar.child(div().stays_put().child(self.profile_button(cx))),
            )
            .when(p.look == Look::Gnome && !self.framed_by_system, |bar| {
                bar.child(self.gnome_close(cx))
            })
            .into_any_element()
    }

    fn sidebar_button(&self, dot: Option<Rgba>, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        div()
            .id("sidebar-button")
            .relative()
            .size(px(28.0))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(p.radius_control))
            .cursor_pointer()
            .hover(move |style| style.bg(p.card_hover))
            .active(move |style| style.bg(p.selected))
            .stays_put()
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_sidebar(cx)))
            .child(icon(Icon::Sidebar, 17.0, p.muted))
            .children(dot.map(|color| {
                div()
                    .absolute()
                    .top(px(3.0))
                    .right(px(2.0))
                    .size(px(8.0))
                    .rounded_full()
                    .border_1()
                    .border_color(p.content)
                    .bg(color)
            }))
            .into_any_element()
    }

    /// Saved, so the window opens with the sidebar as it was left.
    pub(super) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        // The device menu hangs from the switcher, which is going away or coming back.
        self.menu = None;
        #[cfg(debug_assertions)]
        super::scene::sidebar_by_hand();
        if self.narrow {
            self.peek = match self.peek {
                Some(_) => None,
                None => Some((self.page, self.tab)),
            };
            cx.notify();
            return;
        }
        let settings = matches!(self.kind, super::Kind::Settings(_));
        self.model.update(cx, |model, cx| {
            let mut prefs = model.prefs;
            let shown = if settings {
                &mut prefs.settings_sidebar
            } else {
                &mut prefs.sidebar
            };
            *shown = !*shown;
            model.set_prefs(prefs, cx);
        });
    }

    /// Tabs or a segmented control in the look's manner; the highlight slides to the chosen
    /// tab and takes its width, and `fill` spans that width.
    pub(super) fn tabs<T: Copy + 'static>(
        &self,
        id: &'static str,
        style: Tabs,
        fill: Option<f32>,
        choices: Vec<Choice<T>>,
        cx: &mut Context<Self>,
        pick: impl Fn(&mut Self, T, &mut Context<Self>) + Copy + 'static,
    ) -> AnyElement {
        let p = self.palette;
        let gap = match style {
            Tabs::Capsule => 2.0,
            Tabs::Underline => 4.0,
        };
        // Measured in the chosen tab's weight for every tab, so choosing one never
        // changes its width.
        let texts: Vec<f32> = choices
            .iter()
            .map(|choice| self.text_width(&choice.label, TAB_FONT, FontWeight::SEMIBOLD))
            .collect();
        let padding = match (fill, style) {
            (Some(total), Tabs::Capsule) => {
                let room = total - CAPSULE_FRAME - gap * (texts.len() as f32 - 1.0);
                ((room - texts.iter().sum::<f32>()) / (2.0 * texts.len() as f32))
                    .max(TAB_PADDING_TIGHTEST)
            }
            _ => TAB_PADDING,
        };
        let widths: Vec<f32> = texts
            .iter()
            .map(|text| (text + 2.0 * padding).floor())
            .collect();
        let lefts: Vec<f32> = widths
            .iter()
            .scan(0.0, |x, width| {
                let left = *x;
                *x += width + gap;
                Some(left)
            })
            .collect();
        let chosen = choices
            .iter()
            .position(|choice| choice.selected)
            .unwrap_or(0);
        let x = self.follow((id, 0), lefts[chosen], &SLIDE);
        let width = self.follow((id, 1), widths[chosen], &SLIDE);
        let selected_text = match style {
            Tabs::Capsule => p.segment_text,
            Tabs::Underline => p.text,
        };
        let inner_radius = (p.radius_group - 3.0).max(3.0);
        let items = choices.into_iter().enumerate().map(|(index, choice)| {
            let value = choice.value;
            div()
                .tagged((id, index))
                .flex_none()
                .w(px(widths[index]))
                .h(px(TAB_HEIGHT))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(TAB_FONT))
                .cursor_pointer()
                .stays_put()
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| pick(this, value, cx)))
                .map(|item| {
                    if choice.selected {
                        item.text_color(selected_text)
                            .font_weight(FontWeight::SEMIBOLD)
                    } else {
                        item.text_color(p.muted)
                            .hover(move |style| style.text_color(p.text))
                    }
                })
                .child(choice.label)
        });
        let highlight = match style {
            Tabs::Capsule => div()
                .absolute()
                .top_0()
                .left(px(x))
                .w(px(width))
                .h(px(TAB_HEIGHT))
                .rounded(px(inner_radius))
                .bg(p.segment)
                .when(!p.dark, |pill| pill.shadow_sm()),
            Tabs::Underline => div()
                .absolute()
                .bottom(px(-4.0))
                .left(px(x + width / 2.0 - 8.0))
                .w(px(16.0))
                .h(px(3.0))
                .rounded(px(1.5))
                .bg(p.accent),
        };
        let row = div()
            .relative()
            .flex()
            .gap(px(gap))
            .child(highlight)
            .children(items);
        match style {
            Tabs::Capsule => div()
                .flex_none()
                .p(px(3.0))
                .rounded(px(p.radius_group))
                .bg(p.control)
                .border_1()
                .border_color(p.control_border)
                .child(row)
                .into_any_element(),
            Tabs::Underline => div().flex_none().pb(px(4.0)).child(row).into_any_element(),
        }
    }

    /// The panel over the window, `shown` of the way in: it fades and rises into place.
    pub(super) fn overlay(
        &self,
        overlay: Overlay,
        shown: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let panel = match overlay {
            Overlay::None => div().into_any_element(),
            Overlay::AddDevice => self.add_device_sheet(cx),
            Overlay::Feel => self.feel_sheet(cx),
            Overlay::WhatsNew => self.whats_new_popup(cx),
            Overlay::MouseMemory(mode) => self.memory_sheet(mode, cx),
            Overlay::Report => self.report_sheet(cx),
        };
        let lift = if motion::reduced() {
            0.0
        } else {
            (1.0 - shown) * 10.0
        };
        div()
            .id("overlay")
            .occlude()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(if p.dark { 0x00000080 } else { 0x00000038 }))
            .when(overlay == Overlay::WhatsNew, |layer| {
                layer.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.close_whats_new(cx)),
                )
            })
            .opacity(shown)
            .p(px(if self.window_height < SHORT {
                8.0
            } else {
                16.0
            }))
            .child(
                div()
                    .id("overlay-sheet")
                    .relative()
                    .top(px(lift))
                    .max_w_full()
                    .max_h_full()
                    .overflow_y_scroll()
                    .child(panel),
            )
            .into_any_element()
    }

    /// Asks before Musubi changes a mouse's own memory, saying what it costs.
    fn memory_sheet(&self, mode: Mode, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let mouse = self.model.read(cx).current().name.clone();
        self.panel()
            .w(px(440.0))
            .child(
                div()
                    .text_size(px(17.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(l.fill(msg::MEMORY_ASK_TITLE, &[&mouse])),
            )
            .child(
                div()
                    .text_size(px(13.0))
                    .line_height(px(19.0))
                    .text_color(p.muted)
                    .child(l.t(msg::FOR_MUSUBI_TO_GET_THIS_BUTTON_9854)),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.0))
                    .child(
                        self.quiet_button("memory-cancel", l.t(msg::CANCEL))
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.set_overlay(Overlay::None, cx);
                            })),
                    )
                    .child(
                        self.accent_button("memory-allow", l.t(msg::CHANGE_THE_MEMORY), true)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.allow_mouse_memory(mode, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    /// A sheet over the window: no wider than the window, and closer set in a short one.
    pub(super) fn panel(&self) -> gpui::Div {
        let p = self.palette;
        let short = self.window_height < SHORT;
        let (gap, padding) = if short { (10.0, 14.0) } else { (20.0, 24.0) };
        div()
            .w(px(600.0))
            .max_w_full()
            .flex()
            .flex_col()
            .gap(px(gap))
            .p(px(padding))
            .rounded(px(p.radius_card + 4.0))
            .bg(super::buttons::float(p))
            .border_1()
            .border_color(p.border)
            .shadow_lg()
            .text_color(p.text)
    }

    pub(super) fn done_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        div()
            .tagged("done")
            .px(px(18.0))
            .py(px(7.0))
            .rounded(px(if p.look == Look::Mac {
                999.0
            } else {
                p.radius_control
            }))
            .bg(p.accent)
            .text_color(p.on_accent)
            .text_size(px(13.0))
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .hover(|style| style.opacity(0.92))
            .active(|style| style.opacity(0.8))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.set_overlay(Overlay::None, cx);
            }))
            .child(self.lang.t(msg::DONE))
            .into_any_element()
    }

    fn panel_header(&self, title: SharedString) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(px(12.0))
            .child(img(self.icon.clone()).size(px(32.0)))
            .child(
                div()
                    .text_size(px(20.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .into_any_element()
    }

    fn add_device_sheet(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let (art, space) = if self.window_height < SHORT {
            (32.0, 8.0)
        } else {
            (44.0, 12.0)
        };
        self.panel()
            .id("add-device")
            .child(self.panel_header(l.t(msg::ADD_A_DEVICE).into()))
            .child(
                div()
                    .text_size(px(14.0))
                    .text_color(p.muted)
                    .child(l.t(msg::MUSUBI_FINDS_SUPPORTED_DEVICES_BY_ITSELF_08AC)),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.muted)
                    .child(l.t(msg::WORKS_TODAY)),
            )
            .children(
                [
                    (
                        crate::layout::Picture::ProArt,
                        "ASUS ProArt Mouse MD301",
                        SharedString::from(l.t(msg::OVER_ITS_RECEIVER_OR_A_CABLE)),
                    ),
                    (
                        crate::layout::Picture::of("Logitech:MX Master 3S"),
                        "Logitech MX Master 3S",
                        SharedString::from(l.t(msg::OVER_A_LOGI_BOLT_RECEIVER)),
                    ),
                    (
                        crate::layout::Picture::of(musubi_devices::ANY_MOUSE),
                        l.t(msg::ANY_MOUSE),
                        l.fill(
                            msg::ITS_EXTRA_BUTTONS_THROUGH_SYSTEM,
                            &[&crate::i18n::system_name()],
                        )
                        .into(),
                    ),
                ]
                .into_iter()
                .map(|(picture, name, detail)| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(14.0))
                        .p(px(space))
                        .rounded(px(p.radius_card))
                        .bg(p.canvas)
                        .border_1()
                        .border_color(p.border)
                        .child(self.thumbnail(picture, art))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(div().text_size(px(14.0)).child(name))
                                .child(div().text_size(px(12.0)).text_color(p.muted).child(detail)),
                        )
                }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.0))
                            .text_color(p.muted)
                            .child(l.t(msg::MORE_MICE_AND_KEYBOARDS_ARE_ON_THEIR_WAY)),
                    )
                    .child(self.done_button(cx)),
            )
            .into_any_element()
    }
}
