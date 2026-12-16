//! Writes Musubi's app icon as a PNG for macOS's `.icns` (packaging/macos/bundle.sh) and Linux's
//! icon theme (packaging/linux/build.sh). The points size the face; a @2x file passes its 1x size.

#[path = "../icon.rs"]
#[allow(
    dead_code,
    reason = "the app draws the menu-bar icon, musubi-icon the app icon"
)]
mod icon;

use anyhow::Context as _;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let path = args
        .next()
        .context("usage: musubi-icon <output.png> [pixels] [points]")?;
    let pixels: u32 = match args.next() {
        Some(pixels) => pixels.parse().context("the size is a number of pixels")?,
        None => 1024,
    };
    let points = match args.next() {
        Some(points) => points.parse().context("the points are a number")?,
        None => f64::from(pixels),
    };
    std::fs::write(&path, icon::app_icon_png(pixels, points)?)
        .with_context(|| format!("writing {path}"))
}
