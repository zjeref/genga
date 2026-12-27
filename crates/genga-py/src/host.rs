//! What the Python side can ask for: one flat table of functions with plain arguments and results.
//! The same table serves the interpreter in this process and, as JSON lines, an ordinary Python.

use genga_core::*;
use genga_ops::Session;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

/// An argument or a result. Long lists of numbers travel as `F`/`I`.
#[derive(Clone, Debug)]
pub enum Val {
    J(Value),
    F(Vec<f32>),
    I(Vec<i64>),
}
impl From<Value> for Val {
    fn from(v: Value) -> Val {
        Val::J(v)
    }
}
macro_rules! val_from { ($($t:ty),*) => { $(impl From<$t> for Val { fn from(v: $t) -> Val { Val::J(json!(v)) } })* } }
val_from!(bool, f32, f64, u32, usize, String, &str, Vec<String>, Vec<&str>, Option<String>, ());
impl Val {
    /// As one JSON value.
    pub fn json(self) -> Value {
        match self {
            Val::J(v) => v,
            Val::F(v) => json!(v),
            Val::I(v) => json!(v),
        }
    }
}

/// All numbers in nested lists, one after the other.
fn flatten(v: &Value, out: &mut Vec<f32>) -> Result<()> {
    match v {
        Value::Array(a) => a.iter().try_for_each(|x| flatten(x, out)),
        Value::Bool(b) => Ok(out.push(*b as u32 as f32)),
        v => Ok(out.push(v.as_f64().ok_or_else(|| Error::invalid(format!("expected numbers, got {v}")))? as f32)),
    }
}

pub struct Args<'a>(pub &'a [Val]);
impl<'a> Args<'a> {
    pub fn val(&self, i: usize) -> &'a Value {
        match self.0.get(i) {
            Some(Val::J(v)) => v,
            _ => &Value::Null,
        }
    }
    pub fn some(&self, i: usize) -> bool {
        match self.0.get(i) {
            None => false,
            Some(Val::J(v)) => !v.is_null(),
            _ => true,
        }
    }
    pub fn str(&self, i: usize) -> Result<&'a str> {
        self.val(i).as_str().ok_or_else(|| Error::invalid(format!("expected text, got {}", self.val(i))))
    }
    pub fn text(&self, i: usize) -> Option<&'a str> {
        self.val(i).as_str()
    }
    pub fn f32(&self, i: usize) -> Result<f32> {
        match self.val(i) {
            Value::Bool(b) => Ok(*b as u32 as f32),
            v => v.as_f64().map(|v| v as f32).ok_or_else(|| Error::invalid(format!("expected a number, got {v}"))),
        }
    }
    pub fn int(&self, i: usize) -> Result<i64> {
        match self.val(i) {
            Value::Bool(b) => Ok(*b as i64),
            v => v.as_i64().or(v.as_f64().map(|f| f as i64)).ok_or_else(|| Error::invalid(format!("expected a whole number, got {v}"))),
        }
    }
    pub fn index(&self, i: usize) -> Result<usize> {
        usize::try_from(self.int(i)?).map_err(|_| Error::invalid(format!("negative index {}", self.val(i))))
    }
    pub fn yes(&self, i: usize) -> bool {
        self.val(i).as_bool().unwrap_or(self.val(i).as_f64().is_some_and(|f| f != 0.0))
    }
    pub fn kind(&self, i: usize) -> Result<Kind> {
        Kind::parse(self.str(i)?)
    }
    pub fn nums(&self, i: usize) -> Result<Vec<f32>> {
        match self.0.get(i) {
            Some(Val::F(v)) => Ok(v.clone()),
            Some(Val::I(v)) => Ok(v.iter().map(|x| *x as f32).collect()),
            Some(Val::J(v @ Value::Array(_))) => {
                let mut out = vec![];
                flatten(v, &mut out)?;
                Ok(out)
            }
            Some(Val::J(Value::Null)) | None => Err(Error::invalid("expected a list of numbers")),
            Some(Val::J(_)) => Ok(vec![self.f32(i)?]),
        }
    }
    pub fn vec3(&self, i: usize) -> Result<Vec3> {
        match self.nums(i)?[..] {
            [x, y, z] => Ok(vec3(x, y, z)),
            [x, y] => Ok(vec3(x, y, 0.0)),
            _ => Err(Error::invalid("expected 3 numbers")),
        }
    }
    pub fn indices(&self, i: usize) -> Result<Vec<u32>> {
        let bad = || Error::invalid("expected a list of indices");
        match self.0.get(i) {
            Some(Val::I(v)) => v.iter().map(|x| u32::try_from(*x).map_err(|_| Error::invalid(format!("negative index {x}")))).collect(),
            Some(Val::F(v)) => Ok(v.iter().map(|x| *x as u32).collect()),
            Some(Val::J(Value::Array(a))) => a.iter().map(|x| x.as_i64().and_then(|x| u32::try_from(x).ok()).ok_or_else(bad)).collect(),
            _ => Err(bad()),
        }
    }
    pub fn names(&self, i: usize) -> Result<Vec<String>> {
        match self.val(i) {
            Value::String(s) => Ok(vec![s.clone()]),
            Value::Array(a) => a.iter().map(|x| x.as_str().map(String::from).ok_or_else(|| Error::invalid(format!("expected names, got {x}")))).collect(),
            v => Err(Error::invalid(format!("expected names, got {v}"))),
        }
    }
    pub fn mat4(&self, i: usize) -> Result<Mat4> {
        let v = self.nums(i)?;
        <&[f32; 16]>::try_from(&v[..]).map(|a| Mat4::from_cols_array(a).transpose()).map_err(|_| Error::invalid("expected a 4x4 matrix"))
    }
}
/// Row by row, like Python writes matrices.
fn rows(m: &Mat4) -> Val {
    Val::F(m.transpose().to_cols_array().to_vec())
}

pub type Func = fn(&mut Host, &Args) -> Result<Val>;

/// The state behind the functions while a script runs.
#[derive(Default)]
pub struct Host {
    session: Option<std::ptr::NonNull<Session>>,
    /// what the script printed
    pub out: String,
    /// datablocks in JSON form, for reading many properties of one
    json: HashMap<(Kind, String), Value>,
    /// meshes a script works on that are not in the document (evaluated copies)
    pub temp: IndexMap<String, Arc<Mesh>>,
    pub(crate) bvhs: Vec<Option<crate::mesh::Tree>>,
    /// computed mesh data (normals...) until the mesh changes
    pub(crate) derived: HashMap<(String, String), Arc<Vec<f32>>>,
    /// vertex weights being edited, one list per vertex
    pub(crate) weights: Option<(String, Vec<Vec<VertWeight>>)>,
    /// the script set keys or the frame, so stored values are the current ones
    animated: bool,
    /// actions that were edited: their values show at the next update, like in Blender
    stale: HashSet<String>,
    /// curves whose points are all selected (new ones): there the right handle follows the left one
    pub(crate) picked: HashSet<String>,
    /// longest allowed output
    full: bool,
}
const MAX_OUT: usize = 8 << 20;

