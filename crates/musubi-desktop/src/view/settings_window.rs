//! Settings, in a window of its own: its sections listed on the left and the chosen one's
//! rows on the right, each change applied as it is made (DESIGN.md, Components).

use gpui::{
    AnyElement, ClickEvent, Context, FontWeight, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, canvas,
    div, prelude::FluentBuilder as _, px,
};

use super::{
    MusubiWindow,
    frame::TitleBar as _,
    frame::{self, Choice, MAC_BUTTONS_HEIGHT},
    plan,
    shell::{Edge, Menu},
    teleport::Seat,
};
use crate::{
    assets::{Icon, icon},
    i18n::{Lang, Language, msg},
    login::{AtLogin, Unavailable},
    prefs::{Look, Prefs, Theme},
};

/// The window as it opens, and its least size, in points: About and updates fits without
/// scrolling, and the Windows look's title bar keeps its buttons.
pub(crate) const SETTINGS_SIZE: (f32, f32) = (760.0, 560.0);
pub(crate) const SETTINGS_LEAST: (f32, f32) = (460.0, 400.0);
/// The narrowest Settings window its list of sections sits beside the page in; narrower, it
/// comes over the page when asked for.
const LIST_FITS: f32 = 600.0;
const LIST: f32 = 200.0;
const LIST_ROW: f32 = 30.0;
/// Rows keep their words and controls this far inside a card.
const CARD_PADDING: f32 = 16.0;
const CARD_MAX: f32 = 660.0;
/// A described row's least height (DESIGN.md, Layout: row-described).
const ROW_DESCRIBED: f32 = 60.0;
const ROW_PLAIN: f32 = 48.0;
const CHOICES_WIDTH: f32 = 220.0;
/// A keycap's least width and its height, as large as the row's text allows.
const KEYCAP: f32 = 22.0;
const KEYCAP_RADIUS: f32 = 5.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    General,
    Appearance,
    Shortcuts,
    Permissions,
    About,
}

impl Section {
    /// The sections this system has: only macOS asks the person for a permission.
    pub(super) const SHOWN: &[Section] = if cfg!(target_os = "macos") {
        &[
            Section::General,
            Section::Appearance,
            Section::Shortcuts,
            Section::Permissions,
            Section::About,
        ]
    } else {
        &[
            Section::General,
            Section::Appearance,
            Section::Shortcuts,
            Section::About,
        ]
    };

    fn title(self, l: Lang) -> &'static str {
        l.t(match self {
            Section::General => msg::SETTINGS_GENERAL,
            Section::Appearance => msg::SETTINGS_APPEARANCE,
            Section::Shortcuts => msg::SETTINGS_SHORTCUTS,
            Section::Permissions => msg::SETTINGS_PERMISSIONS,
            Section::About => msg::SETTINGS_ABOUT,
        })
    }

    fn icon(self) -> Icon {
        match self {
            Section::General => Icon::Settings,
            Section::Appearance => Icon::Contrast,
            Section::Shortcuts => Icon::Command,
            Section::Permissions => Icon::Keyboard,
            Section::About => Icon::Info,
        }
    }

    /// A section by the name a scene gives it.
    #[cfg(debug_assertions)]
    pub(crate) fn named(name: &str) -> Option<Self> {
        Some(match name {
            "general" => Section::General,
            "appearance" => Section::Appearance,
            "shortcuts" => Section::Shortcuts,
            "permissions" => Section::Permissions,
            "about" => Section::About,
            _ => return None,
        })
    }
}

impl MusubiWindow {
    pub(crate) fn show_section(&mut self, section: Section, cx: &mut Context<Self>) {
        self.section = section;
        self.menu = None;
        self.peek = None;
        cx.notify();
    }

