//! The first time Musubi opens: one grain of rice falls on the desktop, night opens where it
//! lands, and all the rice rains, turns and writes the name; then the whole scene closes into
//! Musubi's window, where the first steps begin (`view::setup`). Played once, over every screen's
//! edge but the main display only, and never with reduced motion.
//!
//! It must run on any computer: everything is drawn from a few small pictures, in as few layers
//! as it takes, and `Pace` sheds grains when frames come late.

use std::time::{Duration, Instant};

use gpui::{
    App, AppContext as _, Bounds, Context, Entity, IntoElement, ParentElement as _, PathBuilder,
    Pixels, Point, Render, RenderImage, Rgba, Styled as _, Window, WindowBackgroundAppearance,
    WindowBounds, WindowHandle, WindowKind, WindowOptions, canvas, div, fill, linear_color_stop,
    linear_gradient, point, px, size, transparent_black,
};
use std::sync::{Arc, OnceLock};

use crate::{
    model::Model,
    motion::{Curve, EASE_OUT},
    palette::Palette,
    rice::{self, Dice, HEAP, Stage, Tone},
    sound::{Playing, Sound},
};

/// The moments, in seconds. `sound` keeps time with them.
const LANDS: f32 = 1.15;
const STILLS: f32 = 3.7;
const TURNS: f32 = 4.5;
const WRITES: f32 = 6.2;
const LETS_GO: f32 = 8.55;
const CLOSES: (f32, f32) = (8.6, 9.9);
const ENDS: f32 = 10.3;
/// The window under it opens while the word stands still, so a slow first frame is not seen.
const OPENS_WINDOW: f32 = 8.1;
/// Whatever happens, it is over by now.
const LONGEST: Duration = Duration::from_secs(25);

const ALL: usize = 3800;
/// Grains kept at each pace.
const PACES: [usize; 4] = [ALL, 2500, 1700, 1200];
/// A frame later than this, in seconds, is a late one: between 60 and 40 a second.
const LATE: f32 = 0.021;

type Colour = [f32; 3];

/// Each sky from its top to its foot, and how bright its stars are.
struct Sky {
    colours: [Colour; 3],
    stars: f32,
}

const SKIES: [Sky; 4] = [
    Sky {
        colours: [[11.0, 23.0, 48.0], [21.0, 48.0, 92.0], [42.0, 85.0, 134.0]],
        stars: 1.0,
    },
    Sky {
        colours: [
            [15.0, 31.0, 71.0],
            [43.0, 69.0, 133.0],
            [109.0, 116.0, 173.0],
        ],
        stars: 0.7,
    },
    Sky {
        colours: [
            [24.0, 44.0, 98.0],
            [82.0, 89.0, 154.0],
            [192.0, 138.0, 152.0],
        ],
        stars: 0.35,
    },
    Sky {
        colours: [
            [32.0, 65.0, 127.0],
            [127.0, 125.0, 178.0],
            [239.0, 174.0, 140.0],
        ],
        stars: 0.1,
    },
];
/// When each sky after the first starts to show.
const DAWNS: [f32; 3] = [4.5, 6.2, 7.2];
/// Where a sky's middle and foot colours are, as a share of its height.
const SKY_MIDDLE: f32 = 0.52;
const SKY_FOOT: f32 = 0.84;
const HILLS: [Colour; 2] = [[18.0, 38.0, 80.0], [11.0, 25.0, 54.0]];
const THREAD: Colour = [47.0, 141.0, 255.0];
const FOAM: Colour = [246.0, 241.0, 231.0];

const GLIDE: Curve = Curve::new(0.65, 0.0, 0.35, 1.0);

