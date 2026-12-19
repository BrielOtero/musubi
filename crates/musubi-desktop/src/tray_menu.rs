//! The tray icon's menu on Windows, drawn by Musubi in Windows 11's look: the menu Windows
//! draws for a tray icon keeps older Windows' look, light whatever the theme.

use gpui::{
    App, AppContext as _, Bounds, ClickEvent, Context, Entity, FocusHandle, FontWeight,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels, Point, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, WindowBackgroundAppearance,
    WindowBounds, WindowKind, WindowOptions, div, img, prelude::FluentBuilder as _, px, rgba, size,
};

use crate::{
    assets::{Icon, icon},
    model::{AppModel, Model},
    palette::Palette,
    prefs::Look,
    tray::{self, Click, Labels},
};

const WIDTH: f32 = 300.0;
/// Windows 11 menus: 4 px round the items, rows of 32 px and more for a picture, a line of
/// 1 px between groups with 4 px either side (WinUI MenuFlyout).
const EDGE: f32 = 4.0;
const ROW: f32 = 32.0;
/// Open, Settings, Updates and Quit: the rows under the mice, as `render` draws them.
const ACTIONS: usize = 4;
const DEVICE_ROW: f32 = 48.0;
const BETWEEN: f32 = 9.0;
const PICTURE: f32 = 32.0;

pub struct TrayMenu {
    model: Entity<Model>,
    focus: FocusHandle,
    font: Option<SharedString>,
    /// The theme the window's frame was last told, so it is told only of a change.
    #[cfg(windows)]
    tinted: Option<bool>,
}

/// Opens the menu by `at`, the point clicked, inside the screen's free area: above a taskbar
/// at the bottom, below one at the top, beside one on a side.
pub fn open(at: Point<Pixels>, cx: &mut App) {
    let model = cx.global::<AppModel>().0.clone();
    let height = height(tray::lines(model.read(cx)).len());
    let screen = cx
        .displays()
        .into_iter()
        .find(|display| display.bounds().contains(&at))
        .or_else(|| cx.primary_display());
    let free = screen.as_ref().map_or_else(
        || Bounds::new(Point::default(), size(px(1920.0), px(1080.0))),
        |screen| screen.visible_bounds(),
    );
    let origin = place(at, size(px(WIDTH), px(height)), free);
    let mica = mica();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            origin,
            size(px(WIDTH), px(height)),
        ))),
        titlebar: None,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        focus: true,
        show: true,
        display_id: screen.map(|screen| screen.id()),
        window_background: if mica {
            WindowBackgroundAppearance::MicaBackdrop
        } else {
            WindowBackgroundAppearance::Opaque
        },
        ..Default::default()
    };
    let installed = cx.text_system().all_font_names();
    let font = Palette::new(Look::Windows, true, None)
        .fonts
        .iter()
        .find(|font| installed.iter().any(|name| name == *font))
        .map(|font| SharedString::from(*font));
    let opened = cx.open_window(options, |window, cx| {
        #[cfg(windows)]
        if mica {
            crate::mica::make_flyout(window);
        }
        window.activate_window();
        cx.new(|cx| {
            // Gone once another window or the desktop is clicked, as a menu goes.
            cx.observe_window_activation(window, |_, window, _| {
                if !window.is_window_active() {
                    window.remove_window();
                }
            })
            .detach();
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            TrayMenu {
                model,
                focus,
                font,
                #[cfg(windows)]
                tinted: None,
            }
        })
    });
    if let Err(error) = opened {
        tracing::warn!(%error, "could not open the tray menu");
    }
}

/// The menu's height with `devices` listed.
fn height(devices: usize) -> f32 {
    let listed = if devices > 0 {
        devices as f32 * DEVICE_ROW + BETWEEN
    } else {
        0.0
    };
    EDGE * 2.0 + listed + ROW * ACTIONS as f32 + BETWEEN
}

fn mica() -> bool {
    #[cfg(windows)]
    return crate::mica::available();
    #[cfg(not(windows))]
    false
}

/// Where a menu `menu` big goes for a click at `at`, within `free`.
fn place(at: Point<Pixels>, menu: gpui::Size<Pixels>, free: Bounds<Pixels>) -> Point<Pixels> {
    let x = if at.x + menu.width <= free.right() {
        at.x
    } else {
        at.x - menu.width
    };
    let y = if at.y < free.top() {
        free.top()
    } else {
        at.y.min(free.bottom()) - menu.height
    };
    let x = x.clamp(free.left(), (free.right() - menu.width).max(free.left()));
    let y = y.clamp(free.top(), (free.bottom() - menu.height).max(free.top()));
    Point::new(x, y)
}

