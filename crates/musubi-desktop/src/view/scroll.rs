//! A scrollbar for GPUI's scrolling areas, which draw none: a thumb that shows how much is
//! hidden, grows under the pointer, and can be dragged, or clicked beside to page.

use std::{cell::Cell, rc::Rc};

use gpui::{
    AnyElement, Bounds, DispatchPhase, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Rgba, ScrollHandle,
    StatefulInteractiveElement as _, Styled as _, canvas, div, fill, point, px, size,
};

use crate::palette::Palette;

/// The thumb never gets shorter than this, so it stays easy to grab.
const THUMB_SHORTEST: f32 = 36.0;
const INSET: f32 = 3.0;
pub(super) const TRACK: f32 = 14.0;

#[derive(Clone, Default)]
pub(super) struct Scroll {
    pub handle: ScrollHandle,
    /// Where on the thumb the pointer grabbed it, while dragging.
    grab: Rc<Cell<Option<f32>>>,
    hovered: Rc<Cell<bool>>,
}

/// The thumb's top and height on a track, for a viewport showing `offset` of `hidden`.
fn thumb(track: f32, viewport: f32, hidden: f32, offset: f32) -> (f32, f32) {
    let height = (viewport * viewport / (viewport + hidden)).max(THUMB_SHORTEST);
    let travel = (track - height - 2.0 * INSET).max(0.0);
    (INSET + travel * (offset / hidden).clamp(0.0, 1.0), height)
}

impl Scroll {
    /// `content` in a vertically scrolling area with this scrollbar over its right edge.
    pub fn area(&self, id: &'static str, p: Palette, content: impl IntoElement) -> AnyElement {
        div()
            .relative()
            .size_full()
            .min_h_0()
            .child(
                div()
                    .id(id)
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.handle)
                    .child(content),
            )
            .child(self.bar(p))
            .into_any_element()
    }

    /// `content` as tall as it is, scrolling only where its column has less room.
    pub fn fitting(&self, id: &'static str, p: Palette, content: impl IntoElement) -> AnyElement {
        div()
            .relative()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .id(id)
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.handle)
                    .child(content),
            )
            .child(self.bar(p))
            .into_any_element()
    }

    fn bar(&self, p: Palette) -> impl IntoElement {
        let Scroll {
            handle,
            grab,
            hovered,
        } = self.clone();
        canvas(
            |_, _, _| (),
            move |track, _, window, _| {
                let hidden = handle.max_offset().y.as_f32();
                if hidden <= 0.5 {
                    return;
                }
                let viewport = handle.bounds().size.height.as_f32();
                let offset = -handle.offset().y.as_f32();
                let length = track.size.height.as_f32();
                let (top, height) = thumb(length, viewport, hidden, offset);
                let hot = hovered.get() || grab.get().is_some();
                let width = if hot { 8.0 } else { 5.0 };
                let color = Rgba {
                    a: if hot { 0.45 } else { 0.28 },
                    ..p.text
                };
                let origin = track.origin;
                let thumb_bounds = Bounds::new(
                    point(origin.x + px(TRACK - width - INSET), origin.y + px(top)),
                    size(px(width), px(height)),
                );
                window.paint_quad(fill(thumb_bounds, color).corner_radii(px(width / 2.0)));

                let travel = (length - height - 2.0 * INSET).max(1.0);
                window.on_mouse_event({
                    let (handle, grab) = (handle.clone(), grab.clone());
                    move |event: &MouseDownEvent, phase, window, cx| {
                        if phase != DispatchPhase::Bubble
                            || event.button != MouseButton::Left
                            || !track.contains(&event.position)
                        {
                            return;
                        }
                        let y = (event.position.y - origin.y).as_f32();
                        if (top..top + height).contains(&y) {
                            grab.set(Some(y - top));
                        } else {
                            let page = if y < top { -viewport } else { viewport };
                            let to = (offset + page * 0.9).clamp(0.0, hidden);
                            handle.set_offset(point(handle.offset().x, px(-to)));
                        }
                        cx.stop_propagation();
                        window.refresh();
                    }
                });
                window.on_mouse_event({
                    let (handle, grab, hovered) = (handle.clone(), grab.clone(), hovered.clone());
                    move |event: &MouseMoveEvent, phase, window, _| {
                        if phase != DispatchPhase::Bubble {
                            return;
                        }
                        let inside = track.contains(&event.position);
                        if inside != hovered.get() {
                            hovered.set(inside);
                            window.refresh();
                        }
                        let Some(at) = grab.get() else {
                            return;
                        };
                        if event.pressed_button != Some(MouseButton::Left) {
                            grab.set(None);
                            window.refresh();
                            return;
                        }
                        let y = (event.position.y - origin.y).as_f32() - at - INSET;
                        let to = (y / travel).clamp(0.0, 1.0) * hidden;
                        handle.set_offset(point(handle.offset().x, px(-to)));
                        window.refresh();
                    }
                });
                window.on_mouse_event({
                    let grab = grab.clone();
                    move |_: &MouseUpEvent, phase, window, _| {
                        if phase == DispatchPhase::Bubble && grab.take().is_some() {
                            window.refresh();
                        }
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .right_0()
        .bottom_0()
        .w(px(TRACK))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thumb_shows_how_much_is_visible_and_where() {
        let (top, height) = thumb(400.0, 400.0, 400.0, 0.0);
        assert_eq!((top, height), (INSET, 200.0));
        let (top, _) = thumb(400.0, 400.0, 400.0, 400.0);
        assert_eq!(
            top,
            400.0 - 200.0 - INSET,
            "at the end it reaches the bottom"
        );
    }

    #[test]
    fn a_long_page_keeps_the_thumb_big_enough_to_grab() {
        let (_, height) = thumb(400.0, 400.0, 40_000.0, 0.0);
        assert_eq!(height, THUMB_SHORTEST);
    }
}
