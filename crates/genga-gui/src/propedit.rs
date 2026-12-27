//! Reading and writing properties for the widgets: a cache of the datablocks' JSON, keyframes, drivers,
//! default values.

use crate::{widgets::Target, *};
use genga_core::{Doc, Driver, FCurve, Interpolation, Kind, Modifier, ModifierKind, props};
use std::{any::Any, cell::RefCell, collections::HashMap, rc::Rc, sync::Arc};

/// JSON of datablocks, kept while their `Arc` stays the same.
#[derive(Default)]
pub struct Blocks(RefCell<HashMap<(Kind, String), (Arc<dyn Any + Send + Sync>, Rc<Value>)>>);

fn arc_of(d: &Doc, kind: Kind, name: &str) -> Option<Arc<dyn Any + Send + Sync>> {
    macro_rules! get { ($($k:ident $f:ident)*) => { match kind { Kind::Scene => Some(d.scene.clone() as _), $(Kind::$k => d.$f.get(name).map(|a| a.clone() as _)),* } } }
    get!(Object objects Mesh meshes Curve curves Text texts Light lights Camera cameras Armature armatures Material materials NodeGroup node_groups World worlds Image images Sound sounds Action actions Collection collections)
}
fn to_json(d: &Doc, kind: Kind, name: &str) -> Option<Value> {
    if kind == Kind::Mesh {
        // never the geometry: a million points as JSON takes seconds
        let m = d.meshes.get(name)?;
        let names: Vec<_> = m.uv_maps.iter().map(|u| &u.name).collect();
        return Some(json!({ "primitive": m.primitive, "materials": m.materials, "active_uv": m.active_uv, "active_color": m.active_color, "vertex_groups": m.vertex_groups, "uv_maps": names }));
    }
    if matches!(kind, Kind::Image | Kind::Sound) {
        let mut d2 = Doc::default();
        // packed files stay out as well
        match kind {
            Kind::Image => drop(d2.add_image(name, genga_core::Image { packed: Default::default(), ..(**d.images.get(name)?).clone() })),
            _ => drop(d2.add_sound(name, genga_core::Sound { packed: Default::default(), ..(**d.sounds.get(name)?).clone() })),
        }
        return d2.to_value(kind, name).ok();
    }
    d.to_value(kind, name).ok()
}

/// Follow a path inside a datablock's JSON, like `props::get` but without copying.
pub fn lookup<'v>(root: &'v Value, path: &str) -> Option<&'v Value> {
    use props::Seg;
    let mut v = root;
    for (i, s) in props::parse_path(path).ok()?.iter().enumerate() {
        v = match s {
            Seg::Key(n) if i == 0 => v.get("props")?.get(n)?,
            Seg::Name(n) if matches!(&**n, "default_value" | "value") && v.get(n).is_none() => v,
            Seg::Name(n) | Seg::Key(n) => match v {
                Value::Object(m) => m.get(n)?,
                Value::Array(a) => a.iter().find(|x| x["name"] == **n).or_else(|| a.get(["x", "y", "z", "w"].iter().position(|c| c == n)?))?,
                _ => return None,
            },
            Seg::Index(i) => match v {
                Value::Array(a) => a.get(*i)?,
                Value::Object(m) => m.values().nth(*i)?,
                _ => return None,
            },
        };
    }
    Some(v)
}

/// How a value is animated, for the colour of its field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Animated {
    #[default]
    No,
    /// has keys, but none on this frame
    Yes,
    Keyed,
    Driven,
}
impl Animated {
    pub fn color(self) -> Option<egui::Color32> {
        match self {
            Animated::No => None,
            Animated::Yes => Some(theme::ANIMATED),
            Animated::Keyed => Some(theme::KEYED),
            Animated::Driven => Some(theme::DRIVEN),
        }
    }
}

/// `data.energy` of a light object is `energy` of its light.
pub fn resolve(d: &Doc, t: Target, path: &str) -> Option<(Kind, String, String)> {
    let far = match t.kind {
        Kind::Object => ["data.", "active_material.", "material_slots["].iter().any(|p| path.starts_with(p)),
        Kind::Scene => path.starts_with("world."),
        _ => false,
    };
    if far { props::resolve(d, t.kind, t.name, path).ok() } else { None }
}

