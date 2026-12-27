//! Fonts for 3D text, subtitles and labels.

use genga_core::{Error, Result};
use std::sync::{Arc, OnceLock};

/// A font file in memory; hand `data` and `index` to a font parser.
#[derive(Clone)]
pub struct Face {
    pub data: Arc<dyn AsRef<[u8]> + Send + Sync>,
    pub index: u32,
    pub family: String,
    /// the weight that was asked for; variable fonts need it set as the `wght` axis
    pub weight: u16,
}

/// The bundled default (SIL Open Font License, see `fonts/OFL.txt`).
pub const DEFAULT_FAMILY: &str = "Inter";
pub const INTER: &[u8] = include_bytes!("../fonts/Inter-Variable.ttf");

/// Bundled font, system fonts and, inside WSL, the Windows fonts. Scanned once.
pub fn database() -> &'static fontdb::Database {
    static DB: OnceLock<fontdb::Database> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = fontdb::Database::new();
        db.load_font_data(INTER.to_vec());
        db.load_system_fonts();
        db.load_fonts_dir("/mnt/c/Windows/Fonts");
        db.set_sans_serif_family(DEFAULT_FAMILY);
        db
    })
}

/// Family names that can be used, sorted.
pub fn families() -> Vec<String> {
    let mut v: Vec<String> = database().faces().filter_map(|f| f.families.first().map(|f| f.0.clone())).collect();
    v.sort();
    v.dedup();
    v
}

/// Find a font by family name or file path; `None` = the bundled default.
pub fn find(name: Option<&str>, bold: bool, italic: bool) -> Result<Face> {
    let weight = if bold { 700 } else { 400 };
    let name = name.filter(|n| !n.is_empty()).unwrap_or(DEFAULT_FAMILY);
    if std::path::Path::new(name).extension().is_some_and(|e| ["ttf", "otf", "ttc"].iter().any(|x| e.eq_ignore_ascii_case(x))) {
        let data = std::fs::read(name).map_err(|e| Error::io(name, e))?;
        return Ok(Face { data: Arc::new(data), index: 0, family: name.into(), weight });
    }
    if name == DEFAULT_FAMILY {
        // no need to look through all fonts of the computer (0.3 s) for the one that is built in
        return Ok(Face { data: Arc::new(INTER), index: 0, family: name.into(), weight });
    }
    let db = database();
    let q = fontdb::Query {
        families: &[fontdb::Family::Name(name)],
        weight: fontdb::Weight(weight),
        stretch: fontdb::Stretch::Normal,
        style: if italic { fontdb::Style::Italic } else { fontdb::Style::Normal },
    };
    let id = db.query(&q).ok_or_else(|| {
        let all = families();
        Error::not_found("font", name, all.iter().map(|s| &**s))
    })?;
    let face = db.face(id).expect("query returned it");
    let data: Arc<dyn AsRef<[u8]> + Send + Sync> = match &face.source {
        fontdb::Source::Binary(b) => b.clone(),
        fontdb::Source::File(p) => Arc::new(std::fs::read(p).map_err(|e| Error::io(p, e))?),
        fontdb::Source::SharedFile(_, b) => b.clone(),
    };
    Ok(Face { data, index: face.index, family: name.into(), weight })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn default_font_is_always_there() {
        let f = find(None, true, false).unwrap();
        assert!(f.data.as_ref().as_ref().len() > 100_000);
        assert!(families().iter().any(|n| n == "Inter"));
        assert!(find(Some("Intr"), false, false).err().unwrap().to_string().contains("Inter"));
    }
}
