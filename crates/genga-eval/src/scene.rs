//! Puts an evaluated state together as an [`EvalScene`], touching only what changed.

use crate::{
    copies::{draws_itself, hash, hidden, slots, unit},
    graph::{Graph, Id, Node},
    state::{Cx, State},
};
use genga_core::*;
use rayon::prelude::*;
use std::{
    collections::{BTreeSet, HashSet},
    ops::Range,
    sync::Arc,
};

/// Where the parts of each object are in the scene.
#[derive(Clone, Default)]
pub(crate) struct Layout {
    ranges: Vec<Range<usize>>,
    /// objects that bring lights
    lit: BTreeSet<u32>,
    /// objects with copies that turn to the camera
    billboards: BTreeSet<u32>,
    /// materials in use, by number
    used: Vec<u32>,
    /// memory that a second frame needs for itself
    pub moving_bytes: usize,
}

/// Is an object drawn, after its own flag and its collections'?
fn visible(cx: Cx, st: &State, i: u32) -> bool {
    cx.g.shown[st.quality as usize][i as usize] && !hidden(&st.objs[i as usize], st.quality)
}

struct Drawn {
    instances: Vec<EvalInstance>,
    object: EvalObject,
    lit: bool,
    billboards: bool,
}

/// Everything about one object. `old_slots`: its list of materials so far, kept if still right.
fn draw(cx: Cx, st: &State, prev: &State, i: u32, camera: Option<Affine3A>, old_slots: Option<&Arc<[Option<String>]>>) -> Drawn {
    let k = i as usize;
    let o = &st.objs[k];
    let name = &cx.g.names[k];
    let show = visible(cx, st, i);
    let (xf, prev_xf) = (st.xf[k], prev.xf[k]);
    let mut instances = vec![];
    if let Some(g) = st.geom[k].as_ref().filter(|g| show && g.render.tri_count() > 0 && draws_itself(o, st.quality)) {
        let materials = slots(o, g);
        let moved = |p: &Arc<RenderMesh>| (!Arc::ptr_eq(p, &g.render) && p.topology == g.render.topology).then(|| p.clone());
        instances.push(EvalInstance {
            object: name.clone(), mesh: g.render.clone(), transform: xf, prev_transform: prev_xf, prev_mesh: prev.geom[k].as_ref().and_then(|p| moved(&p.render)),
            materials: old_slots.filter(|s| ***s == *materials).cloned().unwrap_or(materials),
            visibility: Visibility::of(o), color: o.color, random: unit(hash(name.as_bytes())), pass_index: o.pass_index, display_type: o.display_type, particle_age: -1.0,
        });
    }
    let copies = st.copies[k].as_ref().filter(|_| show);
    let mut billboards = false;
    if let Some(c) = copies {
        let before = prev.copies[k].as_ref().filter(|p| p.items.len() == c.items.len());
        instances.reserve(c.items.len());
        for (n, item) in c.items.iter().enumerate() {
            let mut transform = if item.in_world { item.place } else { xf * item.place };
            if let (true, Some(camera)) = (item.faces_camera, camera) {
                billboards = true;
                // face the camera, but keep the size
                let scale = crate::constraints::column_lengths(&transform.matrix3);
                let to = Vec3::from(camera.translation - transform.translation).normalize_or(Vec3::Z);
                let up = Vec3::from(camera.matrix3.y_axis);
                let x = up.cross(to).try_normalize().unwrap_or_else(|| to.any_orthonormal_vector());
                transform.matrix3 = Mat3A::from_cols((x * scale.x).into(), (to.cross(x) * scale.y).into(), (to * scale.z).into());
            }
            let (prev_transform, prev_mesh) = match before.map(|b| &b.items[n]) {
                // particles are born and die: their speed says where they were
                _ if item.in_world => (Affine3A { translation: transform.translation - Vec3A::from(item.step), ..transform }, None),
                Some(p) => (prev_xf * p.place, (!Arc::ptr_eq(&p.mesh, &item.mesh) && p.mesh.topology == item.mesh.topology).then(|| p.mesh.clone())),
                None => (prev_xf * item.place, None),
            };
            instances.push(EvalInstance {
                object: name.clone(), mesh: item.mesh.clone(), transform, prev_transform, prev_mesh, materials: item.materials.clone(), visibility: item.visibility, color: item.color, random: item.random,
                pass_index: item.pass_index, display_type: item.display_type, particle_age: item.particle_age,
            });
        }
    }
    Drawn {
        instances,
        object: EvalObject { matrix_world: xf, visible: show, mesh: st.geom[k].as_ref().map(|g| g.mesh.clone()), render_mesh: st.geom[k].as_ref().map(|g| g.render.clone()), bones: st.pose[k].clone().unwrap_or_else(no_bones) },
        lit: show && (matches!(o.data, ObjectData::Light(_)) || copies.is_some_and(|c| !c.lights.is_empty())),
        billboards,
    }
}
fn no_bones() -> Arc<[Affine3A]> {
    static NONE: std::sync::OnceLock<Arc<[Affine3A]>> = std::sync::OnceLock::new();
    NONE.get_or_init(|| Arc::new([])).clone()
}