    pub(super) fn settings_window(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let prefs = self.model.read(cx).prefs;
        #[cfg(debug_assertions)]
        let prefs = super::scene::prefs(prefs);
        let spoken = self.lang;
        self.restyle(&prefs, window, cx);
        if self.lang != spoken {
            window.set_window_title(self.lang.t(msg::SETTINGS));
        }
        self.text_system = Some(window.text_system().clone());
        self.default_font = window.text_style().font_family;
        self.window_height = window.viewport_size().height.as_f32();
        #[cfg(debug_assertions)]
        self.play_settings_scene();
        if self.model.read(cx).update_waiting() {
            // Seen here, so the sidebar stops pointing at it; not while drawing the model.
            let model = self.model.clone();
            cx.defer(move |cx| model.update(cx, |model, cx| model.saw_update(cx)));
        }
        let p = self.palette;
        let l = self.lang;
        let section = Some(self.section)
            .filter(|section| Section::SHOWN.contains(section))
            .unwrap_or_default();
        let seat = if self.overlay == super::Overlay::WhatsNew {
            Seat::WhatsNew
        } else if section == Section::About {
            Seat::Home
        } else {
            Seat::Away
        };
        self.send_onigiri(seat, window);
        let held = seat != Seat::Away;
        if self.model.read(cx).onigiri_in_settings != held {
            let model = self.model.clone();
            // Not while drawing the model.
            cx.defer(move |cx| {
                model.update(cx, |model, cx| model.hold_onigiri_in_settings(held, cx))
            });
        }
        let body = match section {
            Section::General => self.general(cx),
            Section::Appearance => self.appearance(&prefs, cx),
            Section::Shortcuts => self.shortcuts(),
            Section::Permissions => self.permissions(cx),
            Section::About => self.about_updates(&prefs, cx),
        };
        self.narrow = window.viewport_size().width.as_f32() < LIST_FITS;
        if !self.narrow {
            self.peek = None;
        }
        let listed = self.follow(
            ("sidebar", 0),
            if prefs.settings_sidebar && !self.narrow {
                1.0
            } else {
                0.0
            },
            &frame::SLIDE,
        );
        let windows = p.look == Look::Windows;
        let sidebar_button = frame::SidebarButton {
            start: plan::toolbar_start(self.window_buttons_end(window), LIST * listed),
            dot: None,
            onigiri: false,
        };
        let column = div()
            .w_full()
            .max_w(px(CARD_MAX))
            .px(px(16.0))
            .pt(px(24.0))
            .pb(px(32.0))
            .child(body);
        // Flat on macOS, as the system's own settings are; the other looks keep the panel
        // their main window has.
        let content = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(p.content)
            .when(windows && listed > 0.0, |content| {
                content
                    .rounded_tl(px(p.radius_card))
                    .border_l_1()
                    .border_t_1()
                    .border_color(p.border)
            })
            .child(self.toolbar(
                section.title(l),
                None,
                (!windows).then_some(sidebar_button),
                cx,
            ))
            .child(div().flex_1().min_h_0().child(self.settings_scroll.area(
                "settings-section",
                p,
                div().w_full().flex().justify_center().child(column),
            )));
        let font = self.font.as_ref().and_then(|(_, font)| font.clone());
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.window)
            .text_color(p.text)
            .when_some(font, |root, font| root.font_family(font))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .children(self.chrome(l.t(msg::SETTINGS), windows.then_some(sidebar_button), cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .flex()
                    .when(listed > 0.0, |row| {
                        row.child(self.section_list(section, LIST * listed, cx))
                    })
                    .child(content)
                    .children(self.peeking_list(section, cx)),
            )
            .when_some(self.menu, |root, menu| {
                root.children(self.choice_menu(menu, cx))
            })
            .children(self.overlay_layer(cx))
            .children(self.onigiri_trip())
            .into_any_element()
    }

    /// The list of sections over the page, in a narrow window.
    fn peeking_list(&self, section: Section, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.over_the_page(LIST, cx, |this, cx| this.section_list(section, LIST, cx))
    }

    /// Drops open the menu a scene's `menu=` names, once.
    #[cfg(debug_assertions)]
    fn play_settings_scene(&mut self) {
        if self.scene_played {
            return;
        }
        self.scene_played = true;
        self.menu = match super::scene::get("menu").as_deref() {
            Some("language") => Some(Menu::Language),
            _ => None,
        };
    }