impl App {
    /// A datablock as JSON (meshes without their geometry). Cheap to call every frame.
    pub fn block(&self, kind: Kind, name: &str) -> Option<Rc<Value>> {
        let arc = arc_of(&self.session.doc, kind, name)?;
        let mut c = self.blocks.0.borrow_mut();
        if let Some((a, v)) = c.get(&(kind, name.to_string())) {
            if std::ptr::addr_eq(Arc::as_ptr(a), Arc::as_ptr(&arc)) {
                return Some(v.clone());
            }
        }
        if c.len() > 400 {
            c.clear();
        }
        let v = Rc::new(to_json(&self.session.doc, kind, name)?);
        c.insert((kind, name.into()), (arc, v.clone()));
        Some(v)
    }

    /// Set a property from the user interface. While a drag runs, all changes are one undo step. A value
    /// that is animated gets a key on the current frame, or the change would be lost at once; so does
    /// everything when automatic keys are on. With Alt held, all selected objects change.
    pub fn set_prop(&mut self, t: Target, path: &str, value: Value, label: &str) -> bool {
        let frame = self.session.doc.scene.frame_current;
        let auto = self.session.doc.scene.tool.use_keyframe_insert_auto;
        let mut names = vec![t.name.to_string()];
        if t.kind == Kind::Object && self.egui.input(|i| i.modifiers.alt) {
            names.extend(self.session.doc.selection.objects.iter().filter(|n| **n != t.name).cloned());
        }
        let r = self.edit(label, |d| {
            for (i, n) in names.iter().enumerate() {
                let r = if t.kind == Kind::Mesh { set_mesh(d, n, path, &value) } else { props::set(d, t.kind, n, path, value.clone()) };
                // the others may lack the property
                if i == 0 {
                    r?;
                }
                let animated = curves(d, t.kind, n).is_some_and(|c| c.iter().any(|c| c.data_path == path));
                if animated || auto && d.animation(t.kind, n).is_ok() && props::get_numbers(d, t.kind, n, path).is_ok() {
                    d.key_current(t.kind, n, path, frame, Interpolation::Bezier)?;
                }
            }
            Ok(())
        });
        match r {
            Ok(()) => true,
            Err(e) => {
                let e: Error = e;
                self.say(app::MessageKind::Error, e.to_string());
                false
            }
        }
    }

