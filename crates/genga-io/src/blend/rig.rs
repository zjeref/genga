//! Objects with what hangs on them: modifiers, constraints, bones and poses, physics.

use super::{file::*, *};

/// Modifiers by their number in the file.
pub const MODIFIERS: &[(i64, &str)] = &[
    (1, "SUBSURF"), (3, "CURVE"), (4, "BUILD"), (5, "MIRROR"), (6, "DECIMATE"), (7, "WAVE"), (8, "ARMATURE"), (11, "BOOLEAN"), (12, "ARRAY"), (13, "EDGE_SPLIT"),
    (14, "DISPLACE"), (16, "SMOOTH"), (17, "CAST"), (22, "CLOTH"), (23, "COLLISION"), (24, "BEVEL"), (25, "SHRINKWRAP"), (27, "MASK"), (28, "SIMPLE_DEFORM"), (29, "MULTIRES"),
    (33, "SOLIDIFY"), (34, "SCREW"), (39, "OCEAN"), (41, "REMESH"), (42, "SKIN"), (44, "TRIANGULATE"), (48, "WIREFRAME"), (55, "WELD"),
];
const OTHER_MODIFIERS: &[(i64, &str)] = &[
    (2, "Lattice"), (9, "Hook"), (10, "Soft Body"), (15, "UV Project"), (18, "Mesh Deform"), (19, "Particle System"), (20, "Particle Instance"), (21, "Explode"), (26, "Fluid"),
    (35, "Warp"), (36, "Vertex Weight Edit"), (37, "Vertex Weight Mix"), (38, "Vertex Weight Proximity"), (40, "Dynamic Paint"), (43, "Laplacian Smooth"), (45, "UV Warp"),
    (46, "Mesh Cache"), (47, "Laplacian Deform"), (49, "Data Transfer"), (50, "Normal Edit"), (51, "Corrective Smooth"), (52, "Mesh Sequence Cache"), (53, "Surface Deform"),
    (54, "Weighted Normal"), (56, "Fluid"), (57, "Geometry Nodes"),
];
pub fn modifier_type(n: i64) -> Option<&'static str> {
    MODIFIERS.iter().find(|m| m.0 == n).map(|m| m.1)
}
pub const CONSTRAINTS: &[(i64, &str)] = &[
    (1, "CHILD_OF"), (2, "TRACK_TO"), (3, "IK"), (4, "FOLLOW_PATH"), (5, "LIMIT_ROTATION"), (6, "LIMIT_LOCATION"), (7, "LIMIT_SCALE"), (8, "COPY_ROTATION"), (9, "COPY_LOCATION"),
    (10, "COPY_SCALE"), (13, "LOCKED_TRACK"), (14, "LIMIT_DISTANCE"), (15, "STRETCH_TO"), (16, "FLOOR"), (20, "SHRINKWRAP"), (21, "DAMPED_TRACK"), (23, "COPY_TRANSFORMS"),
];
const OTHER_CONSTRAINTS: &[(i64, &str)] =
    &[(12, "Action"), (18, "Clamp To"), (19, "Transformation"), (22, "Spline IK"), (24, "Maintain Volume"), (25, "Pivot"), (26, "Follow Track"), (27, "Camera Solver"), (28, "Object Solver"), (29, "Transform Cache")];

pub fn rotation_mode(n: i64) -> RotationMode {
    match n {
        0 => RotationMode::Quaternion,
        -1 => RotationMode::AxisAngle,
        2 => RotationMode::Xzy,
        3 => RotationMode::Yxz,
        4 => RotationMode::Yzx,
        5 => RotationMode::Zxy,
        6 => RotationMode::Zyx,
        _ => RotationMode::Xyz,
    }
}
fn quat(x: &At, name: &str) -> Quat {
    let [w, x, y, z] = x.floats(name);
    let q = Quat::from_xyzw(x, y, z, w);
    if q.length_squared() > 1e-12 { q.normalize() } else { Quat::IDENTITY }
}
/// `settings` with every value of `more` that this kind of thing understands.
fn fill<T: serde::de::DeserializeOwned>(kind: &str, more: serde_json::Map<String, Value>) -> Option<T> {
    let mut all = serde_json::Map::new();
    all.insert("type".into(), json!(kind));
    let whole: serde_json::Map<_, _> = all.clone().into_iter().chain(more.clone()).collect();
    if let Ok(t) = serde_json::from_value(whole.into()) {
        return Some(t);
    }
    for (k, v) in more {
        let mut with = all.clone();
        with.insert(k, v);
        if serde_json::from_value::<T>(with.clone().into()).is_ok() {
            all = with;
        }
    }
    serde_json::from_value(all.into()).ok()
}
/// A setting, or nothing: files of other versions lack some.
fn at<'m>(m: &'m serde_json::Map<String, Value>, k: &str) -> &'m Value {
    m.get(k).unwrap_or(&Value::Null)
}
/// Whether an object has a modifier that adds faces.
pub fn grows(ob: &At) -> bool {
    ob.list("modifiers").iter().any(|m| m.on("mode", 3) || m.sub("modifier").on("mode", 3) && matches!(m.sub("modifier").int("type"), 1 | 4 | 5 | 11 | 12 | 24 | 29 | 33 | 34 | 41 | 42 | 48))
}