    /// The sections, as the system's own settings list theirs, `width` of them showing as the
    /// list slides in or out.
    fn section_list(&self, current: Section, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let top = div()
            .flex_none()
            .when(p.look == Look::Mac, |top| {
                top.h(px(MAC_BUTTONS_HEIGHT))
                    .px(px(18.0))
                    .flex()
                    .items_center()
                    .drags_window()
                    .when(
                        !cfg!(target_os = "macos") && !self.framed_by_system,
                        |top| top.child(self.drawn_traffic_lights(cx)),
                    )
            })
            .when(p.look == Look::Gnome, |top| {
                top.h(px(plan::TOOLBAR))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(14.0))
                    .font_weight(FontWeight::BOLD)
                    .drags_window()
                    .child(l.t(msg::SETTINGS))
            })
            .when(matches!(p.look, Look::Windows | Look::Kde), |top| {
                top.h(px(8.0))
            });
        let rows = Section::SHOWN.iter().map(|&section| {
            let selected = section == current;
            div()
                .id(("settings-section", section as usize))
                .relative()
                .flex()
                .items_center()
                .gap(px(10.0))
                .h(px(LIST_ROW))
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
                    this.show_section(section, cx);
                }))
                .child(icon(
                    section.icon(),
                    16.0,
                    if selected { p.accent } else { p.muted },
                ))
                .child(div().min_w_0().truncate().child(section.title(l)))
        });
        let list = div()
            .w(px(LIST))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .child(top)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .px(px(8.0))
                    .children(rows),
            );
        div()
            .debug_selector(|| "settings-list".to_owned())
            .w(px(width))
            .flex_none()
            .h_full()
            .overflow_hidden()
            .bg(p.sidebar)
            .when(p.look != Look::Windows, |slot| {
                slot.border_r_1().border_color(p.border)
            })
            .child(list)
            .into_any_element()
    }

    /// Opening at login, the menu-bar icon, the mice's pictures, and the way out.
    fn general(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = self.lang;
        let (at_login, menu_bar, pictures) = {
            let model = self.model.read(cx);
            (
                model.open_at_login,
                model.prefs.menu_bar,
                model.prefs.download_pictures,
            )
        };
        let shown_in = if cfg!(target_os = "macos") {
            msg::SHOW_IN_MENU_BAR
        } else {
            msg::SHOW_IN_TRAY
        };
        self.settings_card(vec![
            self.open_at_login(at_login, cx),
            self.setting_row(
                l.t(shown_in),
                Some(l.t(msg::SHOW_IN_MENU_BAR_DETAIL).into()),
                self.switch_knob(
                    "menu-bar",
                    menu_bar,
                    cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.change_prefs(|prefs| prefs.menu_bar = !menu_bar, cx);
                    }),
                ),
            ),
            self.setting_row(
                l.t(msg::DOWNLOAD_PICTURES),
                Some(l.t(msg::DOWNLOAD_PICTURES_DETAIL).into()),
                self.switch_knob(
                    "download-pictures",
                    pictures,
                    cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.change_prefs(|prefs| prefs.download_pictures = !pictures, cx);
                    }),
                ),
            ),
            self.setting_row(
                l.t(msg::MOUSE_MEMORY),
                Some(self.memory_detail(cx)),
                self.quiet_button("restore-mice", l.t(msg::RESTORE_THE_MICE))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.model
                            .update(cx, |model, cx| model.restore_every_memory(cx));
                    }))
                    .into_any_element(),
            ),
            self.setting_row(
                l.t(msg::WELCOME_AGAIN),
                Some(l.t(msg::WELCOME_AGAIN_DETAIL).into()),
                self.quiet_button("welcome-again", l.t(msg::PLAY_THEM_AGAIN))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.welcome_again(window, cx);
                    }))
                    .into_any_element(),
            ),
            self.setting_row(
                l.t(msg::CLOSING_KEEPS_WORKING),
                Some(l.t(msg::CLOSING_KEEPS_WORKING_DETAIL).into()),
                self.quiet_button("quit", l.t(msg::QUIT_MUSUBI))
                    .on_click(|_: &ClickEvent, _, cx| cx.quit())
                    .into_any_element(),
            ),
        ])
    }

    /// Closes Musubi's windows and opens the main one as on the first day, the opening first.
    fn welcome_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let model = self.model.clone();
        model.update(cx, |model, cx| model.welcome_again(cx));
        let main = model.read(cx).window;
        window.remove_window();
        cx.defer(move |cx| {
            if let Some(main) = main {
                let _ = main.update(cx, |_, window, _| window.remove_window());
            }
            model.update(cx, |model, _| model.window = None);
            crate::open_window(cx);
        });
    }

    /// What restoring the mice's memory does, and what each connected mouse holds now that
    /// it would give back, by the names the mice report.
    fn memory_detail(&self, cx: &Context<Self>) -> SharedString {
        let l = self.lang;
        let held: Vec<String> = self
            .model
            .read(cx)
            .devices
            .iter()
            .filter(|entry| entry.connected)
            .filter_map(|entry| {
                let info = &entry.info;
                let what: Vec<String> = info
                    .controls
                    .iter()
                    .filter(|control| info.memory.written & control.bit != 0)
                    .map(|control| l.name(control.name).to_string())
                    .chain(
                        info.limits
                            .as_ref()
                            .filter(|limits| !limits.remappable.is_empty())
                            .map(|_| l.t(msg::MEMORY_EVERY_BUTTON).to_owned()),
                    )
                    .collect();
                (!what.is_empty())
                    .then(|| l.fill(msg::MEMORY_HOLDS, &[&info.name, &what.join(", ")]))
            })
            .collect();
        let held = if held.is_empty() {
            l.t(msg::MEMORY_NOTHING).to_owned()
        } else {
            held.join("\n")
        };
        format!(
            "{}\n{held}",
            l.t(msg::PUTS_BACK_WHAT_MUSUBI_CHANGED_IN_B879)
        )
        .into()
    }

    /// The switch, and on macOS what keeps it from working: a copy that cannot open at login,
    /// or the system holding it back until the person allows it in Login Items.
    fn open_at_login(&self, at_login: AtLogin, cx: &mut Context<Self>) -> AnyElement {
        let l = self.lang;
        let detail = match at_login {
            AtLogin::Off | AtLogin::On => msg::OPEN_AT_LOGIN_DETAIL,
            AtLogin::NeedsApproval => msg::OPEN_AT_LOGIN_NEEDS_APPROVAL,
            AtLogin::Unavailable(Unavailable::NotAnApp) => msg::OPEN_AT_LOGIN_INSTALLED_ONLY,
            AtLogin::Unavailable(Unavailable::TemporaryCopy) => msg::OPEN_AT_LOGIN_MOVE_FIRST,
        };
        let on = at_login.on();
        let switch = if matches!(at_login, AtLogin::Unavailable(_)) {
            div()
                .flex_none()
                .opacity(0.4)
                .child(self.knob("open-at-login", false))
                .into_any_element()
        } else {
            self.switch_knob(
                "open-at-login",
                on,
                cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.model
                        .update(cx, |model, cx| model.set_open_at_login(!on, cx));
                }),
            )
        };
        let control = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .when(at_login == AtLogin::NeedsApproval, |control| {
                control.child(
                    self.quiet_button("login-items", l.t(msg::OPEN_LOGIN_ITEMS))
                        .on_click(|_: &ClickEvent, _, _| crate::login::open_login_items()),
                )
            })
            .child(switch);
        self.setting_row(l.t(msg::OPEN_AT_LOGIN), Some(l.t(detail).into()), control)
    }

    /// Language is a menu, not segments (DESIGN.md, Components, Settings).
    fn appearance(&self, prefs: &Prefs, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let themes = Theme::ALL
            .into_iter()
            .map(|theme| Choice {
                label: l.name(theme.label()).into(),
                value: theme,
                selected: theme == prefs.theme,
            })
            .collect();
        self.settings_card(vec![
            self.setting_row(
                l.t(msg::THEME),
                None,
                self.tabs("theme", p.tabs, None, themes, cx, |this, theme, cx| {
                    this.change_prefs(|prefs| prefs.theme = theme, cx);
                }),
            ),
            self.setting_row(
                l.t(msg::LANGUAGE),
                Some(l.t(msg::THE_LANGUAGE_OF_THE_WINDOW_AND_THE_MENU).into()),
                self.pop_button(
                    "language",
                    language_name(l, prefs.language),
                    Menu::Language,
                    cx,
                ),
            ),
        ])
    }

    /// Musubi's own keyboard shortcuts, each with its keys as keycaps.
    fn shortcuts(&self) -> AnyElement {
        let l = self.lang;
        self.settings_card(
            super::SHORTCUTS
                .iter()
                .map(|shortcut| self.setting_row(l.t(shortcut.name), None, self.keycaps(shortcut)))
                .collect(),
        )
    }

    /// A shortcut's keys, a cap each: macOS sets them side by side in its menus' order (⌃ before
    /// ⌘), and the other systems join them with a plus.
    fn keycaps(&self, shortcut: &super::Shortcut) -> AnyElement {
        let p = self.palette;
        let cap = |label: SharedString| {
            div()
                .min_w(px(KEYCAP))
                .h(px(KEYCAP))
                .px(px(6.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(KEYCAP_RADIUS))
                .bg(p.control)
                .border_1()
                .border_b_2()
                .border_color(p.control_border)
                .text_size(px(12.0))
                .child(label)
        };
        let mac = cfg!(target_os = "macos");
        let keys = [
            (mac && shortcut.control).then(|| SharedString::from("⌃")),
            Some(SharedString::from(if mac { "⌘" } else { "Ctrl" })),
            Some(SharedString::from(shortcut.key.to_uppercase())),
        ];
        let mut caps = div().flex().items_center().gap(px(4.0)).text_color(p.text);
        for (index, key) in keys.into_iter().flatten().enumerate() {
            if index > 0 && !mac {
                caps = caps.child(div().text_size(px(12.0)).text_color(p.muted).child("+"));
            }
            caps = caps.child(cap(key));
        }
        caps.into_any_element()
    }

    /// What macOS must allow; Musubi opens only its mice's vendor channels, which ask for no
    /// Input Monitoring, and its event taps come under pressing keys.
    fn permissions(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let (allowed, _) = self.access(cx);
        let state = if allowed {
            div()
                .flex()
                .items_center()
                .gap(px(7.0))
                .text_size(px(12.5))
                .text_color(p.muted)
                .child(div().size(px(7.0)).flex_none().rounded_full().bg(p.ok))
                .child(l.t(msg::ALLOWED))
                .into_any_element()
        } else {
            self.quiet_button("permissions-allow", l.t(msg::ALLOW_IN_SYSTEM_SETTINGS))
                .on_click(cx.listener(|_, _: &ClickEvent, _, cx| crate::allow_keys(cx)))
                .into_any_element()
        };
        self.settings_card(vec![self.setting_row(
            l.t(msg::PRESS_KEYS),
            Some(l.t(msg::PRESS_KEYS_DETAIL).into()),
            state,
        )])
    }

    /// A row of a Settings card: its words on the text rail and its control on the control
    /// rail.
    pub(super) fn setting_row(
        &self,
        title: impl Into<SharedString>,
        description: Option<SharedString>,
        control: impl IntoElement,
    ) -> AnyElement {
        let p = self.palette;
        let described = description.is_some();
        div()
            .flex()
            .items_center()
            .gap(px(16.0))
            .min_h(px(if described { ROW_DESCRIBED } else { ROW_PLAIN }))
            .px(px(CARD_PADDING))
            .py(px(10.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .line_height(px(17.5))
                            .child(title.into()),
                    )
                    .children(description.map(|description| {
                        div()
                            .text_size(px(12.0))
                            .line_height(px(16.0))
                            .text_color(p.muted)
                            .child(description)
                    })),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(control),
            )
            .into_any_element()
    }

    /// Rows on a card, a hairline between each two; light cards get an edge, since their
    /// fill barely parts from the panel (DESIGN.md, Colors).
    pub(super) fn settings_card(&self, rows: Vec<AnyElement>) -> AnyElement {
        let p = self.palette;
        let mut card = div()
            .flex()
            .flex_col()
            .rounded(px(p.radius_card))
            .bg(p.card)
            .when(!p.dark, |card| card.border_1().border_color(p.border));
        for (index, row) in rows.into_iter().enumerate() {
            if index > 0 {
                card = card.child(div().mx(px(CARD_PADDING)).h(px(1.0)).bg(p.border));
            }
            card = card.child(row);
        }
        card.into_any_element()
    }

    /// A button showing the choice made, which drops a menu of the others.
    fn pop_button(
        &self,
        id: &'static str,
        label: &'static str,
        menu: Menu,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let anchors = self.menu_anchors.clone();
        let open = self.menu == Some(menu);
        div()
            .id(id)
            .relative()
            .flex()
            .items_center()
            .gap(px(8.0))
            .h(px(28.0))
            .pl(px(10.0))
            .pr(px(6.0))
            .rounded(px(p.radius_control))
            .bg(if open { p.card_hover } else { p.control })
            .border_1()
            .border_color(p.control_border)
            .text_size(px(13.0))
            .cursor_pointer()
            .hover(move |style| style.bg(p.card_hover))
            .child(
                canvas(
                    move |bounds, _, _| {
                        anchors.borrow_mut().insert(id, bounds);
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.toggle_menu(menu, cx);
                cx.notify();
            }))
            .child(label)
            .child(icon(Icon::UpDown, 12.0, p.muted))
            .into_any_element()
    }

    /// Language's menu, dropped from its button; `None` for the main window's menus.
    pub(super) fn choice_menu(&self, menu: Menu, cx: &mut Context<Self>) -> Option<AnyElement> {
        let l = self.lang;
        let shown = self.model.read(cx).prefs;
        #[cfg(debug_assertions)]
        let shown = super::scene::prefs(shown);
        let (anchor, choices): (&str, Vec<(&'static str, bool, Language)>) = match menu {
            Menu::Language => (
                "language",
                Language::all()
                    .into_iter()
                    .map(|language| {
                        (
                            language_name(l, language),
                            language == shown.language,
                            language,
                        )
                    })
                    .collect(),
            ),
            Menu::Devices | Menu::Profiles => return None,
        };
        let p = self.palette;
        let items = choices
            .into_iter()
            .enumerate()
            .map(|(index, (label, chosen, pick))| {
                let lead = if chosen {
                    icon(Icon::Check, 13.0, p.accent).into_any_element()
                } else {
                    div().size(px(13.0)).into_any_element()
                };
                self.menu_row((anchor, index), lead, label.into(), None, false)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.menu = None;
                        this.change_prefs(|prefs| prefs.language = pick, cx);
                    }))
                    .into_any_element()
            })
            .collect();
        let at = self.menu_anchors.borrow().get(anchor).copied();
        let top = at.map_or(plan::TOOLBAR, |at| f32::from(at.bottom()) + 4.0);
        let left = at.map_or(LIST, |at| {
            (f32::from(at.right()) - CHOICES_WIDTH).max(CARD_PADDING)
        });
        Some(self.floating_menu(menu, CHOICES_WIDTH, top, Edge::Left(left), items, cx))
    }

    fn change_prefs(&mut self, change: impl FnOnce(&mut Prefs), cx: &mut Context<Self>) {
        self.model.update(cx, |model, cx| {
            let mut prefs = model.prefs;
            change(&mut prefs);
            model.set_prefs(prefs, cx);
        });
    }
}

fn language_name(l: Lang, language: Language) -> &'static str {
    language.label().unwrap_or(l.t(msg::SYSTEM))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_system_lists_general_first_and_about_last() {
        let shown = Section::SHOWN;
        assert_eq!(shown.first(), Some(&Section::General));
        assert_eq!(shown.last(), Some(&Section::About));
        assert_eq!(
            shown[1..3],
            [Section::Appearance, Section::Shortcuts],
            "shortcuts after the look"
        );
        assert_eq!(
            shown.contains(&Section::Permissions),
            cfg!(target_os = "macos"),
            "only macOS asks for a permission"
        );
    }
}
