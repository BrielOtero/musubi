//! Painting a frame of the opening, back to front: the night, the pile rising in the mark, the
//! grains floating and flying into it, the mark and its face, the grains out of focus nearest
//! the eye.

use gpui::{
    Bounds, BoxShadow, ContentMask, Corners, Pixels, Point, Rgba, Window, fill, point, px, rgb,
    size,
};

use super::{
    Opening,
    grains::{GRAIN, floaters, front, rests},
    lights::lights,
    stage::{MARK, View, on_stage},
    timing::{
        CLEARS, CLOSES, DUSK, FILLS, GLIDE, GLIDES, POP, WAKES, WHOLE, WINKS, expression, mix,
        smooth, span, squash,
    },
};
use crate::{
    icon,
    motion::{EASE_IN_OUT, EASE_OUT},
    rice::{self, Tone},
    view::Expression,
};

const NIGHT: u32 = 0x0f0f11;
/// The pile's grains fade into the smooth mark under them over this, about `WHOLE`, as a warm
/// light swells over it and dies down.
pub(super) const BECOMES: (f32, f32) = (WHOLE - 0.1, WHOLE + 0.6);
const BLOOM: (f32, f32) = (WHOLE - 0.35, WHOLE + 0.95);
/// How strongly a lit grain glows, 0 to 1.
const GLOW: f32 = 0.3;

/// How much of the mark's box is still above the smooth mark rising under the pile at `t`, 0
/// to 1, before the first grain lands.
pub(super) fn rising(t: f32) -> Option<f32> {
    let front = front(t.min(FILLS.1))?;
    let share = ((front + 2.4 - icon::BOX_START as f32) / icon::BOX as f32).clamp(0.0, 1.0);
    // The front stays some rows under the last grains, so it rises on to the very tip before
    // the mark is whole: there it would show the tip all at once.
    Some(share * (1.0 - smooth(span(t, FILLS.1, WHOLE))))
}

impl Opening {
    fn whole(&self) -> Bounds<Pixels> {
        Bounds::new(Point::default(), size(px(self.width), px(self.height)))
    }

    /// The night, the halo, and the smooth mark: the pile's own, rising, then all of it.
    pub(super) fn paint_under(&self, window: &mut Window) {
        let view = View::of(self.width, self.height);
        let whole = self.whole();
        if !self.warmed.replace(true) {
            self.warm_up(window);
        }
        window.paint_layer(whole, |window| self.paint_night(window));
        window.paint_layer(whole, |window| self.paint_halo(&view, window));
        window.paint_layer(whole, |window| self.paint_rising(&view, window));
        window.paint_layer(whole, |window| self.paint_mark(&view, window));
    }

    /// How much of the pile's grains still shows over the smooth mark, 0 to 1.
    pub(super) fn grains_shown(&self) -> f32 {
        1.0 - EASE_IN_OUT.at(span(self.clock, BECOMES.0, BECOMES.1))
    }

    /// The grains of the pile, in a layer of their own so they fade as one into the mark.
    pub(super) fn paint_grains(&self, window: &mut Window) {
        if self.clock < BECOMES.1 {
            let view = View::of(self.width, self.height);
            self.paint_pile(&view, window);
        }
    }

    /// The grains floating and flying, the light the mark becomes smooth in, and its face.
    pub(super) fn paint_over(&self, window: &mut Window) {
        let view = View::of(self.width, self.height);
        let whole = self.whole();
        window.paint_layer(whole, |window| self.paint_floaters(&view, false, window));
        window.paint_layer(whole, |window| self.paint_bloom(&view, window));
        window.paint_layer(whole, |window| self.paint_face(&view, window));
        window.paint_layer(whole, |window| self.paint_floaters(&view, true, window));
    }

    /// A warm light swelling over the mark and dying down as its rice becomes smooth.
    fn paint_bloom(&self, view: &View, window: &mut Window) {
        let k = span(self.clock, BLOOM.0, BLOOM.1);
        if k <= 0.0 || k >= 1.0 {
            return;
        }
        // Up fast, down slow: about a third of the way it is brightest.
        let swell = if k < 0.35 {
            smooth(k / 0.35)
        } else {
            1.0 - smooth((k - 0.35) / 0.65)
        };
        let at = view.at(on_stage(60.0, 70.0));
        lights()
            .warm
            .paint(at, 260.0 * view.unit, 0.32 * swell, window);
    }

