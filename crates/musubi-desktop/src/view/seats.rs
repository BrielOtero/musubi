//! Where a window draws its onigiri: each place its page shows one draws its own, so several
//! may show at once. Where each was last laid out is kept for the opening to land on.

use gpui::{
    AnyElement, Bounds, InteractiveElement as _, IntoElement as _, ParentElement as _, Pixels,
    Styled as _, Window, canvas, div, px,
};

use super::{
    Marks, MusubiWindow,
    onigiri::{Expression, Stretch},
};

/// Where a window's onigiri can be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Seat {
    /// At the head of the sidebar, or in About in Settings.
    Home,
    WhatsNew,
    /// Where the first steps made it (`setup`), which draw it themselves.
    Steps,
    /// Beside the sidebar's button in the toolbar, while the sidebar is hidden. Kept last:
    /// `Places` counts the seats up to it.
    Toolbar,
}

/// Where each seat was last laid out, by `Seat as usize`.
pub(super) type Places = [Option<Bounds<Pixels>>; Seat::Toolbar as usize + 1];

impl MusubiWindow {
    /// The onigiri in `seat`, noting where it was laid out.
    pub(super) fn onigiri_in(
        &self,
        seat: Seat,
        rice: &Marks,
        points: f32,
        face: Option<(Expression, f32)>,
        stretch: Stretch,
    ) -> AnyElement {
        let places = self.places.clone();
        div()
            .debug_selector(move || format!("place-{seat:?}"))
            .relative()
            .flex_none()
            .size(px(points))
            .child(
                canvas(
                    move |bounds, _, _| {
                        let mut seats = places.get();
                        seats[seat as usize] = Some(bounds);
                        places.set(seats);
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .child(self.onigiri_drawn(seat, rice, points, face, stretch))
            .into_any_element()
    }
}

/// Whether the person can be looking at the window. A scene held at a moment is a still,
/// taken wherever its window is.
pub(super) fn in_front(window: &Window) -> bool {
    #[cfg(debug_assertions)]
    if super::scene::get("at").is_some() {
        return true;
    }
    window.is_window_active()
}
