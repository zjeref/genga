//! Face groups: named by number, one per face. Brushes can stay inside one, and selections can ask for
//! one. Kept under the same name as Blender's face sets, so `.blend` files carry them.

use super::*;
use crate::topo::face_islands;

/// Name of the face attribute that keeps the groups.
pub const GROUPS: &str = ".sculpt_face_set";

/// What decides where one group ends and the next begins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Split {
    /// pieces that are not connected
    Pieces,
    /// edges bent by more than this angle, radians
    Sharp(f32),
    Material,
    Seams,
}

/// Group per face; empty when the mesh has none.
pub fn face_groups(m: &Mesh) -> Vec<i32> {
    m.attributes.iter().find(|a| a.name == GROUPS && a.domain == Domain::Face).and_then(|a| match &a.data { AttributeData::Int(d) if d.len() == m.face_count() => Some(d.to_vec()), _ => None }).unwrap_or_default()
}
pub fn has_groups(m: &Mesh) -> bool {
    m.attributes.iter().any(|a| a.name == GROUPS)
}
/// Keep groups in the mesh; when all faces are in one, nothing is kept.
pub fn write_groups(m: &mut Mesh, groups: &[i32]) {
    m.attributes.retain(|a| a.name != GROUPS);
    if groups.len() == m.face_count() && groups.windows(2).any(|w| w[0] != w[1]) {
        m.attributes.push(Attribute { name: GROUPS.into(), domain: Domain::Face, data: AttributeData::Int(groups.to_vec().into()) });
    }
}
const NAMED: &str = "part.";
/// Names that faces were given, for parts that are asked for again and again: "wheel", "door".
pub fn face_names(m: &Mesh) -> Vec<String> {
    m.attributes.iter().filter(|a| a.domain == Domain::Face).filter_map(|a| Some(a.name.strip_prefix(NAMED)?.to_string())).collect()
}
/// 1 for the faces of that name, 0 for the others.
pub fn named_faces<'a>(m: &'a Mesh, name: &str) -> Option<&'a [i32]> {
    m.attributes.iter().find(|a| a.domain == Domain::Face && a.name.strip_prefix(NAMED) == Some(name)).and_then(|a| match &a.data { AttributeData::Int(d) => Some(&d[..]), _ => None })
}
/// Give faces a name, instead of those that had it. No face takes the name away.
pub fn name_faces(m: &mut Mesh, name: &str, on: impl Fn(usize) -> bool) {
    let full = format!("{NAMED}{name}");
    m.attributes.retain(|a| a.name != full);
    let d: Vec<i32> = (0..m.face_count()).map(|f| on(f) as i32).collect();
    if d.contains(&1) {
        m.attributes.push(Attribute { name: full, domain: Domain::Face, data: AttributeData::Int(d.into()) });
    }
}
/// New groups for the whole mesh, numbered from 1 in the order of their first faces.
pub fn split_groups(m: &Mesh, by: Split) -> Vec<i32> {
    let t = Topo::new(m);
    let n = m.face_normals();
    let ids = face_islands(&t, |e| {
        let mut f = t.edge_faces(e);
        match by {
            Split::Pieces => true,
            Split::Seams => m.edge_seam.get(e as usize).is_none_or(|s| *s == 0),
            Split::Sharp(a) => match (f.next(), f.next()) { (Some(p), Some(q)) => n[p as usize].dot(n[q as usize]) >= a.cos() - 1e-6, _ => true },
            Split::Material => { let first = f.next().map(|x| m.material_of(x as usize)); f.all(|x| Some(m.material_of(x as usize)) == first) }
        }
    }).0;
    number(ids.into_iter().map(|i| i as i32))
}
/// Numbers from 1 in the order in which they first come.
fn number(ids: impl Iterator<Item = i32>) -> Vec<i32> {
    let mut seen = std::collections::HashMap::new();
    ids.map(|i| { let n = seen.len() as i32 + 1; *seen.entry(i).or_insert(n) }).collect()
}