impl<'a> Import<'a> {
    pub fn object(&mut self, ob: &At<'a>, name: &str) {
        let mut o = self.doc.object(name).map(|o| (**o).clone()).unwrap_or_default();
        o.data = self.object_data(ob, name);

        // ---- place
        o.rotation_mode = rotation_mode(ob.int("rotmode"));
        o.location = ob.vec3("loc") + ob.vec3("dloc");
        let one = |v: Vec3| if v == Vec3::ZERO { Vec3::ONE } else { v };
        o.scale = ob.vec3("size") * one(ob.vec3("dscale"));
        o.rotation_euler = ob.vec3("rot");
        o.rotation_quaternion = quat(ob, "quat");
        let axis = ob.vec3("rotAxis");
        o.rotation_axis_angle = [ob.f("rotAngle"), axis.x, axis.y, axis.z];
        let extra = match o.rotation_mode {
            RotationMode::Quaternion => quat(ob, "dquat"),
            RotationMode::AxisAngle => Quat::from_axis_angle(ob.vec3("drotAxis").normalize_or(Vec3::Y), ob.f("drotAngle")),
            m => euler_to_quat(ob.vec3("drot"), m),
        };
        if !extra.abs_diff_eq(Quat::IDENTITY, 1e-7) {
            o.set_rotation(extra * o.rotation());
        }
        o.parent = self.name_at(ob, "parent");
        if o.parent.is_some() {
            o.matrix_parent_inverse = ob.mat4("parentinv");
            match ob.int("partype") & 15 {
                7 => o.parent_bone = Some(ob.text("parsubstr")).filter(|b| !b.is_empty()),
                5 | 6 => self.lacks("parented to a vertex, which Genga cannot; they follow the whole object", name),
                4 if !ob.list("modifiers").iter().any(|m| m.sub("modifier").int("type") == 8) => {
                    // "armature deform" without a modifier
                    if ob.to("parent").is_some_and(|p| p.int("type") == 25) {
                        o.modifiers.push(Modifier::new(ModifierKind::Armature { object: o.parent.clone(), use_vertex_groups: true, use_deform_preserve_volume: false }));
                    }
                }
                _ => {}
            }
        }

        // ---- materials: a slot belongs to the object or to its data
        let bits = ob.bytes_at("matbits").unwrap_or(&[]);
        let places = ob.bytes_at("mat").map(|_| self.slots(ob)).unwrap_or_default();
        if bits.iter().any(|b| *b != 0) {
            o.materials = places.into_iter().enumerate().map(|(i, m)| m.filter(|_| bits.get(i).is_some_and(|b| *b != 0))).collect();
        }

        // ---- how it shows
        let r = ob.int("restrictflag");
        o.hide_viewport |= r & 1 != 0;
        o.hide_select = r & 2 != 0;
        o.hide_render |= r & 4 != 0;
        let cycles = data::props(ob, "cycles_visibility");
        let seen = |bit: i64, old: &str| r & bit == 0 && cycles[old].as_f64() != Some(0.0) && cycles[old].as_bool() != Some(false);
        // the camera never sees a light in Genga, whatever the file says
        o.visible_camera = seen(8, "camera") || ob.int("type") == 10;
        o.visible_diffuse = seen(16, "diffuse");
        o.visible_glossy = seen(32, "glossy");
        o.visible_transmission = seen(64, "transmission");
        o.visible_shadow = seen(256, "shadow");
        let cycles = data::props(ob, "cycles");
        let on = |k: &str| cycles[k].as_f64().is_some_and(|v| v != 0.0) || cycles[k] == true;
        o.is_holdout |= r & 512 != 0 || on("is_holdout");
        o.is_shadow_catcher = r & 1024 != 0 || on("is_shadow_catcher");
        o.color = ob.floats("col");
        o.pass_index = ob.int("index") as i32;
        o.display_type = match ob.int("dt") {
            0 | 1 => DisplayType::Bounds,
            2 => DisplayType::Wire,
            3 => DisplayType::Solid,
            _ => DisplayType::Textured,
        };
        (o.show_name, o.show_wire, o.show_in_front) = (ob.on("dtx", 8), ob.on("dtx", 32), ob.on("dtx", 64));
        o.empty_display_type = match ob.int("empty_drawtype") {
            1 => EmptyDisplay::Arrows,
            3 => EmptyDisplay::Circle,
            4 => EmptyDisplay::SingleArrow,
            5 => EmptyDisplay::Cube,
            6 => EmptyDisplay::Sphere,
            7 => EmptyDisplay::Cone,
            _ => EmptyDisplay::PlainAxes,
        };
        o.empty_display_size = ob.f("empty_drawsize").max(1e-3);
        if ob.on("transflag", 256) {
            o.instance_collection = self.name_at(ob, "dup_group");
        }
        if ob.on("transflag", 16 | 512) {
            self.lacks("copies its children to every vertex or face (instancing), which Genga cannot; use a Scatter modifier", name);
        }

        // ---- shape keys, modifiers, constraints, pose
        if let Some(key) = ob.to("data").and_then(|d| d.to("key")).filter(|_| matches!(o.data, ObjectData::Mesh(_))) {
            let blocks = key.list("block");
            let shown = ob.int("shapenr") - 1;
            for (i, b) in blocks.iter().enumerate().skip(1) {
                let v = if ob.on("shapeflag", 1) { (i as i64 == shown) as u8 as f32 } else if b.on("flag", 1) { 0.0 } else { b.f("curval") };
                o.shape_keys.insert(b.text("name"), v);
            }
        }
        self.modifiers(ob, name, &mut o);
        o.constraints = ob.list("constraints").iter().filter_map(|c| self.constraint(c, name, false)).collect();
        if matches!(o.data, ObjectData::Armature(_)) {
            let rest = ob.to("data").is_some_and(|d| d.on("flag", 1));
            if rest {
                self.lacks("an armature that shows its rest position; its pose was left out", name);
            }
            for p in ob.to("pose").map_or(vec![], |p| p.list("chanbase")) {
                let axis = p.vec3("rotAxis");
                let bone = p.text("name");
                if rest {
                    o.pose.bones.insert(bone, PoseBone { rotation_mode: rotation_mode(p.int("rotmode")), ..Default::default() });
                    continue;
                }
                let who = format!("{name}: {bone}");
                let b = PoseBone {
                    location: p.vec3("loc"),
                    rotation_mode: rotation_mode(p.int("rotmode")),
                    rotation_quaternion: quat(&p, "quat"),
                    rotation_euler: p.vec3("eul"),
                    rotation_axis_angle: [p.f("rotAngle"), axis.x, axis.y, axis.z],
                    scale: p.vec3("size"),
                    constraints: p.list("constraints").iter().filter_map(|c| self.constraint(c, &who, true)).collect(),
                    ik_stretch: p.f("ikstretch").clamp(0.0, 1.0),
                };
                if p.on("ikflag", 1 | 2 | 4 | 8 | 16 | 32) {
                    self.lacks("limits or locks for IK on a bone, which Genga does not have", &who);
                }
                o.pose.bones.insert(bone, b);
            }
        }
        if let Some(r) = ob.to("rigidbody_object") {
            let shape = [CollisionShape::Box, CollisionShape::Sphere, CollisionShape::Capsule, CollisionShape::Cylinder, CollisionShape::Cone, CollisionShape::ConvexHull, CollisionShape::Mesh];
            o.rigid_body = Some(RigidBody {
                kind: if r.int("type") == 1 { RigidBodyKind::Passive } else { RigidBodyKind::Active },
                mass: r.f("mass").max(1e-3),
                collision_shape: shape.get(r.int("shape") as usize).copied().unwrap_or(CollisionShape::ConvexHull),
                friction: r.f("friction"),
                restitution: r.f("restitution"),
                linear_damping: r.f("lin_damping"),
                angular_damping: r.f("ang_damping"),
                kinematic: r.on("flag", 1),
                enabled: !r.on("flag", 32),
                ..Default::default()
            });
        }
        if ob.to("soft").is_some() && ob.list("modifiers").iter().any(|m| m.sub("modifier").int("type") == 10) {
            self.lacks("a soft body, which Genga cannot", name);
        }
        for p in ob.list("particlesystem") {
            let hair = p.to("part").is_some_and(|p| p.int("type") == 2);
            self.lacks(if hair { "hair particles, which were left out" } else { "particles, which were left out" }, name);
        }
        o.props = data::custom(ob);
        // Genga's bones have no custom properties; the object keeps them as "bone.name"
        for p in ob.to("pose").map_or(vec![], |p| p.list("chanbase")) {
            if let Value::Object(m) = data::group(p.to("prop")) {
                o.props.extend(m.into_iter().filter(|(k, v)| !k.starts_with('_') && (v.is_number() || v.is_boolean() || v.is_string() || v.is_array())).map(|(k, v)| (format!("{}.{k}", p.text("name")), v)));
            }
        }
        *self.doc.object_mut(name).expect("added before") = o;
    }

