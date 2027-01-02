//! Import and export. One module per format.
//!
//! Every importer produces a small [`Doc`] that the caller appends to the open document: Z up,
//! metres, textures packed. Files are untrusted: wrong data becomes an error or a warning in plain
//! words, never a crash, a huge allocation or a read outside the file's own folder.

pub mod bake;
pub mod blend;
mod build;
mod bvh;
pub mod fbx;
#[cfg(test)]
mod fuzz;
pub mod gltf;
pub mod human;
pub mod nodes;
mod obj;
pub mod paint;
pub mod pbr;
mod ply;
mod stage;
mod stl;
mod text;

use genga_core::*;
use genga_eval::{Evaluator, Quality};
use std::{path::Path, sync::Arc};

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct ImportOptions {
    /// multiply all sizes; 0 = decide from the file's units
    pub scale: f32,
    /// convert VRM/MToon and glTF unlit materials to the anime toon shader
    pub toon: bool,
}
impl Default for ImportOptions {
    fn default() -> Self {
        ImportOptions { scale: 0.0, toon: true }
    }
}
#[derive(Clone, Debug, Default)]
pub struct Imported {
    /// new objects, Z up, metres; textures packed
    pub doc: Doc,
    /// what could not be brought over, in plain words
    pub warnings: Vec<String>,
    /// what the file says about itself: format, generator, copyright; for VRM characters title,
    /// authors, licence and what one may do with the model
    pub info: serde_json::Map<String, Value>,
}
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct ExportOptions {
    /// only these objects (and their children); empty = everything visible
    pub objects: Vec<String>,
    /// write modifier results instead of the base meshes (skinned characters keep their skeleton)
    pub apply_modifiers: bool,
    pub animations: bool,
}

pub const IMPORT_EXTENSIONS: &[&str] = &["glb", "gltf", "vrm", "vrma", "obj", "stl", "ply", "bvh", "fbx", "blend", "svg"];
pub const EXPORT_EXTENSIONS: &[&str] = &["glb", "gltf", "vrm", "fbx", "blend", "obj", "stl", "ply", "bvh"];

fn extension(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}
/// Pick the format from the extension. Motion is placed on frames of a scene with 24 per second.
pub fn import(path: impl AsRef<Path>, o: &ImportOptions) -> Result<Imported> {
    import_at(path, o, 24.0)
}
/// The same for a scene with another number of frames per second, so that motion keeps its speed.
pub fn import_at(path: impl AsRef<Path>, o: &ImportOptions, fps: f32) -> Result<Imported> {
    let path = path.as_ref();
    if !(o.scale.is_finite() && o.scale >= 0.0) {
        return Err(Error::invalid("scale must be a positive number, or 0 to take it from the file"));
    }
    if !(fps.is_finite() && fps > 0.0) {
        return Err(Error::invalid("fps must be a positive number"));
    }
    let ext = extension(path);
    let mut r = match &*ext {
        "glb" | "gltf" | "vrm" | "vrma" => gltf::import(path, o, fps),
        "obj" => obj::import(path, o),
        "stl" => stl::import(path, o),
        "ply" => ply::import(path, o),
        "bvh" => bvh::import(path, o, fps),
        "fbx" => fbx::import(path, o, fps),
        "blend" => blend::import(path, o),
        "svg" => return Err(Error::unsupported("drawings on their own; use the operator file.import, or curve.add with \"svg\": path")),
        _ => return Err(Error::unsupported(format!("importing \"{}\"; files that can be imported: {}", path.display(), IMPORT_EXTENSIONS.join(", ")))),
    }?;
    r.info.shift_insert(0, "format".into(), json!(ext));
    if r.doc.objects.is_empty() {
        r.warnings.push("the file has nothing in it that Genga can show".into());
    }
    Ok(r)
}
/// Pick the format from the extension. Returns warnings.
pub fn export(path: impl AsRef<Path>, doc: &Doc, o: &ExportOptions) -> Result<Vec<String>> {
    let path = path.as_ref();
    for n in &o.objects {
        doc.object(n)?;
    }
    match &*extension(path) {
        "glb" | "gltf" | "vrm" => gltf::export(path, doc, o),
        "obj" => obj::export(path, doc, o),
        "stl" => stl::export(path, doc, o),
        "ply" => ply::export(path, doc, o),
        "bvh" => bvh::export(path, doc, o),
        "blend" => blend::export(path, doc, o),
        "fbx" => fbx::export::export(path, doc, o),
        _ => Err(Error::unsupported(format!("exporting \"{}\"; files that can be written: {}", path.display(), EXPORT_EXTENSIONS.join(", ")))),
    }
}