fn span(t: f32, from: f32, to: f32) -> f32 {
    ((t - from) / (to - from)).clamp(0.0, 1.0)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn rgb([r, g, b]: Colour, a: f32) -> Rgba {
    Rgba {
        r: r / 255.0,
        g: g / 255.0,
        b: b / 255.0,
        a,
    }
}

/// How light it is `t` seconds in.
fn sky(t: f32) -> Sky {
    let mut now = Sky { ..SKIES[0] };
    for (next, from) in SKIES[1..].iter().zip(DAWNS) {
        let light = GLIDE.at(span(t, from, from + 1.4));
        for (colour, to) in now.colours.iter_mut().zip(next.colours) {
            *colour = std::array::from_fn(|i| mix(colour[i], to[i], light));
        }
        now.stars = mix(now.stars, next.stars, light);
    }
    now
}

/// The sun's middle down the stage: hidden behind the hills, then up in one slow rise.
fn sun(t: f32) -> f32 {
    const RISE: Curve = Curve::new(0.45, 0.0, 0.35, 1.0);
    mix(730.0, 385.0, RISE.at(span(t, 4.2, 8.9)))
}

/// Half the sun's width, on the stage.
const SUN: f32 = 148.0;
const SUN_COLOUR: Colour = [242.0, 138.0, 98.0];

/// How many grains this computer keeps up with: it only ever goes down, and one late frame
/// among good ones changes nothing.
#[derive(Debug)]
struct Pace {
    level: usize,
    /// The recent share of late frames.
    late: f32,
    seen: u32,
}

impl Pace {
    const fn new() -> Self {
        Self {
            level: 0,
            late: 0.0,
            seen: 0,
        }
    }

    fn frame(&mut self, seconds: f32) {
        self.seen += 1;
        // The first few upload the pictures.
        if self.seen < 10 {
            return;
        }
        self.late = self.late * 0.9 + if seconds > LATE { 0.1 } else { 0.0 };
        if self.late > 0.45 && self.level + 1 < PACES.len() {
            let down = if seconds > 0.045 { 2 } else { 1 };
            self.level = (self.level + down).min(PACES.len() - 1);
            self.late = 0.0;
            self.seen = 0;
        }
    }

    fn grains(&self) -> usize {
        PACES[self.level]
    }

    /// Fewer grains are drawn larger, so what they draw stays full.
    fn larger(&self) -> f32 {
        (ALL as f32 / self.grains() as f32).powf(0.4)
    }
}

#[derive(Clone, Debug)]
struct Grain {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    turn: f32,
    spin: f32,
    /// How near the eye: past 2 it is out of focus.
    near: f32,
    /// Two rolls that make each grain move a little its own way.
    lag: f32,
    aside: f32,
    /// Where it is going.
    to: (f32, f32),
    /// How much of it is left, from 1 to 0: it goes by shrinking.
    left: f32,
    shade: usize,
}

impl Grain {
    fn soft(&self) -> bool {
        self.near > 2.0
    }

    /// Pulled to where it is going, `pull` strong, settling without much swing.
    fn spring(&mut self, dt: f32, pull: f32, still: f32) {
        let pull = pull * (0.55 + self.lag * 0.9);
        let drag = still * pull.sqrt();
        self.vx += ((self.to.0 - self.x) * pull - self.vx * drag) * dt;
        self.vy += ((self.to.1 - self.y) * pull - self.vy * drag) * dt;
        self.x += self.vx * dt;
        self.y += self.vy * dt;
    }
}

/// The rice, and where it goes second by second. Knows nothing of drawing, so a test can run it.
struct Storm {
    grains: Vec<Grain>,
    width: f32,
    height: f32,
    clock: f32,
    wrote: bool,
    let_go: bool,
    /// Where Musubi's window is on this screen, and its stage.
    window: Bounds<Pixels>,
    dice: Dice,
}

impl Storm {
    fn new(width: f32, height: f32, window: Bounds<Pixels>) -> Self {
        let mut dice = Dice::new(5);
        let grains = (0..ALL)
            .map(|i| Grain {
                x: dice.roll() * width,
                y: -60.0 - dice.roll() * height * 1.5,
                vx: 0.0,
                vy: 200.0 + dice.roll() * 300.0,
                turn: dice.roll() * 6.3,
                spin: (dice.roll() - 0.5) * 5.0,
                near: if i >= HEAP && i % 26 == 0 {
                    2.6 + dice.roll() * 2.0
                } else {
                    0.55 + dice.roll() * 0.75
                },
                lag: dice.roll(),
                aside: dice.roll(),
                to: (0.0, 0.0),
                left: 1.0,
                shade: i % 3,
            })
            .collect();
        Self {
            grains,
            width,
            height,
            clock: 0.0,
            wrote: false,
            let_go: false,
            window,
            dice,
        }
    }

    fn stage(&self) -> Stage {
        let within = Stage::within(
            self.window.size.width.as_f32(),
            self.window.size.height.as_f32(),
        );
        Stage {
            left: within.left + self.window.origin.x.as_f32(),
            top: within.top + self.window.origin.y.as_f32(),
            ..within
        }
    }

    fn half(&self, grain: &Grain) -> f32 {
        if grain.soft() {
            grain.near * 6.4
        } else {
            mix(5.4, 8.4, (grain.near - 0.55) / 0.75) * (self.width / 1900.0).max(0.75)
        }
    }

    fn write(&mut self) {
        let wide = (self.width * 0.78).min(self.height * 1.5);
        let (cx, cy) = (self.width / 2.0, self.height * 0.47);
        for (grain, (x, y)) in self.grains.iter_mut().zip(rice::word(ALL)) {
            grain.to = (cx + x * wide, cy + y * wide);
        }
        self.wrote = true;
    }

    fn let_go(&mut self) {
        let stage = self.stage();
        for (grain, loose) in self.grains.iter_mut().zip(rice::heap()) {
            grain.to = stage.at(loose.x, loose.y);
            grain.shade = loose.shade;
        }
        for grain in &mut self.grains[HEAP..] {
            grain.vx += (self.dice.roll() - 0.5) * 700.0;
            grain.vy -= self.dice.roll() * 420.0;
        }
        self.let_go = true;
    }

    /// Moves the first `count` grains on by `dt` seconds.
    fn step(&mut self, dt: f32, count: usize) {
        self.clock += dt;
        let t = self.clock;
        if t < LANDS {
            return;
        }
        if t >= WRITES && !self.wrote {
            self.write();
        }
        if t >= LETS_GO && !self.let_go {
            self.let_go();
        }
        let (width, height) = (self.width, self.height);
        let stop = (-5.0 * dt).exp();
        let reach = width.hypot(height) * 0.55;
        let drawn_in = GLIDE.at(span(t, TURNS, WRITES + 0.1));
        let settled = span(t, LETS_GO, ENDS - 0.2);
        for (i, grain) in self.grains.iter_mut().take(count).enumerate() {
            let fast = ((grain.vx.abs() + grain.vy.abs()) / 300.0).clamp(0.02, 1.6);
            grain.turn += grain.spin * dt * fast;
            if t < STILLS {
                grain.vy = (grain.vy + 1300.0 * grain.near * dt).min(1150.0 * grain.near.min(2.2));
                grain.vx += ((grain.y * 0.006 + i as f32).sin() * 40.0 - grain.vx) * dt * 2.0;
                grain.x += grain.vx * dt;
                grain.y += grain.vy * dt;
                if grain.y > height + 40.0 {
                    grain.y = -40.0 - grain.aside * height * 0.5;
                    grain.x = self.dice.roll() * width;
                    grain.vy *= 0.6;
                }
            } else if t < TURNS {
                grain.vx *= stop;
                grain.vy *= stop;
                grain.x += grain.vx * dt;
                grain.y += grain.vy * dt + (t * 2.0 + i as f32).sin() * 12.0 * dt;
                if grain.y < -20.0 {
                    grain.y = grain.aside * height;
                }
            } else if t < WRITES {
                // Three arms, the middle turning faster than the ends.
                let far = reach * (0.05 + grain.lag.powf(0.62)) * (1.0 - 0.58 * drawn_in);
                let angle = (i % 3) as f32 * std::f32::consts::TAU / 3.0
                    + grain.lag * 5.2
                    + (t - TURNS) * (1.3 + 2.4 * (1.0 - grain.lag))
                    + (grain.aside - 0.5) * 0.75;
                grain.to = (
                    width / 2.0 + angle.cos() * far,
                    height / 2.0 + angle.sin() * far * 0.58,
                );
                grain.spring(dt, 46.0, 1.7);
            } else if t < LETS_GO {
                if grain.soft() {
                    grain.left = (grain.left - dt * 2.4).max(0.0);
                }
                grain.spring(dt, 46.0, 1.7);
            } else if i < HEAP {
                if settled > grain.aside * 0.35 {
                    grain.spring(dt, 60.0 + 90.0 * settled, 2.0);
                } else {
                    grain.vy += 900.0 * dt;
                    grain.x += grain.vx * dt;
                    grain.y += grain.vy * dt;
                }
            } else {
                grain.vy += 1500.0 * dt;
                grain.x += grain.vx * dt;
                grain.y += grain.vy * dt;
                grain.left = (1.0 - settled * 2.2).clamp(0.0, 1.0);
            }
        }
    }
}

/// What it is painted from besides the rice.
struct Pictures {
    /// The light around the sun, twice its width.
    halo: Arc<RenderImage>,
    /// A soft round light, for the first grain.
    glow: Arc<RenderImage>,
}

fn pictures() -> &'static Pictures {
    static PICTURES: OnceLock<Pictures> = OnceLock::new();
    PICTURES.get_or_init(|| {
        let round = |side: u32, colour: [u8; 3], strength: &dyn Fn(f32) -> f32| {
            let middle = side as f32 / 2.0;
            rice::picture(&image::RgbaImage::from_fn(side, side, |x, y| {
                let d = (x as f32 + 0.5 - middle).hypot(y as f32 + 0.5 - middle) / middle;
                let [r, g, b] = colour;
                let alpha = strength(d).clamp(0.0, 1.0);
                image::Rgba([r, g, b, (alpha * 255.0).round() as u8])
            }))
        };
        Pictures {
            halo: round(256, SUN_COLOUR.map(|part| part as u8), &|d| {
                0.4 * ((1.0 - d) / 0.55).clamp(0.0, 1.0).powi(2)
            }),
            glow: round(256, [255, 246, 226], &|d| 0.75 * (1.0 - d).max(0.0).powi(3)),
        }
    })
}

