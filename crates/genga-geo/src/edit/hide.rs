//! Parts of a mesh that are out of sight while it is edited. They stay in renders.

use super::*;

const HIDE: [(&str, Domain); 3] = [(".hide_vert", Domain::Point), (".hide_edge", Domain::Edge), (".hide_poly", Domain::Face)];

/// Which elements are hidden; `None` when none of the kind are.
#[derive(Clone, Copy, Default)]
pub struct Hidden<'a> {
    pub verts: Option<&'a [i32]>,
    pub edges: Option<&'a [i32]>,
    pub faces: Option<&'a [i32]>,
}
impl<'a> Hidden<'a> {
    pub fn of(m: &'a Mesh) -> Hidden<'a> {
        let get = |k: usize, n: usize| {
            m.attributes.iter().find(|a| a.name == HIDE[k].0 && a.domain == HIDE[k].1).and_then(|a| match &a.data {
                AttributeData::Int(v) if v.len() == n && v.iter().any(|x| *x != 0) => Some(&v[..]),
                _ => None,
            })
        };
        Hidden { verts: get(0, m.vert_count()), edges: get(1, m.edge_count()), faces: get(2, m.face_count()) }
    }
    fn on(v: Option<&[i32]>, i: usize) -> bool {
        v.is_some_and(|v| v[i] != 0)
    }
    pub fn vert(&self, i: usize) -> bool {
        Self::on(self.verts, i)
    }
    pub fn edge(&self, i: usize) -> bool {
        Self::on(self.edges, i)
    }
    pub fn face(&self, i: usize) -> bool {
        Self::on(self.faces, i)
    }
}
/// Does the mesh carry marks of hidden parts at all?
pub fn has_hidden(m: &Mesh) -> bool {
    m.attributes.iter().any(|a| HIDE.iter().any(|h| h.0 == a.name))
}
/// Hide more elements, chosen in one domain. Faces that touch a hidden vertex or edge go too, and what
/// then stands alone goes with them. Nothing stays selected.
pub fn hide(m: &Mesh, hit: &[bool], d: Domain) -> Mesh {
    let (t, old) = (Topo::new(m), Hidden::of(m));
    let faces: Vec<bool> = (0..m.face_count())
        .map(|f| {
            old.face(f)
                || match d {
                    Domain::Face => hit[f],
                    Domain::Edge => m.corner_edges[m.face_range(f)].iter().any(|e| hit[*e as usize]),
                    _ => m.face_verts(f).iter().any(|v| hit[*v as usize]),
                }
        })
        .collect();
    let edges: Vec<bool> = (0..m.edge_count())
        .map(|e| {
            let mut n = t.edge_faces(e as u32).peekable();
            old.edge(e) || (d == Domain::Edge && hit[e]) || (d == Domain::Point && m.edges[e].iter().any(|v| hit[*v as usize])) || n.peek().is_some() && n.all(|f| faces[f as usize])
        })
        .collect();
    let verts: Vec<bool> = (0..m.vert_count()).map(|v| old.vert(v) || (d == Domain::Point && hit[v]) || !t.vert_edges()[v].is_empty() && t.vert_edges()[v].iter().all(|e| edges[*e as usize])).collect();
    let mut new = m.clone();
    new.attributes.retain(|a| !HIDE.iter().any(|h| h.0 == a.name));
    for ((name, domain), mask) in HIDE.iter().zip([&verts, &edges, &faces]) {
        new.attributes.push(Attribute { name: (*name).into(), domain: *domain, data: AttributeData::Int(mask.iter().map(|x| *x as i32).collect::<Vec<_>>().into()) });
    }
    crate::select::set_elements(&mut new, &[], &[], &[]);
    new
}
/// Everything back into view; what was hidden is selected. `None` when nothing was.
pub fn reveal(m: &Mesh) -> Option<Mesh> {
    let old = Hidden::of(m);
    let list = |n: usize, on: &dyn Fn(usize) -> bool| -> Vec<u32> { (0..n).filter(|i| on(*i)).map(|i| i as u32).collect() };
    let (v, e, f) = (list(m.vert_count(), &|i| old.vert(i)), list(m.edge_count(), &|i| old.edge(i)), list(m.face_count(), &|i| old.face(i)));
    if v.is_empty() && e.is_empty() && f.is_empty() {
        return None;
    }
    let mut new = m.clone();
    new.attributes.retain(|a| !HIDE.iter().any(|h| h.0 == a.name));
    crate::select::set_elements(&mut new, &v, &e, &f);
    Some(new)
}
