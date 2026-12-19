//! Where each control sits on a mouse's picture, as fractions of a square around it (0..1
//! from the top left). The ProArt MD301's dots were measured on ASUS's render; a Logitech
//! mouse's come with its render, as markers (`renders`).

use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
};

use crate::renders;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub name: &'static str,
    pub x: f32,
    pub y: f32,
}

pub const PROART_MD301: [Spot; 10] = [
    Spot {
        name: "Left",
        x: 0.42,
        y: 0.2,
    },
    Spot {
        name: "Side wheel up",
        x: 0.322,
        y: 0.32,
    },
    Spot {
        name: "Side wheel down",
        x: 0.322,
        y: 0.385,
    },
    Spot {
        name: "Forward",
        x: 0.322,
        y: 0.45,
    },
    Spot {
        name: "Back",
        x: 0.322,
        y: 0.515,
    },
    Spot {
        name: "Scroll up",
        x: 0.552,
        y: 0.12,
    },
    Spot {
        name: "Right",
        x: 0.68,
        y: 0.2,
    },
    Spot {
        name: "Middle",
        x: 0.552,
        y: 0.2,
    },
    Spot {
        name: "Scroll down",
        x: 0.552,
        y: 0.28,
    },
    Spot {
        name: "DPI",
        x: 0.552,
        y: 0.4,
    },
];

/// A way of looking at a mouse; one with several has a switch between them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum View {
    Top,
    /// From above and the thumb side at once, as Logi's buttons renders are.
    Angled,
    Side,
}

impl View {
    #[cfg(test)]
    pub const ALL: [View; 3] = [View::Top, View::Angled, View::Side];

    pub fn label(self) -> &'static str {
        match self {
            Self::Top => "Top",
            Self::Angled => "Angled",
            Self::Side => "Side",
        }
    }
}

/// Which render shows a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Picture {
    ProArt,
    /// Musubi's own render of a plain, unbranded mouse, built in, for any mouse.
    Generic,
    /// The same with back and forward buttons, where Musubi has found one.
    GenericSided,
    /// An Options+ depot's buttons render, by its folder in `assets/logitech-mice.txt`.
    Logitech(&'static str),
    /// A G HUB depot's render from above, by its folder in `assets/logitech-mice.txt`.
    LogitechGaming(&'static str),
}

/// A Logitech mouse with a picture, as `assets/logitech-mice.txt` lists it.
struct Known {
    folder: &'static str,
    /// G HUB's depot, which marks buttons by number; else Options+'s, by name.
    gaming: bool,
    view: View,
    /// The last four hex digits of each product id.
    models: Vec<u16>,
    names: Vec<&'static str>,
}

fn known() -> &'static [Known] {
    static KNOWN: LazyLock<Vec<Known>> =
        LazyLock::new(|| parse_known(include_str!("../assets/logitech-mice.txt")));
    &KNOWN
}

/// `folder kind view models names`: models split by commas, names by `|`.
fn parse_known(text: &'static str) -> Vec<Known> {
    text.lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let mut fields = line.splitn(5, ' ');
            let folder = fields.next()?;
            let gaming = match fields.next()? {
                "gaming" => true,
                "options" => false,
                _ => return None,
            };
            let view = match fields.next()? {
                "top" => View::Top,
                "angled" => View::Angled,
                _ => return None,
            };
            let models = fields
                .next()?
                .split(',')
                .filter_map(|model| u16::from_str_radix(model, 16).ok())
                .collect();
            let names = fields.next()?.split('|').collect();
            Some(Known {
                folder,
                gaming,
                view,
                models,
                names,
            })
        })
        .collect()
}

/// The product ids each mouse connected this session reported, by its settings id: the name
/// alone does not tell a PRO X Superlight from a PRO X Superlight 2.
static MODELS: LazyLock<Mutex<HashMap<String, Vec<u16>>>> = LazyLock::new(Mutex::default);

