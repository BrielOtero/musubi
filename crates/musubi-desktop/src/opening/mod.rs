//! The first time Musubi opens: grains of rice appear over the desktop, one by one, then more
//! and more; the desktop blurs and dims into night, the grains light up softly and fly into
//! Musubi's mark, which wakes and winks. The night closes into Musubi's window as the mark
//! glides to its place there. Played once, over the main display only, and never with reduced
//! motion.
//!
//! It must run on any computer: everything is drawn from a few small pictures, and `Pace` draws
//! fewer grains when frames come late.

mod grains;
mod lights;
mod paint;
mod stage;
pub(crate) mod timing;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{
    App, AppContext as _, Bounds, Context, Entity, FontWeight, IntoElement, ParentElement as _,
    Pixels, Render, RenderImage, Rgba, Styled as _, Window, WindowBackgroundAppearance,
    WindowBounds, WindowHandle, WindowKind, WindowOptions, canvas, div,
    prelude::FluentBuilder as _, px, rgb, size,
};

use crate::{
    icon,
    model::Model,
    motion::EASE_OUT,
    palette::Palette,
    rice,
    sound::{Playing, Sound},
};
use stage::{View, WORD_Y, mark_pixels};
use timing::{CLOSES, DUSK, ENDS, OPENS_WINDOW, WORD, smooth, span};

/// When each grain appears over the desktop, for the music to sound them.
pub(crate) fn appearances() -> Vec<f32> {
    grains::floaters()
        .iter()
        .map(|floater| floater.appears)
        .collect()
}

/// Whatever happens, it is over by now: half as long again as the story, for slow frames.
const LONGEST: Duration = Duration::from_millis((ENDS * 1500.0) as u64);
/// One grain drawn in this many, at each pace.
const STRIDES: [usize; 4] = [1, 2, 3, 4];
/// A frame later than this, in seconds, is a late one: between 60 and 40 a second.
const LATE: f32 = 0.021;
const INK: u32 = 0xf4efe7;

/// Whether this system puts a see-through window over the desktop, dock and panels.
const OVER_DESKTOP: bool = cfg!(any(target_os = "macos", windows));

/// What is made off the drawing thread before the opening starts.
struct Ready {
    sound: Sound,
    mark: Arc<RenderImage>,
}

/// Slows down by drawing fewer grains: a run of late frames drops a step, one late frame
/// among good ones changes nothing.
#[derive(Debug)]
struct Pace {
    level: usize,
    late: f32,
    seen: u32,
    /// Frames drawn, and the longest between two, in seconds: logged as it ends.
    frames: u32,
    longest: f32,
}

impl Pace {
    const fn new() -> Self {
        Self {
            level: 0,
            late: 0.0,
            seen: 0,
            frames: 0,
            longest: 0.0,
        }
    }

    fn frame(&mut self, seconds: f32) {
        self.frames += 1;
        // The first frame waits on the pictures' upload, with nothing yet to see.
        if self.frames > 1 {
            self.longest = self.longest.max(seconds);
        }
        self.seen += 1;
        // The first few upload the pictures.
        if self.seen < 10 {
            return;
        }
        self.late = self.late * 0.9 + if seconds > LATE { 0.1 } else { 0.0 };
        if self.late > 0.45 && self.level + 1 < STRIDES.len() {
            let down = if seconds > 0.045 { 2 } else { 1 };
            self.level = (self.level + down).min(STRIDES.len() - 1);
            self.late = 0.0;
            self.seen = 0;
        }
    }

    /// Draws one grain in this many.
    fn stride(&self) -> usize {
        STRIDES[self.level]
    }
}

pub struct Opening {
    /// Seconds since the first frame.
    clock: f32,
    pace: Pace,
    steps: Steps,
    palette: Palette,
    width: f32,
    height: f32,
    /// Where Musubi's window is on this screen, and how round its corners are.
    place: Bounds<Pixels>,
    round: f32,
    /// Where that window shows its onigiri, on this screen, for the mark to land on.
    target: Option<Bounds<Pixels>>,
    /// The desktop blurred behind, its strength set as night falls.
    #[cfg(target_os = "macos")]
    blur: Option<objc2::rc::Retained<objc2_app_kit::NSVisualEffectView>>,
    /// The mark without its face, which is drawn over it to move.
    mark: Arc<RenderImage>,
    last: Option<Instant>,
    sound: Option<Playing>,
    quiet: Option<Sound>,
    opened: bool,
    /// Whether every picture and shape has been painted once, out of sight.
    warmed: std::cell::Cell<bool>,