impl TrayMenu {
    fn choose(click: Click) -> impl Fn(&mut Self, &ClickEvent, &mut Window, &mut Context<Self>) {
        let click = std::cell::Cell::new(Some(click));
        move |_, _, window, cx| {
            if let Some(click) = click.take() {
                window.remove_window();
                cx.defer(move |cx| tray::act(click, cx));
            }
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, _: &mut Context<Self>) {
        if event.keystroke.key == "escape" {
            window.remove_window();
        }
    }
}

impl Render for TrayMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let model = self.model.read(cx);
        let prefs = model.prefs;
        let dark = prefs
            .theme
            .is_dark(crate::view::is_dark(window.appearance()));
        #[cfg(windows)]
        if self.tinted.replace(dark) != Some(dark) {
            crate::mica::set_dark(window, dark);
        }
        let p = Palette::new(Look::Windows, dark, None);
        let labels = Labels::in_lang(prefs.language.resolve());
        let lines = tray::lines(model);
        // A mouse that connects while it is open gets its line.
        let tall = px(height(lines.len()));
        if window.viewport_size().height != tall {
            window.resize(size(px(WIDTH), tall));
        }
        // Over the flyout material Windows draws, as its own menus are; solid where it draws none.
        let surface = match (mica(), dark) {
            (true, _) => rgba(0x00000000),
            (false, true) => rgba(0x2c2c2cff),
            (false, false) => rgba(0xf9f9f9ff),
        };
        let hover = if dark {
            rgba(0xffffff0f)
        } else {
            rgba(0x0000000a)
        };
        let row = |id: &'static str, label: &str, click: Click, cx: &mut Context<Self>| {
            div()
                .id(id)
                .h(px(ROW))
                .flex_none()
                .flex()
                .items_center()
                .px(px(12.0))
                .rounded(px(p.radius_control))
                .text_size(px(14.0))
                .hover(move |row| row.bg(hover))
                .active(|row| row.opacity(0.8))
                .on_click(cx.listener(Self::choose(click)))
                .child(label.to_owned())
        };
        let between = || {
            div()
                .flex_none()
                .h(px(1.0))
                .my(px(EDGE))
                .mx(px(-EDGE))
                .bg(p.border)
        };
        let devices: Vec<_> = lines
            .into_iter()
            .map(|line| {
                let picture = match crate::renders::load(line.picture, line.picture.first_view()) {
                    Some(render) => img(render.sized(PICTURE).to_path_buf())
                        .size(px(PICTURE))
                        .into_any_element(),
                    None => icon(Icon::Mouse, 20.0, p.accent).into_any_element(),
                };
                div()
                    .id(("tray-device", line.index))
                    .h(px(DEVICE_ROW))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(8.0))
                    .rounded(px(p.radius_control))
                    .hover(move |row| row.bg(hover))
                    .active(|row| row.opacity(0.8))
                    .on_click(cx.listener(Self::choose(Click::Device(line.index))))
                    .child(
                        div()
                            .size(px(PICTURE))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(picture),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .child(line.name),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(p.muted)
                                    .truncate()
                                    .child(line.state),
                            ),
                    )
            })
            .collect();
        let has_devices = !devices.is_empty();
        div()
            .size_full()
            .flex()
            .flex_col()
            .p(px(EDGE))
            .bg(surface)
            .text_color(p.text)
            .when_some(self.font.clone(), |menu, font| menu.font_family(font))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .children(devices)
            .when(has_devices, |menu| menu.child(between()))
            .child(row("tray-open", &labels.open, Click::Open, cx))
            .child(row("tray-settings", &labels.settings, Click::Settings, cx))
            .child(row("tray-updates", &labels.updates, Click::Updates, cx))
            .child(between())
            .child(row("tray-quit", &labels.quit, Click::Quit, cx))
    }
}

#[cfg(test)]
mod tests {
    use gpui::{point, px, size};

    use super::*;

    #[test]
    fn the_menu_opens_above_a_taskbar_and_stays_on_the_screen() {
        let free = Bounds::new(point(px(0.0), px(0.0)), size(px(1280.0), px(672.0)));
        let menu = size(px(300.0), px(260.0));
        // On the taskbar at the bottom, near the right corner.
        let at = place(point(px(1200.0), px(700.0)), menu, free);
        assert_eq!(at, point(px(900.0), px(412.0)));
        // On a taskbar at the top.
        let at = place(point(px(100.0), px(-20.0)), menu, free);
        assert_eq!(at, point(px(100.0), px(0.0)));
    }
}