pub fn note_models(device: &str, models: &[u16]) {
    if !models.is_empty() {
        MODELS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(device.to_owned(), models.to_vec());
        // Only after letting go of `MODELS`, which `look_up` takes while `FOUND` is held.
        FOUND
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(device);
    }
}

/// `logitech`'s answer for each device asked about: windows ask many times a frame, and each
/// answer weighs every listed name.
static FOUND: LazyLock<Mutex<HashMap<String, Option<&'static Known>>>> =
    LazyLock::new(Mutex::default);

/// The listed mouse a Logitech device is: by product id, else by a listed name its name holds,
/// an exact match first, then the longest, so "G203 LIGHTSYNC" is not taken for a G203.
fn logitech(device: &str) -> Option<&'static Known> {
    let found = |cache: &mut HashMap<String, Option<&'static Known>>| {
        *cache
            .entry(device.to_owned())
            .or_insert_with(|| look_up(device))
    };
    found(
        &mut FOUND
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    )
}

fn look_up(device: &str) -> Option<&'static Known> {
    let name = device.strip_prefix("Logitech:")?.to_lowercase();
    let models = MODELS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(device)
        .cloned()
        .unwrap_or_default();
    if let Some(found) = known()
        .iter()
        .find(|mouse| mouse.models.iter().any(|model| models.contains(model)))
    {
        return Some(found);
    }
    // The G102 is the G203 under another name, and the depots list the plain one as G102.
    let names = [name.replace("g102", "g203"), name.replace("g203", "g102")];
    // Backwards, so of names alike the first listed wins: the base model before its variants.
    known()
        .iter()
        .rev()
        .flat_map(|mouse| {
            mouse
                .names
                .iter()
                .map(move |listed| (mouse, listed.to_lowercase()))
        })
        .filter_map(|(mouse, listed)| {
            let exact = names.contains(&listed);
            names
                .iter()
                .any(|name| holds(name, &listed))
                .then_some((mouse, (exact, listed.len())))
        })
        .max_by_key(|(_, rank)| *rank)
        .map(|(mouse, _)| mouse)
}

/// Whether `listed` is whole words of `name`, so "pro" is in "pro x" but not "prodigy".
fn holds(name: &str, listed: &str) -> bool {
    let name: Vec<&str> = name.split_whitespace().collect();
    let listed: Vec<&str> = listed.split_whitespace().collect();
    !listed.is_empty() && name.windows(listed.len()).any(|words| words == listed)
}

impl Picture {
    /// ASUS's eStore renders the ProArt from three sides; Logi's depots ship one buttons
    /// render each.
    pub fn views(self) -> &'static [View] {
        match self {
            Self::ProArt => &[View::Top, View::Angled, View::Side],
            Self::Generic | Self::GenericSided => &[View::Top],
            Self::Logitech(folder) | Self::LogitechGaming(folder) => {
                match known().iter().find(|mouse| mouse.folder == folder) {
                    Some(mouse) if mouse.view == View::Angled => &[View::Angled],
                    _ => &[View::Top],
                }
            }
        }
    }

    /// The view shown when the one asked for is not among `views`.
    pub fn first_view(self) -> View {
        self.views().first().copied().unwrap_or(View::Angled)
    }

    /// A Logitech mouse missing from the list is drawn plain rather than as another model,
    /// whose buttons would sit where its own are not.
    pub fn of(device: &str) -> Self {
        if device.starts_with("ASUS:") {
            return Self::ProArt;
        }
        match logitech(device) {
            Some(mouse) if mouse.gaming => Self::LogitechGaming(mouse.folder),
            Some(mouse) => Self::Logitech(mouse.folder),
            None => Self::Generic,
        }
    }
}

/// Logi's slot names for the controls Musubi knows, by its own names for them.
const SLOTS: [(&str, &str); 6] = [
    ("SLOT_NAME_MIDDLE_BUTTON", "Middle"),
    ("SLOT_NAME_MODESHIFT_BUTTON", "Mode shift"),
    ("SLOT_NAME_FORWARD_BUTTON", "Forward"),
    ("SLOT_NAME_BACK_BUTTON", "Back"),
    ("SLOT_NAME_GESTURE_BUTTON", "Gesture"),
    ("ASSIGNMENT_NAME_SHOW_RADIAL_MENU", "Haptic panel"),
];