    finished: bool,
    model: Entity<Model>,
    /// Holds it at this moment, for a scene's still.
    held: Option<f32>,
}

/// How far each frame moves the story: whole refreshes of the screen, so motion is as even as
/// the screen shows it. A frame is drawn a few milliseconds early or late, and moved by just
/// that it jitters, as plain as a stutter at 60 Hz; what is left over is carried to the next.
#[derive(Default)]
struct Steps {
    owed: f32,
}

impl Steps {
    /// Seconds to move for a frame `seconds` after the last, on a screen redrawn every
    /// `refresh` seconds.
    fn take(&mut self, seconds: f32, refresh: Option<f32>) -> f32 {
        // Anything past these is no screen's refresh, so frames go by the clock alone.
        let Some(refresh) = refresh.filter(|every| (0.002..0.05).contains(every)) else {
            return seconds;
        };
        let due = seconds + self.owed;
        let step = (due / refresh).round() * refresh;
        self.owed = due - step;
        step
    }
}

/// Plays the opening, then shows Musubi's window; with nothing to play it on, shows the window.
pub fn play(model: Entity<Model>, cx: &mut App) {
    // Wayland names no main display, so there the first one is taken.
    let display = cx
        .primary_display()
        .or_else(|| cx.displays().into_iter().next());
    let Some(display) = display else {
        crate::show_window(cx);
        return;
    };
    // Kept before it plays: an opening that fails on this computer must not come back each start.
    model.update(cx, |model, cx| {
        model.saw_opening(cx);
        model.set_opening_playing(true, cx);
    });
    #[cfg(any(target_os = "macos", windows))]
    if held().is_none() {
        crate::prepare_window(cx);
    }
    let screen = display.bounds();
    let pixels = mark_pixels(screen.size.width.as_f32(), screen.size.height.as_f32());
    cx.spawn(async move |cx| {
        // Drawing the pictures and making the sound take a moment a slow computer would stumble on.
        let (sound, mark) = cx
            .background_executor()
            .spawn(async move {
                rice::rice();
                grains::rests();
                grains::floaters();
                lights::lights();
                let mark = image::RgbaImage::from_raw(pixels, pixels, icon::bare_mark(pixels))
                    .map(|image| rice::picture(&image));
                (crate::sound::make(), mark)
            })
            .await;
        cx.update(|cx| match mark {
            Some(mark) => open(model, display, Ready { sound, mark }, cx),
            None => {
                tracing::warn!("could not draw the mark for the opening");
                give_way(&model, cx);
            }
        });
    })
    .detach();
}

/// Opens the opening's window over the whole of `display`.
fn open(
    model: Entity<Model>,
    display: std::rc::Rc<dyn gpui::PlatformDisplay>,
    ready: Ready,
    cx: &mut App,
) {
    // A still is taken in a window like any other, not over the whole screen.
    let still = held().is_some();
    let bounds = if still {
        Bounds::centered(None, size(px(1440.0), px(900.0)), cx)
    } else {
        display.bounds()
    };
    let options = WindowOptions {
        window_bounds: Some(if OVER_DESKTOP || still {
            WindowBounds::Windowed(bounds)
        } else {
            WindowBounds::Fullscreen(bounds)
        }),
        titlebar: None,
        kind: if OVER_DESKTOP && !still {
            WindowKind::PopUp
        } else {
            WindowKind::Normal
        },
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        display_id: Some(display.id()),
        // The desktop shows through until night falls.
        window_background: WindowBackgroundAppearance::Transparent,
        inactive_frame_interval: None,
        app_id: Some("io.github.BrielOtero.Musubi".into()),
        ..Default::default()
    };
    let for_window = model.clone();
    let opened = cx.open_window(options, |window, cx| {
        #[cfg(target_os = "macos")]
        if !still {
            crate::glass::cover_screen(window);
        }
        cx.new(|cx| Opening::new(for_window, bounds, ready, window, cx))
    });
    match opened {
        Ok(window) => give_up_after(window, cx),
        Err(error) => {
            tracing::warn!(%error, "could not play the opening");
            give_way(&model, cx);
        }
    }
}

