//! Turns a station logo from a website (often a JPEG on a white square) into a
//! PNG with a transparent background, trimmed to the logo, ready for the pack.

use std::collections::VecDeque;
use std::io::Cursor;

use image::{ImageReader, Limits, RgbaImage};

use super::error::LogoPackError;

const MAX_INPUT_BYTES: usize = 8 * 1024 * 1024;
const MAX_SIDE: u32 = 4096;
/// Largest side of the stored image; the card build scales it down further.
const STORE_SIDE: u32 = 512;
/// A channel this bright or brighter counts as background white.
const WHITE: u8 = 236;
/// The fill goes on through slightly darker pixels than it starts from, to
/// take the JPEG ringing around the logo with the background.
const NEAR_WHITE: u8 = 222;
/// Share of the outer ring that must be white before anything is removed, so
/// a logo on a coloured square keeps its square.
const WHITE_BORDER_SHARE: f64 = 0.8;
/// A logo whose remaining pixels are this dark on average would vanish on the
/// unit's dark radio screen; it keeps its white background instead.
const MIN_MEAN_LUMA: f64 = 60.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Background {
    /// The white background touching the edges was made transparent.
    Removed,
    /// The background is not white (or the image is already transparent).
    Kept,
    /// The background is white but the logo is dark; removing it would leave a
    /// logo the dark screen cannot show.
    KeptDarkLogo,
}

pub struct Cutout {
    pub png: Vec<u8>,
    pub background: Background,
}

/// Decodes PNG, JPEG or WebP, removes a white background connected to the
/// edges, trims empty margins and returns an 8-bit RGBA PNG.
pub fn cutout(bytes: &[u8], label: &str) -> Result<Cutout, LogoPackError> {
    let bad = |reason: String| LogoPackError::Invalid(vec![format!("{label}: {reason}")]);
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(bad("image is larger than 8 MiB".into()));
    }
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| bad(e.to_string()))?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    reader.limits(limits);
    let mut img = reader
        .decode()
        .map_err(|e| bad(format!("not a usable image: {e}")))?
        .into_rgba8();

    let background = if has_transparency(&img) || white_border_share(&img) < WHITE_BORDER_SHARE {
        Background::Kept
    } else {
        let mut cleared = img.clone();
        clear_white(&mut cleared);
        if mean_luma(&cleared) < MIN_MEAN_LUMA {
            Background::KeptDarkLogo
        } else {
            img = cleared;
            Background::Removed
        }
    };

    let img = trim(&img);
    let img = shrink(&img, STORE_SIDE);
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| bad(format!("cannot encode PNG: {e}")))?;
    Ok(Cutout {
        png: out.into_inner(),
        background,
    })
}

fn is_white(p: &image::Rgba<u8>) -> bool {
    p.0[3] > 0 && p.0[..3].iter().all(|&c| c >= WHITE)
}

fn is_near_white(p: &image::Rgba<u8>) -> bool {
    p.0[3] > 0 && p.0[..3].iter().all(|&c| c >= NEAR_WHITE)
}

fn has_transparency(img: &RgbaImage) -> bool {
    img.pixels().any(|p| p.0[3] < 250)
}

fn border(img: &RgbaImage) -> impl Iterator<Item = (u32, u32)> + '_ {
    let (w, h) = img.dimensions();
    let top_bottom = (0..w).flat_map(move |x| [(x, 0), (x, h - 1)]);
    let sides = (1..h.saturating_sub(1)).flat_map(move |y| [(0, y), (w - 1, y)]);
    top_bottom.chain(sides)
}

fn white_border_share(img: &RgbaImage) -> f64 {
    if img.width() == 0 || img.height() == 0 {
        return 0.0;
    }
    let (white, total) = border(img).fold((0u64, 0u64), |(w, t), (x, y)| {
        (w + u64::from(is_white(img.get_pixel(x, y))), t + 1)
    });
    white as f64 / total as f64
}

/// Flood fill from every white edge pixel through white pixels, so white
/// inside the logo (letters, outlines) stays. Pixels next to the cleared area
/// get alpha by how far from white they are, which softens the JPEG halo.
fn clear_white(img: &mut RgbaImage) {
    let (w, h) = img.dimensions();
    let mut cleared = vec![false; (w * h) as usize];
    let mut queue: VecDeque<(u32, u32)> = border(img)
        .filter(|&(x, y)| is_white(img.get_pixel(x, y)))
        .collect();
    for &(x, y) in &queue {
        cleared[(y * w + x) as usize] = true;
    }
    while let Some((x, y)) = queue.pop_front() {
        let neighbours = [
            (x.wrapping_sub(1), y),
            (x + 1, y),
            (x, y.wrapping_sub(1)),
            (x, y + 1),
        ];
        for (nx, ny) in neighbours {
            if nx >= w || ny >= h {
                continue;
            }
            let i = (ny * w + nx) as usize;
            if !cleared[i] && is_near_white(img.get_pixel(nx, ny)) {
                cleared[i] = true;
                queue.push_back((nx, ny));
            }
        }
    }
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            if cleared[i] {
                img.put_pixel(x, y, image::Rgba([0, 0, 0, 0]));
                continue;
            }
            let touches = [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)]
                .iter()
                .any(|(dx, dy)| {
                    let (nx, ny) = (i64::from(x) + dx, i64::from(y) + dy);
                    nx >= 0
                        && ny >= 0
                        && nx < i64::from(w)
                        && ny < i64::from(h)
                        && cleared[(ny as u32 * w + nx as u32) as usize]
                });
            if touches {
                let p = img.get_pixel_mut(x, y);
                let min = p.0[..3].iter().copied().min().unwrap_or(0);
                // Distance from white decides how much of the pixel is logo.
                let alpha =
                    ((255 - u32::from(min)) * 255 / u32::from(255 - NEAR_WHITE + 1)).min(255);
                p.0[3] = p.0[3].min(alpha as u8);
            }
        }
    }
}