/// Each wheel's directions, either side of its marker, in percent of the render: Logi marks
/// a wheel once.
const WHEELS: [(&str, &str, f32); 4] = [
    ("SLOT_NAME_MIDDLE_BUTTON", "Scroll up", -4.0),
    ("SLOT_NAME_MIDDLE_BUTTON", "Scroll down", 4.0),
    ("SLOT_NAME_THUMBWHEEL", "Thumb wheel right", -3.0),
    ("SLOT_NAME_THUMBWHEEL", "Thumb wheel left", 3.0),
];

/// G HUB's buttons by the G number in their slot ids, as `g203_g4_m1`: the G203's, left
/// being G1.
const GAMING_SLOTS: [(&str, &str); 6] = [
    ("g1", "Left"),
    ("g2", "Right"),
    ("g3", "Middle"),
    ("g4", "Back"),
    ("g5", "Forward"),
    ("g6", "DPI"),
];

/// The G203 depot's markers, for when its render is not on this computer.
const GAMING_FALLBACK: [(&str, f32, f32); 8] = [
    ("DPI", 50.0, 44.8),
    ("Left", 26.0, 29.25),
    ("Right", 76.4, 29.25),
    ("Middle", 50.25, 29.0),
    ("Scroll up", 50.25, 25.0),
    ("Scroll down", 50.25, 33.0),
    ("Forward", 4.4, 46.8),
    ("Back", 4.05, 60.8),
];
const GAMING_FALLBACK_ASPECT: f32 = 1440.0 / 2791.0;

/// The MX Master 3S's markers, for a Logitech mouse whose render is not on this computer.
const FALLBACK: [(&str, f32, f32); 9] = [
    ("Middle", 71.0, 15.0),
    ("Mode shift", 81.0, 34.0),
    ("Forward", 35.0, 43.0),
    ("Back", 45.0, 60.0),
    ("Gesture", 8.0, 58.0),
    ("Scroll up", 71.0, 11.0),
    ("Scroll down", 71.0, 19.0),
    ("Thumb wheel right", 55.0, 48.5),
    ("Thumb wheel left", 55.0, 54.5),
];
const FALLBACK_ASPECT: f32 = 636.0 / 1024.0;

/// The ProArt on ASUS's angled and side renders, in percent of them, measured by eye on
/// the 1000 px eStore files: the front points down and left in the angled one.
const PROART_ANGLED: [(&str, f32, f32); 10] = [
    ("DPI", 46.0, 36.0),
    ("Scroll down", 34.0, 53.0),
    ("Middle", 30.0, 58.0),
    ("Scroll up", 25.0, 63.0),
    ("Right", 21.0, 52.0),
    ("Left", 40.0, 70.0),
    ("Side wheel down", 69.5, 49.5),
    ("Side wheel up", 64.0, 56.5),
    ("Back", 72.5, 53.0),
    ("Forward", 66.0, 60.5),
];
/// The side render shows the main wheel only as an edge, so it marks the thumb's controls.
const PROART_SIDE: [(&str, f32, f32); 4] = [
    ("Side wheel up", 41.5, 42.0),
    ("Forward", 44.0, 49.5),
    ("Side wheel down", 50.0, 41.5),
    ("Back", 52.5, 46.5),
];

/// Any mouse's controls in percent of `assets/mice/plain.png` and `sided.png`;
/// move them with it.
pub const GENERIC_MOUSE: [(&str, f32, f32); 8] = [
    ("Middle", 50.0, 22.0),
    ("Wheel left", 43.5, 22.0),
    ("Wheel right", 56.5, 22.0),
    ("Button 8", 73.2, 46.0),
    ("Button 6", 27.2, 33.0),
    ("Forward", 27.0, 43.0),
    ("Back", 26.2, 53.2),
    ("Button 7", 26.2, 63.0),
];

