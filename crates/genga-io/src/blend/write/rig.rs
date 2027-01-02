//! Objects with what hangs on them, and armatures.

use super::*;
use crate::blend::rig::{CONSTRAINTS, MODIFIERS};

fn mode_number(m: RotationMode) -> i32 {
    match m {
        RotationMode::Quaternion => 0,
        RotationMode::AxisAngle => -1,
        RotationMode::Xyz => 1,
        RotationMode::Xzy => 2,
        RotationMode::Yxz => 3,
        RotationMode::Yzx => 4,
        RotationMode::Zxy => 5,
        RotationMode::Zyx => 6,
    }
}
/// As Genga writes it to JSON, which is what `fields.txt` is about.
fn settings(v: &impl serde::Serialize) -> serde_json::Map<String, Value> {
    match serde_json::to_value(v) {
        Ok(Value::Object(m)) => m,
        _ => Default::default(),
    }
}

impl Write {
    pub fn object(&mut self, name: &str) {
        let ob = self.doc.objects[name].clone();
        let mut r = self.start(Kind::Object, name, "Object", "OB");
        let (number, kind) = match &ob.data {
            ObjectData::Empty => (0, None),
            ObjectData::Mesh(_) => (1, Some(Kind::Mesh)),
            ObjectData::Curve(_) => (2, Some(Kind::Curve)),
            ObjectData::Font(_) => (4, Some(Kind::Text)),
            ObjectData::Light(_) => (10, Some(Kind::Light)),
            ObjectData::Camera(_) => (11, Some(Kind::Camera)),
            ObjectData::Armature(_) => (25, Some(Kind::Armature)),
        };
        r.set("type", number);
        if let (Some(k), Some(n)) = (kind, ob.data.name()) {
            r.set("data", self.to(k, n));
        }

        // ---- place
        let q = ob.rotation_quaternion;
        let a = ob.rotation_axis_angle;
        r.set("loc", ob.location).set("size", ob.scale).set("rot", ob.rotation_euler).set("quat", [q.w, q.x, q.y, q.z]);
        r.set("rotAngle", a[0]).set("rotAxis", [a[1], a[2], a[3]]).set("rotmode", mode_number(ob.rotation_mode));
        r.set("parent", self.to_some(Kind::Object, &ob.parent)).set("parentinv", ob.matrix_parent_inverse);
        if let (Some(b), Some(_)) = (&ob.parent_bone, &ob.parent) {
            r.set("partype", 7).set("parsubstr", b.as_str());
        }

        // ---- materials: a slot with a material of its own, or the one of the data
        let count = match &ob.data {
            ObjectData::Mesh(n) => self.doc.meshes.get(n).map_or(0, |m| m.materials.len()),
            ObjectData::Curve(n) => self.doc.curves.get(n).map_or(0, |m| m.materials.len()),
            ObjectData::Font(n) => self.doc.texts.get(n).map_or(0, |m| m.materials.len()),
            _ => 0,
        };
        if count.max(ob.materials.len()) > 0 && ob.data.is_geometry() {
            let mut all = ob.materials.clone();
            all.resize(count.max(all.len()), None);
            let slots = self.slots(&all);
            let bits = self.o.raw(&all.iter().map(|m| m.is_some() as u8).collect::<Vec<_>>());
            r.set("mat", slots).set("matbits", bits).set("totcol", all.len()).set("actcol", 1);
        }

        // ---- how it shows; the camera never sees a light in Genga
        let hidden = [(1, ob.hide_viewport), (2, ob.hide_select), (4, ob.hide_render), (8, !ob.visible_camera || matches!(ob.data, ObjectData::Light(_))), (16, !ob.visible_diffuse), (32, !ob.visible_glossy), (64, !ob.visible_transmission),
            (256, !ob.visible_shadow), (512, ob.is_holdout), (1024, ob.is_shadow_catcher)];
        r.set("restrictflag", hidden.iter().filter(|h| h.1).map(|h| h.0).sum::<i32>());
        r.set("col", ob.color).set("index", ob.pass_index);
        r.set("dt", match ob.display_type { DisplayType::Bounds => 1, DisplayType::Wire => 2, DisplayType::Solid => 3, DisplayType::Textured => 5 });
        r.set("dtx", (ob.show_name as i32) << 3 | (ob.show_wire as i32) << 5 | (ob.show_in_front as i32) << 6);
        r.set("empty_drawsize", ob.empty_display_size).set("empty_drawtype", match ob.empty_display_type {
            EmptyDisplay::Arrows => 1,
            EmptyDisplay::PlainAxes => 2,
            EmptyDisplay::Circle => 3,
            EmptyDisplay::SingleArrow => 4,
            EmptyDisplay::Cube => 5,
            EmptyDisplay::Sphere => 6,
            EmptyDisplay::Cone => 7,
        });
        if ob.instance_collection.is_some() {
            r.set("transflag", 256).set("dup_group", self.to_some(Kind::Collection, &ob.instance_collection));
        }

        // ---- modifiers, constraints, pose, physics
        let all: Vec<Rec> = ob.modifiers.iter().filter_map(|m| self.modifier(m)).collect();
        self.o.list(&mut r, "modifiers", all);
        let all: Vec<Rec> = ob.constraints.iter().filter_map(|c| self.constraint(c)).collect();
        self.o.list(&mut r, "constraints", all);
        if let ObjectData::Armature(n) = &ob.data {
            if let Some(a) = self.doc.armatures.get(n).cloned() {
                let pose = self.pose(&a, &ob.pose);
                r.set("pose", pose);
                if !a.springs.is_empty() {
                    self.lacks("hair and clothes that swing on springs, which stay still in Blender", name);
                }
                if ob.expressions.values().any(|v| *v != 0.0) {
                    self.lacks("facial expressions, which are only in Blender as separate shape keys", name);
                }
            }
        }
        if let Some(b) = &ob.rigid_body {
            let mut x = self.o.rec("RigidBodyOb");
            x.set("type", b.kind as i32).set("shape", b.collision_shape as i32).set("mass", b.mass).set("friction", b.friction).set("restitution", b.restitution);
            x.set("lin_damping", b.linear_damping).set("ang_damping", b.angular_damping).set("flag", b.kinematic as i32 | (!b.enabled as i32) << 5);
            let x = self.o.put(&x);
            r.set("rigidbody_object", x);
        }
        self.props(&mut r, &ob.props);
        let a = self.anim(Kind::Object, name, anim::Side::Own);
        r.set("adt", a);
        self.o.id(b"OB", &r);
    }

