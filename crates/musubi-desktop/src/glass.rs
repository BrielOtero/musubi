//! The macOS parts GPUI does not draw: the sidebar material, the window buttons and the
//! accent colour. GPUI has no system materials, so an `NSVisualEffectView` sits under the
//! transparent window.

use gpui::Rgba;
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization as _, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSAutoresizingMaskOptions, NSColor, NSColorSpace, NSView, NSVisualEffectBlendingMode,
    NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindow, NSWindowButton,
    NSWindowOrderingMode, NSWindowStyleMask,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::prefs::Theme;

fn ns_window(window: &gpui::Window) -> Option<Retained<NSWindow>> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return None;
    };
    // SAFETY: AppKit handles carry GPUI's live NSView, valid while the window is open.
    let view: &NSView = unsafe { appkit.ns_view.cast::<NSView>().as_ref() };
    view.window()
}

/// Puts the sidebar material under GPUI's view. Does nothing if the window is not there.
pub fn attach(window: &gpui::Window) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    // GPUI's view is a subview of the content view, so a subview placed below everything
    // sits behind GPUI's drawing rather than on top of it.
    let Some(content) = ns_window(window).and_then(|window| window.contentView()) else {
        return;
    };
    let backdrop =
        NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), content.bounds());
    backdrop.setMaterial(NSVisualEffectMaterial::Sidebar);
    backdrop.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
    backdrop.setState(NSVisualEffectState::FollowsWindowActiveState);
    backdrop.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    let backdrop: Retained<NSView> = Retained::into_super(backdrop);
    content.addSubview_positioned_relativeTo(&backdrop, NSWindowOrderingMode::Below, None);
}

/// Adds a blur of the desktop behind the window, under GPUI's view, at zero strength until
/// `set_blur` raises it; `None` without a window.
pub fn blur_behind(window: &gpui::Window) -> Option<Retained<NSVisualEffectView>> {
    let mtm = MainThreadMarker::new()?;
    let content = ns_window(window)?.contentView()?;
    let blur = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), content.bounds());
    blur.setMaterial(NSVisualEffectMaterial::FullScreenUI);
    blur.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
    blur.setState(NSVisualEffectState::Active);
    blur.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    blur.setAlphaValue(0.0);
    content.addSubview_positioned_relativeTo(&blur, NSWindowOrderingMode::Below, None);
    Some(blur)
}

/// How much of the blur `blur_behind` made shows, 0 to 1.
pub fn set_blur(blur: &NSVisualEffectView, amount: f32) {
    blur.setAlphaValue(f64::from(amount.clamp(0.0, 1.0)));
    // Hidden, not only clear: a clear one is still blurred, and the screen with it.
    blur.setHidden(amount <= 0.0);
}

/// Makes the window see-through and deaf to the pointer, or shows it again: AppKit draws only a
/// window on screen, so one meant to be ready unseen is kept on screen this way.
pub fn set_seen(window: &gpui::Window, seen: bool) {
    if let Some(window) = ns_window(window) {
        window.setAlphaValue(if seen { 1.0 } else { 0.0 });
        window.setIgnoresMouseEvents(!seen);
    }
}

/// Makes a window cover its whole screen, the menu bar and the Dock with it, without the frame,
/// corners and shadow macOS gives windows.
pub fn cover_screen(window: &gpui::Window) {
    let Some(window) = ns_window(window) else {
        return;
    };
    window.setStyleMask(NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel);
    window.setHasShadow(false);
    if let Some(screen) = window.screen() {
        window.setFrame_display(screen.frame(), true);
    }
}

/// Shows or hides the close, minimise and zoom buttons, for when the window wears another
/// system's look and draws that system's buttons itself.
pub fn set_window_buttons(window: &gpui::Window, visible: bool) {
    let Some(window) = ns_window(window) else {
        return;
    };
    for kind in [
        NSWindowButton::CloseButton,
        NSWindowButton::MiniaturizeButton,
        NSWindowButton::ZoomButton,
    ] {
        if let Some(button) = window.standardWindowButton(kind) {
            button.setHidden(!visible);
        }
    }
}

/// Holds the window light or dark whatever the system is, or lets it follow the system
/// again, so the materials macOS draws behind it match the theme.
pub fn force_theme(window: &gpui::Window, theme: Theme) {
    let Some(window) = ns_window(window) else {
        return;
    };
    // SAFETY: AppKit's appearance names are constant strings, set before any app code runs.
    let name = match theme {
        Theme::System => None,
        Theme::Light => Some(unsafe { NSAppearanceNameAqua }),
        Theme::Dark => Some(unsafe { NSAppearanceNameDarkAqua }),
    };
    let appearance = name.and_then(NSAppearance::appearanceNamed);
    window.setAppearance(appearance.as_deref());
}

/// Where the zoom button, the last of the window buttons, ends from the window's left
/// edge, in points. macOS 26 made the buttons larger, so this is read, not assumed.
pub fn window_buttons_end(window: &gpui::Window) -> Option<f32> {
    let zoom = ns_window(window)?.standardWindowButton(NSWindowButton::ZoomButton)?;
    let frame = zoom.convertRect_toView(zoom.bounds(), None);
    Some((frame.origin.x + frame.size.width) as f32)
}

/// The accent colour chosen in System Settings, in sRGB.
pub fn system_accent() -> Option<Rgba> {
    let color =
        NSColor::controlAccentColor().colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())?;
    Some(Rgba {
        r: color.redComponent() as f32,
        g: color.greenComponent() as f32,
        b: color.blueComponent() as f32,
        a: 1.0,
    })
}
