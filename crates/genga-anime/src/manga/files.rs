//! Pages out of files: pictures, folders of them, CBZ and PDF.

use super::Direction;
use image::{RgbImage, imageops};
use genga_core::*;
use std::path::{Path, PathBuf};

/// One page and where it comes from.
pub struct Source {
    pub file: PathBuf,
    /// name of the picture in an archive, or number of the page
    pub part: Option<String>,
    pub img: RgbImage,
}
const PICTURES: [&str; 8] = ["png", "jpg", "jpeg", "webp", "bmp", "gif", "tga", "tif"];
/// More than this at once is a mistake or an attack.
const MOST: usize = 400;
const PIXELS: u64 = 120_000_000;

fn ending(p: &Path) -> String {
    p.extension().map_or(String::new(), |e| e.to_string_lossy().to_lowercase())
}
/// "page2" before "page10".
fn natural(s: &str) -> Vec<(String, u64)> {
    let mut v = vec![];
    let mut rest = s;
    while !rest.is_empty() {
        let a = rest.find(|c: char| c.is_ascii_digit()).unwrap_or(rest.len());
        let b = rest[a..].find(|c: char| !c.is_ascii_digit()).map_or(rest.len(), |i| a + i);
        v.push((rest[..a].to_lowercase(), rest[a..b].parse().unwrap_or(0)));
        rest = &rest[b..];
    }
    v
}
fn decode(bytes: &[u8], name: &str) -> Result<RgbImage> {
    let bad = |e: String| Error::invalid(format!("cannot read the picture {name}: {e}"));
    let r = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| bad(e.to_string()))?;
    let (w, h) = r.into_dimensions().map_err(|e| bad(e.to_string()))?;
    if w as u64 * h as u64 > PIXELS { return Err(bad(format!("{w}x{h} is too large; make it smaller first"))) }
    let img = image::load_from_memory(bytes).map_err(|e| bad(e.to_string()))?;
    if !img.color().has_alpha() { return Ok(img.to_rgb8()) }
    // transparent means paper
    let a = img.to_rgba8();
    Ok(RgbImage::from_fn(a.width(), a.height(), |x, y| { let p = a.get_pixel(x, y).0; let k = p[3] as u32; image::Rgb([0, 1, 2].map(|i| ((p[i] as u32 * k + 255 * (255 - k)) / 255) as u8)) }))
}
/// All pages of files and folders in their order. `each` gets one after the other, so that only one is in
/// memory; it returns `false` to stop.
pub fn pages(files: &[PathBuf], each: &mut dyn FnMut(Source) -> Result<bool>) -> Result<()> {
    let mut list: Vec<PathBuf> = vec![];
    for f in files {
        if f.is_dir() {
            let mut v: Vec<PathBuf> = std::fs::read_dir(f).map_err(|e| Error::io(f, e))?.flatten().map(|e| e.path()).filter(|p| { let e = ending(p); PICTURES.contains(&&*e) || ["cbz", "zip", "pdf"].contains(&&*e) }).collect();
            v.sort_by_key(|p| natural(&p.file_name().unwrap_or_default().to_string_lossy()));
            if v.is_empty() { return Err(Error::invalid(format!("there are no pages in the folder {}: put pictures (png, jpg, webp), .cbz or .pdf there", f.display()))) }
            list.extend(v);
        } else { list.push(f.clone()) }
    }
    let mut n = 0;
    for f in list {
        let bytes = std::fs::read(&f).map_err(|e| Error::io(&f, e))?;
        let mut give = |part: Option<String>, img: RgbImage| -> Result<bool> {
            n += 1;
            if n > MOST { return Err(Error::invalid(format!("more than {MOST} pages; open a book chapter by chapter"))) }
            each(Source { file: f.clone(), part, img })
        };
        let more = match &*ending(&f) {
            "cbz" | "zip" => archive(&bytes, &f, &mut give)?,
            "pdf" => pdf(bytes, &f, &mut give)?,
            "cbr" | "rar" => return Err(Error::invalid(format!("{}: RAR archives cannot be read; unpack it and pass the folder, or save it as .cbz", f.display()))),
            "epub" | "mobi" | "azw3" => return Err(Error::invalid(format!("{}: books of this kind cannot be read; save the pages as pictures, .cbz or .pdf", f.display()))),
            _ => give(None, decode(&bytes, &f.display().to_string())?)?,
        };
        if !more { break }
    }
    Ok(())
}
fn archive(bytes: &[u8], f: &Path, give: &mut dyn FnMut(Option<String>, RgbImage) -> Result<bool>) -> Result<bool> {
    let bad = |e: String| Error::invalid(format!("cannot read the archive {}: {e}", f.display()));
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| bad(e.to_string()))?;
    let mut names: Vec<(String, usize)> = (0..z.len()).filter_map(|i| Some((z.name_for_index(i)?.ok()?.into_owned(), i))).filter(|(n, _)| PICTURES.contains(&&*ending(Path::new(n))) && !n.contains("__MACOSX") && !n.rsplit('/').next().unwrap_or(n).starts_with('.')).collect();
    names.sort_by_key(|n| natural(&n.0));
    if names.is_empty() { return Err(bad("there are no pictures in it".into())) }
    for (n, i) in names {
        let mut e = z.by_index(i).map_err(|e| bad(e.to_string()))?;
        if e.size() > 200_000_000 { return Err(bad(format!("{n} is too large"))) }
        let mut b = vec![];
        std::io::Read::read_to_end(&mut std::io::Read::take(&mut e, 200_000_000), &mut b).map_err(|e| bad(e.to_string()))?;
        if !give(Some(n.clone()), decode(&b, &n)?)? { return Ok(false) }
    }
    Ok(true)
}
fn pdf(bytes: Vec<u8>, f: &Path, give: &mut dyn FnMut(Option<String>, RgbImage) -> Result<bool>) -> Result<bool> {
    use hayro::{PixmapSettings, RenderCache, RenderSettings, hayro_interpret::InterpreterSettings, hayro_syntax::Pdf, vello_cpu::color::palette::css::WHITE};
    let doc = Pdf::new(bytes).map_err(|e| Error::invalid(format!("cannot read {}: {e:?}. A protected PDF has to be saved without its password first", f.display())))?;
    let cache = RenderCache::new();
    for (i, p) in doc.pages().iter().enumerate() {
        // as large as a good scan
        let (w, h) = p.render_dimensions();
        let k = (2400.0 / w.max(h).max(1.0)).clamp(0.1, 12.0);
        let set = PixmapSettings { x_scale: k, y_scale: k, bg_color: WHITE };
        let map = hayro::render(p, &cache, &InterpreterSettings::default(), &RenderSettings::default(), &set);
        let (w, h) = (map.width() as u32, map.height() as u32);
        let data = map.data_as_u8_slice();
        let img = RgbImage::from_fn(w, h, |x, y| { let k = ((y * w + x) * 4) as usize; image::Rgb([data[k], data[k + 1], data[k + 2]]) });
        if !give(Some(format!("page {}", i + 1)), img)? { return Ok(false) }
    }
    Ok(true)
}

/// Is the last row of one slice, or the first of the next, one colour? Then nothing is cut through there.
fn plain_row(img: &RgbImage, y: u32) -> bool {
    let first = img.get_pixel(0, y).0;
    (0..img.width()).filter(|x| img.get_pixel(*x, y).0.iter().zip(first).any(|(a, b)| a.abs_diff(b) > 14)).count() < img.width() as usize / 100
}
/// Slices of a webtoon that were cut through the middle of a drawing belong together.
pub fn continues(a: &RgbImage, b: &RgbImage, dir: Direction) -> bool {
    dir == Direction::Webtoon && a.width().abs_diff(b.width()) < 4 && a.height() + b.height() < 40_000 && !(plain_row(a, a.height() - 1) && plain_row(b, 0))
}
pub fn below(a: &RgbImage, b: &RgbImage) -> RgbImage {
    let mut out = RgbImage::new(a.width(), a.height() + b.height());
    imageops::replace(&mut out, a, 0, 0);
    imageops::replace(&mut out, b, 0, a.height() as i64);
    out
}