/// A line through `points`, smooth at each, as points close enough to draw straight between,
/// each with the length up to it.
fn smooth(points: &[(f32, f32)], between: usize) -> Vec<(f32, f32, f32)> {
    let at = |i: isize| points[i.clamp(0, points.len() as isize - 1) as usize];
    let mut line: Vec<(f32, f32, f32)> = Vec::new();
    for i in 0..points.len() as isize - 1 {
        let (a, b, c, d) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        for step in 0..between {
            let t = step as f32 / between as f32;
            let one = |a: f32, b: f32, c: f32, d: f32| {
                0.5 * (2.0 * b
                    + (c - a) * t
                    + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t
                    + (3.0 * b - a - 3.0 * c + d) * t * t * t)
            };
            let (x, y) = (one(a.0, b.0, c.0, d.0), one(a.1, b.1, c.1, d.1));
            let length = line
                .last()
                .map_or(0.0, |(px, py, l)| l + (x - px).hypot(y - py));
            line.push((x, y, length));
        }
    }
    line
}

/// Points of the thread between crossings of the word: it goes under the letters, then over.
const WEAVE: usize = 24;

pub struct Opening {
    storm: Storm,
    pace: Pace,
    palette: Palette,
    /// Whether the desktop shows through until night opens; else it starts at night.
    over_desktop: bool,
    began: Option<Instant>,
    last: Option<Instant>,
    thread: Vec<(f32, f32, f32)>,
    stars: Vec<(f32, f32, f32, f32)>,
    sound: Option<Playing>,
    quiet: Option<Sound>,
    opened: bool,
    finished: bool,
    model: Entity<Model>,
    /// Holds it at this moment, for a scene's still.
    held: Option<f32>,
}