    /// How component `index` of a property is animated.
    pub fn animated(&self, t: Target, path: &str, index: u32) -> Animated {
        let d = &self.session.doc;
        let Ok(a) = d.animation(t.kind, t.name) else { return Animated::No };
        if a.is_empty() {
            return Animated::No;
        }
        if a.drivers.iter().any(|d| d.array_index == index && d.data_path == path) {
            return Animated::Driven;
        }
        match curves(d, t.kind, t.name).and_then(|c| c.iter().find(|c| c.array_index == index && c.data_path == path)) {
            Some(c) if key_at(c, d.scene.frame_current).is_some() => Animated::Keyed,
            Some(_) => Animated::Yes,
            None => Animated::No,
        }
    }
    /// The value on the current frame, when keys decide it.
    pub fn animated_value(&self, t: Target, path: &str, index: u32) -> Option<f64> {
        let c = curves(&self.session.doc, t.kind, t.name)?.iter().find(|c| c.array_index == index && c.data_path == path && !c.mute)?;
        Some(c.eval(self.session.doc.scene.frame_current) as f64)
    }
    /// Set a key on the current frame with the value the property has now.
    pub fn insert_key(&mut self, t: Target, path: &str) {
        let frame = self.session.doc.scene.frame_current;
        self.finish_edit();
        let before = self.session.doc.clone();
        // between keys, the value on this frame counts, not the stored one
        let now: Option<Vec<f32>> = props::get_numbers(&self.session.doc, t.kind, t.name, path).ok().map(|v| {
            v.iter().enumerate().map(|(i, x)| self.animated_value(t, path, i as u32).map_or(*x, |a| a as f32)).collect()
        });
        let d = &mut self.session.doc;
        let r = match now {
            Some(v) => d.key(t.kind, t.name, path, frame, &v, Interpolation::Bezier),
            None => d.key_current(t.kind, t.name, path, frame, Interpolation::Bezier),
        };
        match r {
            Ok(()) => self.session.push_undo("Insert Keyframe", before),
            Err(e) => {
                self.session.doc = before;
                self.say(app::MessageKind::Error, e.to_string());
            }
        }
    }
    /// Take the key on the current frame away, or all keys of the property.
    pub fn remove_key(&mut self, t: Target, path: &str, all: bool) {
        let frame = self.session.doc.scene.frame_current;
        self.finish_edit();
        let before = self.session.doc.clone();
        let Some(action) = before.animation(t.kind, t.name).ok().and_then(|a| a.action.clone()) else { return };
        if let Ok(a) = self.session.doc.action_mut(&action) {
            for c in a.fcurves.iter_mut().filter(|c| c.data_path == path) {
                match key_at(c, frame) {
                    _ if all => c.keyframes.clear(),
                    Some(i) => drop(c.keyframes.remove(i)),
                    None => {}
                }
                c.update_handles();
            }
            a.fcurves.retain(|c| !c.keyframes.is_empty() || c.data_path != path);
        }
        self.session.push_undo(if all { "Clear Keyframes" } else { "Delete Keyframe" }, before);
    }
    pub fn set_driver(&mut self, t: Target, path: &str, index: u32, driver: Option<Driver>) {
        self.finish_edit();
        let on = driver.is_some();
        let before = self.session.doc.clone();
        let r = self.session.doc.animation_mut(t.kind, t.name).map(|a| {
            a.drivers.retain(|d| d.data_path != path || d.array_index != index);
            a.drivers.extend(driver.map(|d| Driver { data_path: path.into(), array_index: index, ..d }));
        });
        match r {
            Ok(()) => self.session.push_undo(if on { "Edit Driver" } else { "Delete Driver" }, before),
            Err(e) => self.say(app::MessageKind::Error, e.to_string()),
        }
    }

    /// Keys for place, rotation and size of all selected objects (`remove`: take them away).
    pub fn key_transforms(&mut self, remove: bool) {
        self.finish_edit();
        let before = self.session.doc.clone();
        let frame = before.scene.frame_current;
        let names = self.session.targets(None).unwrap_or_default();
        if names.is_empty() {
            self.say(app::MessageKind::Warning, "Select an object first");
            return;
        }
        let mut n = 0;
        let depth = self.session.undo_depth();
        for o in &names {
            let rot = match before.objects[o].rotation_mode {
                genga_core::RotationMode::Quaternion => "rotation_quaternion",
                genga_core::RotationMode::AxisAngle => "rotation_axis_angle",
                _ => "rotation_euler",
            };
            for p in ["location", rot, "scale"] {
                if remove {
                    let had = curves(&self.session.doc, Kind::Object, o).is_some_and(|c| c.iter().any(|c| c.data_path == p && key_at(c, frame).is_some()));
                    if had {
                        self.remove_key(Target { kind: Kind::Object, name: o }, p, false);
                        n += 1;
                    }
                } else {
                    self.insert_key(Target { kind: Kind::Object, name: o }, p);
                    n += 1;
                }
            }
        }
        self.session.squash_undo(depth, if remove { "Delete Keyframes" } else { "Insert Keyframes" });
        let what = if names.len() == 1 { names[0].clone() } else { format!("{} objects", names.len()) };
        self.say(app::MessageKind::Info, match (remove, n) {
            (true, 0) => format!("{what}: no keys on frame {frame}"),
            (true, _) => format!("Keys on frame {frame} deleted: {what}"),
            _ => format!("Location, rotation and scale keyed on frame {frame}: {what}"),
        });
    }
}