// ---------------------------------------------------------------- shared by the formats

fn read_file(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).map_err(|e| Error::io(path, e))
}
fn write_file(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| Error::io(dir, e))?;
    }
    std::fs::write(path, bytes).map_err(|e| Error::io(path, e))
}
/// The same for a text made in many pieces.
fn write_pieces(path: &Path, pieces: &[Vec<u8>]) -> Result<()> {
    use std::io::Write;
    write_file(path, &[])?;
    let write = || {
        let mut f = std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(path)?);
        pieces.iter().try_for_each(|p| f.write_all(p))?;
        f.flush()
    };
    write().map_err(|e| Error::io(path, e))
}
/// File name without folder and extension: the name for things that have none.
fn stem(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Import".into())
}
fn scale_or(o: &ImportOptions, natural: f32) -> f32 {
    if o.scale > 0.0 { o.scale } else { natural }
}
fn le_vec3(b: &[u8]) -> Vec3 {
    let f = |i: usize| f32::from_le_bytes(b[i..i + 4].try_into().unwrap());
    vec3(f(0), f(4), f(8))
}
fn add_mesh_object(doc: &mut Doc, name: &str, mesh: Mesh) -> String {
    let m = doc.add_mesh(name, mesh);
    doc.add_object(name, Object::new(ObjectData::Mesh(m)))
}

/// Read a file that another file refers to. Such names come from strangers, so only files next to
/// the referring file or below it are opened; `up` also allows its parent folder ("../textures").
fn read_sibling(base: &Path, name: &str, up: bool) -> Result<Vec<u8>> {
    let refuse = |why: &str| Err(Error::invalid(format!("the file refers to \"{}\", which {why}; not read", shorten(name))));
    let name = name.replace('\\', "/");
    if name.contains("://") || name.contains('\0') {
        return refuse("is not a file on this computer");
    }
    let dir = base.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let Ok(dir) = dir.canonicalize() else { return refuse("cannot be found") };
    let absolute = name.starts_with('/') || name.as_bytes().get(1) == Some(&b':');
    let found = if absolute { None } else { dir.join(&name).canonicalize().ok() };
    // paths from another computer: look for the bare file name
    let last = name.rsplit('/').next().unwrap_or("");
    let found = found.or_else(|| ["", "textures", "Textures", "tex", "maps", "images", "../textures"].iter().filter(|_| !last.is_empty()).find_map(|d| dir.join(d).join(last).canonicalize().ok()));
    match found {
        None => refuse("is missing"),
        Some(p) if !p.starts_with(if up { dir.parent().unwrap_or(&dir) } else { &dir }) => refuse("is outside the folder of the file"),
        Some(p) if !p.is_file() => refuse("is not a file"),
        Some(p) => read_file(&p),
    }
}
fn shorten(s: &str) -> String {
    if s.chars().count() > 80 { s.chars().take(77).chain("...".chars()).collect() } else { s.into() }
}

/// What kind of picture is this? By its first bytes, not by its name.
fn image_kind(b: &[u8]) -> Option<&'static str> {
    Some(match b {
        [0x89, b'P', b'N', b'G', ..] => "png",
        [0xff, 0xd8, 0xff, ..] => "jpg",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "webp",
        [0xab, b'K', b'T', b'X', b' ', b'2', b'0', ..] => "ktx2",
        [b'G', b'I', b'F', b'8', ..] => "gif",
        [b'B', b'M', ..] => "bmp",
        [b'#', b'?', ..] => "hdr",
        [0x76, 0x2f, 0x31, 0x01, ..] => "exr",
        [b'D', b'D', b'S', b' ', ..] => "dds",
        [b'I', b'I', b'*', 0, ..] | [b'M', b'M', 0, b'*', ..] => "tiff",
        _ => return None,
    })
}

/// Decode a picture, refusing absurd sizes.
fn decode_picture(b: &[u8]) -> Option<image::DynamicImage> {
    let mut r = image::ImageReader::new(std::io::Cursor::new(b)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(32768);
    limits.max_image_height = Some(32768);
    limits.max_alloc = Some(1 << 30);
    r.limits(limits);
    // decoders are other people's code: a crash in one is a picture that cannot be read
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| r.decode().ok())).ok().flatten()
}

