//! Colours, corners and control shapes for each system's look, light and dark. The window
//! keeps one layout everywhere; these are the manners each system expects of it (DESIGN.md,
//! Colors and Shapes).

use gpui::{Rgba, rgb, rgba};

use crate::prefs::Look;

/// How a set of tabs is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tabs {
    /// A segmented capsule with the chosen tab raised (macOS, GNOME).
    Capsule,
    /// Plain text with an accent line under the chosen one (Windows' SelectorBar, KDE).
    Underline,
}

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub look: Look,
    pub dark: bool,
    /// The window behind everything; clear in the Mac look, for macOS's sidebar material to show.
    pub window: Rgba,
    pub sidebar: Rgba,
    /// The main area beside the sidebar.
    pub content: Rgba,
    /// The panel the mouse picture sits on.
    pub canvas: Rgba,
    pub chrome: Rgba,
    pub text: Rgba,
    pub muted: Rgba,
    pub card: Rgba,
    pub card_hover: Rgba,
    pub border: Rgba,
    /// A selected row in a list.
    pub selected: Rgba,
    pub control: Rgba,
    pub control_border: Rgba,
    /// The chosen part of a segmented control and its text.
    pub segment: Rgba,
    pub segment_text: Rgba,
    pub accent: Rgba,
    pub accent_soft: Rgba,
    /// Text drawn on an accent fill.
    pub on_accent: Rgba,
    pub ok: Rgba,
    pub warn: Rgba,
    /// The dots marking each control on the mouse's photo.
    pub dot_fill: Rgba,
    pub dot_border: Rgba,
    /// Grains of rice in What's new: the mark's own rice in the dark, its shade in the
    /// light, where white would vanish (DESIGN.md, The mark).
    pub rice: Rgba,
    pub radius_control: f32,
    pub radius_card: f32,
    pub radius_group: f32,
    pub tabs: Tabs,
    /// Windows marks a selected row with a short accent bar on its left edge.
    pub selection_bar: bool,
    /// The UI fonts to try, in order, before the system's default.
    pub fonts: &'static [&'static str],
}

impl Palette {
    /// `fill` made solid, as over the system's material where the window shows it through:
    /// what floats over the page hides what is under it. Windows' own dialogs are this base
    /// (WinUI SolidBackgroundFillColorBase).
    pub fn solid(&self, fill: Rgba) -> Rgba {
        let base = rgb(if self.dark { 0x202020 } else { 0xf3f3f3 });
        let t = fill.a;
        Rgba {
            r: base.r + (fill.r - base.r) * t,
            g: base.g + (fill.g - base.g) * t,
            b: base.b + (fill.b - base.b) * t,
            a: 1.0,
        }
    }

    /// `accent` is the system's own, used by the Mac look alone; the others keep their default.
    pub fn new(look: Look, dark: bool, accent: Option<Rgba>) -> Self {
        let mut palette = match (look, dark) {
            (Look::Mac, true) => mac_dark(),
            (Look::Mac, false) => mac_light(),
            (Look::Windows, true) => windows_dark(),
            (Look::Windows, false) => windows_light(),
            (Look::Kde, true) => kde_dark(),
            (Look::Kde, false) => kde_light(),
            (Look::Gnome, true) => gnome_dark(),
            (Look::Gnome, false) => gnome_light(),
        };
        if let Some(accent) = accent.filter(|_| look == Look::Mac) {
            palette.accent = accent;
            palette.accent_soft = Rgba { a: 0.22, ..accent };
        }
        palette
    }
}

fn base(look: Look, dark: bool) -> Palette {
    let ink = if dark { rgb(0xf5f5f7) } else { rgb(0x1d1d1f) };
    Palette {
        look,
        dark,
        window: ink,
        sidebar: ink,
        content: ink,
        canvas: ink,
        chrome: ink,
        text: ink,
        muted: ink,
        card: ink,
        card_hover: ink,
        border: ink,
        selected: ink,
        control: ink,
        control_border: ink,
        segment: ink,
        segment_text: ink,
        accent: ink,
        accent_soft: ink,
        on_accent: rgb(0xffffff),
        ok: if dark { rgb(0x30d158) } else { rgb(0x1f8a3b) },
        warn: if dark { rgb(0xffd60a) } else { rgb(0xa15c00) },
        dot_fill: if dark {
            rgba(0x2c2c2ee6)
        } else {
            rgba(0xffffffe6)
        },
        dot_border: if dark {
            rgba(0xffffffd9)
        } else {
            rgba(0x3a3a3c99)
        },
        rice: if dark { rgb(0xf4efe7) } else { rgb(0xe3d7c6) },
        radius_control: 8.0,
        radius_card: 12.0,
        radius_group: 999.0,
        tabs: Tabs::Capsule,
        selection_bar: false,
        fonts: &[],
    }
}