    fn modifier(&mut self, m: &Modifier) -> Option<Rec> {
        let kind = m.kind.type_name();
        let number = MODIFIERS.iter().find(|t| t.1 == kind)?.0;
        let structure = match kind {
            "SUBSURF" => "Subsurf", "MIRROR" => "Mirror", "ARRAY" => "Array", "SOLIDIFY" => "Solidify", "BEVEL" => "Bevel", "BOOLEAN" => "Boolean", "DECIMATE" => "Decimate",
            "REMESH" => "Remesh", "TRIANGULATE" => "Triangulate", "WELD" => "Weld", "WIREFRAME" => "Wireframe", "SCREW" => "Screw", "BUILD" => "Build", "MASK" => "Mask",
            "EDGE_SPLIT" => "EdgeSplit", "ARMATURE" => "Armature", "DISPLACE" => "Displace", "SIMPLE_DEFORM" => "SimpleDeform", "SMOOTH" => "Smooth", "CAST" => "Cast",
            "WAVE" => "Wave", "SHRINKWRAP" => "Shrinkwrap", "CURVE" => "Curve",
            _ => return None,
        };
        let mut r = self.o.rec(&format!("{structure}ModifierData"));
        let mut v = settings(&m.kind);
        r.set("modifier.type", number).set("modifier.name", m.name.as_str()).set("modifier.mode", m.show_viewport as i32 | (m.show_render as i32) << 1);
        for f in ["defgrp_name", "vgroup_name", "vgroup"] {
            if let Some(g) = v.get("vertex_group").and_then(|g| g.as_str()).filter(|_| r.has(f)) {
                r.set(f, g);
            }
        }
        let ends = |r: &mut Rec, w: &Self, all: &[(&str, &Option<String>)]| all.iter().for_each(|(f, n)| _ = r.set(f, w.to_some(Kind::Object, n)));
        use ModifierKind::*;
        match &m.kind {
            Mirror { mirror_object, .. } => {
                // a copy of the left arm belongs to the right arm
                r.bit("flag", 64, true);
                ends(&mut r, self, &[("mirror_ob", mirror_object)]);
            }
            Array { curve, offset_object, .. } => ends(&mut r, self, &[("curve_ob", curve), ("offset_ob", offset_object)]),
            Boolean { object, .. } | Armature { object, .. } => ends(&mut r, self, &[("object", object)]),
            Curve { object, vertex_group, .. } => {
                ends(&mut r, self, &[("object", object)]);
                r.set("name", vertex_group.as_str());
            }
            SimpleDeform { origin, deform_method, .. } => {
                ends(&mut r, self, &[("origin", origin)]);
                // both are the same number in the file
                v.remove(if matches!(deform_method, DeformMethod::Twist | DeformMethod::Bend) { "factor" } else { "angle" });
            }
            Shrinkwrap { target, .. } => ends(&mut r, self, &[("target", target)]),
            Smooth { use_axis, .. } => {
                for (i, k) in ["use_x", "use_y", "use_z"].iter().enumerate() {
                    v.insert(k.to_string(), json!(use_axis[i]));
                }
            }
            Cast { .. } => _ = r.set("flag", 2 | 4 | 8),
            Screw { steps, .. } => _ = v.insert("render_steps".into(), json!(steps)),
            EdgeSplit { .. } => _ = v.insert("use_edge_angle".into(), json!(true)),
            _ => {}
        }
        fields::write(&format!("MOD_{kind}"), &v, &mut r, "", None);
        Some(r)
    }

