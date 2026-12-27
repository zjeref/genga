//! Builds what one view shows: surfaces, wires, helpers, labels.

use super::{draw::*, gpu::*, nav::*, overlay::*, *};
use crate::theme;
use egui::Color32;
use genga_core::*;
use std::{collections::{HashMap, HashSet}, sync::Arc};

const POSE: Color32 = Color32::from_rgb(0x50, 0xc8, 0xff);
const POSE_ACTIVE: Color32 = Color32::from_rgb(0x8c, 0xff, 0xff);

fn srgb(c: f32) -> f32 {
    if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}
fn opaque(c: Color32) -> [f32; 4] {
    let c = rgba(c);
    [c[0], c[1], c[2], 1.0]
}
pub fn object_color(sel: &Selection, name: &str, plain: Color32) -> Color32 {
    if !sel.objects.contains(name) {
        plain
    } else if sel.active.as_deref() == Some(name) {
        theme::ACTIVE
    } else {
        theme::SELECTED
    }
}

impl Viewport {
    /// Everything a view shows now. `ppp` = pixels per point.
    pub(super) fn build(&mut self, app: &App, k: usize, ppp: f32, ctx: &egui::Context) -> (Frame3d, Overlay) {
        let p = self.prepared.clone().expect("evaluated before drawing");
        let doc = &app.session.doc;
        let sel = &doc.selection;
        let eye = self.views[k].eye.clone();
        let (style, ov) = (self.style.clone(), self.overlays.clone());
        let rendered = style.shading == Shading::Rendered;
        let edit = sel.mode != Mode::Object;
        let mut f = Frame3d { id: self.views[k].id, size: [(eye.area.width() * ppp).round().max(1.0) as u32, (eye.area.height() * ppp).round().max(1.0) as u32], ..Default::default() };
        let picture = self.views[k].picture.clone().filter(|_| rendered);
        let cx = DrawCx {
            eye: &eye,
            style: &style,
            overlays: &ov,
            selected: &sel.objects,
            active: sel.active.as_deref(),
            outline: ov.on && ov.outline && !edit,
            only: self.local.as_ref(),
            instead: &self.instead,
            paint: self.shows_colors(),
            picture: picture.is_some(),
            ctx,
        };
        meshes(&mut f, &p, &mut self.looks, &cx);
        let mut o = Overlay::default();
        if ov.on {
            self.cage(&mut f, app, &eye);
            self.helpers(&mut o, app, &p, &eye);
        }
        if ov.on && ov.extras {
            self.pictures(&mut f, app, &p, &eye);
        }
        if let Some(m) = &self.modal {
            m.overlay(self, app, &eye, &mut o);
        }
        f.layers = std::mem::take(&mut o.layers);
        f.view = self.uniform(app, &p, &eye, ppp, picture.is_some());
        f.picture = picture;
        (f, o)
    }