/// The F-curves that animate a datablock.
pub fn curves<'d>(d: &'d Doc, kind: Kind, name: &str) -> Option<&'d [FCurve]> {
    let a = d.animation(kind, name).ok()?.action.as_deref()?;
    Some(&d.actions.get(a)?.fcurves)
}
pub fn key_at(c: &FCurve, frame: f32) -> Option<usize> {
    let i = c.keyframes.partition_point(|k| k.frame < frame - 0.01);
    c.keyframes.get(i).filter(|k| (k.frame - frame).abs() <= 0.01).map(|_| i)
}

fn set_mesh(d: &mut Doc, name: &str, path: &str, v: &Value) -> Result<()> {
    let m = d.mesh_mut(name)?;
    match path {
        "active_uv" => m.active_uv = genga_core_from(v)?,
        "active_color" => m.active_color = genga_core_from(v)?,
        "vertex_groups" => m.vertex_groups = genga_core_from(v)?,
        "materials" => m.materials = genga_core_from(v)?,
        p if p.starts_with("primitive.") => {
            // build the shape again, as it was but for this
            let mut j = serde_json::to_value(&m.primitive).unwrap_or_default();
            let Some(f) = j.get_mut(&p["primitive.".len()..]) else { return Err(Error::invalid("the mesh is no simple shape any more")) };
            *f = v.clone();
            let shape: genga_core::Primitive = genga_core_from(&j)?;
            let old = std::mem::replace(m, shape.build());
            (m.materials, m.vertex_groups) = (old.materials, old.vertex_groups);
        }
        _ => return Err(Error::invalid(format!("`{path}` of a mesh cannot be set here"))),
    }
    Ok(())
}
fn genga_core_from<T: serde::de::DeserializeOwned>(v: &Value) -> Result<T> {
    serde_json::from_value(v.clone()).map_err(|e| Error::invalid(e.to_string()))
}