/// Shows Musubi's window as if the opening had played.
fn give_way(model: &Entity<Model>, cx: &mut App) {
    model.update(cx, |model, cx| model.set_opening_playing(false, cx));
    crate::show_window(cx);
}

/// The moment a scene holds the opening at.
fn held() -> Option<f32> {
    #[cfg(debug_assertions)]
    return crate::view::scene_opening().flatten();
    #[cfg(not(debug_assertions))]
    None
}

/// A window this large that never drew its last frame would lock the person out.
fn give_up_after(window: WindowHandle<Opening>, cx: &mut App) {
    cx.spawn(async move |cx| {
        cx.background_executor().timer(LONGEST).await;
        cx.update(|cx| {
            let _ = window.update(cx, |this, window, cx| this.finish(window, cx));
        });
    })
    .detach();
}

impl Opening {
    fn new(
        model: Entity<Model>,
        screen: Bounds<Pixels>,
        ready: Ready,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (width, height) = (screen.size.width.as_f32(), screen.size.height.as_f32());
        let place = crate::window_bounds(cx);
        let place = Bounds::new(place.origin - screen.origin, place.size);
        let prefs = model.read(cx).prefs;
        let dark = prefs
            .theme
            .is_dark(crate::view::is_dark(window.appearance()));
        // Closed from outside (Alt+F4 on Windows), it gives way as if it had played.
        cx.on_release(|this, cx| {
            if !this.finished {
                let model = this.model.clone();
                cx.defer(move |cx| give_way(&model, cx));
            }
        })
        .detach();
        Self {
            clock: 0.0,
            pace: Pace::new(),
            steps: Steps::default(),
            palette: Palette::new(crate::view::look(), dark, None),
            width,
            height,
            place,
            round: if cfg!(target_os = "macos") { 16.0 } else { 8.0 },
            target: None,
            #[cfg(target_os = "macos")]
            blur: crate::glass::blur_behind(window),
            mark: ready.mark,
            last: None,
            sound: None,
            quiet: Some(ready.sound),
            opened: false,
            warmed: std::cell::Cell::new(false),
            finished: false,
            model,
            held: held(),
        }
    }

    /// Moves on to now, and opens Musubi's window under itself when it is time.
    fn advance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A Wayland compositor sizes a full-screen window itself, not to the screen asked for.
        let given = window.viewport_size();
        if given.width.as_f32() > 0.0 && given.height.as_f32() > 0.0 {
            (self.width, self.height) = (given.width.as_f32(), given.height.as_f32());
        }
        if let Some(held) = self.held {
            self.clock = held;
            self.blur_desktop();
            return;
        }
        let now = Instant::now();
        let Some(last) = self.last.replace(now) else {
            // Only once shown: GPUI places the window as it shows it, undoing an earlier size.
            #[cfg(windows)]
            crate::mica::cover_screen(window);
            self.sound = self.quiet.take().and_then(Sound::play);
            return;
        };
        let seconds = (now - last).as_secs_f32();
        if seconds > LATE {
            tracing::debug!(
                at = self.clock,
                ms = seconds * 1000.0,
                "a slow frame in the opening"
            );
        }
        self.pace.frame(seconds);
        let refresh = window.refresh_interval(cx).map(|every| every.as_secs_f32());
        // Past a tenth of a second it runs slower rather than jump.
        self.clock += self.steps.take(seconds.min(0.1), refresh);
        self.blur_desktop();
        if self.clock >= OPENS_WINDOW && OVER_DESKTOP {
            self.follow_window(window, cx);
        }
        if self.clock >= ENDS {
            self.finish(window, cx);
        }
    }

    /// Blurs the desktop as night falls, sharp again around the window as the night closes.
    fn blur_desktop(&self) {
        let t = self.clock;
        // Off while night hides the whole desktop: the system blurs the screen anew each frame.
        let hidden = (DUSK.1..CLOSES.0).contains(&t);
        let amount = if hidden {
            0.0
        } else {
            smooth(span(span(t, DUSK.0, DUSK.1), 0.0, 0.6))
                * (1.0 - smooth(span(t, CLOSES.0, CLOSES.1)))
        };
        #[cfg(target_os = "macos")]
        if let Some(blur) = &self.blur {
            crate::glass::set_blur(blur, amount);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = amount;
    }

    /// Opens Musubi's window the first time, and keeps up with where it is and where it shows
    /// its onigiri: a system can place or size it after it opens, not where asked.
    fn follow_window(&mut self, window: &Window, cx: &mut Context<Self>) {
        let opens = !std::mem::replace(&mut self.opened, true);
        let this = cx.entity();
        let screen = window.bounds().origin;
        cx.defer(move |cx| {
            if opens {
                crate::show_window(cx);
            }
            let opened = this.read(cx).model.read(cx).window;
            let found = opened.and_then(|opened| {
                opened
                    .update(cx, |view, w, cx| (w.bounds(), view.onigiri_place(cx)))
                    .ok()
            });
            if let Some((place, seat)) = found {
                this.update(cx, |this, _| {
                    let origin = place.origin - screen;
                    this.place = Bounds::new(origin, place.size);
                    this.target = seat.map(|seat| Bounds::new(seat.origin + origin, seat.size));
                });
            }
        });
    }

    fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.finished, true) {
            return;
        }
        tracing::info!(
            stride = self.pace.stride(),
            per_second = (self.pace.frames as f32 / self.clock).round(),
            longest_ms = (self.pace.longest * 1000.0).round(),
            "the opening played"
        );
        let model = self.model.clone();
        let opened = self.opened;
        cx.defer(move |cx| {
            // The mark lands in the window now there is nothing left over it.
            model.update(cx, |model, cx| model.set_opening_playing(false, cx));
            if !opened {
                crate::show_window(cx);
            }
        });
        window.remove_window();
    }

    /// The word under the mark, and how much of it shows.
    fn unseen_word(&self) -> Option<(View, f32)> {
        (!self.warmed.get()).then(|| (View::of(self.width, self.height), 0.0))
    }

    fn word(&self) -> Option<(View, f32)> {
        let t = self.clock;
        let shown = EASE_OUT.at(span(t, WORD, WORD + 0.8))
            * (1.0 - span(t, CLOSES.0 - 0.2, CLOSES.0 + 0.4));
        (shown > 0.0).then(|| (View::of(self.width, self.height), shown))
    }
}