    /// Paints every picture and kind of shape once, out of sight, while nothing shows yet: the
    /// first time each reaches the graphics card it holds up its frame, up to 30 ms (measured
    /// on an M3 Pro).
    fn warm_up(&self, window: &mut Window) {
        let away = Bounds::new(point(px(-200.0), px(-200.0)), size(px(64.0), px(64.0)));
        let pictures = rice::rice().pictures().chain(lights().pictures());
        for picture in pictures.chain(std::iter::once(&self.mark)) {
            rice::paint_picture(picture, away, window);
        }
        let night: Rgba = rgb(NIGHT);
        window.paint_drop_shadows(
            away,
            Corners::all(px(8.0)),
            &[BoxShadow {
                color: night.into(),
                offset: point(px(0.0), px(4.0)),
                blur_radius: px(8.0),
                spread_radius: px(0.0),
                inset: false,
            }],
        );
        window.paint_quad(fill(away, night).corner_radii(px(8.0)));
        let face = Some((Expression::Wink, 1.0));
        crate::view::paint_expression(away, 64.0, face, window);
    }

    /// How far the night has closed into the window, 0 to 1.
    fn closed(&self) -> f32 {
        EASE_IN_OUT.at(span(self.clock, CLOSES.0, CLOSES.1))
    }

    /// The night over the desktop, then the window's shape it closes into, then clearing to
    /// show the window under it.
    fn paint_night(&self, window: &mut Window) {
        let t = self.clock;
        let falling = span(t, DUSK.0, DUSK.1);
        if falling <= 0.0 {
            return;
        }
        let (width, height) = (self.width, self.height);
        let middle = (width / 2.0, height / 2.0);
        let reach = width.hypot(height) / 2.0;
        let mut night: Rgba = rgb(NIGHT);
        let closed = self.closed();
        if closed <= 0.0 {
            night.a = smooth(span(falling, 0.2, 1.0));
            let whole = Bounds::new(Point::default(), size(px(width), px(height)));
            window.paint_quad(fill(whole, night));
            let pale = 0.55 * smooth(span(falling, 0.8, 1.0));
            lights().pale.paint(middle, reach * 0.9, pale, window);
            return;
        }
        let keep = 1.0 - smooth(span(t, CLEARS.0, CLEARS.1));
        let to = self.place;
        let edge = |from: f32, to: Pixels| mix(from, to.as_f32(), closed);
        let rect = Bounds::from_corners(
            point(px(edge(-30.0, to.origin.x)), px(edge(-30.0, to.origin.y))),
            point(
                px(edge(width + 30.0, to.right())),
                px(edge(height + 30.0, to.bottom())),
            ),
        );
        let round = px(mix(0.0, self.round, closed));
        window.paint_drop_shadows(
            rect,
            Corners::all(round),
            &[BoxShadow {
                color: gpui::hsla(0.0, 0.0, 0.0, 0.45 * closed * keep),
                offset: point(px(0.0), px(14.0)),
                blur_radius: px(40.0),
                spread_radius: px(0.0),
                inset: false,
            }],
        );
        night.a = keep;
        window.paint_quad(fill(rect, night).corner_radii(round));
        window.with_content_mask(Some(ContentMask { bounds: rect }), |window| {
            let centre = rect.center();
            let at = (centre.x.as_f32(), centre.y.as_f32());
            lights().pale.paint(at, reach * 0.9, 0.55 * keep, window);
        });
        // As the window shows its page: over Mica, not the see-through layer alone.
        let mut app = self.palette.solid(self.palette.content);
        app.a = smooth(closed) * keep;
        window.paint_quad(fill(rect, app).corner_radii(round));
    }

    /// A faint warmth round the mark once it is whole, gone as the night closes.
    fn paint_halo(&self, view: &View, window: &mut Window) {
        let t = self.clock;
        let strength =
            0.08 * span(t, WHOLE, WHOLE + 0.6) * (1.0 - span(t, CLOSES.0, CLOSES.0 + 0.5));
        let at = view.at(on_stage(60.0, 62.0));
        lights().warm.paint(at, 300.0 * view.unit, strength, window);
    }

    /// The smooth mark rising under the pile, until the mark is whole.
    fn paint_rising(&self, view: &View, window: &mut Window) {
        let t = self.clock;
        if t >= WHOLE {
            return;
        }
        let Some(share) = rising(t) else {
            return;
        };
        let bounds = view.mark(1.0, 1.0);
        let top = bounds.origin.y + bounds.size.height * share;
        let pile = Bounds::from_corners(point(bounds.origin.x, top), bounds.bottom_right());
        window.with_content_mask(Some(ContentMask { bounds: pile }), |window| {
            rice::paint_picture(&self.mark, bounds, window);
        });
    }