    fn modifiers(&mut self, ob: &At<'a>, name: &str, o: &mut Object) {
        let groups: Vec<String> = match &o.data {
            ObjectData::Mesh(m) => self.doc.mesh(m).map(|m| m.vertex_groups.clone()).unwrap_or_default(),
            _ => vec![],
        };
        for m in ob.list("modifiers") {
            let head = m.sub("modifier");
            let n = head.int("type");
            let (viewport, render) = (head.on("mode", 1), head.on("mode", 2));
            let Some(ty) = modifier_type(n) else {
                if n == 57 && self.smooth_by_angle(&m, &head, ob, o) {
                    continue;
                }
                // a switched off one is not missed; particles are reported by themselves
                if (viewport || render) && !matches!(n, 19 | 10) {
                    let what = OTHER_MODIFIERS.iter().find(|m| m.0 == n).map_or(format!("unknown ({n})"), |m| m.1.to_string());
                    let group = m.to("node_group").map(|g| format!(" \"{}\"", id_name(&g))).unwrap_or_default();
                    self.lacks(format!("{what} modifier{group}, which Genga does not have"), name);
                }
                continue;
            };
            let mut v = fields::read(&format!("MOD_{ty}"), &m);
            let mut kind = ty;
            let object = |i: &Self, f: &str| json!(i.name_at(&m, f));
            for f in ["defgrp_name", "vgroup_name", "vgroup"] {
                if m.has(f) && !m.text(f).is_empty() {
                    v.insert("vertex_group".into(), json!(m.text(f)));
                }
            }
            let axes = |v: &serde_json::Map<String, Value>| json!([at(&v, "use_x"), at(&v, "use_y"), at(&v, "use_z")]);
            let mut note: Option<&str> = None;
            match ty {
                "MIRROR" => {
                    v.insert("mirror_object".into(), object(self, "mirror_ob"));
                    if at(&v, "merge_threshold").as_f64() == Some(0.0) {
                        v.insert("use_mirror_merge".into(), json!(false));
                    }
                }
                "ARRAY" => {
                    v.insert("curve".into(), object(self, "curve_ob"));
                    v.insert("offset_object".into(), object(self, "offset_ob"));
                    if m.address("start_cap") != 0 || m.address("end_cap") != 0 {
                        note = Some("an Array modifier with caps; the caps were left out");
                    }
                }
                "BOOLEAN" => {
                    v.insert("object".into(), object(self, "object"));
                    if at(&v, "operand_type") == "COLLECTION" {
                        note = Some("a Boolean modifier with a collection, which Genga cannot: use one modifier per object");
                    }
                }
                "ARMATURE" => _ = v.insert("object".into(), object(self, "object")),
                "CURVE" => {
                    v.insert("object".into(), object(self, "object"));
                    let axis = at(&v, "deform_axis").as_str().unwrap_or("POS_X").to_string();
                    if axis.starts_with("NEG") {
                        note = Some("a Curve modifier along a negative axis; Genga uses the positive one");
                    }
                    v.insert("deform_axis".into(), json!(axis[4..].to_string()));
                    v.insert("vertex_group".into(), json!(m.text("name")));
                }
                "SIMPLE_DEFORM" => _ = v.insert("origin".into(), object(self, "origin")),
                "SHRINKWRAP" => {
                    v.insert("target".into(), object(self, "target"));
                    if at(&v, "wrap_method") == "TARGET_PROJECT" {
                        v.insert("wrap_method".into(), json!("NEAREST_SURFACEPOINT"));
                    }
                }
                "SMOOTH" => {
                    let a = axes(&v);
                    v.insert("use_axis".into(), a);
                }
                "EDGE_SPLIT" if at(&v, "use_edge_angle") == false => _ = v.insert("split_angle".into(), json!(std::f32::consts::PI)),
                "SCREW" => {
                    // pictures use the finer steps
                    let steps = at(&v, "steps").as_i64().max(at(&v, "render_steps").as_i64());
                    v.insert("steps".into(), json!(steps));
                }
                "BEVEL" if !matches!(v.get("offset_type").and_then(|t| t.as_str()), None | Some("OFFSET" | "WIDTH")) => note = Some("a Bevel modifier whose width is not an offset; the width may differ"),
                "REMESH" if at(&v, "mode") != "VOXEL" => {
                    self.lacks("a Remesh modifier that is not of the voxel kind; it was left out", name);
                    continue;
                }
                "MULTIRES" => {
                    kind = "SUBSURF";
                    v.insert("levels".into(), json!(m.int("lvl").clamp(0, 6)));
                    v.insert("render_levels".into(), json!(m.int("renderlvl").clamp(0, 6)));
                    note = Some("sculpted detail (Multiresolution), which was left out; bake it to a normal or displacement map, or apply the modifier in Blender");
                }
                "SUBSURF" => {
                    // values up to 11 are legal but would never finish
                    for k in ["levels", "render_levels"] {
                        let l = at(&v, k).as_i64().unwrap_or(1).clamp(0, 6);
                        v.insert(k.into(), json!(l));
                    }
                }
                "OCEAN" => _ = v.insert("seed".into(), json!(m.int("seed").max(0))),
                "SOLIDIFY" if v.get("solidify_mode").is_some_and(|m| m == "NON_MANIFOLD") => note = Some("a Solidify modifier in \"complex\" mode; Genga uses the simple one"),
                "MASK" if at(&v, "mode") != "VERTEX_GROUP" => note = Some("a Mask modifier by bones, which Genga cannot"),
                "DISPLACE" => {
                    v.insert("texture".into(), self.texture(&m, name));
                    if at(&v, "direction") == "RGB_TO_XYZ" {
                        v.insert("direction".into(), json!("RGB"));
                    }
                }
                "CLOTH" => {
                    v.extend(fields::read("CLS", &m));
                    v.extend(fields::read("CLC", &m));
                    if let Some(s) = m.to("sim_parms") {
                        let group = groups.get((s.int("vgroup_mass") - 1).max(-1) as usize).cloned().unwrap_or_default();
                        v.insert("pin_group".into(), json!(group));
                        v.insert("pressure".into(), json!(if at(&v, "use_pressure") == true { s.f("uniform_pressure_force") } else { 0.0 }));
                        v.insert("collision_distance".into(), at(&v, "distance_min").clone());
                        v.insert("damping".into(), json!(s.f("tension_damp")));
                    }
                    if let Some(c) = m.to("point_cache") {
                        v.insert("frame_start".into(), json!(c.int("startframe")));
                    }
                }
                _ => {}
            }
            if v.get("invert_vertex_group").is_some_and(|i| *i == true) && !at(&v, "vertex_group").is_null() && !matches!(ty, "MASK") {
                note = Some("a modifier with an inverted vertex group, which Genga only has for Mask");
            }
            if let Some(n) = note.filter(|_| viewport || render) {
                self.lacks(n, name);
            }
            let Some(kind) = fill::<ModifierKind>(kind, v) else { continue };
            let label = unique_name(&head.text("name"), |n| o.modifiers.iter().any(|m| m.name == n));
            o.modifiers.push(Modifier { name: label, show_viewport: viewport, show_render: render, kind });
        }
        // up to 4.0 smoothing by angle was a switch of the mesh that worked on the final shape
        if let Some(d) = ob.to("data").filter(|d| self.f.version < 401 && d.kind() == "Mesh" && d.on("flag", 32)) {
            if grows(ob) {
                o.modifiers.push(Modifier::new(ModifierKind::EdgeSplit { split_angle: d.f("smoothresh"), use_edge_sharp: true }));
            }
        }
    }