    fn constraint(&mut self, c: &Constraint) -> Option<Rec> {
        let mut v = settings(c);
        let kind = v.get("type")?.as_str()?.to_string();
        let armature = kind == "ARMATURE";
        let number = if armature { 30 } else { CONSTRAINTS.iter().find(|t| t.1 == kind)?.0 };
        let structure = match &*kind {
            "COPY_LOCATION" => "LocateLike", "COPY_ROTATION" => "RotateLike", "COPY_SCALE" => "SizeLike", "COPY_TRANSFORMS" => "TransLike", "LIMIT_LOCATION" => "LocLimit",
            "LIMIT_ROTATION" => "RotLimit", "LIMIT_SCALE" => "SizeLimit", "LIMIT_DISTANCE" => "DistLimit", "TRACK_TO" => "TrackTo", "DAMPED_TRACK" => "DampTrack", "LOCKED_TRACK" => "LockTrack",
            "STRETCH_TO" => "StretchTo", "FOLLOW_PATH" => "FollowPath", "CHILD_OF" => "ChildOf", "IK" => "Kinematic", "FLOOR" => "MinMax", "SHRINKWRAP" => "Shrinkwrap", "ARMATURE" => "Armature",
            _ => return None,
        };
        let mut r = self.o.rec("bConstraint");
        let mut d = self.o.rec(&format!("b{structure}Constraint"));
        r.set("type", number).set("name", c.name.as_str()).set("data", d.address);
        for end in ["min", "max"] {
            let Some(all) = v.get(end).and_then(|v| v.as_array()).cloned() else { continue };
            for (a, x) in ["x", "y", "z"].iter().zip(all).filter(|x| !x.1.is_null()) {
                v.insert(format!("use_{end}_{a}"), json!(true));
                v.insert(format!("use_limit_{a}"), json!(true));
                v.insert(format!("{end}_{a}"), x);
            }
        }
        let ends = c.kind.targets();
        if let Some(t) = ends.first().filter(|_| !armature) {
            d.set(if d.has("tar") { "tar" } else { "target" }, self.to(Kind::Object, t.0));
        }
        match &c.kind {
            ConstraintKind::Ik { pole_target, .. } => _ = d.set("poletar", self.to_some(Kind::Object, pole_target)),
            ConstraintKind::FollowPath { .. } => _ = v.insert("use_fixed_location".into(), json!(true)),
            ConstraintKind::ChildOf { inverse_matrix, .. } => _ = d.set("invmat", *inverse_matrix),
            ConstraintKind::Armature { targets } => {
                let all = targets.iter().map(|t| {
                    let mut x = self.o.rec("bConstraintTarget");
                    x.set("tar", self.to_some(Kind::Object, &t.target)).set("subtarget", t.subtarget.as_str()).set("weight", t.weight);
                    x
                }).collect();
                self.o.list(&mut d, "targets", all);
            }
            _ => {}
        }
        fields::write(&format!("CON_{}", if armature { "CHILD_OF" } else { &kind }), &v, &mut r, "data", (!armature).then_some(&mut d));
        self.o.put(&d);
        Some(r)
    }