impl Host {
    /// Attach to a session for one run. The pointer must stay valid until [`Host::leave`].
    pub fn enter(&mut self, s: std::ptr::NonNull<Session>) {
        self.leave();
        self.session = Some(s);
        self.out.clear();
        self.full = false;
        self.animated = false;
        self.stale.clear();
        self.picked.clear();
    }
    /// For one request of a remote Python: caches stay.
    pub fn attach(&mut self, s: std::ptr::NonNull<Session>) {
        self.session = Some(s);
    }
    pub fn detach(&mut self) {
        let _ = self.flush_weights();
        self.session = None;
    }
    pub fn leave(&mut self) {
        self.session = None;
        self.json.clear();
        self.temp.clear();
        self.bvhs.clear();
        self.derived.clear();
        self.weights = None;
    }
    pub fn session(&mut self) -> Result<&mut Session> {
        // SAFETY: `enter` promises that the session outlives the run; the caller of the run waits
        // for it and does not touch the session meanwhile, and only the interpreter's thread gets here.
        self.session.map(|mut s| unsafe { s.as_mut() }).ok_or_else(|| Error::other("no script is running, so there is no document to work on"))
    }
    pub fn doc(&mut self) -> Result<&mut Doc> {
        Ok(&mut self.session()?.doc)
    }
    /// Forget cached data of a datablock that is about to change.
    pub(crate) fn touch(&mut self, kind: Kind, name: &str) {
        if !self.json.is_empty() {
            self.json.remove(&(kind, name.to_string()));
        }
        if kind == Kind::Mesh && !self.derived.is_empty() {
            self.derived.retain(|k, _| k.0 != name);
        }
    }
    fn touch_all(&mut self) {
        self.json.clear();
        self.derived.clear();
    }
    pub fn print(&mut self, s: &str) {
        if self.out.len() < MAX_OUT {
            self.out.push_str(s);
        } else if !std::mem::replace(&mut self.full, true) {
            self.out.push_str("\n... more output was left out\n");
        }
    }

    /// Call a function of the table.
    pub fn call(&mut self, name: &str, args: &[Val]) -> Result<Val> {
        let f = table().get(name).ok_or_else(|| Error::not_found("function", name, table().keys().copied()))?;
        if self.weights.is_some() && !name.starts_with("weight") {
            self.flush_weights()?;
        }
        f(self, &Args(args))
    }

    fn cached(&mut self, kind: Kind, name: &str) -> Result<&mut Value> {
        let key = (kind, name.to_string());
        if !self.json.contains_key(&key) {
            let v = match kind {
                // geometry has its own functions; here only names and settings
                Kind::Mesh => {
                    let m = self.mesh(name)?.clone();
                    let mut l = Mesh { active_uv: m.active_uv, active_color: m.active_color, vertex_groups: m.vertex_groups.clone(), materials: m.materials.clone(), primitive: m.primitive.clone(), ..Default::default() };
                    l.uv_maps = m.uv_maps.iter().map(|u| UvMap { name: u.name.clone(), ..Default::default() }).collect();
                    l.colors = m.colors.iter().map(|c| ColorAttribute { name: c.name.clone(), domain: c.domain, ..Default::default() }).collect();
                    l.shape_keys = m.shape_keys.iter().map(|k| ShapeKey { name: k.name.clone(), ..Default::default() }).collect();
                    l.attributes = m.attributes.iter().map(|a| Attribute { name: a.name.clone(), domain: a.domain, data: a.data.filled(0) }).collect();
                    serde_json::to_value(l)?
                }
                _ => self.doc()?.to_value(kind, name)?,
            };
            if self.json.len() > 8192 {
                self.json.clear();
            }
            self.json.insert(key.clone(), v);
        }
        Ok(self.json.get_mut(&key).unwrap())
    }
    /// Change a datablock through its JSON form.
    fn edit<T>(&mut self, kind: Kind, name: &str, f: impl FnOnce(&mut Value) -> Result<T>) -> Result<T> {
        if kind == Kind::Mesh {
            return Err(Error::invalid("mesh geometry is changed through its vertices, layers and `from_pydata`"));
        }
        self.cached(kind, name)?;
        let mut v = self.json.remove(&(kind, name.to_string())).unwrap();
        let r = f(&mut v)?;
        self.doc()?.set_value(kind, name, v)?;
        Ok(r)
    }

    fn world(&mut self, name: &str) -> Result<Mat4> {
        let animated = self.animated;
        let s = self.session()?;
        let mut m = Mat4::IDENTITY;
        let mut at = name;
        for _ in 0..1000 {
            let o = s.doc.object(at)?;
            let a = &o.animation;
            if !o.constraints.is_empty() || o.rigid_body.is_some() || o.parent_bone.is_some() || !a.nla_tracks.is_empty() || !a.drivers.is_empty() || (a.action.is_some() && !animated) {
                return s.matrix_world(name).map(Mat4::from);
            }
            m = o.matrix_basis() * m;
            match &o.parent {
                Some(p) => {
                    m = o.matrix_parent_inverse * m;
                    at = p;
                }
                None => return Ok(m),
            }
        }
        Err(Error::invalid(format!("\"{name}\" is its own ancestor")))
    }
    /// Parent transform and parent inverse of an object.
    fn parent_matrix(&mut self, name: &str) -> Result<Mat4> {
        let o = self.doc()?.object(name)?.clone();
        Ok(match &o.parent {
            None => Mat4::IDENTITY,
            Some(p) if o.parent_bone.is_none() => self.world(p)? * o.matrix_parent_inverse,
            Some(_) => {
                let w = Mat4::from(self.session()?.matrix_world(name)?);
                w * o.matrix_basis().inverse()
            }
        })
    }

    /// Write the values of all actions at `frame` into the datablocks, like Blender does.
    fn go_to(&mut self, frame: f32) -> Result<Vec<String>> {
        self.play(frame, None)
    }
    /// The same for the actions in `only`.
    fn play(&mut self, frame: f32, only: Option<&HashSet<String>>) -> Result<Vec<String>> {
        self.touch_all();
        self.animated = true;
        let doc = self.doc()?;
        if doc.scene.frame_current != frame {
            doc.scene_mut().frame_current = frame;
        }
        let mut failed = vec![];
        let sets = |doc: &Doc, a: &AnimData| -> Option<Arc<Action>> { a.action.as_ref().filter(|a| only.is_none_or(|o| o.contains(*a))).and_then(|a| doc.actions.get(a)).filter(|a| !a.fcurves.is_empty()).cloned() };
        macro_rules! play {
            ($($field:ident, $kind:expr);*) => { $(
                let todo: Vec<(String, Arc<Action>)> = doc.$field.iter().filter_map(|(n, v)| Some((n.clone(), sets(doc, &v.animation)?))).collect();
                for (n, act) in todo {
                    let set: Vec<props::Set> = act.fcurves.iter().filter(|c| !c.mute && !c.keyframes.is_empty()).map(|c| props::Set { path: &c.data_path, index: c.array_index, value: c.eval(frame) }).collect();
                    let v = Arc::make_mut(doc.$field.get_mut(&n).unwrap());
                    failed.extend(play!(@apply $kind, v, &set));
                }
            )* };
            (@apply Kind::Object, $v:ident, $set:expr) => { props::apply_object($v, $set) };
            (@apply $kind:expr, $v:ident, $set:expr) => { props::apply($v, $kind, $set) };
        }
        play!(curves, Kind::Curve; texts, Kind::Text; lights, Kind::Light; cameras, Kind::Camera; materials, Kind::Material; worlds, Kind::World);
        let todo: Vec<(String, Arc<Action>)> = doc.objects.iter().filter_map(|(n, v)| Some((n.clone(), sets(doc, &v.animation)?))).collect();
        for (n, act) in todo {
            let set: Vec<props::Set> = act.fcurves.iter().filter(|c| !c.mute && !c.keyframes.is_empty()).map(|c| props::Set { path: &c.data_path, index: c.array_index, value: c.eval(frame) }).collect();
            failed.extend(props::apply_object(Arc::make_mut(doc.objects.get_mut(&n).unwrap()), &set));
        }
        if let Some(act) = sets(doc, &doc.scene.animation) {
            let set: Vec<props::Set> = act.fcurves.iter().filter(|c| !c.keyframes.is_empty()).map(|c| props::Set { path: &c.data_path, index: c.array_index, value: c.eval(frame) }).collect();
            failed.extend(props::apply(doc.scene_mut(), Kind::Scene, &set));
        }
        Ok(failed)
    }