    /// The node group that Blender 4.1 and newer adds for "Shade Auto Smooth".
    fn smooth_by_angle(&mut self, m: &At<'a>, head: &At<'a>, ob: &At<'a>, o: &mut Object) -> bool {
        if !m.to("node_group").is_some_and(|g| id_name(&g).starts_with("Smooth by Angle")) {
            return false;
        }
        // the angle is input 1
        let old = data::group(m.sub("settings").to("properties"));
        let new = data::group(head.to("system_properties"));
        let v = [&old["Input_1"], &new["inputs"]["Input_1"]["value"], &new["inputs"]["Input_1"]].into_iter().find_map(|v| v.as_f64());
        let angle = v.unwrap_or(30f64.to_radians()) as f32;
        if !head.on("mode", 3) {
            return true;
        }
        match &o.data {
            ObjectData::Mesh(n) if !grows(ob) => {
                if let Ok(m) = self.doc.mesh_mut(n) {
                    mesh::sharpen(m, angle);
                }
            }
            _ => o.modifiers.push(Modifier { name: head.text("name"), show_viewport: head.on("mode", 1), show_render: head.on("mode", 2), kind: ModifierKind::EdgeSplit { split_angle: angle, use_edge_sharp: true } }),
        }
        true
    }

    /// An Armature constraint holds its owner the way bones hold a skin.
    fn armature_constraint(&mut self, c: &At<'a>, bone: bool) -> Option<Constraint> {
        let mut targets = vec![];
        for t in c.to("data")?.list("targets") {
            let (name, object) = (t.text("subtarget"), t.to("tar"));
            let mut open = object.and_then(|o| o.to("data")).map_or(vec![], |a| a.list("bonebase"));
            let mut rest = Mat4::IDENTITY;
            while let Some(b) = open.pop() {
                if b.text("name") == name {
                    rest = b.mat4("arm_mat");
                    break;
                }
                open.extend(b.list("childbase"));
            }
            // bones are seen from their armature, objects from the world
            let place = object.filter(|_| !bone).map_or(Mat4::IDENTITY, |o| {
                let mode = rotation_mode(o.int("rotmode"));
                let turn = if mode == RotationMode::Quaternion { quat(&o, "quat") } else { euler_to_quat(o.vec3("rot"), mode) };
                Mat4::from_scale_rotation_translation(o.vec3("size"), turn, o.vec3("loc"))
            });
            targets.push(WeightedTarget { target: self.name_at(&t, "tar"), subtarget: name, weight: t.f("weight"), inverse_matrix: (place * rest).inverse() });
        }
        let mut v = fields::read("CON_CHILD_OF", c);
        v.insert("name".into(), json!(c.text("name")));
        v.insert("target_space".into(), json!("WORLD"));
        v.insert("owner_space".into(), json!(if bone { "POSE" } else { "WORLD" }));
        v.insert("targets".into(), json!(targets));
        fill("ARMATURE", v)
    }