/// Remove vertices that no face and no edge uses.
fn drop_unused(m: &mut Mesh) {
    let mut used = vec![false; m.vert_count()];
    m.corner_verts.iter().chain(m.edges.iter().flatten()).for_each(|v| used[*v as usize] = true);
    let mut map = vec![0u32; used.len()];
    let mut n = 0;
    for (m, u) in map.iter_mut().zip(&used) {
        *m = n;
        n += *u as u32;
    }
    if n as usize == used.len() {
        return;
    }
    let keep: Vec<usize> = (0..used.len()).filter(|i| used[*i]).collect();
    fn pick<T: Copy>(b: &mut Buf<T>, keep: &[usize]) {
        if !b.is_empty() {
            *b = keep.iter().map(|i| b[*i]).collect();
        }
    }
    pick(&mut m.positions, &keep);
    for c in m.colors.iter_mut().filter(|c| c.domain == Domain::Point) {
        pick(&mut c.data, &keep);
    }
    for k in &mut m.shape_keys {
        pick(&mut k.positions, &keep);
    }
    for a in m.attributes.iter_mut().filter(|a| a.domain == Domain::Point) {
        match &mut a.data {
            AttributeData::Float(b) => pick(b, &keep),
            AttributeData::Int(b) => pick(b, &keep),
            AttributeData::Vector(b) => pick(b, &keep),
            AttributeData::Color(b) => pick(b, &keep),
        }
    }
    if !m.deform.offsets.is_empty() {
        let rows: Vec<Vec<VertWeight>> = keep.iter().map(|i| m.deform.of(*i).to_vec()).collect();
        m.deform = Deform::from_rows(&rows);
    }
    m.corner_verts.make_mut().iter_mut().for_each(|v| *v = map[*v as usize]);
    m.edges.make_mut().iter_mut().flatten().for_each(|v| *v = map[*v as usize]);
}