    /// The pile's grains dropping into place.
    fn paint_pile(&self, view: &View, window: &mut Window) {
        let t = self.clock;
        let (rice, stride) = (rice::rice(), self.pace.stride());
        let half = GRAIN * MARK * view.unit / 2.0;
        for (i, rest) in rests().iter().enumerate() {
            if rest.lands - 0.06 > t {
                break;
            }
            if i % stride != 0 {
                continue;
            }
            let drop = 3.0 * (1.0 - EASE_OUT.at(span(t, rest.lands - 0.06, rest.lands + 0.2)));
            let shown = span(t, rest.lands - 0.06, rest.lands + 0.06);
            let at = view.at(on_stage(rest.x, rest.y - drop));
            rice.paint(at, rest.turn, half * shown, Tone::Plain, rest.shade, window);
        }
    }

    /// The grains over the desktop, flying in: those out of focus `in_front`, the rest behind
    /// the mark.
    fn paint_floaters(&self, view: &View, in_front: bool, window: &mut Window) {
        let t = self.clock;
        let (rice, rests, warm) = (rice::rice(), rests(), &lights().warm);
        let unit = view.unit;
        for (i, floater) in floaters().iter().enumerate() {
            if t < floater.appears {
                break;
            }
            let lit = span(t, floater.lights, floater.lights + 0.7);
            let pulse = GLOW * (0.85 + 0.15 * (t * 3.0 + floater.phase).sin());
            if t >= floater.lands {
                let fading = 1.0 - span(t, floater.lands, floater.lands + 0.45);
                if !in_front && lit > 0.0 && fading > 0.0 {
                    let rest = &rests[floater.place];
                    let at = view.at(on_stage(rest.x, rest.y));
                    warm.paint(at, 14.0 * unit, pulse * fading, window);
                }
                continue;
            }
            let flown = floater.flown(t);
            let blurred = floater.blurred(flown);
            if blurred != in_front {
                continue;
            }
            let popped = span(t, floater.appears, floater.appears + 0.32);
            let size = floater.size(flown);
            let grown = if flown > 0.0 { 1.0 } else { POP.at(popped) };
            let at = view.at(floater.at(flown, view));
            if lit * pulse > 0.005 {
                warm
                    // Kept small on the big ones near the eye: full-size halos cover the screen
                    // many times over, too much for the graphics card once all light up.
                    .paint(
                        at,
                        15.0 * unit * (size * 0.8).clamp(1.0, 1.4),
                        lit * pulse,
                        window,
                    );
            }
            let half = size * GRAIN * MARK * unit / 2.0 * grown;
            let turn = floater.turn(flown, EASE_OUT.at(popped));
            let tone = if blurred { Tone::Soft } else { Tone::Plain };
            rice.paint(at, turn, half, tone, i % 3, window);
        }
    }

    /// The mark's box now: where it stands on the stage, waking, then gliding to its place in
    /// the window as the night closes.
    fn mark_bounds(&self, view: &View) -> Bounds<Pixels> {
        let t = self.clock;
        let wake = squash(t, WAKES);
        let standing = view.mark(wake, wake);
        let Some(target) = self.target else {
            return standing;
        };
        let e = GLIDE.at(span(t, GLIDES, CLOSES.1));
        let between = |a: Pixels, b: Pixels| px(mix(a.as_f32(), b.as_f32(), e));
        Bounds::new(
            point(
                between(standing.origin.x, target.origin.x),
                between(standing.origin.y, target.origin.y),
            ),
            size(
                between(standing.size.width, target.size.width),
                between(standing.size.height, target.size.height),
            ),
        )
    }

    fn paint_mark(&self, view: &View, window: &mut Window) {
        if self.clock < WHOLE {
            return;
        }
        rice::paint_picture(&self.mark, self.mark_bounds(view), window);
    }

    /// The face over the mark: in a layer of its own, since GPUI paints the lines of one layer
    /// under its pictures.
    fn paint_face(&self, view: &View, window: &mut Window) {
        if self.clock < WAKES - 0.3 {
            return;
        }
        let bounds = self.mark_bounds(view);
        let points = bounds.size.width.as_f32();
        crate::view::paint_expression(bounds, points, self.face(), window);
    }

    /// The face waking, blinking once, and winking.
    fn face(&self) -> Option<(Expression, f32)> {
        let t = self.clock;
        let wink = expression(t, WINKS, 0.18, 0.9, 0.2);
        if wink > 0.0 {
            return Some((Expression::Wink, wink));
        }
        let asleep = 1.0 - EASE_OUT.at(span(t, WAKES, WAKES + 0.12));
        let blink = expression(t, WAKES + 0.55, 0.09, 0.0, 0.14);
        let shut = asleep.max(blink);
        (shut > 0.0).then_some((Expression::Blink, shut))
    }
}