/// The value a property has in a fresh datablock.
pub fn default_value(kind: Kind, block: &Value, path: &str) -> Option<Value> {
    use props::Seg;
    thread_local!(static FRESH: RefCell<HashMap<Kind, Rc<Value>>> = RefCell::default());
    let segs = props::parse_path(path).ok()?;
    if let [Seg::Name(list), at, rest @ ..] = &segs[..] {
        let item = match at {
            Seg::Index(i) => block[list.as_str()].get(*i),
            Seg::Key(n) => block[list.as_str()].as_array().and_then(|a| a.iter().find(|m| m["name"] == **n)),
            _ => None,
        };
        let ty = item.and_then(|m| m["type"].as_str()).unwrap_or("");
        let fresh = match &**list {
            "modifiers" => Some(serde_json::to_value(Modifier::new(ModifierKind::from_type(ty).ok()?)).ok()?),
            "constraints" => Some(serde_json::to_value(genga_core::Constraint::new(genga_core::ConstraintKind::from_type(ty).ok()?)).ok()?),
            "particle_systems" => Some(serde_json::to_value(genga_core::ParticleSystem::default()).ok()?),
            _ => None,
        };
        if let Some(f) = fresh {
            let mut v = &f;
            for s in rest {
                v = match s {
                    Seg::Name(n) | Seg::Key(n) => v.get(n)?,
                    Seg::Index(i) => v.get(*i)?,
                };
            }
            return Some(v.clone());
        }
        if let ("shape_keys", Seg::Key(_)) = (&**list, at) {
            return Some(json!(0.0));
        }
    }
    if let [Seg::Name(t), _, Seg::Key(node), Seg::Name(io), Seg::Key(socket), ..] = &segs[..] {
        if t == "node_tree" {
            let n = genga_core::Node::new(block["node_tree"]["nodes"][node]["type"].as_str()?).ok()?;
            let n = serde_json::to_value(n).ok()?;
            return n[io.as_str()].get(socket).cloned();
        }
    }
    if path.starts_with("rigid_body.") || path.starts_with("force_field.") {
        let (a, b) = path.split_once('.')?;
        let v = if a == "rigid_body" { serde_json::to_value(genga_core::RigidBody::default()) } else { serde_json::to_value(genga_core::ForceField::default()) };
        return lookup(&v.ok()?, b).cloned();
    }
    let fresh = FRESH.with_borrow_mut(|f| {
        f.entry(kind).or_insert_with(|| {
            let mut d = Doc::default();
            macro_rules! new { ($($k:ident $add:ident)*) => { match kind { Kind::Scene => String::new(), $(Kind::$k => d.$add("x", genga_core::$k::default()),)* Kind::Text => d.add_text("x", genga_core::TextData::default()) } } }
            let n = new!(Object add_object Mesh add_mesh Curve add_curve Light add_light Camera add_camera Armature add_armature Material add_material NodeGroup add_node_group World add_world Image add_image Sound add_sound Action add_action Collection add_collection);
            Rc::new(d.to_value(kind, &n).unwrap_or(Value::Null))
        }).clone()
    });
    lookup(&fresh, path).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn app() -> App {
        App::new(genga_ops::Session::new())
    }
    const CUBE: Target<'static> = Target { kind: Kind::Object, name: "Cube" };

    #[test]
    fn the_cache_follows_changes() {
        let mut a = app();
        let one = a.block(Kind::Object, "Cube").unwrap();
        assert!(Rc::ptr_eq(&one, &a.block(Kind::Object, "Cube").unwrap()));
        assert!(a.set_prop(CUBE, "location.x", json!(3.0), "Move"));
        assert_eq!(lookup(&a.block(Kind::Object, "Cube").unwrap(), "location.x"), Some(&json!(3.0)));
        a.finish_edit();
        a.session.undo();
        assert_eq!(lookup(&a.block(Kind::Object, "Cube").unwrap(), "location.x"), Some(&json!(0.0)));
        // a mesh comes without its points
        assert!(a.block(Kind::Mesh, "Cube").unwrap().get("positions").is_none());
    }
    #[test]
    fn keys_and_animated_changes() {
        let mut a = app();
        a.insert_key(CUBE, "location");
        assert_eq!(a.animated(CUBE, "location", 0), Animated::Keyed);
        a.session.doc.scene_mut().frame_current = 11.0;
        assert_eq!(a.animated(CUBE, "location", 0), Animated::Yes);
        // changing an animated value keys it
        a.set_prop(CUBE, "location", json!([10.0, 0.0, 0.0]), "Move");
        a.finish_edit();
        assert_eq!(a.animated(CUBE, "location", 0), Animated::Keyed);
        a.session.doc.scene_mut().frame_current = 6.0;
        assert!((a.animated_value(CUBE, "location", 0).unwrap() - 5.0).abs() < 1e-3);
        a.session.doc.scene_mut().frame_current = 11.0;
        a.remove_key(CUBE, "location", false);
        assert_eq!(a.animated_value(CUBE, "location", 0), Some(0.0));
        a.remove_key(CUBE, "location", true);
        assert_eq!(a.animated(CUBE, "location", 0), Animated::No);
        assert_eq!(a.session.history().0, ["Insert Keyframe", "Move", "Delete Keyframe", "Clear Keyframes"]);
    }
    #[test]
    fn defaults() {
        let mut a = app();
        a.session.doc.object_mut("Cube").unwrap().modifiers.push(Modifier::new(ModifierKind::from_type("BEVEL").unwrap()));
        let v = a.block(Kind::Object, "Cube").unwrap();
        let near = |v: Option<Value>, x: f64| (v.unwrap().as_f64().unwrap() - x).abs() < 1e-6;
        assert!(near(default_value(Kind::Object, &v, "modifiers[\"Bevel\"].width"), 0.1));
        assert_eq!(default_value(Kind::Object, &v, "scale"), Some(json!([1.0, 1.0, 1.0])));
        let m = a.block(Kind::Material, "Material").unwrap();
        assert!(near(default_value(Kind::Material, &m, "node_tree.nodes[\"Principled BSDF\"].inputs[\"IOR\"].default_value"), 1.5));
        assert_eq!(default_value(Kind::Scene, &a.block(Kind::Scene, "").unwrap(), "render.samples"), Some(json!(128)));
    }
}