/// Every control name a layout can show, for the translations' check.
#[cfg(test)]
pub fn names() -> Vec<&'static str> {
    PROART_MD301
        .iter()
        .map(|spot| spot.name)
        .chain(
            GENERIC_MOUSE
                .iter()
                .chain(&PROART_ANGLED)
                .chain(&PROART_SIDE)
                .chain(&FALLBACK)
                .chain(&GAMING_FALLBACK)
                .map(|(name, _, _)| *name),
        )
        .chain(SLOTS.iter().map(|(_, name)| *name))
        .collect()
}

/// A device's view, or its first when it has no such view.
pub fn view_of(device: &str, wanted: View) -> View {
    let picture = Picture::of(device);
    if picture.views().contains(&wanted) {
        wanted
    } else {
        picture.first_view()
    }
}

/// The thumb's controls, on the ProArt's left side: the top render shows them only edge on,
/// so it leaves them to the angled and side views.
const PROART_THUMB: [&str; 4] = ["Side wheel up", "Side wheel down", "Forward", "Back"];

/// The ProArt's controls as the list reads them: the top's from the front, then the thumb's.
const PROART_ORDER: [&str; 10] = [
    "Left",
    "Right",
    "Middle",
    "Scroll up",
    "Scroll down",
    "DPI",
    "Side wheel up",
    "Side wheel down",
    "Forward",
    "Back",
];