const MAC_FONTS: &[&str] = &[".SystemUIFont", "SF Pro Text", "Helvetica Neue"];
const WINDOWS_FONTS: &[&str] = &["Segoe UI Variable Text", "Segoe UI", "Selawik", "Inter"];
const KDE_FONTS: &[&str] = &["Noto Sans", "Inter", "DejaVu Sans"];
const GNOME_FONTS: &[&str] = &["Adwaita Sans", "Cantarell", "Inter", "DejaVu Sans"];

/// On macOS the sidebar is left clear for the system's sidebar material behind the
/// window; elsewhere (a preview of this look) it gets a fill of its own.
fn mac_sidebar(fill: Rgba) -> Rgba {
    if cfg!(target_os = "macos") {
        rgba(0x00000000)
    } else {
        fill
    }
}

fn mac_dark() -> Palette {
    Palette {
        window: rgba(0x00000000),
        sidebar: mac_sidebar(rgb(0x262628)),
        content: rgb(0x1e1e20),
        canvas: rgb(0x19191b),
        chrome: rgb(0x262628),
        text: rgb(0xf5f5f7),
        muted: rgb(0x98989d),
        card: rgb(0x2a2a2d),
        card_hover: rgb(0x333336),
        border: rgba(0xffffff17),
        selected: rgba(0xffffff1c),
        control: rgba(0xffffff14),
        control_border: rgba(0xffffff1a),
        segment: rgba(0xffffff29),
        segment_text: rgb(0xffffff),
        accent: rgb(0x0a84ff),
        accent_soft: rgba(0x0a84ff38),
        radius_control: 10.0,
        radius_card: 14.0,
        fonts: MAC_FONTS,
        ..base(Look::Mac, true)
    }
}

fn mac_light() -> Palette {
    Palette {
        window: rgba(0x00000000),
        sidebar: mac_sidebar(rgb(0xf0f0f2)),
        content: rgb(0xffffff),
        canvas: rgb(0xf7f7f8),
        chrome: rgb(0xf0f0f2),
        text: rgb(0x1d1d1f),
        muted: rgb(0x6a6a6f),
        card: rgb(0xf5f5f7),
        card_hover: rgb(0xececee),
        border: rgba(0x00000014),
        selected: rgba(0x00000014),
        control: rgba(0x0000000d),
        control_border: rgba(0x00000014),
        segment: rgb(0xffffff),
        segment_text: rgb(0x1d1d1f),
        accent: rgb(0x007aff),
        accent_soft: rgba(0x007aff29),
        radius_control: 10.0,
        radius_card: 14.0,
        fonts: MAC_FONTS,
        ..base(Look::Mac, false)
    }
}

/// Clear where Windows draws Mica behind the window, for it to show; elsewhere (Windows before
/// 11 22H2, or a scene's preview of this look) the fill.
fn under_mica(fill: Rgba) -> Rgba {
    on_mica(fill, rgba(0x00000000))
}

/// `layer` over Mica, as Windows lays a page over it (WinUI's LayerFillColorDefault), or the
/// fill where there is none.
fn on_mica(fill: Rgba, layer: Rgba) -> Rgba {
    #[cfg(windows)]
    if crate::mica::available() {
        return layer;
    }
    let _ = layer;
    fill
}

/// Windows 11: 8 px corners for panels and 4 px for controls (Windows design guidance:
/// Geometry, Typography).
fn windows_dark() -> Palette {
    Palette {
        window: under_mica(rgb(0x202020)),
        sidebar: under_mica(rgb(0x202020)),
        content: on_mica(rgb(0x282828), rgba(0x3a3a3a4d)),
        canvas: on_mica(rgb(0x2d2d2d), rgba(0xffffff0a)),
        chrome: under_mica(rgb(0x202020)),
        text: rgb(0xffffff),
        muted: rgba(0xffffff9b),
        card: rgba(0xffffff0d),
        card_hover: rgba(0xffffff15),
        border: rgba(0xffffff12),
        selected: rgba(0xffffff0f),
        control: rgba(0xffffff0f),
        control_border: rgba(0xffffff12),
        segment: rgba(0x00000000),
        segment_text: rgb(0xffffff),
        accent: rgb(0x60cdff),
        accent_soft: rgba(0x60cdff2e),
        on_accent: rgb(0x000000),
        radius_control: 4.0,
        radius_card: 8.0,
        radius_group: 4.0,
        tabs: Tabs::Underline,
        selection_bar: true,
        fonts: WINDOWS_FONTS,
        ..base(Look::Windows, true)
    }
}

