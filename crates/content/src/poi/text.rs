use std::fmt::Write;

use super::model::{Category, Language, PoiSet};

// Icon scales: the base icon and two larger ones the unit picks for bigger map scales.
// Anchor, sizes and id ranges follow a package that works on MIB2 High units.
const ANCHOR: &str = "-19,-39";
const CATEGORY_ID_BASE: usize = 1000;
const SEARCH_INDEX_START: usize = 300;
const SEARCH_INDEX_STEP: usize = 100;
const PRIORITY_OFFSET: usize = 3;

#[derive(Clone, Copy)]
pub struct Scale {
    suffix: &'static str,
    pub size: u32,
    /// The `type` attribute of the bitmap in the type list; the base icon has none.
    type_attr: Option<u8>,
    id_base: usize,
}

pub const SCALES: [Scale; 3] = [
    Scale {
        suffix: "",
        size: 39,
        type_attr: None,
        id_base: 1,
    },
    Scale {
        suffix: "_s2",
        size: 41,
        type_attr: Some(2),
        id_base: 60000,
    },
    Scale {
        suffix: "_s3",
        size: 43,
        type_attr: Some(1),
        id_base: 70000,
    },
];

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

fn res_id(ty: usize, scale: &Scale) -> usize {
    scale.id_base + ty
}

pub fn icon_file(key: &str, scale: &Scale) -> String {
    format!("bitmaps/{key}{}.png", scale.suffix)
}

fn bitmap_ref(key: &str, scale: &Scale) -> String {
    format!(
        "{},0,0,{size},{size},{ANCHOR}",
        icon_file(key, scale),
        size = scale.size
    )
}

pub fn bitmaps_xml(set: &PoiSet) -> String {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?>\n");
    let _ = writeln!(out, "<bitmaps count=\"{}\">", set.categories.len() * 3);
    for (ty, c) in set.categories.iter().enumerate() {
        for scale in &SCALES {
            let _ = writeln!(
                out,
                "    <resource id=\"{}\" name=\"{}\"/>",
                res_id(ty, scale),
                bitmap_ref(&c.key, scale)
            );
        }
    }
    out.push_str("</bitmaps>");
    out
}

pub fn categories_pc(set: &PoiSet) -> String {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?>\n");
    out.push_str("<poicategories version=\"02010011\">\n\t<categories>\n");
    for (ty, c) in set.categories.iter().enumerate() {
        let _ = writeln!(
            out,
            "\t\t<category bitmapIndex=\"{}\" warnable=\"{}\" name=\"{ty}\" id=\"{}\">\n\t\t\t<bitmap res_id=\"{}\">{}</bitmap>\n\t\t</category>",
            res_id(ty, &SCALES[0]),
            c.warnable,
            CATEGORY_ID_BASE + ty,
            res_id(ty, &SCALES[0]),
            bitmap_ref(&c.key, &SCALES[0])
        );
    }
    out.push_str("\t</categories>\n\t<types>\n");
    for (ty, c) in set.categories.iter().enumerate() {
        out.push_str(&type_entry(ty, c));
    }
    out.push_str("\t</types>\n\t<search type=\"Generic\">\n");
    for ty in 0..set.categories.len() {
        let _ = writeln!(
            out,
            "\t\t<category index=\"{}\" id=\"{}\">\n\t\t\t<type id=\"{ty}\"/>\n\t\t</category>",
            SEARCH_INDEX_START + SEARCH_INDEX_STEP * ty,
            CATEGORY_ID_BASE + ty
        );
    }
    out.push_str("\t</search>\n</poicategories>");
    out
}

fn type_entry(ty: usize, c: &Category) -> String {
    let base = res_id(ty, &SCALES[0]);
    let mut out = format!("\t\t<type id=\"{ty}\">\n");
    for module in [0, 1] {
        let _ = writeln!(
            out,
            "\t\t\t<bitmap res_id=\"{base}\" size=\"10\" module=\"{module}\">{}</bitmap>",
            bitmap_ref(&c.key, &SCALES[0])
        );
    }
    for scale in &SCALES[1..] {
        let _ = writeln!(
            out,
            "\t\t\t<bitmap type=\"{}\" module=\"0\" size=\"10\" res_id=\"{}\">{}</bitmap>",
            scale.type_attr.unwrap_or_default(),
            res_id(ty, scale),
            bitmap_ref(&c.key, scale)
        );
    }
    let _ = write!(
        out,
        "\t\t\t<zoomlevel min=\"0\" max=\"{}\"/>\n\t\t\t<priority>{}</priority>\n\t\t\t<code>{ty}</code>\n\t\t</type>\n",
        c.zoom_max,
        ty + PRIORITY_OFFSET
    );
    out
}