/// Bring `scene` in line with `st`. `prev`: one frame earlier (`None` = nothing moves).
/// `touched`: objects that changed since `scene` was made.
pub(crate) fn build(cx: Cx, st: &State, prev: Option<&State>, scene: &mut Option<Arc<EvalScene>>, layout: &mut Layout, touched: &[u32], touched_data: bool) {
    let prev = prev.unwrap_or(st);
    let n = st.objs.len();
    let cam = camera(cx, st, prev);
    let cam_place = cam.as_ref().map(|c| c.transform);
    let mut slots_changed = false;
    let fresh = scene.is_none();
    if fresh {
        let drawn: Vec<Drawn> = (0..n as u32).into_par_iter().with_min_len(64).map(|i| draw(cx, st, prev, i, cam_place, None)).collect();
        let mut s = EvalScene { images: cx.doc.images.clone(), node_groups: cx.doc.node_groups.clone(), base_dir: cx.doc.base_dir(), ..Default::default() };
        *layout = Layout::default();
        s.instances.reserve(drawn.iter().map(|d| d.instances.len()).sum());
        s.objects.reserve(n);
        for (i, d) in drawn.into_iter().enumerate() {
            let from = s.instances.len();
            s.instances.extend(d.instances);
            layout.ranges.push(from..s.instances.len());
            s.objects.insert(cx.doc.objects.get_index(i).unwrap().0.clone(), d.object);
            if d.lit {
                layout.lit.insert(i as u32);
            }
            if d.billboards {
                layout.billboards.insert(i as u32);
            }
        }
        *scene = Some(Arc::new(s));
        slots_changed = true;
    } else {
        let old = scene.as_ref().unwrap();
        let mut list: Vec<u32> = touched.iter().chain(&cx.g.moving).chain(&layout.billboards).copied().collect();
        list.sort_unstable();
        list.dedup();
        if list.is_empty() && !touched_data && old.frame == st.frame {
            return;
        }
        let one = |i: &u32| {
            let r = &layout.ranges[*i as usize];
            draw(cx, st, prev, *i, cam_place, old.instances[r.clone()].first().map(|e| &e.materials))
        };
        let drawn: Vec<Drawn> = if list.len() < 64 { list.iter().map(one).collect() } else { list.par_iter().with_min_len(16).map(one).collect() };
        let s = Arc::make_mut(scene.as_mut().unwrap());
        let same_counts = list.iter().zip(&drawn).all(|(i, d)| layout.ranges[*i as usize].len() == d.instances.len());
        let mut parts = Vec::with_capacity(drawn.len());
        for (i, d) in list.iter().zip(drawn) {
            *s.objects.get_index_mut(*i as usize).unwrap().1 = d.object;
            let flag = |set: &mut BTreeSet<u32>, on: bool| if on { set.insert(*i) } else { set.remove(i) };
            flag(&mut layout.lit, d.lit);
            flag(&mut layout.billboards, d.billboards);
            parts.push((*i, d.instances));
        }
        if same_counts {
            for (i, new) in parts {
                for (slot, e) in s.instances[layout.ranges[i as usize].clone()].iter_mut().zip(new) {
                    slots_changed |= !Arc::ptr_eq(&slot.materials, &e.materials);
                    *slot = e;
                }
            }
        } else {
            slots_changed = true;
            let mut old = std::mem::take(&mut s.instances).into_iter();
            let mut parts = parts.into_iter().peekable();
            for (i, r) in layout.ranges.iter_mut().enumerate() {
                let from = s.instances.len();
                let mine = old.by_ref().take(r.len());
                if parts.peek().is_some_and(|p| p.0 == i as u32) {
                    mine.for_each(drop);
                    s.instances.extend(parts.next().unwrap().1);
                } else {
                    s.instances.extend(mine);
                }
                *r = from..s.instances.len();
            }
        }
        if touched_data {
            if !same_map(&s.images, &cx.doc.images) {
                s.images = cx.doc.images.clone();
            }
            if !same_map(&s.node_groups, &cx.doc.node_groups) {
                s.node_groups = cx.doc.node_groups.clone();
            }
            s.base_dir = cx.doc.base_dir();
        }
    }
    let s = Arc::make_mut(scene.as_mut().unwrap());
    s.frame = st.frame;
    s.time = cx.doc.scene.seconds(st.frame);
    s.scene = st.scene.clone();
    s.camera = cam;
    s.world = st.scene.world_at(st.frame).and_then(|w| cx.doc.worlds.get_index_of(w)).map(|w| st.worlds[w].clone());
    s.lights.clear();
    for i in &layout.lit {
        lights(cx, st, *i, &mut s.lights);
    }
    if slots_changed {
        let mut lists: HashSet<*const Option<String>> = HashSet::new();
        let mut used: HashSet<u32> = HashSet::new();
        for e in &s.instances {
            if lists.insert(e.materials.as_ptr()) {
                used.extend(e.materials.iter().flatten().filter_map(|m| cx.doc.materials.get_index_of(m)).map(|m| m as u32));
            }
        }
        layout.used = used.into_iter().collect();
        layout.used.sort_unstable();
        s.materials = layout.used.iter().map(|m| (cx.doc.materials.get_index(*m as usize).unwrap().0.clone(), st.materials[*m as usize].clone())).collect();
    } else {
        for (slot, m) in s.materials.values_mut().zip(&layout.used) {
            *slot = st.materials[*m as usize].clone();
        }
    }
    layout.moving_bytes = cx.g.moving.iter().filter_map(|i| st.geom[*i as usize].as_ref()).map(|g| g.bytes()).sum();
}