/// The objects an export is about: the named ones with everything below them, or all visible ones.
fn chosen(doc: &Doc, o: &ExportOptions, scene: &EvalScene) -> IndexSet<String> {
    if o.objects.is_empty() {
        return doc.objects.keys().filter(|n| scene.objects.get(*n).is_some_and(|e| e.visible)).cloned().collect();
    }
    o.objects.iter().flat_map(|n| doc.with_descendants(n)).collect()
}
struct Placed {
    name: String,
    /// world space
    mesh: Mesh,
    /// material name per slot
    materials: Vec<Option<String>>,
}
/// Everything an export without a scene graph writes: one mesh per visible thing, in the world.
fn world_meshes(doc: &Doc, o: &ExportOptions, warnings: &mut Vec<String>) -> Result<Vec<Placed>> {
    let scene = Evaluator::new().eval(doc, doc.scene.frame_current, Quality::Viewport);
    let names = chosen(doc, o, &scene);
    let mut out = vec![];
    // instances carry triangles; find the polygons they came from
    let sources: std::collections::HashMap<_, _> = scene.objects.iter().rev().filter_map(|(n, e)| Some((Arc::as_ptr(e.render_mesh.as_ref()?), (n, e)))).collect();
    for i in scene.instances.iter().filter(|i| names.contains(&*i.object)) {
        let source = sources.get(&Arc::as_ptr(&i.mesh));
        let base = source.filter(|_| !o.apply_modifiers).and_then(|(n, _)| doc.mesh_of(n).ok());
        let mut mesh = match base.or(source.and_then(|(_, e)| e.mesh.as_ref())) {
            Some(m) => (**m).clone(),
            None => from_render_mesh(&i.mesh),
        };
        transform_mesh(&mut mesh, &i.transform);
        out.push(Placed { name: i.object.to_string(), mesh, materials: i.materials.to_vec() });
    }
    if out.is_empty() {
        return Err(Error::invalid("nothing to export: no visible object with a surface. Pass \"objects\" or make something visible"));
    }
    if out.iter().any(|p| p.mesh.positions.iter().any(|v| !v.is_finite())) {
        warnings.push("some vertices have impossible positions (not a number)".into());
    }
    Ok(out)
}
fn transform_mesh(m: &mut Mesh, t: &Affine3A) {
    m.touch();
    m.positions.make_mut().iter_mut().for_each(|p| *p = t.transform_point3(*p));
    if !m.corner_normals.is_empty() {
        let n = t.matrix3.inverse().transpose();
        m.corner_normals.make_mut().iter_mut().for_each(|v| *v = Vec3::from(n * Vec3A::from(*v)).normalize_or(Vec3::Z));
    }
    if t.matrix3.determinant() < 0.0 {
        flip_faces(m);
    }
}
/// Turn every face around, keeping per-corner data on its vertex.
fn flip_faces(m: &mut Mesh) {
    let offsets = m.face_offsets.clone();
    fn rev<T: Copy>(b: &mut Buf<T>, offsets: &[u32]) {
        if !b.is_empty() {
            let v = b.make_mut();
            offsets.windows(2).for_each(|w| v[w[0] as usize..w[1] as usize].reverse());
        }
    }
    rev(&mut m.corner_verts, &offsets);
    rev(&mut m.corner_edges, &offsets);
    // corner c starts edge c: after reversing, the edge between two corners belongs to the other one
    if !m.corner_edges.is_empty() {
        let v = m.corner_edges.make_mut();
        offsets.windows(2).filter(|w| w[1] > w[0]).for_each(|w| v[w[0] as usize..w[1] as usize].rotate_left(1));
    }
    rev(&mut m.corner_normals, &offsets);
    for u in &mut m.uv_maps {
        rev(&mut u.data, &offsets);
    }
    for c in m.colors.iter_mut().filter(|c| c.domain == Domain::Corner) {
        rev(&mut c.data, &offsets);
    }
}
fn from_render_mesh(r: &RenderMesh) -> Mesh {
    let mut m = build::mesh(r.positions.to_vec(), build::Polygons::triangles(r.indices.as_flattened().to_vec()), &[]);
    if !r.uvs.is_empty() {
        m.uv_maps.push(UvMap { name: "UVMap".into(), data: m.corner_verts.iter().map(|v| r.uvs[*v as usize]).collect() });
    }
    m.face_material = r.tri_material.clone();
    m.corner_normals = m.corner_verts.iter().map(|v| r.normals[*v as usize]).collect();
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mirrored_objects_stay_right_side_out() {
        let mut m = Primitive::from_name("cube").unwrap().build();
        m.uv_maps = vec![UvMap { name: "UVMap".into(), data: (0..24).map(|i| vec2(i as f32, 0.0)).collect() }];
        let before: Vec<(Vec3, Vec2)> = (0..24).map(|c| (m.positions[m.corner_verts[c] as usize], m.uv_maps[0].data[c])).collect();
        transform_mesh(&mut m, &Affine3A::from_scale(vec3(-1.0, 1.0, 1.0)));
        m.validate().unwrap();
        for f in 0..6 {
            assert!(m.face_normals()[f].dot(m.face_center(f)) > 0.9);
        }
        for c in 0..24 {
            let p = m.positions[m.corner_verts[c] as usize] * vec3(-1.0, 1.0, 1.0);
            assert!(before.contains(&(p, m.uv_maps[0].data[c])));
        }
    }
    #[test]
    fn references_stay_in_their_folder() {
        let d = std::env::temp_dir().join(format!("genga-io-ref-{}", std::process::id()));
        std::fs::create_dir_all(d.join("a/b/textures")).unwrap();
        for f in ["secret.txt", "a/near.txt", "a/b/own.txt", "a/b/textures/t.txt"] {
            std::fs::write(d.join(f), f).unwrap();
        }
        let base = d.join("a/b/model.gltf");
        let get = |n: &str| read_sibling(&base, n, true).map(|b| String::from_utf8(b).unwrap());
        assert_eq!(get("own.txt").unwrap(), "a/b/own.txt");
        assert_eq!(get("../near.txt").unwrap(), "a/near.txt");
        assert_eq!(get("C:\\Users\\bob\\t.txt").unwrap(), "a/b/textures/t.txt");
        assert!(read_sibling(&base, "../near.txt", false).is_err());
        for bad in ["../../secret.txt", "/etc/hostname", "http://x.y/z.png", "none.txt", "textures", "", "a\0b"] {
            let e = get(bad).unwrap_err().to_string();
            assert!(e.contains("not read"), "{bad}: {e}");
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}