    fn tree(&mut self, a: &Args) -> Result<&mut NodeTree> {
        let (kind, name) = (a.kind(0)?, a.str(1)?);
        self.touch(kind, name);
        let doc = self.doc()?;
        Ok(match kind {
            Kind::Material => &mut doc.material_mut(name)?.node_tree,
            Kind::World => &mut doc.world_mut(name)?.node_tree,
            Kind::NodeGroup => &mut doc.node_group_mut(name)?.node_tree,
            k => return Err(Error::invalid(format!("a {} has no node tree", k.label()))),
        })
    }
    fn tree_ref(&mut self, a: &Args) -> Result<&NodeTree> {
        let (kind, name) = (a.kind(0)?, a.str(1)?);
        let doc = self.doc()?;
        Ok(match kind {
            Kind::Material => &doc.material(name)?.node_tree,
            Kind::World => &doc.world(name)?.node_tree,
            Kind::NodeGroup => &doc.node_group(name)?.node_tree,
            k => return Err(Error::invalid(format!("a {} has no node tree", k.label()))),
        })
    }
    fn curve_of(&mut self, a: &Args) -> Result<&mut FCurve> {
        let (action, path, index) = (a.str(0)?, a.str(1)?, a.int(2)? as u32);
        self.touch(Kind::Action, action);
        self.animated = true;
        if !self.stale.contains(action) {
            self.stale.insert(action.to_string());
        }
        let act = self.doc()?.action_mut(action)?;
        act.fcurves.iter_mut().find(|c| c.array_index == index && c.data_path == path).ok_or_else(|| Error::other(format!("the F-curve {path}[{index}] was removed")))
    }
    fn curve_ref(&mut self, a: &Args) -> Result<&FCurve> {
        let (action, path, index) = (a.str(0)?, a.str(1)?, a.int(2)? as u32);
        self.doc()?.action(action)?.curve(path, index).ok_or_else(|| Error::other(format!("the F-curve {path}[{index}] was removed")))
    }
}

/// Direct access to what scripts read and write most.
fn quick_get(o: &Object, path: &str) -> Option<Val> {
    Some(match path {
        "location" => Val::F(o.location.to_array().to_vec()),
        "rotation_euler" => Val::F(o.rotation_euler.to_array().to_vec()),
        "scale" => Val::F(o.scale.to_array().to_vec()),
        "rotation_quaternion" => {
            let q = o.rotation_quaternion;
            Val::F(vec![q.w, q.x, q.y, q.z])
        }
        "type" => o.data.type_name().into(),
        "data" => o.data.name().map(String::from).into(),
        "parent" => o.parent.clone().into(),
        "rotation_mode" => json!(o.rotation_mode).into(),
        _ => return None,
    })
}
fn quick_set(o: &mut Object, path: &str, v: &[f32]) -> bool {
    match (path, v) {
        ("location", &[x, y, z]) => o.location = vec3(x, y, z),
        ("rotation_euler", &[x, y, z]) => o.rotation_euler = vec3(x, y, z),
        ("scale", &[x, y, z]) => o.scale = vec3(x, y, z),
        ("rotation_quaternion", &[w, x, y, z]) => o.rotation_quaternion = Quat::from_xyzw(x, y, z, w),
        _ => return false,
    }
    true
}

/// Where a list or map edit happens: the container behind a path.
fn list<'v>(root: &'v mut Value, kind: Kind, path: &str) -> Result<&'v mut Vec<Value>> {
    props::find(root, kind, path)?.as_array_mut().ok_or_else(|| Error::invalid(format!("`{path}` is not a list")))
}

