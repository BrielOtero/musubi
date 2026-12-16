//! Profiles for apps: the whole mouse works differently while one of a profile's apps is in
//! front. A profile keeps only what it changes; every other control works as in every app.

use std::sync::Arc;

use gpui::{
    AnyElement, ClickEvent, Context, Div, ElementId, FontWeight, Image, ImageFormat,
    InteractiveElement as _, IntoElement, Keystroke, ParentElement as _, Stateful,
    StatefulInteractiveElement as _, Styled as _, div, img, prelude::FluentBuilder as _, px,
};
use musubi_core::{App, AppProfile, InApp};

use super::{MusubiWindow, note};
use crate::{
    assets::{Icon, icon},
    i18n::msg,
};

/// The line over the mouse saying which profile it shows, in pixels.
pub(super) const SUMMARY_HEIGHT: f32 = 38.0;
/// App icons are drawn at this size, read at twice it for sharp screens.
const ICON: f32 = 16.0;
/// Apps listed at once while searching; typing narrows the rest down.
const LISTED: usize = 48;

/// The list of apps to add, open under the title row.
pub(super) struct AppPicker {
    running: Vec<App>,
    /// Read off the main thread when the list opens; `None` until then.
    installed: Option<Vec<App>>,
    query: String,
    /// The profile the app joins, by its key; `None` makes the app a profile of its own.
    into: Option<String>,
}

impl MusubiWindow {
    pub(super) fn pick_app(&mut self, app: Option<App>, cx: &mut Context<Self>) {
        self.app = app;
        self.app_picker = None;
        self.renaming = None;
        self.removing = false;
        self.pending_mode = None;
        cx.notify();
    }