fn mean_luma(img: &RgbaImage) -> f64 {
    let (sum, weight) = img.pixels().fold((0.0, 0.0), |(s, wsum), p| {
        let a = f64::from(p.0[3]) / 255.0;
        let luma =
            0.2126 * f64::from(p.0[0]) + 0.7152 * f64::from(p.0[1]) + 0.0722 * f64::from(p.0[2]);
        (s + luma * a, wsum + a)
    });
    if weight == 0.0 { 0.0 } else { sum / weight }
}

/// Crops to the pixels that are not fully transparent.
fn trim(img: &RgbaImage) -> RgbaImage {
    let (w, h) = img.dimensions();
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for (x, y, p) in img.enumerate_pixels() {
        if p.0[3] > 32 {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    }
    if x0 > x1 || y0 > y1 {
        return img.clone();
    }
    image::imageops::crop_imm(img, x0, y0, x1 - x0 + 1, y1 - y0 + 1).to_image()
}

fn shrink(img: &RgbaImage, side: u32) -> RgbaImage {
    let (w, h) = img.dimensions();
    if w <= side && h <= side {
        return img.clone();
    }
    let scale = f64::from(side) / f64::from(w.max(h));
    let nw = ((f64::from(w) * scale).round() as u32).max(1);
    let nh = ((f64::from(h) * scale).round() as u32).max(1);
    image::imageops::resize(img, nw, nh, image::imageops::FilterType::Lanczos3)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgba};

    fn encode(img: &RgbaImage, format: ImageFormat) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        if format == ImageFormat::Jpeg {
            image::DynamicImage::ImageRgba8(img.clone())
                .to_rgb8()
                .write_to(&mut out, format)
                .unwrap();
        } else {
            img.write_to(&mut out, format).unwrap();
        }
        out.into_inner()
    }

    fn decode(png: &[u8]) -> RgbaImage {
        image::load_from_memory(png).unwrap().into_rgba8()
    }

    /// A red square with a white hole in the middle, on a white page.
    fn logo_on_white(color: [u8; 3]) -> RgbaImage {
        RgbaImage::from_fn(100, 100, |x, y| {
            let inside = (30..70).contains(&x) && (30..70).contains(&y);
            let hole = (45..55).contains(&x) && (45..55).contains(&y);
            if inside && !hole {
                Rgba([color[0], color[1], color[2], 255])
            } else {
                Rgba([255, 255, 255, 255])
            }
        })
    }

    #[test]
    fn white_background_goes_and_white_inside_stays() {
        let out = cutout(
            &encode(&logo_on_white([200, 20, 20]), ImageFormat::Png),
            "t",
        )
        .unwrap();
        assert_eq!(out.background, Background::Removed);
        let img = decode(&out.png);
        assert_eq!(img.dimensions(), (40, 40), "trimmed to the logo");
        assert_eq!(img.get_pixel(0, 0).0[3], 255);
        // The hole is enclosed by the logo, so it is not background.
        assert_eq!(img.get_pixel(20, 20).0, [255, 255, 255, 255]);
    }

    #[test]
    fn jpeg_input_works() {
        let out = cutout(
            &encode(&logo_on_white([20, 60, 200]), ImageFormat::Jpeg),
            "t",
        )
        .unwrap();
        assert_eq!(out.background, Background::Removed);
        let img = decode(&out.png);
        assert!(
            img.width() <= 46 && img.height() <= 46,
            "{:?}",
            img.dimensions()
        );
    }

    #[test]
    fn coloured_square_is_kept() {
        let img = RgbaImage::from_pixel(64, 64, Rgba([10, 120, 60, 255]));
        let out = cutout(&encode(&img, ImageFormat::Png), "t").unwrap();
        assert_eq!(out.background, Background::Kept);
        assert_eq!(decode(&out.png).dimensions(), (64, 64));
    }

    #[test]
    fn dark_logo_keeps_its_white() {
        let out = cutout(&encode(&logo_on_white([15, 15, 15]), ImageFormat::Png), "t").unwrap();
        assert_eq!(out.background, Background::KeptDarkLogo);
        assert_eq!(decode(&out.png).get_pixel(0, 0).0, [255, 255, 255, 255]);
    }

    #[test]
    fn large_images_are_stored_at_most_512() {
        let img = RgbaImage::from_pixel(1200, 600, Rgba([10, 120, 60, 255]));
        let out = cutout(&encode(&img, ImageFormat::Png), "t").unwrap();
        assert_eq!(decode(&out.png).dimensions(), (512, 256));
    }
}
