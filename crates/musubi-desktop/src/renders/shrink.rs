//! Smaller copies of a render for the sizes the window draws it at, so the sidebar's thumbnail
//! does not keep a 1000 px picture decoded.

use image::{
    ExtendedColorType, ImageEncoder as _, ImageFormat, RgbaImage, codecs::png::PngEncoder,
};

/// A size with its longer side `longest` and the same proportions, rounded, never under a
/// pixel.
fn fitted(width: u32, height: u32, longest: u32) -> (u32, u32) {
    let scale = |side: u32| {
        let longer = u64::from(width.max(height).max(1));
        let scaled = (u64::from(side) * u64::from(longest) + longer / 2) / longer;
        u32::try_from(scaled).unwrap_or(u32::MAX).max(1)
    };
    if width >= height {
        (longest, scale(height))
    } else {
        (scale(width), longest)
    }
}

/// A PNG as RGBA, 8 bits a channel.
pub struct Decoded(RgbaImage);

impl Decoded {
    /// A PNG of this picture with its longer side `longest`; `None` if it is no larger or will
    /// not encode.
    pub fn shrunk(&self, longest: u32) -> Option<Vec<u8>> {
        if self.0.width().max(self.0.height()) <= longest {
            return None;
        }
        encode(&smaller(&self.0, longest)).ok()
    }
}

/// Any PNG, its palette and transparency expanded and 16 bits a channel cut to 8.
pub fn decode(bytes: &[u8]) -> Option<Decoded> {
    let image = image::load_from_memory_with_format(bytes, ImageFormat::Png).ok()?;
    Some(Decoded(image.into_rgba8()))
}

/// `picture` with its longer side `longest`, in proportion (`resize`).
pub fn smaller(picture: &RgbaImage, longest: u32) -> RgbaImage {
    let (width, height) = fitted(picture.width(), picture.height(), longest);
    let rgba = resize(picture.as_raw(), picture.dimensions(), (width, height));
    RgbaImage::from_raw(width, height, rgba).expect("`resize` makes width × height pixels")
}

fn encode(picture: &RgbaImage) -> image::ImageResult<Vec<u8>> {
    let mut bytes = Vec::new();
    PngEncoder::new(&mut bytes).write_image(
        picture.as_raw(),
        picture.width(),
        picture.height(),
        ExtendedColorType::Rgba8,
    )?;
    Ok(bytes)
}

/// An area average, partial pixels by their share, weighted by alpha: unweighted, the
/// transparent white around a render would grey its edges.
fn resize(rgba: &[u8], from: (u32, u32), to: (u32, u32)) -> Vec<u8> {
    let (width, height) = (from.0 as usize, from.1 as usize);
    let (new_width, new_height) = (to.0 as usize, to.1 as usize);
    let premultiplied: Vec<f32> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[r, g, b, a]| {
            let alpha = f32::from(a) / 255.0;
            [
                f32::from(r) * alpha,
                f32::from(g) * alpha,
                f32::from(b) * alpha,
                f32::from(a),
            ]
        })
        .collect();
    let columns = shares(width, new_width);
    let mut across = vec![0.0f32; height * new_width * 4];
    for y in 0..height {
        for (x, share) in columns.iter().enumerate() {
            for &(source, weight) in share {
                let from = (y * width + source) * 4;
                let to = (y * new_width + x) * 4;
                for channel in 0..4 {
                    across[to + channel] += premultiplied[from + channel] * weight;
                }
            }
        }
    }
    let rows = shares(height, new_height);
    let mut out = Vec::with_capacity(new_width * new_height * 4);
    for share in &rows {
        for x in 0..new_width {
            let mut sum = [0.0f32; 4];
            for &(source, weight) in share {
                let from = (source * new_width + x) * 4;
                for (channel, total) in sum.iter_mut().enumerate() {
                    *total += across[from + channel] * weight;
                }
            }
            let alpha = sum[3];
            let colour = |premultiplied: f32| {
                if alpha <= 0.0 {
                    0
                } else {
                    (premultiplied / (alpha / 255.0)).round().clamp(0.0, 255.0) as u8
                }
            };
            out.extend([
                colour(sum[0]),
                colour(sum[1]),
                colour(sum[2]),
                alpha.round().clamp(0.0, 255.0) as u8,
            ]);
        }
    }
    out
}

/// For each of `to` new pixels along a side of `from`, the source pixels it covers and the
/// share of each, summing to one.
fn shares(from: usize, to: usize) -> Vec<Vec<(usize, f32)>> {
    let step = from as f64 / to as f64;
    (0..to)
        .map(|index| {
            let start = index as f64 * step;
            let end = ((index + 1) as f64 * step).min(from as f64);
            (start.floor() as usize..end.ceil() as usize)
                .filter_map(|source| {
                    let covered = end.min(source as f64 + 1.0) - start.max(source as f64);
                    (covered > 0.0).then_some((source, (covered / step) as f32))
                })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_keeps_the_render_s_proportions_by_its_longer_side() {
        assert_eq!(fitted(1000, 1000, 360), (360, 360));
        assert_eq!(fitted(636, 1024, 72), (45, 72));
        assert_eq!(fitted(1346, 882, 920), (920, 603));
        assert_eq!(fitted(10, 4000, 72), (1, 72), "never under a pixel");
    }

    #[test]
    fn each_new_pixel_shares_out_the_source_evenly() {
        for (from, to) in [(1000, 360), (1024, 72), (7, 3), (4, 2)] {
            let shares = shares(from, to);
            assert_eq!(shares.len(), to);
            for share in &shares {
                let total: f32 = share.iter().map(|(_, weight)| weight).sum();
                assert!((total - 1.0).abs() < 1e-4, "{from} to {to}: {total}");
            }
        }
        assert_eq!(
            shares(4, 2),
            [vec![(0, 0.5), (1, 0.5)], vec![(2, 0.5), (3, 0.5)]]
        );
    }

    #[test]
    fn halving_averages_colour_and_ignores_the_colour_of_clear_pixels() {
        // Two by one: opaque red beside clear white.
        let rgba = [255, 0, 0, 255, 255, 255, 255, 0];
        assert_eq!(resize(&rgba, (2, 1), (1, 1)), [255, 0, 0, 128]);
        let grey = [0, 0, 0, 255, 255, 255, 255, 255];
        assert_eq!(resize(&grey, (2, 1), (1, 1)), [128, 128, 128, 255]);
    }

    #[test]
    fn a_png_shrinks_to_the_size_asked_and_decodes_again() {
        let (width, height) = (40, 20);
        let rgba: Vec<u8> = (0..width * height)
            .flat_map(|index| [(index % 256) as u8, 80, 160, 255])
            .collect();
        let png = encode(&RgbaImage::from_raw(width, height, rgba).unwrap()).unwrap();
        let decoded = decode(&png).expect("decodes");
        let smaller = decode(&decoded.shrunk(10).expect("shrinks")).unwrap();
        assert_eq!(smaller.0.dimensions(), (10, 5));
        assert_eq!(smaller.0.as_raw().len(), 10 * 5 * 4);
        assert_eq!(decoded.shrunk(40), None, "no larger copy");
        assert!(decode(b"not a png").is_none());
    }

    #[test]
    fn a_wide_picture_fits_by_its_width() {
        let wide = RgbaImage::from_pixel(80, 20, image::Rgba([10, 20, 30, 255]));
        assert_eq!(smaller(&wide, 36).dimensions(), (36, 9));
    }
}