    /// Opens the list of apps, reading them off the main thread: the running ones first,
    /// then the installed ones, which take longer.
    pub(super) fn open_picker(&mut self, into: Option<String>, cx: &mut Context<Self>) {
        self.renaming = None;
        self.app_picker = Some(AppPicker {
            running: Vec::new(),
            installed: None,
            query: String::new(),
            into,
        });
        cx.spawn(async move |this, cx| {
            let running = cx
                .background_executor()
                .spawn(async { musubi_platform::running_apps() })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(picker) = this.app_picker.as_mut() {
                    picker.running = running;
                    cx.notify();
                }
            });
            let installed = cx
                .background_executor()
                .spawn(async { musubi_platform::installed_apps() })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(picker) = this.app_picker.as_mut() {
                    picker.installed = Some(installed);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn take_app(&mut self, app: App, cx: &mut Context<Self>) {
        let into = self
            .app_picker
            .as_ref()
            .and_then(|picker| picker.into.clone());
        match into {
            Some(profile) => {
                self.model
                    .update(cx, |model, cx| model.add_to(&profile, &app, cx));
                self.app_picker = None;
                cx.notify();
            }
            None => {
                self.model.update(cx, |model, cx| model.add_app(&app, cx));
                self.pick_app(Some(app), cx);
            }
        }
    }

    /// The apps offered: running ones first, then installed, without those some profile
    /// has, narrowed by what was typed.
    fn offered(&self, picker: &AppPicker, cx: &Context<Self>) -> Vec<App> {
        let taken: Vec<App> = self
            .model
            .read(cx)
            .apps()
            .iter()
            .flat_map(AppProfile::members)
            .collect();
        let query = picker.query.to_lowercase();
        let mut offered: Vec<App> = Vec::new();
        for app in picker
            .running
            .iter()
            .chain(picker.installed.iter().flatten())
        {
            if app.name == "Musubi"
                || taken.iter().any(|member| member.is(app))
                || offered.iter().any(|listed| listed.is(app))
                || !app.name.to_lowercase().contains(&query)
            {
                continue;
            }
            offered.push(app.clone());
        }
        offered
    }

    /// Typing while the list is open searches it: Enter takes the first app, Escape closes.
    pub(super) fn picker_key(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) -> bool {
        if self.app_picker.is_none() {
            return false;
        }
        match keystroke.key.as_str() {
            "escape" => self.app_picker = None,
            "enter" => {
                let first = self
                    .app_picker
                    .as_ref()
                    .and_then(|picker| self.offered(picker, cx).into_iter().next());
                if let Some(app) = first {
                    self.take_app(app, cx);
                    return true;
                }
            }
            "backspace" => {
                if let Some(picker) = self.app_picker.as_mut() {
                    picker.query.pop();
                }
            }
            _ => {
                let plain = !keystroke.modifiers.platform && !keystroke.modifiers.control;
                if let (Some(typed), Some(picker)) = (
                    keystroke.key_char.as_ref().filter(|_| plain),
                    self.app_picker.as_mut(),
                ) {
                    picker.query.push_str(typed);
                }
            }
        }
        cx.notify();
        true
    }

    /// Typing while renaming a profile: Enter keeps the name, Escape leaves it as it was.
    pub(super) fn rename_key(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(name) = self.renaming.as_mut() else {
            return false;
        };
        match keystroke.key.as_str() {
            "escape" => self.renaming = None,
            "enter" => {
                let name = std::mem::take(name);
                self.renaming = None;
                if let Some(app) = &self.app {
                    let profile = app.path.clone();
                    self.model
                        .update(cx, |model, cx| model.rename(&profile, &name, cx));
                }
            }
            "backspace" => {
                name.pop();
            }
            _ => {
                let plain = !keystroke.modifiers.platform && !keystroke.modifiers.control;
                if let Some(typed) = keystroke.key_char.as_ref().filter(|_| plain) {
                    name.push_str(typed);
                }
            }
        }
        cx.notify();
        true
    }

    /// An app's icon once it is loaded; the first time it is asked for, it is loaded after the
    /// frame (`load_wanted_icons`).
    pub(super) fn app_icon(&self, path: &str) -> Option<Arc<Image>> {
        if let Some(icon) = self.app_icons.borrow().get(path) {
            return icon.clone();
        }
        self.app_icons.borrow_mut().insert(path.to_owned(), None);
        self.wanted_icons.borrow_mut().push(path.to_owned());
        None
    }

    /// Away from the thread that draws: an icon takes up to a quarter of a second on macOS, and
    /// the app list shows dozens.
    pub(super) fn load_wanted_icons(&self, cx: &mut Context<Self>) {
        let wanted = std::mem::take(&mut *self.wanted_icons.borrow_mut());
        if wanted.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            for path in wanted {
                let executable = path.clone();
                let png = cx
                    .background_executor()
                    .spawn(async move {
                        musubi_platform::app_icon_png(&executable, f64::from(ICON) * 2.0)
                    })
                    .await;
                let Some(png) = png else {
                    continue;
                };
                let loaded = this.update(cx, |this, cx| {
                    let icon = Arc::new(Image::from_bytes(ImageFormat::Png, png));
                    this.app_icons.borrow_mut().insert(path, Some(icon));
                    cx.notify();
                });
                if loaded.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// A chip led by app icons: one for an app, up to three for a profile.
    fn app_chip(
        &self,
        id: impl Into<ElementId>,
        apps: &[App],
        label: String,
        selected: bool,
    ) -> Stateful<Div> {
        let p = self.palette;
        div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(6.0))
            .pl(px(7.0))
            .pr(px(10.0))
            .py(px(4.0))
            .rounded(px(p.radius_control))
            .border_1()
            .text_size(px(12.0))
            .cursor_pointer()
            .map(|chip| {
                if selected {
                    chip.bg(p.accent)
                        .border_color(p.accent)
                        .text_color(p.on_accent)
                } else {
                    chip.bg(p.control)
                        .border_color(p.control_border)
                        .hover(move |style| style.bg(p.card_hover))
                }
            })
            .active(|style| style.opacity(0.8))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .children(apps.iter().take(3).enumerate().filter_map(|(index, app)| {
                        let image = self.app_icon(&app.path)?;
                        Some(
                            img(image)
                                .size(px(ICON))
                                .flex_none()
                                .when(index > 0, |icon| icon.ml(px(-6.0))),
                        )
                    })),
            )
            .child(div().truncate().max_w(px(140.0)).child(label))
    }

    /// What the mouse below shows: every app, or a profile with its name and apps; then
    /// how much it changes, removing it, and the profile in use now.
    pub(super) fn profile_summary(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let model = self.model.read(cx);
        let in_use = model
            .in_use()
            .map_or_else(|| l.t(msg::EVERY_APP).to_owned(), str::to_owned);
        let profile = self
            .app
            .as_ref()
            .and_then(|app| model.apps().iter().find(|profile| profile.path == app.path));
        let left = match profile {
            None => div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(l.t(msg::EDITING_EVERY_APP))
                .into_any_element(),
            Some(profile) => {
                let key = profile.path.clone();
                let name = match &self.renaming {
                    Some(typed) => div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .flex_none()
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(p.radius_control))
                        .border_1()
                        .border_color(p.accent)
                        .text_color(p.text)
                        .child(format!("{typed}|"))
                        .child(div().text_color(p.muted).child(l.t(msg::RENAME_HINT)))
                        .into_any_element(),
                    None => {
                        let label = profile.label().to_owned();
                        div()
                            .id("profile-name")
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .flex_none()
                            .cursor_pointer()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.text)
                            .child(label.clone())
                            .child(icon(Icon::Settings, 11.0, p.muted))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.app_picker = None;
                                this.renaming = Some(label.clone());
                                cx.notify();
                            }))
                            .into_any_element()
                    }
                };
                let members: Vec<AnyElement> = profile
                    .members()
                    .enumerate()
                    .map(|(index, app)| {
                        let (from, gone) = (key.clone(), app.clone());
                        div()
                            .id(("profile-member", index))
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .flex_none()
                            .children(
                                self.app_icon(&app.path)
                                    .map(|image| img(image).size(px(14.0))),
                            )
                            .child(app.name.clone())
                            .when(index > 0, |member| {
                                member.child(
                                    div()
                                        .id(("profile-member-remove", index))
                                        .cursor_pointer()
                                        .child(icon(Icon::Close, 10.0, p.muted))
                                        .on_click(cx.listener(
                                            move |this, _: &ClickEvent, _, cx| {
                                                this.model.update(cx, |model, cx| {
                                                    model.remove_from(&from, &gone, cx);
                                                });
                                            },
                                        )),
                                )
                            })
                            .into_any_element()
                    })
                    .collect();
                let add_to = key.clone();
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_3()
                    .overflow_hidden()
                    .child(name)
                    .children(members)
                    .child(
                        div()
                            .id("profile-add-member")
                            .flex()
                            .items_center()
                            .gap(px(3.0))
                            .flex_none()
                            .cursor_pointer()
                            .text_color(p.accent)
                            .child(icon(Icon::Plus, 11.0, p.accent))
                            .child(l.t(msg::ADD_ANOTHER_APP))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.open_picker(Some(add_to.clone()), cx);
                            })),
                    )
                    .into_any_element()
            }
        };
        let right = profile.map(|profile| {
            let path = profile.path.clone();
            let label = profile.label().to_owned();
            let changed = model.changes_in(&profile.path);
            div()
                .flex()
                .items_center()
                .gap_3()
                .flex_none()
                .child(l.fill(msg::BUTTONS_CHANGED, &[&changed]))
                .child(
                    div()
                        .id("profile-remove")
                        .cursor_pointer()
                        .text_color(if self.removing { p.warn } else { p.accent })
                        .child(if self.removing {
                            l.fill(msg::REMOVE_APP_CONFIRM, &[&label])
                        } else {
                            l.fill(msg::REMOVE_APP, &[&label])
                        })
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if !this.removing {
                                this.removing = true;
                                cx.notify();
                                return;
                            }
                            this.model
                                .update(cx, |model, cx| model.remove_app(&path, cx));
                            this.pick_app(None, cx);
                        })),
                )
        });
        div()
            .flex()
            .items_center()
            .gap_3()
            .h(px(SUMMARY_HEIGHT))
            .flex_none()
            .px(px(20.0))
            .text_size(px(12.0))
            .text_color(p.muted)
            .child(left)
            .children(right)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .flex_none()
                    .child(div().size(px(6.0)).rounded_full().bg(p.ok))
                    .child(l.fill(msg::IN_USE_NOW, &[&in_use])),
            )
            .into_any_element()
    }

    /// The apps to add, under the title row while picking: a search, the running apps,
    /// then the installed ones.
    pub(super) fn app_list(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette;
        let l = self.lang;
        let picker = self.app_picker.as_ref()?;
        let model = self.model.read(cx);
        let title = match picker
            .into
            .as_ref()
            .and_then(|key| model.apps().iter().find(|profile| &profile.path == key))
        {
            Some(profile) => l.fill(msg::ADD_TO_PROFILE, &[&profile.label()]),
            None => l.t(msg::NEW_PROFILE_FOR).to_owned(),
        };
        let offered = self.offered(picker, cx);
        let running = offered
            .iter()
            .filter(|app| picker.running.iter().any(|running| running.is(app)))
            .count();
        let shown = offered.len().min(LISTED);
        let (now, rest) = offered[..shown].split_at(running.min(shown));
        let section = |heading: &'static str, apps: &[App], first: usize| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_xs().text_color(p.muted).child(heading))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .children(apps.iter().enumerate().map(|(index, app)| {
                            let app = app.clone();
                            self.app_chip(
                                ("profile-pick", first + index),
                                std::slice::from_ref(&app),
                                app.name.clone(),
                                false,
                            )
                            .on_click(cx.listener(
                                move |this, _: &ClickEvent, _, cx| {
                                    this.take_app(app.clone(), cx);
                                },
                            ))
                        })),
                )
        };
        Some(
            div()
                .id("app-list")
                .absolute()
                .top(px(4.0))
                .right(px(16.0))
                .w(px(460.0))
                .max_h(px(420.0))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_3()
                .p_3()
                .rounded(px(p.radius_card))
                .bg(p.card)
                .border_1()
                .border_color(p.border)
                .shadow_lg()
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py(px(7.0))
                        .rounded(px(p.radius_control))
                        .border_1()
                        .border_color(p.accent)
                        .text_size(px(13.0))
                        .child(if picker.query.is_empty() {
                            div().text_color(p.muted).child(l.t(msg::SEARCH_APPS))
                        } else {
                            div().child(format!("{}|", picker.query))
                        }),
                )
                .when(!now.is_empty(), |list| {
                    list.child(section(l.t(msg::RUNNING_NOW), now, 0))
                })
                .when(!rest.is_empty(), |list| {
                    list.child(section(l.t(msg::INSTALLED), rest, now.len()))
                })
                .when(picker.installed.is_none(), |list| {
                    list.child(note(p, l.t(msg::FINDING_INSTALLED_APPS)))
                })
                .when(offered.is_empty() && picker.installed.is_some(), |list| {
                    list.child(note(p, l.fill(msg::NO_APP_MATCHES, &[&picker.query])))
                })
                .when(offered.len() > shown, |list| {
                    list.child(note(p, l.t(msg::TYPE_TO_FIND_MORE)))
                })
                .into_any_element(),
        )
    }

    /// For the control shown while setting a profile: whether that profile changes it.
    pub(super) fn in_app_line(
        &self,
        control: &'static str,
        locked: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.palette;
        let l = self.lang;
        let app = self.app.as_ref().filter(|_| !locked)?;
        let model = self.model.read(cx);
        let what = model.in_app(&app.path, control);
        let label = model
            .apps()
            .iter()
            .find(|profile| profile.path == app.path)
            .map_or_else(|| app.name.clone(), |profile| profile.label().to_owned());
        let reset = app.clone();
        Some(match what {
            InApp::Same => note(p, l.fill(msg::AS_IN_EVERY_APP, &[&label])),
            InApp::Own | InApp::Bound(_) => div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .child(div().size(px(6.0)).rounded_full().bg(p.accent))
                        .child(l.fill(msg::CHANGED_IN_APP, &[&label])),
                )
                .child(
                    div()
                        .id("profile-same")
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .text_size(px(12.0))
                        .text_color(p.accent)
                        .cursor_pointer()
                        .child(icon(Icon::Reset, 12.0, p.accent))
                        .child(l.t(msg::USE_EVERY_APPS_SETTING))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.pending_mode = None;
                            this.model.update(cx, |model, cx| {
                                model.set_in_app(&reset, control, InApp::Same, cx);
                            });
                        })),
                )
                .into_any_element(),
        })
    }
}