fn same_map<T>(a: &IndexMap<String, Arc<T>>, b: &IndexMap<String, Arc<T>>) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|((k, v), (l, w))| k == l && Arc::ptr_eq(v, w))
}

fn lights(cx: Cx, st: &State, i: u32, out: &mut Vec<EvalLight>) {
    let name = &cx.g.names[i as usize];
    let xf = st.xf[i as usize];
    if let ObjectData::Light(l) = &st.objs[i as usize].data {
        out.extend(cx.doc.lights.get_index_of(l).map(|l| EvalLight { object: name.clone(), light: st.lights[l].clone(), transform: xf }));
    }
    out.extend(st.copies[i as usize].iter().flat_map(|c| &c.lights).map(|(l, p)| EvalLight { object: name.clone(), light: l.clone(), transform: xf * *p }));
}

fn camera(cx: Cx, st: &State, prev: &State) -> Option<EvalCamera> {
    let name = st.scene.camera_at(st.frame)?;
    let (i, ..) = cx.doc.objects.get_full(name)?;
    let ObjectData::Camera(c) = &st.objs[i].data else { return None };
    let camera = st.cameras[cx.doc.cameras.get_index_of(c)?].clone();
    // cameras see along -Z whatever their scale
    let clean = |m: Affine3A| {
        let (t, r, _) = crate::constraints::split(&m);
        Affine3A::from_rotation_translation(r, t)
    };
    let transform = clean(st.xf[i]);
    let focus = camera.dof.focus_object.as_ref().and_then(|o| cx.doc.objects.get_index_of(o)).map(|o| (st.xf[o].translation - transform.translation).dot(transform.matrix3.z_axis).abs());
    Some(EvalCamera { object: cx.g.names[i].clone(), focus_distance: focus.unwrap_or(camera.dof.focus_distance), camera, transform, prev_transform: clean(prev.xf[i]) })
}

/// Nodes with rigid bodies and force fields.
pub(crate) fn body_roots(g: &Graph) -> Vec<Id> {
    g.bodies.iter().flat_map(|i| [Node::Xf(*i), Node::Geom(*i)]).chain(g.fields.iter().flat_map(|i| [Node::Obj(*i), Node::Xf(*i)])).map(|n| g.id(n)).collect()
}