fn windows_light() -> Palette {
    Palette {
        window: under_mica(rgb(0xf3f3f3)),
        sidebar: under_mica(rgb(0xf3f3f3)),
        content: on_mica(rgb(0xf9f9f9), rgba(0xffffff80)),
        canvas: on_mica(rgb(0xffffff), rgba(0xffffffb3)),
        chrome: under_mica(rgb(0xf3f3f3)),
        text: rgb(0x1b1b1b),
        muted: rgba(0x0000009b),
        card: rgb(0xffffff),
        card_hover: rgb(0xf6f6f6),
        border: rgba(0x0000000f),
        selected: rgba(0x0000000a),
        control: rgba(0xffffffb3),
        control_border: rgba(0x0000001a),
        segment: rgba(0x00000000),
        segment_text: rgb(0x1b1b1b),
        accent: rgb(0x005fb8),
        accent_soft: rgba(0x005fb81f),
        radius_control: 4.0,
        radius_card: 8.0,
        radius_group: 4.0,
        tabs: Tabs::Underline,
        selection_bar: true,
        fonts: WINDOWS_FONTS,
        ..base(Look::Windows, false)
    }
}

/// KDE Plasma's Breeze. Its highlight blue is too light for white text, so text on it
/// is dark.
fn kde_dark() -> Palette {
    Palette {
        window: rgb(0x2a2e32),
        sidebar: rgb(0x2a2e32),
        content: rgb(0x1b1e20),
        canvas: rgb(0x202326),
        chrome: rgb(0x31363b),
        text: rgb(0xfcfcfc),
        muted: rgb(0xa1a9b1),
        card: rgb(0x2a2e32),
        card_hover: rgb(0x31363b),
        border: rgba(0xffffff1a),
        selected: rgba(0x3daee940),
        control: rgb(0x31363b),
        control_border: rgba(0xffffff26),
        segment: rgba(0x00000000),
        segment_text: rgb(0xfcfcfc),
        accent: rgb(0x3daee9),
        accent_soft: rgba(0x3daee92e),
        on_accent: rgb(0x232629),
        radius_control: 4.0,
        radius_card: 6.0,
        radius_group: 5.0,
        tabs: Tabs::Underline,
        fonts: KDE_FONTS,
        ..base(Look::Kde, true)
    }
}

fn kde_light() -> Palette {
    Palette {
        window: rgb(0xeff0f1),
        sidebar: rgb(0xeff0f1),
        content: rgb(0xfcfcfc),
        canvas: rgb(0xffffff),
        chrome: rgb(0xdee0e2),
        text: rgb(0x232629),
        muted: rgb(0x646a6e),
        card: rgb(0xffffff),
        card_hover: rgb(0xf3f4f5),
        border: rgba(0x0000001f),
        selected: rgba(0x3daee933),
        control: rgb(0xfcfcfc),
        control_border: rgba(0x00000033),
        segment: rgba(0x00000000),
        segment_text: rgb(0x232629),
        accent: rgb(0x3daee9),
        accent_soft: rgba(0x3daee92e),
        on_accent: rgb(0x232629),
        radius_control: 4.0,
        radius_card: 6.0,
        radius_group: 5.0,
        tabs: Tabs::Underline,
        fonts: KDE_FONTS,
        ..base(Look::Kde, false)
    }
}

/// GNOME's Adwaita: a sidebar of its own shade and round corners.
fn gnome_dark() -> Palette {
    Palette {
        window: rgb(0x222226),
        sidebar: rgb(0x2e2e32),
        content: rgb(0x1d1d20),
        canvas: rgb(0x242428),
        chrome: rgb(0x2e2e32),
        text: rgb(0xffffff),
        muted: rgba(0xffffff8c),
        card: rgb(0x303034),
        card_hover: rgb(0x38383c),
        border: rgba(0xffffff17),
        selected: rgba(0x3584e440),
        control: rgba(0xffffff17),
        control_border: rgba(0x00000000),
        segment: rgba(0xffffff26),
        segment_text: rgb(0xffffff),
        accent: rgb(0x3584e4),
        accent_soft: rgba(0x3584e433),
        radius_control: 8.0,
        radius_card: 12.0,
        radius_group: 9.0,
        fonts: GNOME_FONTS,
        ..base(Look::Gnome, true)
    }
}