/// Every control a device has, in the order the window lists them, whichever view shows it.
/// `reported` names the ones the mouse itself says it has.
pub fn controls(device: &str, reported: &[&'static str]) -> Vec<Spot> {
    match Picture::of(device) {
        Picture::ProArt => {
            let mut spots = PROART_MD301.to_vec();
            spots.sort_by_key(|spot| PROART_ORDER.iter().position(|name| *name == spot.name));
            spots
        }
        // A Logitech mouse's own list says what it has, its picture only where. Drawn plain, it
        // keeps only the plain mouse's spots it has, not the tilt wheel and buttons it may lack.
        picture if device.starts_with("Logitech:") => {
            let mut marked = spots(device, picture.first_view());
            if picture == Picture::Generic {
                marked.retain(|spot| reported.contains(&spot.name));
            }
            with_unmarked(marked, reported)
        }
        picture => spots(device, picture.first_view()),
    }
}

/// The controls marked on a picture, then those `reported` that it does not mark, as when it
/// stands in for another mouse's: they are listed all the same, with no dot.
fn with_unmarked(mut marked: Vec<Spot>, reported: &[&'static str]) -> Vec<Spot> {
    for name in reported {
        if marked.iter().all(|spot| spot.name != *name) {
            marked.push(Spot {
                name,
                x: 0.5,
                y: 0.5,
            });
        }
    }
    marked
}

/// `wanted` when it shows the control, else the device's first view that does.
pub fn showing(device: &str, wanted: View, control: &str) -> View {
    let shows = |view: View| spots(device, view).iter().any(|spot| spot.name == control);
    if shows(wanted) {
        return view_of(device, wanted);
    }
    Picture::of(device)
        .views()
        .iter()
        .copied()
        .find(|view| shows(*view))
        .unwrap_or_else(|| view_of(device, wanted))
}

/// The spots a view marks for a device, by its settings id: the controls it shows clearly.
pub fn spots(device: &str, view: View) -> Vec<Spot> {
    let picture = Picture::of(device);
    let view = view_of(device, view);
    let render = renders::load(picture, view);
    match (picture, render) {
        (Picture::Generic | Picture::GenericSided, _) => placed(&GENERIC_MOUSE, 1.0),
        (Picture::ProArt, _) => match view {
            View::Top => PROART_MD301
                .into_iter()
                .filter(|spot| !PROART_THUMB.contains(&spot.name))
                .collect(),
            View::Angled => placed(&PROART_ANGLED, 1.0),
            View::Side => placed(&PROART_SIDE, 1.0),
        },
        (Picture::Logitech(_), Some(render)) if !render.markers.is_empty() => {
            let named: Vec<(&'static str, f32, f32)> = render
                .markers
                .iter()
                .filter_map(|marker| {
                    let (_, name) = SLOTS.iter().find(|(slot, _)| *slot == marker.slot)?;
                    Some((*name, marker.x, marker.y))
                })
                .chain(render.markers.iter().flat_map(|marker| {
                    WHEELS
                        .iter()
                        .filter(|(slot, _, _)| *slot == marker.slot)
                        .map(|(_, name, rise)| (*name, marker.x, marker.y + rise))
                }))
                .collect();
            placed(&named, render.aspect)
        }
        (Picture::Logitech(_), _) => placed(&FALLBACK, FALLBACK_ASPECT),
        (Picture::LogitechGaming(_), Some(render)) if !render.markers.is_empty() => {
            let button = |slot: &str| {
                let number = slot.rsplit('_').nth(1)?;
                GAMING_SLOTS
                    .iter()
                    .find(|(g, _)| *g == number)
                    .map(|(_, name)| *name)
            };
            let named: Vec<(&'static str, f32, f32)> = render
                .markers
                .iter()
                .filter_map(|marker| Some((button(&marker.slot)?, marker.x, marker.y)))
                .flat_map(|(name, x, y)| {
                    // The wheel's directions sit either side of its one marker, as on Logi's
                    // other renders (`WHEELS`).
                    let wheel = (name == "Middle")
                        .then_some([("Scroll up", x, y - 4.0), ("Scroll down", x, y + 4.0)])
                        .into_iter()
                        .flatten();
                    std::iter::once((name, x, y)).chain(wheel)
                })
                .collect();
            placed(&named, render.aspect)
        }
        (Picture::LogitechGaming(_), _) => placed(&GAMING_FALLBACK, GAMING_FALLBACK_ASPECT),
    }
}

/// Spots for markers in percent of a render `aspect` wide for each unit tall, centred in the
/// square.
fn placed(markers: &[(&'static str, f32, f32)], aspect: f32) -> Vec<Spot> {
    let (width, height) = if aspect <= 1.0 {
        (aspect, 1.0)
    } else {
        (1.0, 1.0 / aspect)
    };
    markers
        .iter()
        .map(|&(name, x, y)| Spot {
            name,
            x: 0.5 + (x / 100.0 - 0.5) * width,
            y: 0.5 + (y / 100.0 - 0.5) * height,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_logitech_mouse_missing_from_the_list_shows_only_what_it_has() {
        let reported = ["Left", "Right", "Middle", "Back", "Forward"];
        let names: Vec<&str> = controls("Logitech:Prodigy 9000", &reported)
            .iter()
            .map(|spot| spot.name)
            .collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        let mut expected = reported.to_vec();
        expected.sort_unstable();
        assert_eq!(sorted, expected, "{names:?}");
    }

    #[test]
    fn a_control_its_picture_does_not_mark_is_still_listed() {
        let marked = placed(&[("Middle", 50.0, 20.0), ("Back", 20.0, 50.0)], 1.0);
        let listed = with_unmarked(marked.clone(), &["Middle", "Mode shift", "Back"]);
        let names: Vec<&str> = listed.iter().map(|spot| spot.name).collect();
        assert_eq!(names, ["Middle", "Back", "Mode shift"]);
        assert_eq!(listed[..2], marked, "those marked keep their place");
    }

    #[test]
    fn each_proart_view_marks_what_it_shows_and_the_list_keeps_every_control() {
        let id = "ASUS:ProArt Mouse MD301";
        let names = |view| -> Vec<&str> { spots(id, view).iter().map(|spot| spot.name).collect() };
        assert!(
            names(View::Top)
                .iter()
                .all(|name| !PROART_THUMB.contains(name))
        );
        assert_eq!(
            names(View::Side),
            ["Side wheel up", "Forward", "Side wheel down", "Back"]
        );
        assert_eq!(names(View::Angled).len(), 10);
        assert_eq!(controls(id, &[]).len(), 10);
        assert_eq!(showing(id, View::Top, "Back"), View::Angled);
        assert_eq!(showing(id, View::Top, "DPI"), View::Top);
        assert_eq!(showing(id, View::Side, "DPI"), View::Top);
    }

    #[test]
    fn a_marker_lands_on_the_render_centred_in_the_square() {
        let spots = placed(&[("Back", 0.0, 50.0), ("Middle", 100.0, 0.0)], 0.5);
        assert_eq!((spots[0].x, spots[0].y), (0.25, 0.5));
        assert_eq!((spots[1].x, spots[1].y), (0.75, 0.0));
        let wide = placed(&[("Middle", 50.0, 0.0)], 2.0);
        assert_eq!((wide[0].x, wide[0].y), (0.5, 0.25));
    }

    #[test]
    fn each_logitech_mouse_shows_its_own_render_and_one_unlisted_a_plain_mouse() {
        for (id, picture) in [
            ("Logitech:MX Master 3S", Picture::Logitech("mx_master_3s")),
            (
                "Logitech:MX Master 3s for Business",
                Picture::Logitech("mx_master_3s_for_business"),
            ),
            (
                "Logitech:MX Master 3 for Mac",
                Picture::Logitech("mx_master_3"),
            ),
            ("Logitech:MX Master 2S", Picture::Logitech("mx_master_2s")),
            (
                "Logitech:Wireless Mouse MX Master",
                Picture::Logitech("mx_master"),
            ),
            ("Logitech:MX Master 4", Picture::Logitech("mx_master_4")),
            (
                "Logitech:MX Anywhere 3S",
                Picture::Logitech("mx_anywhere_3s"),
            ),
            ("Logitech:PRO X", Picture::LogitechGaming("pro_mouse")),
            ("Logitech:Prodigy 9000", Picture::Generic),
            (
                "Logitech:G203 Prodigy Gaming Mouse",
                Picture::LogitechGaming("g203"),
            ),
            (
                "Logitech:G203 LIGHTSYNC Gaming Mouse",
                Picture::LogitechGaming("g203_lightsync"),
            ),
            (
                "Logitech:G102 Gaming Mouse",
                Picture::LogitechGaming("g203"),
            ),
            ("ASUS:ProArt Mouse MD301", Picture::ProArt),
            (musubi_devices::ANY_MOUSE, Picture::Generic),
        ] {
            assert_eq!(Picture::of(id), picture, "{id}");
        }
    }

    #[test]
    fn a_mouse_s_product_ids_tell_apart_models_that_share_a_name() {
        let id = "Logitech:PRO X (product ids test)";
        assert_eq!(Picture::of(id), Picture::LogitechGaming("pro_mouse"));
        note_models(id, &[0x4093]);
        assert_eq!(
            Picture::of(id),
            Picture::LogitechGaming("pro_x_wireless_mouse")
        );
        assert_eq!(view_of(id, View::Angled), View::Top);
    }

    #[test]
    fn the_list_has_the_mice_musubi_showed_before_and_every_line_reads() {
        let text = include_str!("../assets/logitech-mice.txt");
        let lines = text.lines().filter(|line| !line.starts_with('#')).count();
        assert_eq!(known().len(), lines);
        for folder in [
            "mx_master_3s",
            "mx_master_4",
            "signature_m650",
            "g203",
            "g203_lightsync",
        ] {
            assert!(
                known().iter().any(|mouse| mouse.folder == folder),
                "{folder}"
            );
        }
        assert!(holds("pro x superlight", "pro x"));
        assert!(!holds("prodigy", "pro"));
    }

    #[test]
    fn a_g203_marks_its_buttons_from_above() {
        let id = "Logitech:G203 Prodigy Gaming Mouse";
        assert_eq!(view_of(id, View::Angled), View::Top);
        let names: Vec<&str> = spots(id, View::Top).iter().map(|spot| spot.name).collect();
        for name in [
            "Left",
            "Right",
            "Middle",
            "Back",
            "Forward",
            "DPI",
            "Scroll up",
            "Scroll down",
        ] {
            assert!(names.contains(&name), "{name} in {names:?}");
        }
    }
}