    fn uniform(&self, app: &App, p: &Prepared, eye: &Eye, ppp: f32, picture: bool) -> ViewUniform {
        let (style, ov) = (&self.style, &self.overlays);
        let doc = &app.session.doc;
        let mut u = ViewUniform::default();
        u.view = eye.view.to_cols_array_2d();
        u.proj = eye.proj.to_cols_array_2d();
        u.inv_vp = eye.inv_vp.to_cols_array_2d();
        u.inv_proj = eye.proj.inverse().to_cols_array_2d();
        u.cam = if eye.ortho { (-eye.forward()).extend(0.0) } else { eye.pos.extend(1.0) }.into();
        u.size = [(eye.area.width() * ppp).round(), (eye.area.height() * ppp).round(), ppp, 4.0];
        let back = rgba(theme::VIEW);
        (u.bg_top, u.bg_bottom) = (back, back);
        let shading = if style.shading == Shading::Rendered && !picture { Shading::Solid } else { style.shading };
        u.mode[0] = match shading {
            Shading::Solid if style.flat => 3,
            Shading::Solid => 0,
            Shading::Material => 1,
            Shading::Rendered => 2,
            Shading::Wire => 3,
        };
        let solid = matches!(shading, Shading::Solid | Shading::Material);
        u.mode[1] = (shading == Shading::Solid && style.object_outline) as u32;
        u.mode[3] = (ov.on && ov.face_orientation && shading != Shading::Rendered) as u32;
        let focus = eye.point_size(self.views[self.hot.min(self.views.len() - 1)].nav.target);
        if style.cavity && shading == Shading::Solid {
            (u.fx[0], u.fx[1]) = (style.ridge, style.valley);
        }
        if style.contact && solid {
            (u.fx[2], u.fx[3]) = (0.55, (focus * 45.0).max(1e-5));
        }
        let sun = vec3(-0.55, -0.45, 0.7).normalize();
        if style.shadow && shading == Shading::Solid && !p.bounds.is_empty() {
            let (m, off) = shadow_view(sun, &p.bounds);
            u.shadow = m.to_cols_array_2d();
            u.fx2[0] = 0.5;
            u.sun = sun.extend(off).into();
        }
        u.fx2[1] = if style.xray && shading != Shading::Wire { style.xray_alpha } else { 1.0 };
        u.fx2[2] = 0.0012;
        u.fx2[3] = if ov.on && ov.outline && doc.selection.mode == Mode::Object && shading != Shading::Wire { (1.4 * ppp).max(1.0) } else { 0.0 };
        (u.select_line, u.active_line) = (opaque(theme::SELECTED), opaque(theme::ACTIVE));
        // the floor, or the plane a side view looks at
        let side = self.views.iter().find(|v| v.id == self.building).and_then(|v| v.nav.side()).filter(|_| eye.ortho && eye.frame.is_none());
        let axis = |on: bool, c: Color32| if on { let c = rgba(c); [c[0], c[1], c[2], 0.75] } else { [0.0; 4] };
        let (x, y, z) = (axis(ov.axis_x, theme::AXIS_X), axis(ov.axis_y, theme::AXIS_Y), axis(ov.axis_z, theme::AXIS_Z));
        let any = ov.on && (ov.floor || ov.axis_x || ov.axis_y);
        let (n, a, b, ca, cb) = match side {
            Some(Side::Front | Side::Back) => (Vec3::Y, Vec3::X, Vec3::Z, x, z),
            Some(Side::Left | Side::Right) => (Vec3::X, Vec3::Y, Vec3::Z, y, z),
            _ => (Vec3::Z, Vec3::X, Vec3::Y, x, y),
        };
        u.mode[2] = if !any { 0 } else if side.is_some() { 2 } else { 1 };
        u.grid_n = n.extend(0.0).into();
        u.grid_u = a.extend(0.001).into();
        u.grid_v = b.extend(0.0).into();
        u.grid_line = [0.33, 0.33, 0.33, if ov.floor { 0.75 } else { 0.0 }];
        (u.axis_u, u.axis_v) = (ca, cb);
        if shading == Shading::Material {
            let own = style.scene_world;
            if let Some(c) = p.scene.world.as_ref().filter(|_| own).and_then(|w| world_color(w)) {
                u.world = [c[0], c[1], c[2], 1.0];
                u.count[1] = 1;
                let s = [srgb(c[0].min(1.0)), srgb(c[1].min(1.0)), srgb(c[2].min(1.0)), 1.0];
                (u.bg_top, u.bg_bottom) = (s, s);
            }
            if style.scene_lights {
                let l = scene_lights(&p.scene, self.views[0].nav.target);
                u.count[0] = l.len() as u32;
                l.into_iter().enumerate().for_each(|(i, l)| u.lights[i] = l);
            }
        }
        u
    }

    /// The mesh being edited: its edges, points and selected faces.
    fn cage(&mut self, f: &mut Frame3d, app: &App, _eye: &Eye) {
        let doc = &app.session.doc;
        let Some((name, mesh)) = edited(doc) else { return };
        if doc.selection.mode != Mode::Edit {
            return;
        }
        let Some(m) = self.world_of(name) else { return };
        let mesh = self.visible_part(mesh);
        let [vm, em, fm] = doc.scene.tool.mesh_select_mode;
        let xray = self.style.xray || self.style.shading == Shading::Wire;
        let orange = opaque(Color32::from_rgb(0xff, 0x8d, 0x1a));
        let mut push = |base: [f32; 4], emit: [f32; 4], mat: [u8; 4]| {
            let mut i = Inst::new(&m).color(base).emit(emit);
            i.mat = mat;
            f.instances.push(i);
            f.instances.len() as u32 - 1
        };
        let faces = push([1.0, 0.55, 0.1, if fm { 0.26 } else { 0.2 }], [0.0; 4], [2, 0, 0, 0]);
        let edges = push([0.0, 0.0, 0.0, if em || vm { 0.85 } else { 0.6 }], orange, [4, if vm { 255 } else { 0 }, 0, 0]);
        let picked = push(if em { [1.0, 0.72, 0.35, 1.0] } else { orange }, orange, [6, 0, 0, 0]);
        let dots = push([0.0, 0.0, 0.0, 1.0], orange, [8, 0, 14, 0]);
        let active = match self.active_part {
            Some((Domain::Point, v)) if (v as usize) < mesh.vert_count() && mesh.vert_select.get(v as usize) == Some(&1) => v,
            _ => u32::MAX,
        };
        f.wires.push(WireDraw { mesh, edges: Some(edges), picked_edges: (em || fm).then_some(picked), dots: vm.then_some(dots), faces: Some(faces), count: 1, through: xray, active_vert: active });
    }