/// Every language that has at least one name, in order.
pub fn languages(set: &PoiSet) -> Vec<&Language> {
    let mut all: Vec<&Language> = set.categories.iter().flat_map(|c| c.names.keys()).collect();
    all.sort();
    all.dedup();
    all
}

/// `strings_<lang>.xml`. English is the fallback file, so a category that lacks
/// a translation is left out of that language's file.
pub fn strings_xml(set: &PoiSet, lang: &Language) -> String {
    let mut out =
        String::from("<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?>\n<strings>\n");
    for (ty, c) in set.categories.iter().enumerate() {
        if let Some(name) = c.names.get(lang) {
            let _ = write!(
                out,
                "\t<string type=\"0\" id=\"{ty}\">\n\t\t<lang lang=\"{}\">\n\t\t\t<text>{}</text>\n\t\t</lang>\n\t</string>\n",
                lang.as_str(),
                escape(name)
            );
        }
    }
    out.push_str("</strings>");
    out
}

pub fn strings_file(lang: &Language) -> String {
    format!("strings_{}.xml", lang.file_tag())
}

pub fn lang_map_xml(set: &PoiSet) -> String {
    let en = Language::en_gb();
    let mut out =
        String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<LanguageCodeToFileMappings>\n");
    let _ = writeln!(
        out,
        "  <Mapping langCode=\"default\" file=\"{}\"/>",
        strings_file(&en)
    );
    for lang in languages(set) {
        let _ = writeln!(
            out,
            "  <Mapping langCode=\"{}\" file=\"{}\"/>",
            lang.as_str(),
            strings_file(lang)
        );
    }
    out.push_str("</LanguageCodeToFileMappings>");
    out
}

// Component versions the reference package declares; the unit's own SQLite is 3.6.23.
pub const VERSIONS_XML: &str = "<?xml version='1.0' encoding='UTF-8'?>\n<versioninfos>\n  <versioninfo>\n    <component>sqlite</component>\n    <version>\n      <major>3.6.23</major>\n      <minor/>\n    </version>\n  </versioninfo>\n  <versioninfo>\n    <component>poidb</component>\n    <version>\n      <major>2</major>\n      <minor>0</minor>\n    </version>\n  </versioninfo>\n  <versioninfo>\n    <component>poiconfig</component>\n    <version>\n      <major>1</major>\n      <minor>06</minor>\n    </version>\n  </versioninfo>\n</versioninfos>\n";

// Names of the update entry per unit language. The unit shows the one for its
// own language and `default` otherwise.
const UPDATE_NAMES: [(&str, &str); 13] = [
    ("default", "POI & Speed Cams"),
    ("de_DE", "Personal POI"),
    ("en_GB", "POI & Speed Cams"),
    ("en_SA", "POI तथा स्पीड् कैमरा"),
    ("es_ES", "PDI y radares"),
    ("fr_FR", "POI et radars"),
    ("it_IT", "POI e autovelox"),
    ("nl_NL", "POI en Flitspalen"),
    ("pt_PT", "POI e radares de velocidade"),
    ("ru_RU", "POI и камеры скорости"),
    ("pl_PL", "POI i fotoradary"),
    ("cs_CZ", "POI a rychlostní kamery"),
    ("uk_UA", "POI та камери швидкості"),
];

pub fn update_txt(set: &PoiSet) -> String {
    let mut out = String::from("device=PersonalPOI\r\n\r\n");
    for (lang, name) in UPDATE_NAMES {
        let _ = write!(out, "name.{lang}={name}\r\n");
    }
    out.push_str("\r\n");
    let version = set.date.display();
    for (lang, _) in UPDATE_NAMES {
        let _ = write!(out, "version.{lang}={version}\r\n");
    }
    out
}