fn gnome_light() -> Palette {
    Palette {
        window: rgb(0xfafafb),
        sidebar: rgb(0xebebed),
        content: rgb(0xffffff),
        canvas: rgb(0xfafafb),
        chrome: rgb(0xebebed),
        text: rgb(0x2e2e32),
        muted: rgb(0x626166),
        card: rgb(0xffffff),
        card_hover: rgb(0xf3f3f5),
        border: rgba(0x00000014),
        selected: rgba(0x3584e426),
        control: rgba(0x0000000f),
        control_border: rgba(0x00000000),
        segment: rgb(0xffffff),
        segment_text: rgb(0x2e2e32),
        accent: rgb(0x3584e4),
        accent_soft: rgba(0x3584e426),
        radius_control: 8.0,
        radius_card: 12.0,
        radius_group: 9.0,
        fonts: GNOME_FONTS,
        ..base(Look::Gnome, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOKS: [Look; 4] = [Look::Mac, Look::Windows, Look::Kde, Look::Gnome];

    fn over(top: Rgba, under: Rgba) -> Rgba {
        let mix = |a: f32, b: f32| a * top.a + b * (1.0 - top.a);
        Rgba {
            r: mix(top.r, under.r),
            g: mix(top.g, under.g),
            b: mix(top.b, under.b),
            a: 1.0,
        }
    }

    fn luminance(color: Rgba) -> f32 {
        let channel = |c: f32| {
            if c <= 0.039_28 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
    }

    /// WCAG's contrast ratio of text, blended over its background, against it.
    fn contrast(text: Rgba, background: Rgba) -> f32 {
        let text = over(text, background);
        let (a, b) = (luminance(text), luminance(background));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    fn all() -> Vec<Palette> {
        let mut all: Vec<Palette> = LOOKS
            .into_iter()
            .flat_map(|look| {
                [
                    Palette::new(look, false, None),
                    Palette::new(look, true, None),
                ]
            })
            .collect();
        // Windows' as it is over Mica, whichever system runs the tests.
        for dark in [false, true] {
            let mut over_mica = Palette::new(Look::Windows, dark, None);
            let (content, canvas) = if dark {
                (0x3a3a3a4d, 0xffffff0a)
            } else {
                (0xffffff80, 0xffffffb3)
            };
            over_mica.content = rgba(content);
            over_mica.canvas = rgba(canvas);
            over_mica.sidebar = rgba(0x00000000);
            all.push(over_mica);
        }
        all
    }

    /// Surfaces text is drawn on. A clear sidebar shows the system's material, which
    /// macOS keeps readable itself.
    /// Each surface text sits on, as seen: see-through layers over what is under them, down to
    /// the base Windows draws Mica as.
    fn surfaces(palette: &Palette) -> Vec<(&'static str, Rgba)> {
        let base = rgb(if palette.dark { 0x202020 } else { 0xf3f3f3 });
        let page = over(palette.content, base);
        let mut surfaces = vec![("content", page), ("canvas", over(palette.canvas, page))];
        if palette.sidebar.a > 0.0 {
            surfaces.push(("sidebar", over(palette.sidebar, base)));
        }
        surfaces.push(("card", over(palette.card, page)));
        surfaces
    }

    #[test]
    fn text_and_secondary_text_read_on_every_surface() {
        for palette in all() {
            for (name, surface) in surfaces(&palette) {
                let label = format!(
                    "{:?} {} on {name}",
                    palette.look,
                    if palette.dark { "dark" } else { "light" }
                );
                let text = contrast(palette.text, surface);
                let muted = contrast(palette.muted, surface);
                assert!(text >= 7.0, "{label}: text {text:.2}");
                assert!(muted >= 4.5, "{label}: secondary text {muted:.2}");
            }
        }
    }

    #[test]
    fn text_on_an_accent_fill_stands_out() {
        // Apple and GNOME pair their blue with white at about 4:1, so a button's label
        // is held to the 3:1 asked of controls, not the 4.5:1 of body text.
        for palette in all() {
            let ratio = contrast(palette.on_accent, palette.accent);
            assert!(
                ratio >= 3.0,
                "{:?} dark={}: {ratio:.2}",
                palette.look,
                palette.dark
            );
        }
    }

    #[test]
    fn each_look_keeps_its_own_manners() {
        let windows = Palette::new(Look::Windows, true, None);
        assert_eq!(
            (windows.tabs, windows.selection_bar, windows.radius_control),
            (Tabs::Underline, true, 4.0)
        );
        let mac = Palette::new(Look::Mac, false, None);
        assert_eq!((mac.tabs, mac.selection_bar), (Tabs::Capsule, false));
        assert_eq!(Palette::new(Look::Kde, false, None).tabs, Tabs::Underline);
        assert_eq!(Palette::new(Look::Gnome, true, None).radius_card, 12.0);
    }

    #[test]
    fn the_system_accent_only_replaces_the_mac_one() {
        let pink = rgb(0xff2d55);
        assert_eq!(Palette::new(Look::Mac, true, Some(pink)).accent, pink);
        assert_eq!(
            Palette::new(Look::Windows, true, Some(pink)).accent,
            rgb(0x60cdff)
        );
    }

    #[test]
    fn every_look_names_fonts_to_try() {
        assert!(all().iter().all(|palette| !palette.fonts.is_empty()));
    }
}