/// Whether this system puts a see-through window over the desktop, dock and panels.
const OVER_DESKTOP: bool = cfg!(any(target_os = "macos", windows));

/// Plays the opening, then shows Musubi's window; with nothing to play it on, shows the window.
pub fn play(model: Entity<Model>, cx: &mut App) {
    let Some(display) = cx.primary_display() else {
        crate::show_window(cx);
        return;
    };
    cx.spawn(async move |cx| {
        // Drawing the rice and making the sound take a moment a slow computer would stumble on.
        let sound = cx
            .background_executor()
            .spawn(async {
                rice::rice();
                rice::heap();
                pictures();
                crate::sound::make()
            })
            .await;
        cx.update(|cx| {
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
                window_background: WindowBackgroundAppearance::Transparent,
                inactive_frame_interval: None,
                app_id: Some("io.github.BrielOtero.Musubi".into()),
                ..Default::default()
            };
            let opened = cx.open_window(options, |window, cx| {
                #[cfg(target_os = "macos")]
                if !still {
                    crate::glass::cover_screen(window);
                }
                let model = model.clone();
                cx.new(|cx| Opening::new(model, bounds, sound, window, cx))
            });
            match opened {
                Ok(window) => give_up_after(window, cx),
                Err(error) => {
                    tracing::warn!(%error, "could not play the opening");
                    crate::show_window(cx);
                }
            }
        });
    })
    .detach();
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
        sound: Sound,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (width, height) = (screen.size.width.as_f32(), screen.size.height.as_f32());
        let held = held();
        let place = crate::window_bounds(cx);
        let place = Bounds::new(place.origin - screen.origin, place.size);
        let prefs = model.read(cx).prefs;
        let dark = prefs
            .theme
            .is_dark(crate::view::is_dark(window.appearance()));
        let mut dice = Dice::new(13);
        let thread: Vec<(f32, f32)> = [
            (-0.06, 0.64),
            (0.1, 0.6),
            (0.2, 0.3),
            (0.29, 0.64),
            (0.4, 0.33),
            (0.5, 0.63),
            (0.6, 0.32),
            (0.7, 0.62),
            (0.8, 0.3),
            (0.9, 0.58),
            (1.1, 0.4),
        ]
        .map(|(x, y)| (x * width, y * height))
        .to_vec();
        Self {
            storm: Storm::new(width, height, place),
            pace: Pace::new(),
            palette: Palette::new(prefs.style.look(), dark, None),
            over_desktop: OVER_DESKTOP,
            began: None,
            last: None,
            thread: smooth(&thread, WEAVE),
            stars: (0..160)
                .map(|_| {
                    (
                        dice.roll() * width,
                        dice.roll().powf(1.6) * height * 0.75,
                        0.5 + dice.roll(),
                        dice.roll() * 0.7,
                    )
                })
                .collect(),
            sound: None,
            quiet: Some(sound),
            opened: false,
            finished: false,
            model,
            held,
        }
    }

    /// Moves on to now, and opens Musubi's window under itself when it is time.
    fn advance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        if let Some(held) = self.held {
            while self.storm.clock < held {
                self.storm.step(1.0 / 90.0, ALL);
            }
            return;
        }
        let Some(last) = self.last.replace(now) else {
            return;
        };
        if self.began.is_none() {
            self.began = Some(now);
            self.sound = self.quiet.take().and_then(Sound::play);
        }
        let seconds = (now - last).as_secs_f32();
        self.pace.frame(seconds);
        // Past a tenth of a second it runs slower rather than jump.
        let dt = seconds.min(0.1);
        let steps = (dt / 0.025).ceil().max(1.0);
        for _ in 0..steps as usize {
            self.storm.step(dt / steps, self.pace.grains());
        }
        if self.storm.clock >= OPENS_WINDOW && OVER_DESKTOP && !self.opened {
            self.opened = true;
            let this = cx.entity();
            let screen = window.bounds().origin;
            cx.defer(move |cx| {
                crate::show_window(cx);
                let opened = this.read(cx).model.read(cx).window;
                let place = opened.and_then(|opened| opened.update(cx, |_, w, _| w.bounds()).ok());
                if let Some(place) = place {
                    this.update(cx, |this, _| {
                        this.storm.window = Bounds::new(place.origin - screen, place.size);
                    });
                }
            });
        }
        if self.storm.clock >= ENDS {
            self.finish(window, cx);
        }
    }

    fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.finished, true) {
            return;
        }
        self.sound = None;
        tracing::info!(grains = self.pace.grains(), "the opening played");
        if !self.opened {
            cx.defer(crate::show_window);
        }
        window.remove_window();
    }

    /// The world's edges now: the whole screen, closing into the window.
    fn world(&self) -> (Bounds<Pixels>, f32) {
        let t = self.storm.clock;
        let closed = GLIDE.at(span(t, CLOSES.0, CLOSES.1));
        let to = self.storm.window;
        // On whole points: the sky, the land and its edge each round their own way, and a line
        // of one would show past another.
        let edge = |from: f32, to: Pixels| mix(from, to.as_f32(), closed).round();
        let corner = point(px(edge(0.0, to.origin.x)), px(edge(0.0, to.origin.y)));
        let far = point(
            px(edge(self.storm.width, to.right())),
            px(edge(self.storm.height, to.bottom())),
        );
        let round = if cfg!(target_os = "macos") { 16.0 } else { 8.0 };
        (Bounds::from_corners(corner, far), round * closed)
    }

    fn paint_sky(&self, now: &Sky, window: &mut Window) {
        let (width, height, t) = (self.storm.width, self.storm.height, self.storm.clock);
        let [top, middle, foot] = now.colours;
        let colour_at = |share: f32| {
            let (from, to, along) = if share < SKY_MIDDLE {
                (top, middle, share / SKY_MIDDLE)
            } else {
                (middle, foot, span(share, SKY_MIDDLE, SKY_FOOT))
            };
            std::array::from_fn(|i| mix(from[i], to[i], along))
        };
        let open = if self.over_desktop {
            span(t, LANDS, 2.2)
        } else {
            1.0
        };
        if open < 1.0 {
            // A round hole cannot be cut in a gradient: thin bands make one, their steps
            // under the ring painted on its edge.
            let radius = width.hypot(height) * 0.52 * EASE_OUT.at(open);
            let (cx, cy) = (width / 2.0, height / 2.0);
            const BAND: f32 = 4.0;
            let mut y = (cy - radius).max(0.0);
            while y < (cy + radius).min(height) {
                let half = (radius * radius - (y + BAND / 2.0 - cy).powi(2))
                    .max(0.0)
                    .sqrt();
                let band = Bounds::new(point(px(cx - half), px(y)), size(px(half * 2.0), px(BAND)));
                window.paint_quad(fill(band, rgb(colour_at(y / height), 1.0)));
                y += BAND;
            }
            return;
        }
        let (world, round) = self.world();
        let (left, right, tall) = (world.left(), world.right(), world.size.height.as_f32());
        let at = |share: f32| world.top() + px(tall * share);
        let part =
            |from: f32, to: f32| Bounds::from_corners(point(left, at(from)), point(right, at(to)));
        let down = |from: Colour, to: Colour| {
            linear_gradient(
                180.0,
                linear_color_stop(rgb(from, 1.0), 0.0),
                linear_color_stop(rgb(to, 1.0), 1.0),
            )
        };
        let mut first = fill(part(0.0, SKY_MIDDLE), down(top, middle));
        first.corner_radii.top_left = px(round);
        first.corner_radii.top_right = px(round);
        window.paint_quad(first);
        window.paint_quad(fill(part(SKY_MIDDLE, SKY_FOOT), down(middle, foot)));
        let mut last = fill(part(SKY_FOOT, 1.0), rgb(foot, 1.0));
        last.corner_radii.bottom_left = px(round);
        last.corner_radii.bottom_right = px(round);
        window.paint_quad(last);
    }

    fn paint_land(&self, now: &Sky, window: &mut Window) {
        let (width, height, t) = (self.storm.width, self.storm.height, self.storm.clock);
        // Night has to cover the screen before there is land in it.
        let shown = span(t, 1.9, 2.5);
        if shown <= 0.0 {
            return;
        }
        // The whole land closes into the window with the sky.
        let closed = GLIDE.at(span(t, CLOSES.0, CLOSES.1));
        let (open, shut) = (Stage::within(width, height), self.storm.stage());
        let stage = Stage {
            left: mix(open.left, shut.left, closed),
            top: mix(open.top, shut.top, closed),
            unit: mix(open.unit, shut.unit, closed),
        };
        let (world, _) = self.world();
        let (left, top) = (world.left().as_f32(), world.top().as_f32());
        let (wide, tall) = (world.size.width.as_f32(), world.size.height.as_f32());
        for (x, y, r, bright) in &self.stars {
            let at = point(px(left + x / width * wide), px(top + y / height * tall));
            let star = Bounds::centered_at(at, size(px(r * 2.0), px(r * 2.0)));
            let white = rgb([255.0, 255.0, 255.0], bright * now.stars * shown);
            window.paint_quad(fill(star, white).corner_radii(px(*r)));
        }
        // On whole pixels, its size too: rounded each on its own, its edge would tremble.
        let whole = |points: f32| {
            let scale = window.scale_factor();
            (points * scale).round() / scale
        };
        let (x, y) = stage.at(698.0, sun(t));
        let middle = point(px(whole(x)), px(whole(y)));
        let radius = whole(SUN * stage.unit);
        let disc = size(px(radius * 2.0), px(radius * 2.0));
        let halo = size(px(radius * 4.0), px(radius * 4.0));
        rice::paint_picture(&pictures().halo, Bounds::centered_at(middle, halo), window);
        window.paint_quad(
            fill(Bounds::centered_at(middle, disc), rgb(SUN_COLOUR, shown))
                .corner_radii(px(radius)),
        );
        for (which, colour) in HILLS.iter().enumerate() {
            let mut hill = PathBuilder::fill();
            let foot = px(top + tall + 4.0);
            let mut outline = vec![point(px(left), foot)];
            for i in 0..=48 {
                let x = left + wide * i as f32 / 48.0;
                let along = (x - stage.left) / stage.unit;
                let y = if which == 0 {
                    497.0 - 44.0 * (along / 300.0 + 0.45).sin()
                } else {
                    572.0 + 22.0 * (along / 420.0 + 0.6).sin()
                };
                outline.push(point(px(x), px(stage.at(0.0, y).1)));
            }
            outline.push(point(px(left + wide), foot));
            hill.add_polygon(&outline, true);
            if let Ok(hill) = hill.build() {
                window.paint_path(hill, rgb(*colour, shown));
            }
        }
    }

    fn paint_thread(&self, over: bool, window: &mut Window) {
        let t = self.storm.clock;
        let (out, on) = (GLIDE.at(span(t, 8.4, 9.1)), GLIDE.at(span(t, 6.7, 7.9)));
        if on <= 0.0 || out >= 1.0 {
            return;
        }
        let whole = self.thread.last().map_or(0.0, |last| last.2);
        let (from, to) = (out * whole, on * whole);
        for (wide, colour, alpha) in [
            (13.0, [6.0, 16.0, 44.0], 0.35),
            (9.0, THREAD, 1.0),
            (3.0, [190.0, 222.0, 255.0], 0.85),
        ] {
            let mut path = PathBuilder::stroke(px(wide));
            let mut drawn = false;
            for (i, pair) in self.thread.windows(2).enumerate() {
                let ((ax, ay, a), (bx, by, b)) = (pair[0], pair[1]);
                if (i / WEAVE % 2 == 1) != over || b < from || a > to {
                    continue;
                }
                let at = |length: f32| {
                    let share = span(length, a, b.max(a + 0.001));
                    point(px(mix(ax, bx, share)), px(mix(ay, by, share)))
                };
                // A little past each end, so no gap shows between pieces.
                path.move_to(at(from.max(a)));
                path.line_to(at(to.min(b)));
                drawn = true;
            }
            if drawn && let Ok(path) = path.build() {
                window.paint_path(path, rgb(colour, alpha));
            }
        }
    }

    fn paint_rice(&self, window: &mut Window) {
        let t = self.storm.clock;
        let rice = rice::rice();
        let larger = self.pace.larger();
        let unit = self.storm.stage().unit;
        let settled = span(t, LETS_GO, ENDS - 0.2);
        let toasted = !self.palette.dark && t > 9.2;
        let heap = rice::heap();
        let height = self.storm.height;
        for (i, grain) in self
            .storm
            .grains
            .iter()
            .take(self.pace.grains())
            .enumerate()
        {
            if grain.left <= 0.0 || grain.y < -40.0 || grain.y > height + 40.0 {
                continue;
            }
            let (mut half, mut turn) = (self.storm.half(grain) * larger * grain.left, grain.turn);
            let tone = if grain.soft() {
                Tone::Soft
            } else if toasted {
                Tone::Toasted
            } else {
                Tone::Plain
            };
            if let Some(loose) = heap.get(i).filter(|_| settled > 0.0) {
                // It comes to rest just as the first step draws it.
                half = mix(half, loose.half * unit, settled);
                turn = mix(turn.rem_euclid(std::f32::consts::PI), loose.turn, settled);
            }
            rice.paint((grain.x, grain.y), turn, half, tone, grain.shade, window);
        }
    }

    fn paint_rings(&self, window: &mut Window) {
        let (width, height, t) = (self.storm.width, self.storm.height, self.storm.clock);
        if !self.over_desktop {
            return;
        }
        let centre = point(px(width / 2.0), px(height / 2.0));
        let edge = width.hypot(height) * 0.52;
        for (reach, lasts, wide) in [(edge, 1.05, 11.0), (240.0, 0.9, 4.0)] {
            let x = span(t, LANDS, LANDS + lasts);
            if x <= 0.0 || x >= 1.0 {
                continue;
            }
            let radius = reach * EASE_OUT.at(x);
            ring(
                centre,
                radius + wide / 2.0,
                wide,
                rgb(FOAM, 0.9 * (1.0 - x * 0.5)),
                window,
            );
        }
    }

    fn paint(&self, window: &mut Window) {
        let t = self.storm.clock;
        let whole = Bounds::new(
            Point::default(),
            size(px(self.storm.width), px(self.storm.height)),
        );
        if t < LANDS && self.over_desktop {
            let fallen = span(t, 0.0, LANDS);
            let at = (
                self.storm.width / 2.0,
                mix(-60.0, self.storm.height / 2.0, fallen * fallen),
            );
            let light = px(380.0);
            window.paint_layer(whole, |window| {
                let around = Bounds::centered_at(point(px(at.0), px(at.1)), size(light, light));
                rice::paint_picture(&pictures().glow, around, window);
            });
            window.paint_layer(whole, |window| {
                rice::rice().paint(at, 0.5 + fallen * 5.0, 19.0, Tone::Plain, 0, window);
            });
            return;
        }
        let now = sky(t);
        window.paint_layer(whole, |window| self.paint_sky(&now, window));
        let (world, round) = self.world();
        let app = span(t, 8.7, 9.6);
        if app < 1.0 {
            window.with_content_mask(Some(gpui::ContentMask { bounds: world }), |window| {
                self.paint_land(&now, window);
            });
        }
        if app > 0.0 {
            let mut plain = self.palette.content;
            plain.a = GLIDE.at(app);
            window.paint_layer(whole, |window| {
                window.paint_quad(fill(world, plain).corner_radii(px(round)));
            });
        }
        window.paint_layer(whole, |window| self.paint_thread(false, window));
        window.paint_layer(whole, |window| self.paint_rice(window));
        window.paint_layer(whole, |window| self.paint_thread(true, window));
        window.paint_layer(whole, |window| self.paint_rings(window));
    }
}