    /// Lights, cameras, empties, bones, curves and what tells about objects.
    fn helpers(&self, o: &mut Overlay, app: &App, p: &Prepared, eye: &Eye) {
        let doc = &app.session.doc;
        let (sel, ov) = (&doc.selection, &self.overlays);
        let scene = &p.scene;
        let size = (doc.scene.render.resolution_x, doc.scene.render.resolution_y);
        let through = eye.frame.is_some().then(|| doc.scene.camera_at(doc.scene.frame_current)).flatten();
        let black = Color32::from_black_alpha(235);
        for (name, e) in &scene.objects {
            if !e.visible || self.local.as_ref().is_some_and(|l| !l.contains(name)) || through == Some(name) {
                continue;
            }
            let Some(ob) = doc.objects.get(name) else { continue };
            let (m, at) = (&e.matrix_world, Vec3::from(e.matrix_world.translation));
            let picked = sel.objects.contains(name) && sel.mode == Mode::Object;
            let color = if sel.mode == Mode::Object { object_color(sel, name, black) } else { black };
            let who = || Some(Who::Object(name.clone()));
            if ov.extras {
                match &ob.data {
                    ObjectData::Light(l) => {
                        if let Ok(l) = doc.light(l) {
                            light(&mut o.pen(false, color, who()), eye, l, m);
                        }
                    }
                    ObjectData::Camera(c) => {
                        if let Ok(c) = doc.camera(c) {
                            camera(&mut o.pen(false, color, who()), eye, c, m, size, doc.scene.camera.as_deref() == Some(name), picked && ov.camera_limits);
                        }
                    }
                    ObjectData::Empty => {
                        if ob.instance_collection.is_none() || picked {
                            empty(&mut o.pen(false, color, who()), eye, ob, m);
                        }
                    }
                    ObjectData::Curve(c) if e.render_mesh.as_ref().is_none_or(|r| r.tri_count() == 0) => {
                        // a curve without thickness is a line
                        if let Ok(c) = doc.curve(c) {
                            let mut pen = o.pen(false, color, who());
                            pen.width = 1.5;
                            for s in &c.splines {
                                pen.strip(spline_points(s, 12).into_iter().map(|q| m.transform_point3(q)), false);
                            }
                        }
                    }
                    _ => {}
                }
                if let Some(ff) = &ob.force_field {
                    force(&mut o.pen(false, color, who()), eye, ff, m);
                }
            }
            if let (ObjectData::Armature(a), true) = (&ob.data, ov.bones) {
                if let Ok(a) = doc.armature(a) {
                    self.armature(o, eye, sel, name, ob, a, &e.bones, m);
                }
            }
            if ob.display_type == DisplayType::Bounds {
                if let Some(r) = &e.render_mesh {
                    box_lines(&mut o.pen(false, color, who()), &r.bounds, m);
                }
            }
            if ov.relations {
                if let Some(q) = ob.parent.as_ref().and_then(|q| scene.objects.get(q)).filter(|q| q.visible) {
                    let mut pen = o.pen(false, Color32::from_black_alpha(200), None);
                    (pen.dash, pen.width) = (3.0, 1.0);
                    pen.line(q.matrix_world.translation.into(), at);
                }
            }
            if ov.origins && (picked || ov.all_origins) && sel.mode == Mode::Object {
                o.pen(true, object_color(sel, name, Color32::from_gray(0xe0)), None).dot(at, 5.0, Color32::BLACK);
            }
            if ov.names || ob.show_name {
                o.pen(true, if picked { color } else { Color32::from_gray(0xd0) }, None).label(eye, at, format!("  {name}"), false);
            }
            if picked && ov.measures {
                if let Some(r) = &e.render_mesh {
                    dimensions(o, eye, &r.bounds, m);
                }
            }
        }
        if let (Mode::Edit, Some(n)) = (sel.mode, sel.active.as_ref()) {
            if let (Some(ObjectData::Curve(c)), Some(e)) = (doc.objects.get(n).map(|x| &x.data), scene.objects.get(n)) {
                if let Ok(c) = doc.curve(c) {
                    edit_curve(o, c, &e.matrix_world, &self.curve_picks);
                }
            }
            self.mesh_notes(o, app, eye);
        }
        if ov.axis_z && !eye.ortho {
            let far = eye.pos.length() * 4.0 + 100.0;
            o.pen(false, theme::AXIS_Z.gamma_multiply(0.75), None).line(Vec3::Z * -far, Vec3::Z * far);
        }
        if ov.paths {
            for (name, path) in &self.paths.lines {
                let c = object_color(sel, name, Color32::from_gray(0x90));
                let frame = doc.scene.frame_current;
                for w in path.windows(2) {
                    let past = w[0].0 < frame;
                    let mut pen = o.pen(true, if past { c.gamma_multiply(0.55) } else { c }, None);
                    pen.width = 1.6;
                    pen.line(w[0].1, w[1].1);
                }
                for (_, q, _) in path.iter().filter(|x| x.2) {
                    o.pen(true, theme::KEYED, None).dot(*q, 6.0, Color32::BLACK);
                }
            }
        }
        if ov.cursor && !matches!(sel.mode, Mode::Sculpt | Mode::VertexPaint | Mode::WeightPaint) {
            cursor(o, eye, doc.scene.cursor_location);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn armature(&self, o: &mut Overlay, eye: &Eye, sel: &Selection, name: &str, ob: &Object, a: &Armature, posed: &[Affine3A], m: &Affine3A) {
        let mode = if sel.active.as_deref() == Some(name) { sel.mode } else { Mode::Object };
        let (pose, edit) = (mode == Mode::Pose, mode == Mode::Edit);
        let front = ob.show_in_front || self.overlays.bones_in_front || pose || edit;
        let plain = object_color(sel, name, Color32::BLACK);
        for (i, (b, bone)) in a.bones.iter().enumerate() {
            if bone.hide {
                continue;
            }
            let local = if edit { bone.rest_matrix() } else { posed.get(i).map_or_else(|| bone.rest_matrix(), |x| Mat4::from(*x)) };
            let on = (pose || edit) && sel.bones.contains(b);
            let active = on && sel.active_bone.as_deref() == Some(b);
            let wire = match (on, active) {
                (true, true) if pose => POSE_ACTIVE,
                (true, false) if pose => POSE,
                (true, true) => theme::ACTIVE,
                (true, false) => theme::SELECTED,
                _ if mode == Mode::Object => plain,
                _ => Color32::BLACK,
            };
            let part = |k: u8| (edit && !on && self.bone_ends.contains(&(b.clone(), k))).then_some(theme::SELECTED);
            let look = bone_look(wire, on && pose, part(1), part(2));
            let who = if pose || edit { Who::Bone(name.into(), b.clone(), 0) } else { Who::Object(name.into()) };
            let mw = Mat4::from(*m) * local;
            overlay::bone(&mut o.pen(front, wire, Some(who)), eye, &mw, bone.length(), look, self.overlays.sticks);
            if edit {
                for (k, y) in [(1, 0.0), (2, bone.length())] {
                    let q = mw.transform_point3(vec3(0.0, y, 0.0));
                    o.who.push(Who::Bone(name.into(), b.clone(), k));
                    o.picks.push((q, q, o.who.len() as u32 - 1));
                }
            }
            if self.overlays.bone_names {
                let q = mw.transform_point3(vec3(0.0, bone.length() * 0.5, 0.0));
                o.pen(true, if on { Color32::WHITE } else { Color32::from_gray(0xc0) }, None).label(eye, q, format!("  {b}"), false);
            }
        }
    }

    /// Normals, lengths, angles and areas of what is selected in a mesh.
    fn mesh_notes(&self, o: &mut Overlay, app: &App, eye: &Eye) {
        let ov = &self.overlays;
        if !(ov.normals || ov.measures) {
            return;
        }
        let Some((name, mesh)) = edited(&app.session.doc) else { return };
        let Some(m) = self.world_of(name) else { return };
        let to = |q: Vec3| m.transform_point3(q);
        let blue = Color32::from_rgb(0x22, 0xdd, 0xdd);
        if ov.normals && mesh.face_count() < 100_000 {
            let mut pen = o.pen(false, blue, None);
            for i in 0..mesh.face_count() {
                let c = to(mesh.face_center(i));
                let n = (m.matrix3.inverse().transpose() * glam::Vec3A::from(mesh.face_normal_raw(i))).normalize_or_zero();
                pen.line(c, c + Vec3::from(n) * eye.point_size(c) * 16.0);
            }
        }
        if ov.measures {
            let picked = |b: &[u8], i: usize| b.get(i) == Some(&1);
            for i in (0..mesh.edge_count()).filter(|i| picked(&mesh.edge_select, *i)).take(200) {
                let [a, b] = mesh.edges[i].map(|v| to(mesh.positions[v as usize]));
                o.pen(true, Color32::WHITE, None).label(eye, (a + b) * 0.5, length_text((b - a).length()), true);
            }
            for i in (0..mesh.face_count()).filter(|i| picked(&mesh.face_select, *i)).take(200) {
                let v: Vec<Vec3> = mesh.face_verts(i).iter().map(|v| to(mesh.positions[*v as usize])).collect();
                let area = (1..v.len() - 1).map(|k| (v[k] - v[0]).cross(v[k + 1] - v[0])).sum::<Vec3>().length() * 0.5;
                o.pen(true, Color32::from_rgb(0x9c, 0xf0, 0x9c), None).label(eye, to(mesh.face_center(i)), format!("{} m²", number(area)), true);
            }
        }
    }

    /// Reference pictures: empties and cameras with a `reference_image` property.
    fn pictures(&mut self, f: &mut Frame3d, app: &App, p: &Prepared, eye: &Eye) {
        let doc = &app.session.doc;
        let far = p.size * 3.0 + 50.0 + eye.pos.length();
        let camera = doc.scene.camera_at(doc.scene.frame_current).filter(|_| eye.frame.is_some());
        for (name, e) in &p.scene.objects {
            let Some(ob) = doc.objects.get(name).filter(|x| e.visible && !x.props.is_empty()) else { continue };
            let Some(r) = ob.props.get("reference_image").and_then(|v| Reference::of(v)) else { continue };
            let Some(maps) = self.references.get(&p.scene, doc, &r.image) else { continue };
            let Some(pic) = &maps.base else { continue };
            let aspect = pic.height() as f32 / pic.width().max(1) as f32;
            let t = if let ObjectData::Camera(_) = ob.data {
                if camera != Some(name) {
                    continue;
                }
                let Some(c) = p.scene.camera.as_ref() else { continue };
                let h = c.camera.half_extent(doc.scene.render.resolution_x, doc.scene.render.resolution_y);
                let long = h.x.max(h.y) * 2.0;
                let (shift, d) = (vec2(c.camera.shift_x, c.camera.shift_y) * long, if r.front { eye.near * 1.5 } else { far });
                let k = if eye.ortho { 1.0 } else { d };
                // fit inside the picture of the camera
                let w = (h.x * 2.0).min(h.y * 2.0 / aspect) * r.scale;
                let c = eye.pos - eye.rot * Vec3::Z * d + eye.rot * vec3(shift.x, shift.y, 0.0) * k;
                Affine3A::from_scale_rotation_translation(vec3(w, w * aspect, 1.0) * k, eye.rot, c)
            } else {
                let long = ob.empty_display_size * r.scale;
                let s = if aspect > 1.0 { vec3(long / aspect, long, 1.0) } else { vec3(long, long * aspect, 1.0) };
                e.matrix_world * Affine3A::from_scale(s)
            };
            let mut i = Inst::new(&t).color([1.0, 1.0, 1.0, r.alpha]);
            // 4: no light
            i.mat = [0, 255, 4, 0];
            let first = f.instances.len() as u32;
            f.instances.push(i);
            f.glassy.insert(0, MeshDraw { mesh: self.references.plane(), slot: None, instances: first..first + 1, textures: Some(maps) });
        }
    }
}

/// Colour of a plain world; `None` for skies and pictures.
pub fn world_color(w: &World) -> Option<[f32; 3]> {
    let n = w.node_tree.nodes.iter().find(|n| n.1.kind == "ShaderNodeBackground")?;
    if w.node_tree.input_link(n.0, "Color").is_some() {
        return None;
    }
    let k = match n.1.inputs.get("Strength") {
        Some(SocketValue::Float(k)) => *k,
        _ => 1.0,
    };
    match n.1.inputs.get("Color") {
        Some(SocketValue::Color(c)) => Some([c[0] * k, c[1] * k, c[2] * k]),
        _ => None,
    }
}

fn bone_look(wire: Color32, lit: bool, head: Option<Color32>, tail: Option<Color32>) -> BoneLook {
    BoneLook { fill: if lit { Color32::from_rgb(0x9a, 0xb4, 0xc0) } else { Color32::from_gray(0xa8) }, wire, head, tail }
}

pub fn box_lines(pen: &mut Pen, b: &Aabb, m: &Affine3A) {
    if b.is_empty() {
        return;
    }
    let c = b.corners().map(|q| m.transform_point3(q));
    for i in 0..8usize {
        for bit in [1, 2, 4] {
            if i & bit == 0 {
                pen.line(c[i], c[i | bit]);
            }
        }
    }
}
/// Width, depth and height at the edges of the box nearest to the viewer.
fn dimensions(o: &mut Overlay, eye: &Eye, b: &Aabb, m: &Affine3A) {
    if b.is_empty() {
        return;
    }
    box_lines(&mut o.pen(false, Color32::from_white_alpha(70), None), b, m);
    let (lo, hi) = (b.min, b.max);
    for (axis, color) in [(0, theme::AXIS_X), (1, theme::AXIS_Y), (2, theme::AXIS_Z)] {
        let mut best: Option<(f32, Vec3, Vec3)> = None;
        for k in 0..4 {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let (mut a, mut c) = (lo, lo);
            a[u] = if k & 1 == 0 { lo[u] } else { hi[u] };
            a[v] = if k & 2 == 0 { lo[v] } else { hi[v] };
            (c[u], c[v]) = (a[u], a[v]);
            (a[axis], c[axis]) = (lo[axis], hi[axis]);
            let (a, c) = (m.transform_point3(a), m.transform_point3(c));
            // edges on the outline of the box read best: lowest on the screen for x, y; leftmost for z
            let Some(q) = eye.project((a + c) * 0.5) else { continue };
            let score = if axis == 2 { q.x } else { -q.y };
            if best.is_none_or(|b| score < b.0) {
                best = Some((score, a, c));
            }
        }
        if let Some((_, a, c)) = best {
            let mut pen = o.pen(true, color, None);
            pen.width = 1.6;
            pen.line(a, c);
            pen.label(eye, (a + c) * 0.5, length_text((c - a).length()), true);
        }
    }
}
/// 1.25 m, 3.2 cm, 4 mm
pub fn length_text(m: f32) -> String {
    let a = m.abs();
    if a >= 1000.0 {
        format!("{} km", number(m / 1000.0))
    } else if a >= 1.0 || a == 0.0 {
        format!("{} m", number(m))
    } else if a >= 0.01 {
        format!("{} cm", number(m * 100.0))
    } else {
        format!("{} mm", number(m * 1000.0))
    }
}
/// At most four digits after the point, no zeros at the end.
pub fn number(x: f32) -> String {
    let s = format!("{:.*}", if x.abs() >= 1000.0 { 1 } else { 3 }, x);
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
    if s == "-0" { "0".into() } else { s.into() }
}

/// The object being edited and its mesh.
pub fn edited(doc: &Doc) -> Option<(&str, &Arc<Mesh>)> {
    let n = doc.selection.active.as_deref()?;
    match &doc.objects.get(n)?.data {
        ObjectData::Mesh(m) => Some((n, doc.meshes.get(m)?)),
        _ => None,
    }
}

/// Picture shown on an empty or behind the view of a camera.
pub struct Reference {
    pub image: String,
    pub alpha: f32,
    pub scale: f32,
    pub front: bool,
}
impl Reference {
    pub fn of(v: &Value) -> Option<Reference> {
        let get = |k: &str, d: f64| v.get(k).and_then(|x| x.as_f64()).unwrap_or(d) as f32;
        Some(Reference {
            image: v.as_str().or_else(|| v.get("image")?.as_str())?.into(),
            alpha: get("alpha", 1.0).clamp(0.0, 1.0),
            scale: get("scale", 1.0),
            front: v.get("front").and_then(|x| x.as_bool()).unwrap_or(false),
        })
    }
}
/// Loaded reference pictures.
#[derive(Default)]
pub struct References {
    maps: HashMap<String, (usize, Option<Arc<MaterialMaps>>)>,
    plane: Option<Arc<RenderMesh>>,
}
impl References {
    fn get(&mut self, scene: &EvalScene, doc: &Doc, name: &str) -> Option<Arc<MaterialMaps>> {
        let img = doc.images.get(name)?;
        let id = Arc::as_ptr(img) as usize;
        if self.maps.get(name).is_none_or(|m| m.0 != id) {
            let got = load(img, &scene.base_dir).map(|p| Arc::new(MaterialMaps { base: Some(p.into()), ..Default::default() }));
            self.maps.insert(name.into(), (id, got));
        }
        self.maps.get(name)?.1.clone()
    }
    fn plane(&mut self) -> Arc<RenderMesh> {
        self.plane
            .get_or_insert_with(|| {
                let mut m = Primitive::Plane { size: 1.0 }.build();
                m.primitive = None;
                RenderMesh::from_mesh(&m).shared()
            })
            .clone()
    }
}

fn load(img: &Image, base: &std::path::Path) -> Option<image::RgbaImage> {
    let p = if img.packed.is_empty() { image::open(base.join(&img.filepath)) } else { image::load_from_memory(&img.packed) }.ok()?;
    let p = if p.width().max(p.height()) > 4096 { p.thumbnail(4096, 4096) } else { p };
    Some(p.to_rgba8())
}

/// Points and edges that belong to hidden faces go too: what H leaves of a mesh.
pub fn without_hidden(m: &Mesh) -> Option<Mesh> {
    let h = pick::Hidden::of(m);
    if h.verts.is_none() && h.edges.is_none() && h.faces.is_none() {
        return None;
    }
    // same vertices, so that numbers stay the same
    let mut faces: Vec<Vec<u32>> = vec![];
    let mut keep = Mesh { positions: m.positions.clone(), vert_select: m.vert_select.clone(), ..Default::default() };
    let (mut fs, mut material, mut smooth) = (vec![], vec![], vec![]);
    for f in 0..m.face_count() {
        if !h.face(f) {
            faces.push(m.face_verts(f).to_vec());
            fs.push(m.face_select.get(f).copied().unwrap_or(0));
            material.push(m.material_of(f));
            smooth.push(m.is_smooth(f) as u8);
        }
    }
    let shown: HashSet<[u32; 2]> = faces.iter().flat_map(|f| (0..f.len()).map(|i| [f[i].min(f[(i + 1) % f.len()]), f[i].max(f[(i + 1) % f.len()])])).collect();
    let loose: Vec<[u32; 2]> = (0..m.edge_count()).filter(|e| !h.edge(*e)).map(|e| m.edges[e]).filter(|e| !shown.contains(&[e[0].min(e[1]), e[0].max(e[1])])).collect();
    let built = Mesh::from_polygons(m.positions.to_vec(), &faces, &loose).ok()?;
    (keep.edges, keep.face_offsets, keep.corner_verts, keep.corner_edges) = (built.edges, built.face_offsets, built.corner_verts, built.corner_edges);
    let on: HashSet<[u32; 2]> = (0..m.edge_count()).filter(|e| m.edge_select.get(*e) == Some(&1)).map(|e| [m.edges[e][0].min(m.edges[e][1]), m.edges[e][0].max(m.edges[e][1])]).collect();
    keep.edge_select = keep.edges.iter().map(|e| on.contains(&[e[0].min(e[1]), e[0].max(e[1])]) as u8).collect::<Vec<_>>().into();
    (keep.face_select, keep.face_material, keep.face_smooth) = (fs.into(), material.into(), smooth.into());
    keep.materials = m.materials.clone();
    Some(keep)
}