fn data_functions(t: &mut HashMap<&'static str, Func>) {
    t.insert("print", |h, a| {
        h.print(a.str(0)?);
        Ok(().into())
    });
    t.insert("names", |h, a| Ok(h.doc()?.names(a.kind(0)?).into()));
    t.insert("count", |h, a| Ok(h.doc()?.names(a.kind(0)?).len().into()));
    t.insert("has", |h, a| Ok(h.doc()?.contains(a.kind(0)?, a.str(1)?).into()));
    t.insert("get", |h, a| {
        let (kind, name, path) = (a.kind(0)?, a.str(1)?, a.str(2)?);
        if kind == Kind::Object {
            if let Some(v) = quick_get(h.doc()?.object(name)?, path) {
                return Ok(v);
            }
        }
        if kind == Kind::Curve {
            if let Some(v) = crate::curves::get(h.doc()?.curve(name)?, path) {
                return Ok(v);
            }
        }
        let root = h.cached(kind, name)?;
        Ok(if path.is_empty() { root.clone() } else { props::find(root, kind, path)?.clone() }.into())
    });
    // like `get`, but nothing instead of an error
    t.insert("find", |h, a| {
        let (kind, name, path) = (a.kind(0)?, a.str(1)?, a.str(2)?);
        Ok(props::find(h.cached(kind, name)?, kind, path).map(|v| v.clone()).unwrap_or_default().into())
    });
    t.insert("set", |h, a| {
        let (kind, name, path) = (a.kind(0)?, a.str(1)?, a.str(2)?);
        h.touch(kind, name);
        if kind == Kind::Object {
            if matches!(path, "location" | "rotation_euler" | "scale" | "rotation_quaternion") {
                let v = a.nums(3)?;
                if quick_set(h.doc()?.object_mut(name)?, path, &v) {
                    return Ok(().into());
                }
            }
        }
        if kind == Kind::Mesh {
            let m = h.mesh_mut(name)?;
            match path {
                "materials" => m.materials = serde_json::from_value(a.val(3).clone())?,
                "active_uv" => m.active_uv = a.index(3)?,
                "active_color" => m.active_color = a.index(3)?,
                _ => return Err(Error::invalid(format!("`{path}` of a mesh cannot be set this way"))),
            }
            return Ok(().into());
        }
        let v = a.0.get(3).cloned().unwrap_or(().into());
        if kind == Kind::Curve && path.starts_with("splines") {
            let picked = h.picked.contains(name);
            let doc = h.doc()?;
            if !crate::curves::set(doc.curve_mut(name)?, path, &v, picked) {
                props::set(doc, kind, name, path, v.json())?;
                crate::curves::all_handles(doc.curve_mut(name)?, picked);
            }
            return Ok(().into());
        }
        if path == "animation.action" {
            h.animated = true;
            h.stale.extend(v.clone().json().as_str().map(String::from));
        }
        props::set(h.doc()?, kind, name, path, v.json())?;
        Ok(().into())
    });
    t.insert("len", |h, a| {
        let (kind, name, path) = (a.kind(0)?, a.str(1)?, a.str(2)?);
        if kind == Kind::Curve {
            if let Some(n) = crate::curves::count(h.doc()?.curve(name)?, path) {
                return Ok(n.into());
            }
        }
        Ok(match props::find(h.cached(kind, name)?, kind, path)? {
            Value::Array(a) => a.len(),
            Value::Object(m) => m.len(),
            _ => 0,
        }.into())
    });
    // names of the entries of a list or map
    t.insert("keys", |h, a| {
        let (kind, name, path) = (a.kind(0)?, a.str(1)?, a.str(2)?);
        Ok(match props::find(h.cached(kind, name)?, kind, path)? {
            Value::Array(a) => a.iter().map(|x| x.get("name").and_then(Value::as_str).unwrap_or("").to_string()).collect::<Vec<_>>(),
            Value::Object(m) => m.keys().cloned().collect(),
            _ => vec![],
        }.into())
    });
    t.insert("list_insert", |h, a| {
        let (kind, name, path) = (a.kind(0)?, a.str(1)?, a.str(2)?);
        let item = a.val(4).clone();
        h.edit(kind, name, |root| {
            let l = list(root, kind, path)?;
            let i = if a.some(3) { a.index(3)?.min(l.len()) } else { l.len() };
            l.insert(i, item);
            Ok(i.into())
        })
    });
    t.insert("list_remove", |h, a| {
        let (kind, name, path) = (a.kind(0)?, a.str(1)?, a.str(2)?);
        h.edit(kind, name, |root| {
            let l = list(root, kind, path)?;
            let i = a.index(3)?;
            if i >= l.len() {
                return Err(Error::invalid(format!("there is no item {i}, there are {}", l.len())));
            }
            Ok(l.remove(i).into())
        })
    });
    t.insert("list_move", |h, a| {
        let (kind, name, path) = (a.kind(0)?, a.str(1)?, a.str(2)?);
        h.edit(kind, name, |root| {
            let l = list(root, kind, path)?;
            let (i, k) = (a.index(3)?, a.index(4)?);
            if i >= l.len() || k >= l.len() {
                return Err(Error::invalid(format!("cannot move item {i} to {k}, there are {}", l.len())));
            }
            let v = l.remove(i);
            l.insert(k, v);
            Ok(().into())
        })
    });
    // map entries; a missing value removes the entry
    t.insert("map_set", |h, a| {
        let (kind, name, path, key) = (a.kind(0)?, a.str(1)?, a.str(2)?, a.str(3)?);
        h.edit(kind, name, |root| {
            let m = if path.is_empty() { root } else { props::find(root, kind, path)? };
            let m = m.as_object_mut().ok_or_else(|| Error::invalid(format!("`{path}` has no entries")))?;
            match a.0.get(4) {
                Some(v) => drop(m.insert(key.into(), v.clone().json())),
                None => drop(m.shift_remove(key).ok_or_else(|| Error::not_found("entry", key, []))?),
            }
            Ok(().into())
        })
    });
    // rename a map entry, keeping its place
    t.insert("map_rename", |h, a| {
        let (kind, name, path, old, new) = (a.kind(0)?, a.str(1)?, a.str(2)?, a.str(3)?, a.str(4)?);
        h.edit(kind, name, |root| {
            let m = props::find(root, kind, path)?.as_object_mut().ok_or_else(|| Error::invalid(format!("`{path}` has no entries")))?;
            let new = unique_name(new, |n| n != old && m.contains_key(n));
            *m = std::mem::take(m).into_iter().map(|(k, v)| if k == old { (new.clone(), v) } else { (k, v) }).collect();
            Ok(new.into())
        })
    });
    t.insert("new", |h, a| {
        let (kind, name) = (a.kind(0)?, a.str(1)?);
        let value = a.val(2).clone();
        let doc = h.doc()?;
        macro_rules! add {
            ($($k:ident $add:ident $ty:ty;)*) => {
                match kind {
                    $(Kind::$k => doc.$add(name, if value.is_null() { <$ty>::default() } else { serde_json::from_value::<$ty>(value)? }),)*
                    Kind::Scene => return Err(Error::unsupported("a Genga document has one scene; use collections, or a second .genga file")),
                }
            };
        }
        Ok(add! {
            Object add_object Object; Mesh add_mesh Mesh; Curve add_curve Curve; Text add_text TextData; Light add_light Light; Camera add_camera Camera;
            Armature add_armature Armature; Material add_material Material; NodeGroup add_node_group NodeGroup; World add_world World; Image add_image Image;
            Sound add_sound Sound; Action add_action Action; Collection add_collection Collection;
        }.into())
    });
    t.insert("copy", |h, a| {
        let (kind, name) = (a.kind(0)?, a.str(1)?);
        let doc = h.doc()?;
        macro_rules! dup {
            ($($k:ident $field:ident $get:ident $add:ident;)*) => { match kind { $(Kind::$k => { let v = doc.$get(name)?.clone(); doc.$add(name, v) })* Kind::Scene => return Err(Error::unsupported("a Genga document has one scene")) } };
        }
        Ok(dup! {
            Object objects object add_object; Mesh meshes mesh add_mesh; Curve curves curve add_curve; Text texts text add_text; Light lights light add_light;
            Camera cameras camera add_camera; Armature armatures armature add_armature; Material materials material add_material; NodeGroup node_groups node_group add_node_group;
            World worlds world add_world; Image images image add_image; Sound sounds sound add_sound; Action actions action add_action; Collection collections collection add_collection;
        }.into())
    });
    t.insert("rename", |h, a| {
        h.touch_all();
        Ok(h.doc()?.rename(a.kind(0)?, a.str(1)?, a.str(2)?)?.into())
    });
    // remove many of a kind at once; returns the objects that went with their data
    t.insert("remove", |h, a| {
        let (kind, names) = (a.kind(0)?, a.names(1)?);
        h.touch_all();
        let doc = h.doc()?;
        for n in &names {
            if !doc.detach(kind, n) {
                return Err(Error::not_found(kind.label(), n, doc.names(kind)));
            }
        }
        let gone: IndexSet<&str> = names.iter().map(|n| &**n).collect();
        doc.visit_refs(&mut |k, r| {
            if k == kind && r.as_deref().is_some_and(|r| gone.contains(r)) {
                *r = None;
            }
        });
        let mut dead = vec![];
        if matches!(kind, Kind::Mesh | Kind::Curve | Kind::Text | Kind::Light | Kind::Camera | Kind::Armature) {
            dead = doc.objects.iter().filter(|(_, o)| o.data.name() == Some("")).map(|(n, _)| n.clone()).collect();
            for d in &dead {
                doc.remove(Kind::Object, d)?;
            }
        }
        if kind == Kind::Object {
            let sel = &mut doc.selection;
            sel.objects.retain(|o| !gone.contains(&**o));
            if sel.active.as_deref().is_some_and(|a| gone.contains(a)) {
                sel.active = None;
                sel.mode = Mode::Object;
            }
        }
        Ok(dead.into())
    });
    t.insert("orphans", |h, a| {
        let kinds: Vec<Kind> = a.names(0)?.iter().map(|k| Kind::parse(k)).collect::<Result<_>>()?;
        Ok(json!(h.doc()?.orphans().into_iter().filter(|(k, _)| kinds.contains(k)).map(|(k, n)| [k.plural().to_string(), n]).collect::<Vec<_>>()).into())
    });
    // how many references there are to a datablock
    t.insert("users", |h, a| {
        let (kind, name) = (a.kind(0)?, a.str(1)?);
        let mut n = 0usize;
        h.doc()?.clone().visit_refs(&mut |k, r| n += (k == kind && r.as_deref() == Some(name)) as usize);
        Ok(n.into())
    });
    t.insert("call", |h, a| {
        h.touch_all();
        let p = a.val(1).clone();
        let count = |d: &Doc| Kind::ALL.iter().map(|k| d.names(*k).len()).collect::<Vec<_>>();
        let before = count(h.doc()?);
        let r = h.session()?.call(a.str(0)?, if p.is_null() { json!({}) } else { p })?;
        let gone = count(h.doc()?).iter().zip(before).any(|(a, b)| *a < b);
        Ok(json!({"result": r.result, "warnings": r.warnings, "gone": gone}).into())
    });
    t.insert("ops", |_, _| Ok(genga_ops::registry().iter().map(|d| d.name).collect::<Vec<_>>().into()));
    t.insert("op_help", |_, a| {
        let d = genga_ops::registry().get(a.str(0)?)?;
        Ok(json!({"name": d.name, "doc": d.doc, "schema": d.schema}).into())
    });
    t.insert("op_search", |_, a| Ok(json!(genga_ops::registry().search(a.str(0)?).iter().map(|d| (d.name, d.summary())).collect::<Vec<_>>()).into()));
    t.insert("defaults", |_, a| {
        let ty = a.str(1)?;
        Ok(match a.str(0)? {
            "modifier" => serde_json::to_value(ModifierKind::from_type(ty)?)?,
            "constraint" => serde_json::to_value(ConstraintKind::from_type(ty)?)?,
            "node" => serde_json::to_value(Node::new(ty)?)?,
            o => return Err(Error::not_found("defaults of", o, ["modifier", "constraint", "node"])),
        }.into())
    });
    t.insert("path", |h, a| {
        let p = a.str(0)?;
        let p = if p.starts_with("//") || a.yes(1) { h.doc()?.resolve_path(p) } else { p.into() };
        Ok(p.to_string_lossy().into_owned().into())
    });
    // which datablocks another file has, by kind
    t.insert("file_names", |_, a| {
        let d = genga_core::file::load(a.str(0)?)?.doc;
        Ok(json!(Kind::ALL.iter().map(|k| (k.plural(), d.names(*k))).collect::<HashMap<_, _>>()).into())
    });
    // bring datablocks of another file in, with what they use; returns their names here
    t.insert("file_take", |h, a| {
        let (path, kind, names) = (a.str(0)?, a.kind(1)?, a.names(2)?);
        let mut d = genga_core::file::load(path)?.doc;
        if let Some(n) = names.iter().find(|n| !d.contains(kind, n)) {
            return Err(Error::not_found(kind.label(), n, d.names(kind)));
        }
        let base = d.base_dir();
        let mut keep: IndexSet<String> = IndexSet::new();
        if kind == Kind::Object {
            names.iter().for_each(|n| keep.extend(d.with_descendants(n)));
        }
        let mut sets: Vec<String> = if kind == Kind::Collection { names.clone() } else { vec![] };
        let mut i = 0;
        while i < sets.len() {
            let c = d.collection(&sets[i])?.clone();
            keep.extend(c.objects.iter().cloned());
            sets.extend(c.children.iter().filter(|c| !sets.contains(c)).cloned().collect::<Vec<_>>());
            i += 1;
        }
        for n in d.objects.keys().filter(|n| !keep.contains(*n)).cloned().collect::<Vec<_>>() {
            d.remove(Kind::Object, &n)?;
        }
        d.collections.retain(|n, _| sets.contains(n));
        d.scene_mut().world = None;
        loop {
            let dead: Vec<_> = d.orphans().into_iter().filter(|(k, n)| *k != kind || !names.contains(n)).collect();
            if dead.is_empty() {
                break;
            }
            for (k, n) in dead {
                d.detach(k, &n);
            }
        }
        for i in d.images.values_mut().filter(|i| !i.filepath.is_empty()) {
            let i = Arc::make_mut(i);
            i.filepath = base.join(&i.filepath).to_string_lossy().into_owned();
        }
        let old: Vec<String> = d.names(kind).into_iter().map(String::from).collect();
        h.touch_all();
        let doc = h.doc()?;
        let had: IndexSet<String> = doc.names(kind).into_iter().map(String::from).collect();
        doc.append(&d);
        let new: Vec<String> = doc.names(kind).into_iter().filter(|n| !had.contains(*n)).map(String::from).collect();
        Ok(names.iter().filter_map(|n| new.get(old.iter().position(|o| o == n)?).cloned()).collect::<Vec<_>>().into())
    });
    t.insert("image_save", |h, a| {
        let (name, path) = (a.str(0)?, a.str(1)?);
        let v = h.pixels(&Args(&[Val::J(name.into()), Val::J(true.into())]))?;
        let Val::F(v) = v else { return Err(Error::other("no pixels")) };
        let (w, hi) = (v[0] as usize, v[1] as usize);
        let mut img = image::Rgba32FImage::new(w as u32, hi as u32);
        for (x, y, p) in img.enumerate_pixels_mut() {
            let i = 2 + ((hi - 1 - y as usize) * w + x as usize) * 4;
            p.0 = [v[i], v[i + 1], v[i + 2], v[i + 3]];
        }
        let img = image::DynamicImage::ImageRgba32F(img);
        let ext = std::path::Path::new(path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if let Some(d) = std::path::Path::new(path).parent() {
            std::fs::create_dir_all(d).map_err(|e| Error::io(d, e))?;
        }
        let r = match &*ext {
            "exr" | "hdr" => image::DynamicImage::ImageRgb32F(img.to_rgb32f()).save(path),
            "jpg" | "jpeg" => image::DynamicImage::ImageRgb8(img.to_rgb8()).save(path),
            _ => image::DynamicImage::ImageRgba8(img.to_rgba8()).save(path),
        };
        r.map_err(|e| Error::other(format!("cannot write \"{path}\": {e}")))?;
        Ok(().into())
    });
    t.insert("file", |h, a| {
        if a.some(0) {
            h.doc()?.path = a.text(0).filter(|p| !p.is_empty()).map(Into::into);
        }
        Ok(h.doc()?.path.as_ref().map(|p| std::path::absolute(p).unwrap_or(p.clone()).to_string_lossy().into_owned()).into())
    });
    t.insert("png", |h, a| h.png(a));
    t.insert("pixels", |h, a| h.pixels(a));
}

fn object_functions(t: &mut HashMap<&'static str, Func>) {
    t.insert("world", |h, a| Ok(rows(&h.world(a.str(0)?)?)));
    t.insert("set_world", |h, a| {
        let (name, m) = (a.str(0)?, a.mat4(1)?);
        let p = h.parent_matrix(name)?;
        h.touch(Kind::Object, name);
        h.doc()?.object_mut(name)?.set_matrix_basis(&(p.inverse() * m));
        Ok(().into())
    });
    t.insert("basis", |h, a| Ok(rows(&h.doc()?.object(a.str(0)?)?.matrix_basis())));
    t.insert("set_basis", |h, a| {
        h.touch(Kind::Object, a.str(0)?);
        h.doc()?.object_mut(a.str(0)?)?.set_matrix_basis(&a.mat4(1)?);
        Ok(().into())
    });
    t.insert("parent_inverse", |h, a| {
        let name = a.str(0)?;
        h.touch(Kind::Object, name);
        let o = h.doc()?.object_mut(name)?;
        if a.some(1) {
            o.matrix_parent_inverse = a.mat4(1)?;
        }
        Ok(rows(&o.matrix_parent_inverse))
    });
    // rest rotation of a bone: head, tail, roll -> 3 x 3, row by row
    // names of the bones of an armature object; every bone gets its place in the pose
    t.insert("pose_bones", |h, a| {
        let doc = h.doc()?;
        let o = doc.object(a.str(0)?)?;
        let ObjectData::Armature(arm) = &o.data else { return Err(Error::invalid(format!("\"{}\" is a {} object, only armatures have a pose", a.str(0)?, o.data.type_name()))) };
        let names: Vec<String> = doc.armature(arm)?.bones.keys().cloned().collect();
        if names.iter().any(|n| !o.pose.bones.contains_key(n)) {
            h.touch(Kind::Object, a.str(0)?);
            let o = h.doc()?.object_mut(a.str(0)?)?;
            for n in &names {
                o.pose.bones.entry(n.clone()).or_default();
            }
        }
        Ok(names.into())
    });
    t.insert("bone_matrix", |_, a| {
        let b = genga_core::Bone { head: a.vec3(0)?, tail: a.vec3(1)?, roll: a.f32(2)?, ..Default::default() };
        Ok(Val::F(genga_core::Mat3::from_quat(b.rest_rotation()).transpose().to_cols_array().to_vec()))
    });
    // what an object shows: kind and name, or nothing for an empty
    t.insert("set_data", |h, a| {
        let name = a.str(0)?;
        let data = if a.some(1) {
            let (k, n) = (a.kind(1)?, a.str(2)?.to_string());
            match k {
                Kind::Mesh => ObjectData::Mesh(n),
                Kind::Curve => ObjectData::Curve(n),
                Kind::Text => ObjectData::Font(n),
                Kind::Light => ObjectData::Light(n),
                Kind::Camera => ObjectData::Camera(n),
                Kind::Armature => ObjectData::Armature(n),
                _ => return Err(Error::invalid(format!("an object cannot show a {}", k.label()))),
            }
        } else {
            ObjectData::Empty
        };
        h.touch(Kind::Object, name);
        h.doc()?.object_mut(name)?.data = data;
        Ok(().into())
    });
    t.insert("bones", |h, a| {
        let name = a.str(0)?;
        let e = h.session()?.eval();
        let o = e.objects.get(name).ok_or_else(|| Error::other(format!("\"{name}\" was not evaluated")))?;
        Ok(Val::F(o.bones.iter().flat_map(|b| Mat4::from(*b).transpose().to_cols_array()).collect()))
    });
    // local box after modifiers: min xyz, max xyz
    t.insert("bounds", |h, a| {
        let name = a.str(0)?;
        let o = h.doc()?.object(name)?.clone();
        let mut b = Aabb::EMPTY;
        match &o.data {
            ObjectData::Mesh(m) if o.modifiers.is_empty() => b = h.mesh(m)?.bounds(),
            d if d.is_geometry() => {
                if let Some(m) = h.session()?.eval().objects.get(name).and_then(|e| e.mesh.clone()) {
                    b = m.bounds();
                }
            }
            _ => {}
        }
        Ok(if b.is_empty() { Val::F(vec![]) } else { Val::F([b.min.to_array(), b.max.to_array()].concat()) })
    });
    t.insert("selection", |h, _| {
        let s = &h.doc()?.selection;
        Ok(json!({"active": s.active, "objects": s.objects, "mode": s.mode, "bone": s.active_bone, "bones": s.bones}).into())
    });
    t.insert("active", |h, _| Ok(h.doc()?.selection.active.clone().into()));
    t.insert("mode", |h, a| {
        let doc = h.doc()?;
        if a.some(0) {
            doc.selection.mode = serde_json::from_value(a.val(0).clone()).map_err(|_| Error::not_found("mode", a.text(0).unwrap_or(""), ["OBJECT", "EDIT", "POSE", "SCULPT", "VERTEX_PAINT", "WEIGHT_PAINT"]))?;
        }
        Ok(json!(doc.selection.mode).into())
    });
    t.insert("set_active", |h, a| {
        let doc = h.doc()?;
        let n = a.text(0).map(String::from);
        if let Some(n) = &n {
            doc.object(n)?;
        }
        doc.selection.active = n;
        Ok(().into())
    });
    t.insert("select", |h, a| {
        let (name, on) = (a.str(0)?, a.yes(1));
        let doc = h.doc()?;
        doc.object(name)?;
        if on { doc.selection.objects.insert(name.into()); } else { doc.selection.objects.shift_remove(name); }
        Ok(().into())
    });
    t.insert("selected", |h, a| {
        let doc = h.doc()?;
        Ok(match a.text(0) {
            Some(n) => doc.selection.objects.contains(n).into(),
            None => doc.objects.keys().filter(|k| doc.selection.objects.contains(*k)).cloned().collect::<Vec<_>>().into(),
        })
    });
    t.insert("select_set", |h, a| {
        let names = a.names(0)?;
        h.doc()?.selection.objects = names.into_iter().collect();
        Ok(().into())
    });
    t.insert("select_bones", |h, a| {
        let doc = h.doc()?;
        doc.selection.bones = a.names(0)?.into_iter().collect();
        doc.selection.active_bone = a.text(1).map(String::from);
        Ok(().into())
    });
    t.insert("children", |h, a| Ok(h.doc()?.children_of(a.str(0)?).map(String::from).collect::<Vec<_>>().into()));
    t.insert("collections_of", |h, a| Ok(h.doc()?.collections_of(a.str(0)?).map(String::from).collect::<Vec<_>>().into()));
    t.insert("link", |h, a| {
        let (c, o) = (a.str(0)?, a.str(1)?);
        h.touch(Kind::Collection, c);
        let doc = h.doc()?;
        doc.object(o)?;
        let c = doc.collection_mut(c)?;
        let new = !c.objects.iter().any(|x| x == o);
        if new {
            c.objects.push(o.into());
        }
        Ok(new.into())
    });
    t.insert("unlink", |h, a| {
        let (c, o) = (a.str(0)?, a.str(1)?);
        h.touch(Kind::Collection, c);
        let l = &mut h.doc()?.collection_mut(c)?.objects;
        let n = l.len();
        l.retain(|x| x != o);
        Ok((l.len() < n).into())
    });
    t.insert("ray", |h, a| {
        let (o, d, max) = (a.vec3(1)?, a.vec3(2)?.normalize_or_zero(), if a.some(3) { a.f32(3)? } else { f32::INFINITY });
        let Some(b) = h.session()?.bvh(a.str(0)?) else { return Ok(().into()) };
        Ok(hit(b.ray(o, d, max)))
    });
    t.insert("near", |h, a| {
        let (p, max) = (a.vec3(1)?, if a.some(2) { a.f32(2)? } else { f32::INFINITY });
        let Some(b) = h.session()?.bvh(a.str(0)?) else { return Ok(().into()) };
        Ok(hit(b.nearest(p, max)))
    });
    t.insert("scene_ray", |h, a| {
        let r = h.session()?.sub("place.raycast", json!({"from": a.nums(0)?, "direction": a.nums(1)?}))?;
        Ok(r.into())
    });
}
pub(crate) fn hit(h: Option<genga_geo::bvh::SurfaceHit>) -> Val {
    match h {
        Some(h) => json!([h.position, h.normal, h.face, h.distance]).into(),
        None => ().into(),
    }
}

fn anim_functions(t: &mut HashMap<&'static str, Func>) {
    t.insert("frame", |h, a| Ok(h.go_to(a.f32(0)?)?.into()));
    // show the values of actions that were edited
    t.insert("refresh", |h, _| {
        let stale = std::mem::take(&mut h.stale);
        if !stale.is_empty() {
            let f = h.doc()?.scene.frame_current;
            h.play(f, Some(&stale))?;
        }
        Ok(().into())
    });
    t.insert("curve_picked", |h, a| {
        h.picked.insert(a.str(0)?.to_string());
        Ok(().into())
    });
    // key a property: kind, name, path, component or none, frame, interpolation, value or none
    t.insert("key", |h, a| {
        let (kind, name, path) = (a.kind(0)?, a.str(1)?, a.str(2)?);
        h.touch(kind, name);
        h.animated = true;
        let interp: Interpolation = if a.some(5) { serde_json::from_value(a.val(5).clone())? } else { Default::default() };
        let doc = h.doc()?;
        let v = if a.some(6) { a.nums(6)? } else { props::get_numbers(doc, kind, name, path)? };
        let frame = a.f32(4)?;
        let act = doc.ensure_action(kind, name)?;
        match a.some(3).then(|| a.index(3)).transpose()? {
            Some(i) => {
                let v = *v.get(i).ok_or_else(|| Error::invalid(format!("`{path}` has {} components, there is no index {i}", v.len())))?;
                let c = act.curve_mut(path, i as u32);
                c.insert(frame, v, interp);
                c.update_handles();
            }
            None => act.key(path, frame, &v, interp),
        }
        let act = doc.animation(kind, name)?.action.clone();
        h.touch(Kind::Action, act.as_deref().unwrap_or(""));
        Ok(act.into())
    });
    t.insert("unkey", |h, a| {
        let (kind, name, path) = (a.kind(0)?, a.str(1)?, a.str(2)?);
        let frame = a.f32(4)?;
        let index = a.some(3).then(|| a.int(3)).transpose()?;
        let doc = h.doc()?;
        let Some(act) = doc.animation(kind, name)?.action.clone() else { return Ok(false.into()) };
        let mut n = 0;
        let action = doc.action_mut(&act)?;
        for c in action.fcurves.iter_mut().filter(|c| c.data_path == path && index.is_none_or(|i| i == c.array_index as i64)) {
            let before = c.keyframes.len();
            c.keyframes.retain(|k| (k.frame - frame).abs() > 1e-3);
            n += before - c.keyframes.len();
            c.update_handles();
        }
        action.fcurves.retain(|c| !c.keyframes.is_empty() || !c.modifiers.is_empty());
        h.touch(Kind::Action, &act);
        Ok((n > 0).into())
    });
    t.insert("numbers", |h, a| Ok(Val::F(props::get_numbers(h.doc()?, a.kind(0)?, a.str(1)?, a.str(2)?)?)));
    t.insert("fcurves", |h, a| Ok(json!(h.doc()?.action(a.str(0)?)?.fcurves.iter().map(|c| (&c.data_path, c.array_index)).collect::<Vec<_>>()).into()));
    t.insert("fcurve_new", |h, a| {
        h.touch(Kind::Action, a.str(0)?);
        let act = h.doc()?.action_mut(a.str(0)?)?;
        let (path, index) = (a.str(1)?, a.int(2)? as u32);
        if act.curve(path, index).is_some() {
            return Err(Error::invalid(format!("F-Curve '{path}[{index}]' already exists in action '{}'", a.str(0)?)));
        }
        act.fcurves.push(FCurve::new(path, index));
        Ok(().into())
    });
    t.insert("fcurve_remove", |h, a| {
        h.touch(Kind::Action, a.str(0)?);
        let (path, index) = (a.text(1), a.0.get(2).map(|_| a.int(2)).transpose()?);
        h.doc()?.action_mut(a.str(0)?)?.fcurves.retain(|c| path.is_some_and(|p| p != c.data_path || index != Some(c.array_index as i64)));
        Ok(().into())
    });
    t.insert("fcurve_get", |h, a| {
        let mut c = h.curve_ref(a)?.clone();
        c.keyframes.clear();
        Ok(serde_json::to_value(c)?.into())
    });
    // the curve's own settings (extrapolation, mute, modifiers, data_path, array_index)
    t.insert("fcurve_set", |h, a| {
        let c = h.curve_of(a)?;
        let keys = std::mem::take(&mut c.keyframes);
        let mut v = serde_json::to_value(&*c)?;
        v[a.str(3)?] = a.val(4).clone();
        let r = serde_json::from_value(v);
        match r {
            Ok(n) => *c = n,
            Err(e) => {
                c.keyframes = keys;
                return Err(e.into());
            }
        }
        c.keyframes = keys;
        if a.str(3)? == "extrapolation" {
            c.update_handles();
        }
        Ok(().into())
    });
    t.insert("fcurve_eval", |h, a| Ok(h.curve_ref(a)?.eval(a.f32(3)?).into()));
    t.insert("fcurve_update", |h, a| {
        let c = h.curve_of(a)?;
        c.keyframes.sort_by(|a, b| a.frame.total_cmp(&b.frame));
        c.update_handles();
        Ok(().into())
    });
    t.insert("keys_len", |h, a| Ok(h.curve_ref(a)?.keyframes.len().into()));
    t.insert("keys_co", |h, a| Ok(Val::F(h.curve_ref(a)?.keyframes.iter().flat_map(|k| [k.frame, k.value]).collect())));
    t.insert("keys_set_co", |h, a| {
        let v = a.nums(3)?;
        let c = h.curve_of(a)?;
        if v.len() != c.keyframes.len() * 2 {
            return Err(Error::invalid(format!("expected {} numbers for {} keyframes, got {}", c.keyframes.len() * 2, c.keyframes.len(), v.len())));
        }
        for (k, p) in c.keyframes.iter_mut().zip(v.chunks(2)) {
            let d = [p[0] - k.frame, p[1] - k.value];
            (k.frame, k.value) = (p[0], p[1]);
            for h in [&mut k.handle_left, &mut k.handle_right] {
                *h = [h[0] + d[0], h[1] + d[1]];
            }
        }
        Ok(().into())
    });
    t.insert("keys_add", |h, a| {
        let n = a.index(3)?;
        h.curve_of(a)?.keyframes.extend(std::iter::repeat_n(Keyframe::new(0.0, 0.0), n));
        Ok(().into())
    });
    t.insert("keys_insert", |h, a| {
        let (f, v) = (a.f32(3)?, a.f32(4)?);
        let interp: Interpolation = if a.some(5) { serde_json::from_value(a.val(5).clone())? } else { Default::default() };
        let c = h.curve_of(a)?;
        let i = c.insert(f, v, interp);
        c.update_handles();
        Ok(i.into())
    });
    t.insert("keys_remove", |h, a| {
        let i = a.some(3).then(|| a.index(3)).transpose()?;
        let c = h.curve_of(a)?;
        match i {
            Some(i) if i < c.keyframes.len() => drop(c.keyframes.remove(i)),
            Some(i) => return Err(Error::invalid(format!("there is no keyframe {i}"))),
            None => c.keyframes.clear(),
        }
        Ok(().into())
    });
    t.insert("key_get", |h, a| {
        let (i, field) = (a.index(3)?, a.str(4)?);
        let c = h.curve_ref(a)?;
        let k = c.keyframes.get(i).ok_or_else(|| Error::invalid(format!("there is no keyframe {i}, there are {}", c.keyframes.len())))?;
        Ok(match field {
            "co" => Val::F(vec![k.frame, k.value]),
            "handle_left" => Val::F(k.handle_left.to_vec()),
            "handle_right" => Val::F(k.handle_right.to_vec()),
            f => serde_json::to_value(k)?.get(f).cloned().ok_or_else(|| Error::not_found("keyframe property", f, ["interpolation", "easing"]))?.into(),
        })
    });
    t.insert("key_set", |h, a| {
        let (i, field) = (a.index(3)?, a.str(4)?);
        let c = h.curve_of(a)?;
        let n = c.keyframes.len();
        let k = c.keyframes.get_mut(i).ok_or_else(|| Error::invalid(format!("there is no keyframe {i}, there are {n}")))?;
        let pair = || a.nums(5).and_then(|v| <[f32; 2]>::try_from(v).map_err(|_| Error::invalid("expected 2 numbers")));
        match field {
            "co" => {
                let [f, v] = pair()?;
                let d = [f - k.frame, v - k.value];
                (k.frame, k.value) = (f, v);
                k.handle_left = [k.handle_left[0] + d[0], k.handle_left[1] + d[1]];
                k.handle_right = [k.handle_right[0] + d[0], k.handle_right[1] + d[1]];
            }
            "handle_left" => k.handle_left = pair()?,
            "handle_right" => k.handle_right = pair()?,
            f => {
                let mut v = serde_json::to_value(*k)?;
                v[f] = a.val(5).clone();
                *k = serde_json::from_value(v)?;
            }
        }
        if field != "co" {
            c.update_handles();
        }
        Ok(().into())
    });
}

fn node_functions(t: &mut HashMap<&'static str, Func>) {
    t.insert("node_defs", |_, _| {
        let socks = |s: &[SocketDef]| s.iter().map(|s| json!([s.name, s.kind])).collect::<Vec<_>>();
        Ok(Value::Object(node_defs().iter().map(|(k, d)| {
            let props: serde_json::Map<String, Value> = Node::new(k).map(|n| n.props).unwrap_or_default();
            let kinds: Vec<Value> = d.props.iter().map(|p| json!([p.name, match &p.kind { PropKind::Enum(e) => json!(e), PropKind::Image => json!("IMAGE"), PropKind::Ramp => json!("RAMP"), PropKind::Curves => json!("CURVES"), _ => Value::Null }])).collect();
            (k.clone(), json!([d.label, d.category, socks(&d.inputs), socks(&d.outputs), props, kinds]))
        }).collect()).into())
    });
    t.insert("nodes", |h, a| Ok(json!(h.tree_ref(a)?.nodes.iter().map(|(k, n)| (k, &n.kind)).collect::<Vec<_>>()).into()));
    t.insert("node_new", |h, a| {
        let n = Node::new(a.str(2)?)?;
        Ok(h.tree(a)?.add(n).into())
    });
    t.insert("node_remove", |h, a| Ok(h.tree(a)?.remove(a.str(2)?).is_some().into()));
    t.insert("nodes_clear", |h, a| {
        *h.tree(a)? = NodeTree::default();
        Ok(().into())
    });
    t.insert("node_rename", |h, a| {
        let (old, new) = (a.str(2)?, a.str(3)?);
        let t = h.tree(a)?;
        t.node(old)?;
        let new = unique_name(new, |n| n != old && t.nodes.contains_key(n));
        t.nodes = std::mem::take(&mut t.nodes).into_iter().map(|(k, v)| if k == old { (new.clone(), v) } else { (k, v) }).collect();
        for l in &mut t.links {
            for n in [&mut l.from_node, &mut l.to_node] {
                if n == old {
                    *n = new.clone();
                }
            }
        }
        Ok(new.into())
    });
    t.insert("node_get", |h, a| {
        let n = h.tree_ref(a)?.node(a.str(2)?)?;
        Ok(match a.str(3)? {
            "type" => n.kind.as_str().into(),
            "label" => n.label.as_str().into(),
            "mute" => n.mute.into(),
            "location" => Val::F(n.location.to_vec()),
            p => n.props.get(p).cloned().unwrap_or_default().into(),
        })
    });
    t.insert("node_set", |h, a| {
        let (field, v) = (a.str(3)?, a.val(4));
        let loc = (field == "location").then(|| a.nums(4)).transpose()?;
        let n = h.tree(a)?.node_mut(a.str(2)?)?;
        match field {
            "label" => n.label = v.as_str().unwrap_or("").into(),
            "mute" => n.mute = v.as_bool().unwrap_or(false),
            "location" => n.location = loc.and_then(|l| l.try_into().ok()).ok_or_else(|| Error::invalid("a node's location is (x, y)"))?,
            p => n.set_prop(p, v)?,
        }
        Ok(().into())
    });
    t.insert("socket_get", |h, a| {
        let n = h.tree_ref(a)?.node(a.str(2)?)?;
        let s = a.str(4)?;
        Ok(match if a.yes(3) { n.outputs.get(s) } else { n.inputs.get(s) } {
            Some(v) => serde_json::to_value(v)?.into(),
            None => ().into(),
        })
    });
    t.insert("socket_set", |h, a| {
        let (out, s, v) = (a.yes(3), a.str(4)?, a.0.get(5).cloned().unwrap_or(().into()).json());
        let n = h.tree(a)?.node_mut(a.str(2)?)?;
        if out {
            let kind = n.def().output(s).map(|d| d.kind).ok_or_else(|| Error::not_found("output", s, n.def().outputs.iter().map(|s| &*s.name)))?;
            n.outputs.insert(s.into(), SocketValue::coerce(&v, kind)?);
        } else if n.def().category == "group" {
            // the sockets of a group node are those of its group
            let v: SocketValue = serde_json::from_value(v)?;
            n.inputs.insert(s.into(), v);
        } else {
            n.set_input(s, &v)?;
        }
        Ok(().into())
    });
    t.insert("links", |h, a| Ok(serde_json::to_value(&h.tree_ref(a)?.links)?.into()));
    t.insert("link_new", |h, a| {
        h.tree(a)?.link(a.str(2)?, a.str(3)?, a.str(4)?, a.str(5)?)?;
        Ok(().into())
    });
    t.insert("link_remove", |h, a| {
        match a.text(2) {
            Some(n) => h.tree(a)?.unlink(n, a.str(3)?),
            None => h.tree(a)?.links.clear(),
        }
        Ok(().into())
    });
}

/// Pictures made or read by scripts.
impl Host {
    /// Pack RGBA floats (bottom row first) into an image datablock as PNG, or as EXR with all their digits.
    fn png(&mut self, a: &Args) -> Result<Val> {
        let (name, w, h, px) = (a.str(0)?, a.index(1)? as u32, a.index(2)? as u32, a.nums(3)?);
        if px.len() != (w * h * 4) as usize {
            return Err(Error::invalid(format!("an image of {w} x {h} needs {} numbers (RGBA per pixel), got {}", w * h * 4, px.len())));
        }
        if w == 0 || h == 0 {
            return Err(Error::invalid("an image needs a size above 0"));
        }
        let rows = px.chunks_exact(w as usize * 4).rev().flatten();
        let mut out = std::io::Cursor::new(vec![]);
        let r = if a.yes(4) {
            image::Rgba32FImage::from_raw(w, h, rows.copied().collect()).map(|i| i.write_to(&mut out, image::ImageFormat::OpenExr))
        } else {
            let bytes = rows.map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8).collect();
            image::RgbaImage::from_raw(w, h, bytes).map(|i| i.write_to(&mut out, image::ImageFormat::Png))
        };
        r.transpose().map_err(|e| Error::other(e.to_string()))?;
        self.touch(Kind::Image, name);
        let i = self.doc()?.image_mut(name)?;
        i.packed = out.into_inner().into();
        i.generated = None;
        Ok(().into())
    }
    /// Size, or size and RGBA floats (bottom row first) of an image datablock.
    fn pixels(&mut self, a: &Args) -> Result<Val> {
        let i = self.doc()?.image(a.str(0)?)?.clone();
        if let Some(g) = &i.generated {
            let mut v = vec![g.width as f32, g.height as f32];
            if a.yes(1) {
                v.extend(std::iter::repeat_n(g.color, (g.width * g.height) as usize).flatten());
            }
            return Ok(Val::F(v));
        }
        let bytes = if i.packed.is_empty() {
            let p = self.doc()?.resolve_path(&i.filepath);
            std::fs::read(&p).map_err(|e| Error::io(p, e))?
        } else {
            i.packed.to_vec()
        };
        let r = image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format().map_err(|e| Error::other(e.to_string()))?;
        let bad = |e: image::ImageError| Error::other(format!("cannot read the image: {e}"));
        if !a.yes(1) {
            let (w, h) = r.into_dimensions().map_err(bad)?;
            return Ok(Val::F(vec![w as f32, h as f32]));
        }
        let img = r.decode().map_err(bad)?.to_rgba32f();
        let mut v = vec![img.width() as f32, img.height() as f32];
        img.rows().rev().for_each(|r| r.for_each(|p| v.extend(p.0)));
        Ok(Val::F(v))
    }
}

/// All functions by name.
pub fn table() -> &'static HashMap<&'static str, Func> {
    static T: std::sync::OnceLock<HashMap<&'static str, Func>> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let mut t = HashMap::new();
        data_functions(&mut t);
        object_functions(&mut t);
        anim_functions(&mut t);
        node_functions(&mut t);
        crate::mesh::functions(&mut t);
        t
    })
}

