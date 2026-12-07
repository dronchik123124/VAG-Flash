use std::io::Cursor;

use image::imageops::{self, FilterType};
use image::{ImageFormat, ImageReader, Limits, Rgba, RgbaImage};

use super::error::StationError;

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_SIDE: u32 = 4096;

/// Logo size a station database holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogoSize {
    /// MIB2 (MST2, MHI2, MHI2Q): 160 by 120.
    Mib2,
    /// MH2p: 320 by 240.
    Mh2p,
}

impl LogoSize {
    pub fn dimensions(self) -> (u32, u32) {
        match self {
            Self::Mib2 => (160, 120),
            Self::Mh2p => (320, 240),
        }
    }
}

fn bad(label: &str, reason: impl Into<String>) -> StationError {
    StationError::BadLogo {
        target: label.to_owned(),
        reason: reason.into(),
    }
}

/// Decodes a PNG and returns an 8-bit RGBA PNG of exactly `size`. An image with
/// another aspect ratio is scaled to fit and centred on a transparent canvas, so
/// a logo is never stretched or cropped.
pub fn prepare_logo(bytes: &[u8], size: LogoSize, label: &str) -> Result<Vec<u8>, StationError> {
    if bytes.len() > MAX_BYTES {
        return Err(bad(label, "image is larger than 8 MiB"));
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    reader.limits(limits);
    let source = reader
        .decode()
        .map_err(|e| bad(label, format!("not a usable PNG: {e}")))?
        .into_rgba8();

    let (w, h) = size.dimensions();
    let fitted = if source.dimensions() == (w, h) {
        source
    } else {
        fit(&source, w, h)
    };
    let mut out = Cursor::new(Vec::new());
    fitted
        .write_to(&mut out, ImageFormat::Png)
        .map_err(|e| bad(label, format!("cannot encode PNG: {e}")))?;
    Ok(out.into_inner())
}

fn fit(source: &RgbaImage, w: u32, h: u32) -> RgbaImage {
    let (sw, sh) = source.dimensions();
    let scale = (f64::from(w) / f64::from(sw)).min(f64::from(h) / f64::from(sh));
    let nw = ((f64::from(sw) * scale).round() as u32).clamp(1, w);
    let nh = ((f64::from(sh) * scale).round() as u32).clamp(1, h);

    // Filtering straight alpha bleeds the colour of transparent pixels into the edge.
    let mut premultiplied = source.clone();
    for p in premultiplied.pixels_mut() {
        let a = u32::from(p.0[3]);
        for c in &mut p.0[..3] {
            *c = ((u32::from(*c) * a + 127) / 255) as u8;
        }
    }
    let mut scaled = imageops::resize(&premultiplied, nw, nh, FilterType::Lanczos3);
    for p in scaled.pixels_mut() {
        let a = u32::from(p.0[3]);
        if a == 0 {
            p.0 = [0, 0, 0, 0];
            continue;
        }
        for c in &mut p.0[..3] {
            *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
        }
    }

    let mut canvas = RgbaImage::from_pixel(w, h, Rgba([0, 0, 0, 0]));
    imageops::overlay(
        &mut canvas,
        &scaled,
        i64::from((w - nw) / 2),
        i64::from((h - nh) / 2),
    );
    canvas
}