    fn constraint(&mut self, c: &At<'a>, who: &str, bone: bool) -> Option<Constraint> {
        let n = c.int("type");
        if n == 30 {
            return self.armature_constraint(c, bone);
        }
        let Some(ty) = CONSTRAINTS.iter().find(|t| t.0 == n).map(|t| t.1) else {
            if !c.on("flag", 512) && c.f("enforce") > 0.0 {
                let what = OTHER_CONSTRAINTS.iter().find(|m| m.0 == n).map_or("unknown", |m| m.1);
                self.lacks(format!("{what} constraint, which Genga does not have"), who);
            }
            return None;
        };
        let mut v = fields::read(&format!("CON_{ty}"), c);
        let d = c.to("data")?;
        v.insert("target".into(), json!(self.name_at(&d, "tar").or_else(|| self.name_at(&d, "target"))));
        v.insert("name".into(), json!(c.text("name")));
        let limit = |v: &serde_json::Map<String, Value>, end: &str| -> Value {
            ["x", "y", "z"].iter().map(|a| {
                let on = v.get(&format!("use_{end}_{a}")).or(v.get(&format!("use_limit_{a}"))).is_some_and(|b| *b == true);
                if on { at(v, &format!("{end}_{a}")).clone() } else { Value::Null }
            }).collect()
        };
        let mut note = None;
        match ty {
            "LIMIT_LOCATION" | "LIMIT_ROTATION" | "LIMIT_SCALE" => {
                let (min, max) = (limit(&v, "min"), limit(&v, "max"));
                v.insert("min".into(), min);
                v.insert("max".into(), max);
            }
            // files from before 2.83 only know this switch
            "COPY_ROTATION" if at(&v, "use_offset") == true && !d.has("mix_mode") => _ = v.insert("mix_mode".into(), json!("ADD")),
            "SHRINKWRAP" if at(&v, "shrinkwrap_type") == "PROJECT" => note = Some("a Shrinkwrap constraint that projects; Genga goes to the nearest point"),
            "CHILD_OF" => {
                v.insert("inverse_matrix".into(), json!(d.mat4("invmat")));
                if [&at(&v, "use_location_x"), &at(&v, "use_rotation_x"), &at(&v, "use_scale_x")].iter().any(|b| **b != true) {
                    note = Some("a Child Of constraint on some channels only; Genga uses all");
                }
            }
            "IK" => {
                v.insert("pole_target".into(), json!(self.name_at(&d, "poletar")));
                if d.int("type") != 0 {
                    note = Some("an IK constraint of the \"copy pose\" or \"distance\" kind; Genga reaches for the target");
                }
            }
            "FOLLOW_PATH" => {
                if at(&v, "use_fixed_location") != true {
                    // the place on the path comes from the curve's own clock
                    let path = d.to("tar").and_then(|t| t.to("data"));
                    let length = path.map_or(100.0, |p| p.f_or("pathlen", 100.0)).max(1.0);
                    let time = path.map_or(0.0, |p| p.f("ctime"));
                    v.insert("offset_factor".into(), json!(((time - at(&v, "offset").as_f64().unwrap_or(0.0) as f32) / length).clamp(0.0, 1.0)));
                }
            }
            "FLOOR" if at(&v, "floor_location") != "FLOOR_Z" => note = Some("a Floor constraint on another side than Z; Genga uses Z"),
            _ => {}
        }
        if !bone {
            // LOCAL for objects is what Genga calls local too; spaces of bones make no sense here
            for k in ["owner_space", "target_space"] {
                if at(&v, k) == "POSE" || at(&v, k) == "LOCAL_WITH_PARENT" {
                    v.insert(k.into(), json!("LOCAL"));
                }
            }
        }
        if at(&v, "owner_space") == "CUSTOM" || at(&v, "target_space") == "CUSTOM" {
            note = Some("a constraint in a custom space, which Genga does not have; it uses the world");
        }
        if let Some(n) = note.filter(|_| at(&v, "mute") != true) {
            self.lacks(n, who);
        }
        fill(ty, v)
    }

