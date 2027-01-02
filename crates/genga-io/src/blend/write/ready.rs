//! Turns a document into one that holds only what Blender has: shapes made by modifiers that Blender
//! does not know, or that look different there, are worked out first.

use super::*;
use genga_eval::{Evaluator, Quality};
use std::sync::Arc;

type Missing = BTreeMap<String, Vec<String>>;

/// Whether Blender has this modifier and makes the same shape with it.
fn native(m: &Modifier) -> bool {
    use ModifierKind::*;
    match &m.kind {
        Skin { .. } | Scatter { .. } | Clay(_) | Ocean { .. } | Cloth(_) => false,
        Displace { texture, .. } => texture.kind == TextureKind::None,
        Shrinkwrap { wrap_method, .. } => *wrap_method != WrapMethod::Project,
        _ => true,
    }
}

/// The chosen objects with everything they depend on.
fn needed(doc: &Doc, chosen: &[String]) -> HashSet<String> {
    let mut open: Vec<String> = chosen.iter().flat_map(|n| doc.with_descendants(n)).collect();
    let mut out = HashSet::new();
    while let Some(n) = open.pop() {
        let Some(o) = doc.objects.get(&n) else { continue };
        if !out.insert(n) {
            continue;
        }
        let of_constraints = o.constraints.iter().chain(o.pose.bones.values().flat_map(|b| &b.constraints)).flat_map(|c| c.kind.targets()).map(|t| t.0.to_string());
        open.extend(o.modifiers.iter().flat_map(|m| m.kind.object_refs()).map(String::from).chain(of_constraints).chain(o.parent.clone()));
        open.extend(o.instance_collection.iter().filter_map(|c| doc.collections.get(c)).flat_map(|c| c.objects.iter().cloned()));
        if let ObjectData::Curve(c) = &o.data {
            open.extend(doc.curves.get(c).into_iter().flat_map(|c| [c.bevel_object.clone(), c.taper_object.clone()]).flatten());
        }
    }
    out
}

pub fn ready(doc: &Doc, o: &ExportOptions, missing: &mut Missing) -> Result<Doc> {
    let mut d = doc.clone();
    if !o.objects.is_empty() {
        let keep = needed(doc, &o.objects);
        d.objects.retain(|n, _| keep.contains(n));
        for c in d.collections.keys().cloned().collect::<Vec<_>>() {
            d.collection_mut(&c)?.objects.retain(|n| keep.contains(n));
        }
        if d.scene.camera.as_ref().is_some_and(|c| !keep.contains(c)) {
            d.scene_mut().camera = None;
        }
        d.purge();
    }
    let mut lacks = |what: &str, who: &str| missing.entry(what.into()).or_default().push(who.into());

    // ---- how much of every stack has to be worked out here
    let mut until: IndexMap<String, usize> = IndexMap::new();
    for (n, ob) in &d.objects {
        let skinned = ob.modifiers.iter().any(|m| matches!(m.kind, ModifierKind::Armature { .. })) || !ob.shape_keys.is_empty();
        let odd = ob.modifiers.iter().rposition(|m| !native(m)).map_or(0, |i| i + 1);
        let count = if o.apply_modifiers && !skinned { ob.modifiers.len() } else { odd };
        if count > 0 && ob.data.is_geometry() {
            until.insert(n.clone(), count);
        }
        for m in ob.modifiers[..count].iter().filter(|m| !native(m)) {
            lacks(match &m.kind {
                ModifierKind::Cloth(_) => "cloth keeps the shape it has at this frame",
                ModifierKind::Scatter { .. } => "a Scatter modifier; its copies became objects",
                ModifierKind::Clay(_) => "clay became a mesh",
                _ => "a modifier that Blender does not have or that looks different there; its result became the mesh",
            }, n);
        }
        if !ob.particle_systems.is_empty() {
            lacks("particles, which were left out", n);
        }
        if ob.force_field.is_some() {
            lacks("a force field, which was left out", n);
        }
    }
    let mut texts = vec![];
    for (n, ob) in &d.objects {
        if let ObjectData::Font(t) = &ob.data {
            if !until.contains_key(n) && genga_geo::text::font_file(&*d.text(t)?).is_none() {
                texts.push(n.clone());
            }
        }
    }
    for n in &texts {
        lacks("text in a style that Blender cannot make from the font; it became a mesh", n);
        until.insert(n.clone(), 0);
    }
    for (n, ob) in &mut d.objects {
        if ob.modifiers.iter().any(|m| matches!(m.kind, ModifierKind::Collision { .. })) && !until.contains_key(n) {
            Arc::make_mut(ob).modifiers.retain(|m| !matches!(m.kind, ModifierKind::Collision { .. }));
        }
    }
    if until.is_empty() {
        return Ok(d);
    }

    // ---- work them out, without what stays a modifier
    let mut half = d.clone();
    for (n, count) in &until {
        half.object_mut(n)?.modifiers.truncate(*count);
    }
    let mut eval = Evaluator::new();
    let s = eval.eval(&half, half.scene.frame_current, Quality::Render);
    let drawn: HashMap<usize, &String> = s.objects.iter().filter_map(|(n, e)| Some((Arc::as_ptr(e.render_mesh.as_ref()?) as usize, n))).collect();
    for (n, count) in &until {
        let Some(e) = s.objects.get(n) else { continue };
        let mut mesh = e.mesh.as_ref().map(|m| (**m).clone()).unwrap_or_default();
        mesh.primitive = None;
        mesh.shape_keys.clear();
        let scatters = d.object(n)?.modifiers[..*count].iter().any(|m| matches!(m.kind, ModifierKind::Scatter { .. }));
        let name = d.add_mesh(n, mesh);
        let ob = d.object_mut(n)?;
        ob.data = ObjectData::Mesh(name);
        ob.shape_keys.clear();
        ob.modifiers.drain(..*count);
        ob.modifiers.retain(|m| !matches!(m.kind, ModifierKind::Collision { .. }));
        if scatters {
            let mut copies = vec![];
            for i in s.instances.iter().filter(|i| *i.object == **n) {
                let Some(from) = drawn.get(&(Arc::as_ptr(&i.mesh) as usize)).filter(|f| **f != n) else { continue };
                let mut c = Object::new(d.object(from)?.data.clone());
                c.materials = i.materials.to_vec();
                c.modifiers = d.object(from)?.modifiers.clone();
                c.color = i.color;
                c.set_matrix_basis(&Mat4::from(i.transform));
                copies.push(d.add_object(from, c));
            }
            if !copies.is_empty() {
                d.add_collection(&format!("{n} Copies"), Collection { objects: copies, ..Default::default() });
            }
        }
    }
    Ok(d)
}