    /// The pose has a part for every bone.
    fn pose(&mut self, a: &Armature, pose: &Pose) -> To {
        let mut all: IndexMap<&String, Rec> = IndexMap::new();
        for n in a.bones.keys() {
            let b = pose.bones.get(n).cloned().unwrap_or_default();
            let mut r = self.o.rec("bPoseChannel");
            let (q, x) = (b.rotation_quaternion, b.rotation_axis_angle);
            r.set("name", n.as_str()).set("loc", b.location).set("size", b.scale).set("eul", b.rotation_euler).set("quat", [q.w, q.x, q.y, q.z]);
            r.set("rotAngle", x[0]).set("rotAxis", [x[1], x[2], x[3]]).set("rotmode", mode_number(b.rotation_mode)).set("ikstretch", b.ik_stretch);
            let hung: Vec<Rec> = b.constraints.iter().filter_map(|c| self.constraint(c)).collect();
            self.o.list(&mut r, "constraints", hung);
            all.insert(n, r);
        }
        for (n, b) in &a.bones {
            if let Some(p) = b.parent.as_ref().and_then(|p| all.get(p)).map(|p| p.address) {
                all[n].set("parent", p);
            }
        }
        let mut p = self.o.rec("bPose");
        // bones are matched with their armature again when it is opened
        p.set("flag", 1);
        self.o.list(&mut p, "chanbase", all.into_values().collect());
        self.o.put(&p)
    }

    pub fn armature(&mut self, name: &str) {
        let a = self.doc.armatures[name].clone();
        let mut r = self.start(Kind::Armature, name, "bArmature", "AR");
        let roots: Vec<String> = a.bones.iter().filter(|(_, b)| !b.parent.as_ref().is_some_and(|p| a.bones.contains_key(p))).map(|b| b.0.clone()).collect();
        self.bones(&a, &mut r, "bonebase", &roots, To(0), 0);
        let x = self.anim(Kind::Armature, name, anim::Side::Own);
        r.set("adt", x);
        self.o.id(b"AR", &r);
    }
    fn bones(&mut self, a: &Armature, owner: &mut Rec, field: &str, names: &[String], parent: To, depth: usize) {
        if depth > 250 {
            return;
        }
        let all = names.iter().map(|n| {
            let b = &a.bones[n];
            let mut r = self.o.rec("Bone");
            // a bone is measured from the end of its parent
            let (turn, from) = b.parent.as_ref().and_then(|p| a.bones.get(p)).map_or((Quat::IDENTITY, Vec3::ZERO), |p| (p.rest_rotation().inverse(), p.tail));
            r.set("name", n.as_str()).set("parent", parent).set("head", turn * (b.head - from)).set("tail", turn * (b.tail - from)).set("length", b.length());
            r.set("bone_mat", Mat3::from_quat(turn * b.rest_rotation())).set("arm_mat", b.rest_matrix()).set("arm_head", b.head).set("arm_tail", b.tail).set("arm_roll", b.roll).set("roll", b.roll);
            let joined = b.use_connect && b.parent.is_some();
            r.set("flag", (joined as i32) << 4 | (b.hide as i32) << 6 | (!b.use_inherit_rotation as i32) << 9 | (!b.use_deform as i32) << 12);
            r.set("inherit_scale_mode", match b.inherit_scale {
                InheritScale::Full => 0,
                InheritScale::FixShear => 1,
                InheritScale::Average => 2,
                InheritScale::None => 3,
                InheritScale::Aligned => 5,
            });
            let inner: Vec<String> = a.bones.iter().filter(|c| c.1.parent.as_ref() == Some(n)).map(|c| c.0.clone()).collect();
            let to = r.address;
            self.bones(a, &mut r, "childbase", &inner, to, depth + 1);
            r
        }).collect();
        self.o.list(owner, field, all);
    }
}