    pub fn armature(&mut self, a: &At<'a>) -> Armature {
        let mut out = Armature::default();
        let mut open: Vec<(At, Option<String>)> = a.list("bonebase").into_iter().rev().map(|b| (b, None)).collect();
        while let Some((b, parent)) = open.pop() {
            let name = b.text("name");
            if name.is_empty() || out.bones.contains_key(&name) {
                continue;
            }
            let flag = b.int("flag");
            let mut bone = Bone {
                head: b.vec3("arm_head"),
                tail: b.vec3("arm_tail"),
                use_connect: flag & 16 != 0 && parent.is_some(),
                use_deform: flag & 4096 == 0,
                hide: flag & 64 != 0,
                use_inherit_rotation: flag & 512 == 0,
                inherit_scale: serde_json::from_value(json!(["FULL", "FIX_SHEAR", "AVERAGE", "NONE", "NONE_LEGACY", "ALIGNED"].get(b.int("inherit_scale_mode") as usize))).unwrap_or_default(),
                parent,
                ..Default::default()
            };
            if bone.length() < 1e-6 {
                bone.tail = bone.head + vec3(0.0, 0.0, 1e-3);
            }
            bone.roll = bone.roll_for_z(b.mat4("arm_mat").z_axis.truncate());
            if b.int("segments") > 1 {
                self.lacks("bendy bones, which stay straight in Genga", &id_name(a));
            }
            open.extend(b.list("childbase").into_iter().rev().map(|c| (c, Some(name.clone()))));
            out.bones.insert(name, bone);
        }
        crate::human::name_bones(&mut out);
        out
    }
}