/// A circle's edge, `wide` thick inside `radius`.
pub fn ring(centre: Point<Pixels>, radius: f32, wide: f32, colour: Rgba, window: &mut Window) {
    let side = px(radius * 2.0);
    window.paint_quad(
        fill(
            Bounds::centered_at(centre, size(side, side)),
            transparent_black(),
        )
        .corner_radii(px(radius))
        .border_widths(px(wide))
        .border_color(colour),
    );
}

impl Render for Opening {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.advance(window, cx);
        if !self.finished && self.held.is_none() {
            window.request_animation_frame();
        }
        let this = cx.entity();
        div().size_full().child(
            canvas(
                |_, _, _| {},
                move |_, (), window, cx| {
                    let this = this.clone();
                    this.read(cx).paint(window);
                },
            )
            .size_full(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn storm() -> Storm {
        let window = Bounds::new(point(px(40.0), px(60.0)), size(px(1360.0), px(800.0)));
        Storm::new(1440.0, 900.0, window)
    }

    fn run(storm: &mut Storm, until: f32, dt: f32, count: usize) {
        while storm.clock < until {
            storm.step(dt, count);
        }
    }

    #[test]
    fn the_rice_ends_on_the_heap_the_first_step_draws_at_any_speed() {
        for (dt, count) in [(1.0 / 120.0, ALL), (1.0 / 60.0, ALL), (0.025, PACES[3])] {
            let mut storm = storm();
            run(&mut storm, ENDS, dt, count);
            let stage = storm.stage();
            let off = storm
                .grains
                .iter()
                .zip(rice::heap())
                .map(|(grain, loose)| {
                    let (x, y) = stage.at(loose.x, loose.y);
                    (grain.x - x).hypot(grain.y - y)
                })
                .fold(0.0_f32, f32::max);
            assert!(off < 3.0, "a grain {off} points off at {dt} s a frame");
            assert!(
                storm.grains[HEAP..count]
                    .iter()
                    .all(|grain| grain.left == 0.0)
            );
        }
    }

    #[test]
    fn the_word_is_written_before_it_lets_go() {
        let mut storm = storm();
        run(&mut storm, 7.9, 1.0 / 60.0, ALL);
        let off = storm
            .grains
            .iter()
            .map(|grain| (grain.x - grain.to.0).hypot(grain.y - grain.to.1));
        assert!(off.fold(0.0_f32, f32::max) < 12.0);
        assert!(
            storm
                .grains
                .iter()
                .filter(|grain| grain.soft())
                .all(|grain| grain.left == 0.0)
        );
    }

    #[test]
    fn a_slow_computer_gets_fewer_grains_and_one_hitch_changes_nothing() {
        let mut quick = Pace::new();
        for i in 0..600 {
            quick.frame(if i % 50 == 0 { 0.08 } else { 0.0167 });
        }
        assert_eq!(quick.grains(), ALL);

        let mut slow = Pace::new();
        (0..600).for_each(|_| slow.frame(0.033));
        assert_eq!(slow.grains(), PACES[PACES.len() - 1]);
        assert!(slow.grains() > HEAP, "enough for the heap");
        assert!(slow.larger() > 1.3);
    }

    #[test]
    fn the_sky_only_gets_lighter() {
        let mut last = sky(0.0);
        for tenth in 1..110 {
            let now = sky(tenth as f32 / 10.0);
            assert!(now.stars <= last.stars);
            assert!(now.colours[2][0] >= last.colours[2][0]);
            last = now;
        }
    }

    #[test]
    fn the_sun_comes_up_in_one_go_from_behind_the_hills() {
        assert!(sun(0.0) - SUN > 572.0, "hidden at night");
        let heights: Vec<f32> = (0..=100)
            .map(|i| sun(4.2 + 4.7 * i as f32 / 100.0))
            .collect();
        let steps: Vec<f32> = heights.windows(2).map(|pair| pair[0] - pair[1]).collect();
        assert!(steps.iter().all(|step| *step >= 0.0), "never back down");
        let fastest = steps
            .iter()
            .position(|step| *step == steps.iter().copied().fold(0.0, f32::max))
            .unwrap();
        assert!(steps[..fastest].is_sorted(), "faster and faster");
        assert!(steps[fastest..].is_sorted_by(|a, b| a >= b), "then slower");
    }

    #[test]
    fn a_smooth_line_goes_through_its_points_and_measures_itself() {
        let line = smooth(&[(0.0, 0.0), (10.0, 0.0), (20.0, 0.0)], 10);
        assert_eq!((line[0].0, line[10].0), (0.0, 10.0));
        assert!((line[10].2 - 10.0).abs() < 0.2);
        assert!(line.windows(2).all(|pair| pair[1].2 > pair[0].2));
    }
}