/// A canvas over the whole window painting with `paint`: GPUI fades a picture only through the
/// element it is in, so what fades on its own is painted in its own.
fn layer(this: Entity<Opening>, paint: fn(&Opening, &mut Window)) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_, (), window, cx| paint(this.read(cx), window),
    )
    .absolute()
    .size_full()
}

impl Render for Opening {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.advance(window, cx);
        if !self.finished && self.held.is_none() {
            window.request_animation_frame();
        }
        let this = cx.entity();
        let ink: Rgba = rgb(INK);
        div()
            .relative()
            .size_full()
            .child(layer(this.clone(), Opening::paint_under))
            .child(
                div()
                    .absolute()
                    .size_full()
                    .opacity(self.grains_shown())
                    .child(layer(this.clone(), Opening::paint_grains)),
            )
            .child(layer(this, Opening::paint_over))
            // Laid out unseen on the first frame too: shaping it takes 10 ms (measured on an
            // M3 Pro).
            .when_some(self.word().or(self.unseen_word()), |root, (view, shown)| {
                let (_, y) = view.at((0.0, WORD_Y + (1.0 - shown) * 10.0));
                let tall = 44.0 * view.unit;
                root.child(
                    div()
                        .absolute()
                        .left_0()
                        .w_full()
                        .top(px(y - tall * 0.7))
                        .flex()
                        .justify_center()
                        .opacity(shown)
                        .text_size(px(tall))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ink)
                        .child("musubi"),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use timing::{FILLS, LIGHTS};

    /// Frame gaps a screen redrawn every `refresh` seconds gives, each drawn up to a fifth of a
    /// refresh early or late, now and then one missed.
    fn jittered(refresh: f32, count: usize) -> Vec<f32> {
        let mut dice = crate::rice::Dice::new(7);
        let mut shown = 0.0_f32;
        let mut drawn = 0.0_f32;
        (1..=count)
            .map(|frame| {
                let missed = if frame % 37 == 0 { 1.0 } else { 0.0 };
                shown += refresh * (1.0 + missed);
                let at = shown + (dice.roll() - 0.5) * 0.4 * refresh;
                let gap = at - drawn;
                drawn = at;
                gap
            })
            .collect()
    }

    #[test]
    fn each_slower_pace_draws_fewer_grains() {
        assert!(STRIDES.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn every_frame_moves_by_whole_refreshes_on_any_screen() {
        for hertz in [60.0, 90.0, 120.0, 144.0, 165.0, 240.0, 360.0] {
            let refresh = 1.0 / hertz;
            let mut steps = Steps::default();
            let gaps = jittered(refresh, 2000);
            let mut moved = 0.0;
            for gap in &gaps {
                let step = steps.take(*gap, Some(refresh));
                let refreshes = step / refresh;
                assert!(
                    (refreshes - refreshes.round()).abs() < 1e-3,
                    "{step} at {hertz} Hz"
                );
                moved += step;
            }
            let passed: f32 = gaps.iter().sum();
            assert!(
                (moved - passed).abs() <= refresh,
                "keeps time at {hertz} Hz"
            );
        }
    }

    #[test]
    fn a_computer_slower_than_its_screen_still_keeps_time() {
        let mut steps = Steps::default();
        let moved: f32 = (0..850)
            .map(|_| steps.take(1.0 / 85.0, Some(1.0 / 120.0)))
            .sum();
        assert!((moved - 10.0).abs() < 0.01, "{moved}");
    }

    #[test]
    fn with_no_refresh_known_frames_go_by_the_clock() {
        let mut steps = Steps::default();
        assert_eq!(steps.take(0.013, None), 0.013);
        assert_eq!(steps.take(0.013, Some(0.0)), 0.013);
    }

    #[test]
    fn musubi_s_window_opens_while_night_covers_everything_and_nothing_moves() {
        assert!(OPENS_WINDOW >= DUSK.1, "the desktop is covered");
        // A fifth of a second for the window's first frame, and a margin.
        let quiet = (OPENS_WINDOW, OPENS_WINDOW + 0.25);
        for floater in grains::floaters() {
            assert!(floater.appears + 0.32 < quiet.0, "still popping in");
            assert!(floater.lights >= quiet.1, "lighting up");
            assert!(floater.launches >= quiet.1, "flying");
        }
        assert!(LIGHTS.0 >= quiet.1 && FILLS.0 > quiet.1);
    }

    /// Grains and lights painted in a frame at `t`, as `paint` draws them at full pace.
    fn drawn(t: f32) -> usize {
        let pile = if t < paint::BECOMES.1 {
            grains::rests()
                .iter()
                .filter(|rest| rest.lands - 0.06 <= t)
                .count()
        } else {
            0
        };
        let floating: usize = grains::floaters()
            .iter()
            .filter(|floater| floater.appears <= t && t < floater.lands + 0.45)
            .map(|floater| if t >= floater.lights { 2 } else { 1 })
            .sum();
        pile + floating
    }

    #[test]
    fn the_smooth_mark_rises_to_its_tip_without_a_jump() {
        let frames = (timing::FILLS.0 * 240.0) as usize..(timing::WHOLE * 240.0) as usize + 1;
        let shares: Vec<f32> = frames
            .filter_map(|f| paint::rising(f as f32 / 240.0))
            .collect();
        assert!(
            shares.last().is_some_and(|share| *share < 1e-3),
            "short of the tip"
        );
        let jump = shares
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        // A row of grains is some 3 % of the box: no more than that in a 240th of a second.
        assert!(jump < 0.035, "jumps by {jump}");
    }

    #[test]
    fn no_frame_paints_more_than_a_slow_computer_keeps_up_with() {
        // Pictures a frame, at most: `Pace` sheds grains past that.
        const MOST: usize = 1200;
        let busiest = (0..(ENDS * 60.0) as usize)
            .map(|frame| drawn(frame as f32 / 60.0))
            .max()
            .unwrap_or(0);
        assert!(busiest <= MOST, "{busiest} in a frame");
    }

    #[test]
    fn the_pictures_and_the_sound_are_made_before_the_first_frame() {
        // Made in `play` off the drawing thread; here, that each is quick to reach after.
        let started = std::time::Instant::now();
        grains::rests();
        grains::floaters();
        lights::lights();
        rice::rice();
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_slow_computer_draws_fewer_grains_and_one_hitch_changes_nothing() {
        let mut quick = Pace::new();
        for _ in 0..200 {
            quick.frame(1.0 / 60.0);
        }
        quick.frame(0.2);
        assert_eq!(quick.stride(), 1);
        let mut slow = Pace::new();
        for _ in 0..200 {
            slow.frame(1.0 / 25.0);
        }
        assert!(slow.stride() > 1);
    }
}
