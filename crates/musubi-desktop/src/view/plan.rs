//! Where things go for a window size: the sidebar, the content beside it, and the mouse's
//! picture. Worked out from sizes alone, so every size can be tested. Sizes are in pixels.

pub(super) const SIDEBAR: f32 = 220.0;
pub(super) const TOOLBAR: f32 = 52.0;
pub(super) const TOOLBAR_PADDING: f32 = 20.0;
/// Kept clear right of macOS's window buttons, which sit over the toolbar once the sidebar
/// is hidden.
const BUTTONS_MARGIN: f32 = 14.0;
/// The smallest window the Buttons page fits in: ten controls listed beside the editor.
pub(crate) const MIN_WIDTH: f32 = 960.0;
pub(crate) const MIN_HEIGHT: f32 = 620.0;

pub(super) struct Plan {
    /// The sidebar's width, from 0 while hidden to `SIDEBAR`, passing between as it slides.
    pub sidebar: f32,
    /// The page beside the sidebar.
    pub content_width: f32,
    /// The page under the toolbar.
    pub body_height: f32,
    /// Room before the toolbar's first button.
    pub toolbar_start: f32,
}

impl Plan {
    pub fn shows_sidebar(&self) -> bool {
        self.sidebar >= 1.0
    }
}

/// What a plan is worked out from.
pub(super) struct Sizes {
    pub width: f32,
    pub height: f32,
    /// The title bar Musubi draws itself, if any.
    pub chrome: f32,
    /// Where macOS's window buttons end, or 0 where the look has none.
    pub buttons_end: f32,
    pub sidebar: f32,
}

pub(super) fn plan(sizes: Sizes) -> Plan {
    let Sizes {
        width,
        height,
        chrome,
        buttons_end,
        sidebar,
    } = sizes;
    Plan {
        sidebar,
        content_width: (width - sidebar).max(0.0),
        body_height: (height - chrome - TOOLBAR).max(0.0),
        toolbar_start: TOOLBAR_PADDING.max(buttons_end + BUTTONS_MARGIN - sidebar),
    }
}

/// A mouse picture's square, in pixels.
pub(super) struct Geometry {
    pub size: f32,
}

impl Geometry {
    pub fn square(size: f32) -> Self {
        Self { size }
    }

    pub fn at(&self, x: f32, y: f32) -> (f32, f32) {
        (x * self.size, y * self.size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The zoom button ends 78 pt from the window's edge on macOS 27.3 (measured in a
    /// screenshot).
    const MAC_BUTTONS_END: f32 = 78.0;

    /// The smallest window with the sidebar shown, and no window buttons or title bar.
    fn sizes() -> Sizes {
        Sizes {
            width: MIN_WIDTH,
            height: MIN_HEIGHT,
            chrome: 0.0,
            buttons_end: 0.0,
            sidebar: SIDEBAR,
        }
    }

    /// A window with macOS's buttons and the sidebar `sidebar` wide.
    fn mac(sidebar: f32) -> Plan {
        plan(Sizes {
            buttons_end: MAC_BUTTONS_END,
            sidebar,
            ..sizes()
        })
    }

    #[test]
    fn a_hidden_sidebar_leaves_the_toolbar_clear_of_the_window_buttons() {
        let hidden = mac(0.0);
        assert!(!hidden.shows_sidebar());
        assert_eq!(hidden.content_width, MIN_WIDTH);
        assert_eq!(hidden.toolbar_start, MAC_BUTTONS_END + BUTTONS_MARGIN);
        assert_eq!(
            mac(SIDEBAR).toolbar_start,
            TOOLBAR_PADDING,
            "the sidebar holds the buttons"
        );
        assert_eq!(
            mac(40.0).toolbar_start,
            MAC_BUTTONS_END + BUTTONS_MARGIN - 40.0
        );
        let no_buttons = plan(Sizes {
            sidebar: 0.0,
            ..sizes()
        });
        assert_eq!(
            no_buttons.toolbar_start, TOOLBAR_PADDING,
            "no window buttons to clear"
        );
    }

    #[test]
    fn the_page_takes_what_the_sidebar_and_toolbar_leave() {
        let plan = plan(Sizes {
            width: 1280.0,
            height: 800.0,
            chrome: 32.0,
            ..sizes()
        });
        assert!(plan.shows_sidebar());
        assert_eq!(plan.content_width, 1280.0 - SIDEBAR);
        assert_eq!(plan.body_height, 800.0 - 32.0 - TOOLBAR);
    }

    #[test]
    fn at_the_smallest_window_the_photo_keeps_its_room_beside_the_editor() {
        let plan = plan(sizes());
        let stage = super::super::buttons::stage_width(plan.content_width);
        assert!(stage >= 360.0, "{stage}");
    }
}
