use resvg::{tiny_skia, usvg};

use super::error::PoiError;
use super::model::Icon;

/// Lucide glyphs bundled with the crate (ISC, see `assets/lucide/LICENSE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    Camera,
    Construction,
    Fuel,
    MapPin,
    Package,
    ShoppingCart,
    TrainFront,
    Utensils,
    Zap,
}

impl Glyph {
    pub const ALL: [Glyph; 9] = [
        Glyph::Camera,
        Glyph::Construction,
        Glyph::Fuel,
        Glyph::MapPin,
        Glyph::Package,
        Glyph::ShoppingCart,
        Glyph::TrainFront,
        Glyph::Utensils,
        Glyph::Zap,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Glyph::Camera => "camera",
            Glyph::Construction => "construction",
            Glyph::Fuel => "fuel",
            Glyph::MapPin => "map-pin",
            Glyph::Package => "package",
            Glyph::ShoppingCart => "shopping-cart",
            Glyph::TrainFront => "train-front",
            Glyph::Utensils => "utensils",
            Glyph::Zap => "zap",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|g| g.name() == name)
    }

    fn svg(self) -> &'static str {
        match self {
            Glyph::Camera => include_str!("../../assets/lucide/camera.svg"),
            Glyph::Construction => include_str!("../../assets/lucide/construction.svg"),
            Glyph::Fuel => include_str!("../../assets/lucide/fuel.svg"),
            Glyph::MapPin => include_str!("../../assets/lucide/map-pin.svg"),
            Glyph::Package => include_str!("../../assets/lucide/package.svg"),
            Glyph::ShoppingCart => include_str!("../../assets/lucide/shopping-cart.svg"),
            Glyph::TrainFront => include_str!("../../assets/lucide/train-front.svg"),
            Glyph::Utensils => include_str!("../../assets/lucide/utensils.svg"),
            Glyph::Zap => include_str!("../../assets/lucide/zap.svg"),
        }
    }

    /// The shapes between the outer `<svg>` tags.
    fn body(self) -> &'static str {
        let svg = self.svg();
        let start = svg.find('>').map_or(0, |i| i + 1);
        let end = svg.rfind("</svg>").unwrap_or(svg.len());
        &svg[start..end]
    }
}

/// A round badge with the glyph in white, `size` pixels square, as RGBA PNG.
pub fn render_png(icon: &Icon, size: u32, key: &str) -> Result<Vec<u8>, PoiError> {
    let fail = |reason: String| PoiError::Icon {
        key: key.to_owned(),
        reason,
    };
    let crate::poi::model::Rgb(r, g, b) = icon.color;
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}" viewBox="0 0 24 24"><circle cx="12" cy="12" r="11" fill="#{r:02x}{g:02x}{b:02x}" stroke="#ffffff" stroke-width="1"/><g transform="translate(5 5) scale(0.5833)" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{}</g></svg>"##,
        icon.glyph.body()
    );
    let tree =
        usvg::Tree::from_str(&svg, &usvg::Options::default()).map_err(|e| fail(e.to_string()))?;
    let mut pixmap = tiny_skia::Pixmap::new(size, size).ok_or_else(|| fail("zero size".into()))?;
    resvg::render(
        &tree,
        tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    pixmap.encode_png().map_err(|e| fail(e.to_string()))
}
