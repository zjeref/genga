//! Lights, cameras, curves, text, pictures and worlds.

use super::*;

/// File name of Genga's own font.
pub const BUILT_IN: &str = "genga-built-in.ttf";

impl Write {
    pub fn light(&mut self, name: &str) {
        let l = self.doc.lights[name].clone();
        let mut r = self.start(Kind::Light, name, "Lamp", "LA");
        let kind = match l.kind {
            LightKind::Point => 0,
            LightKind::Sun => 1,
            LightKind::Spot => 2,
            LightKind::Area => 4,
        };
        let shape = match l.shape {
            AreaShape::Square => 0,
            AreaShape::Rectangle => 1,
            AreaShape::Disk => 4,
            AreaShape::Ellipse => 5,
        };
        // temperature is newer than Blender 4.2, so it goes into the colour
        let c = l.effective_color();
        r.set("type", kind).set("r", c[0]).set("g", c[1]).set("b", c[2]).set("energy", l.energy * strength(l.kind)).set("energy_new", l.energy);
        r.set("radius", l.shadow_soft_size).set("sun_angle", l.angle).set("spotsize", l.spot_size).set("spotblend", l.spot_blend);
        r.set("area_shape", shape).set("area_size", l.size).set("area_sizey", l.size_y).bit("mode", 1, l.use_shadow);
        r.set("diff_fac", l.diffuse_factor).set("spec_fac", l.specular_factor);
        let a = self.anim(Kind::Light, name, anim::Side::Own);
        r.set("adt", a);
        self.o.id(b"LA", &r);
    }

    pub fn camera(&mut self, name: &str) {
        let c = self.doc.cameras[name].clone();
        let mut r = self.start(Kind::Camera, name, "Camera", "CA");
        r.set("type", c.kind as i32).set("lens", c.lens).set("sensor_x", c.sensor_width).set("sensor_y", c.sensor_height).set("sensor_fit", c.sensor_fit as i32);
        r.set("ortho_scale", c.ortho_scale).set("clipsta", c.clip_start).set("clipend", c.clip_end).set("shiftx", c.shift_x).set("shifty", c.shift_y);
        let d = &c.dof;
        r.set("dof.flag", d.use_dof).set("dof.focus_object", self.to_some(Kind::Object, &d.focus_object)).set("dof.focus_distance", d.focus_distance).set("dof.aperture_fstop", d.aperture_fstop);
        r.set("dof.aperture_blades", d.aperture_blades).set("dof.aperture_rotation", d.aperture_rotation).set("dof.aperture_ratio", d.aperture_ratio);
        if c.kind == CameraKind::Pano {
            self.props(&mut r, json!({ "cycles": { "panorama_type": 0 } }).as_object().unwrap());
        }
        let a = self.anim(Kind::Camera, name, anim::Side::Own);
        r.set("adt", a);
        self.o.id(b"CA", &r);
    }

    pub fn curve(&mut self, name: &str) {
        let c = self.doc.curves[name].clone();
        let mut r = self.start(Kind::Curve, name, "Curve", "CU");
        let flat = c.dimensions == CurveDimensions::TwoD;
        r.set("type", 2).bit("flag", 1, !flat).bit("flag", 6, flat).bit("flag", 16384, c.use_fill_caps);
        r.set("resolu", c.resolution_u).set("ext2", c.bevel_depth).set("bevresol", c.bevel_resolution).set("ext1", c.extrude).set("width", 1.0 + c.offset);
        r.set("bevobj", self.to_some(Kind::Object, &c.bevel_object)).set("taperobj", self.to_some(Kind::Object, &c.taper_object)).set("bevel_mode", c.bevel_object.is_some());
        r.set("bevfac1", c.bevel_factor_start).set("bevfac2", c.bevel_factor_end);
        let slots = self.slots(&c.materials);
        r.set("mat", slots).set("totcol", c.materials.len());
        let all = c.splines.iter().map(|s| {
            let mut n = self.o.rec("Nurb");
            let count = s.points.len();
            n.set("pntsu", count).set("resolu", c.resolution_u).set("orderu", s.order.clamp(2, 6)).set("flagu", s.use_cyclic as i32 | (s.use_endpoint as i32) << 1);
            if s.kind == SplineKind::Bezier {
                let handle = |h: HandleType| match h {
                    HandleType::Free => 0,
                    HandleType::Auto | HandleType::AutoClamped => 1,
                    HandleType::Vector => 2,
                    HandleType::Aligned => 3,
                };
                // Blender takes the handles as they are written, automatic ones too
                let points: Vec<Rec> = s.points.iter().zip(genga_geo::curve::handles(s)).map(|(p, h)| {
                    let mut b = self.o.rec("BezTriple");
                    let near = |own: Vec3, h: Vec3| if own.abs_diff_eq(h, 1e-5) { own } else { h };
                    b.set("vec", [near(p.handle_left, h.0), p.co, near(p.handle_right, h.1)].map(|v| v.to_array()).as_flattened());
                    b.set("h1", handle(p.handle_left_type)).set("h2", handle(p.handle_right_type)).set("radius", p.radius).set("alfa", p.tilt).set("ipo", 0);
                    b
                }).collect();
                let to = self.o.array(&points);
                n.set("type", 1).set("bezt", to);
            } else {
                let points: Vec<Rec> = s.points.iter().map(|p| {
                    let mut b = self.o.rec("BPoint");
                    b.set("vec", [p.co.x, p.co.y, p.co.z, p.weight]).set("radius", p.radius).set("alfa", p.tilt);
                    b
                }).collect();
                let to = self.o.array(&points);
                n.set("bp", to);
                if s.kind == SplineKind::Nurbs {
                    let knots = knots(count, s.order.clamp(2, 6) as usize, s.use_cyclic, s.use_endpoint);
                    let to = self.o.raw(bytemuck::cast_slice(&knots));
                    n.set("type", 4).set("knotsu", to);
                }
            }
            n
        }).collect();
        self.o.list(&mut r, "nurb", all);
        let a = self.anim(Kind::Curve, name, anim::Side::Own);
        r.set("adt", a);
        self.o.id(b"CU", &r);
    }

    pub fn text(&mut self, name: &str) {
        let t = self.doc.texts[name].clone();
        let file = genga_geo::text::font_file(&t);
        let mut r = self.start(Kind::Text, name, "Curve", "CU");
        let letters = t.body.chars().count();
        let body = self.o.text(&t.body);
        let info: Vec<Rec> = (0..=letters).map(|_| self.o.rec("CharInfo")).collect();
        let info = self.o.array(&info);
        let mut room = self.o.rec("TextBox");
        room.set("w", t.width);
        let room = self.o.put(&room);
        r.set("type", 4).bit("flag", 1, false).bit("flag", 6, true).set("str", body).set("len", t.body.len()).set("len_wchar", letters).set("pos", letters).set("strinfo", info).set("tb", room);
        let grow = file.as_ref().map_or(1.0, |f| f.grow);
        r.set("fsize", t.size * grow).set("linedist", t.space_line / grow).set("spacing", t.space_character).set("wordspace", t.space_word).set("shear", t.shear);
        r.set("spacemode", t.align_x as i32).set("align_y", match t.align_y { AlignY::TopBaseline => 0, AlignY::Top => 1, AlignY::Center => 2, AlignY::Bottom => 4 });
        r.set("width", 1.0 + t.offset).set("ext1", t.extrude).set("ext2", t.bevel_depth).set("bevresol", t.bevel_resolution);
        let slots = self.slots(&t.materials);
        r.set("mat", slots).set("totcol", t.materials.len());
        let font = self.o.rec("VFont");
        if file.is_some() {
            for f in ["vfont", "vfontb", "vfonti", "vfontbi"] {
                r.set(f, font.address);
            }
        }
        let a = self.anim(Kind::Text, name, anim::Side::Own);
        r.set("adt", a);
        self.o.id(b"CU", &r);
        if let Some(f) = file {
            // the built-in one is told by its name when Genga reads the file again
            let file = t.font.clone().unwrap_or(format!("//{BUILT_IN}"));
            self.font(font, &f.data, name, &file);
        }
    }
    fn font(&mut self, mut r: Rec, data: &[u8], name: &str, file: &str) {
        let pack = self.packed(data);
        r.set("id.name", &format!("VFFont of {}", cut(name, 50))).set("name", file).set("packedfile", pack);
        self.o.id(b"VF", &r);
    }
    fn packed(&mut self, data: &[u8]) -> To {
        let bytes = self.o.raw(data);
        let mut p = self.o.rec("PackedFile");
        p.set("size", data.len()).set("data", bytes);
        self.o.put(&p)
    }

    pub fn image(&mut self, name: &str) {
        let i = self.doc.images[name].clone();
        let mut r = self.start(Kind::Image, name, "Image", "IM");
        r.set("colorspace_settings.name", match i.colorspace {
            ColorSpace::Srgb => "sRGB",
            ColorSpace::NonColor => "Non-Color",
            ColorSpace::Linear => "Linear Rec.709",
        });
        let mut tile = self.o.rec("ImageTile");
        let film = i.frame_duration > 1 || i.filepath.contains('#');
        if let Some(g) = &i.generated {
            for r in [&mut r, &mut tile] {
                r.set("gen_x", g.width).set("gen_y", g.height).set("gen_color", g.color).set("gen_type", g.uv_grid);
            }
            r.set("source", 4).set("type", 4);
        } else if film {
            let first = self.doc.resolve_path(&numbered(&i.filepath, i.frame_start));
            r.set("source", 2).set("name", &first.to_string_lossy().into_owned());
        } else {
            // one file holds everything
            let bytes = if i.packed.is_empty() { std::fs::read(self.doc.resolve_path(&i.filepath)).unwrap_or_default() } else { i.packed.to_vec() };
            let end = crate::image_kind(&bytes).unwrap_or("png");
            let file = if i.filepath.is_empty() || !i.packed.is_empty() { format!("//textures/{}.{end}", cut(name, 200)) } else { i.filepath.clone() };
            r.set("name", &file);
            if bytes.is_empty() {
                self.lacks("a picture whose file is missing", name);
            } else {
                let pack = self.packed(&bytes);
                let mut p = self.o.rec("ImagePackedFile");
                p.set("packedfile", pack).set("filepath", &file);
                self.o.list(&mut r, "packedfiles", vec![p]);
            }
        }
        self.o.list(&mut r, "tiles", vec![tile]);
        self.o.id(b"IM", &r);
    }

    pub fn world(&mut self, name: &str) {
        let w = self.doc.worlds[name].clone();
        let mut r = self.start(Kind::World, name, "World", "WO");
        r.set("miststa", w.mist_start).set("mistdist", w.mist_depth);
        if w.use_mist {
            self.lacks("mist, which is only a separate layer in Blender", name);
        }
        let tree = self.tree(&w.node_tree, r.address, Kind::World, name);
        let a = self.anim(Kind::World, name, anim::Side::Own);
        r.set("nodetree", tree).set("adt", a);
        self.o.id(b"WO", &r);
    }
}

/// Blender up to 4.4 makes an area light of the same number a little darker.
pub fn strength(kind: LightKind) -> f32 {
    if kind == LightKind::Area { 4.0 / std::f32::consts::PI } else { 1.0 }
}

/// "walk_####.png" -> "walk_0012.png"
fn numbered(path: &str, frame: i32) -> String {
    let Some(at) = path.find('#') else { return path.into() };
    let n = path[at..].bytes().take_while(|b| *b == b'#').count();
    format!("{}{frame:0n$}{}", &path[..at], &path[at + n..])
}

/// Where the pieces of a NURBS curve meet.
fn knots(points: usize, order: usize, cyclic: bool, ends: bool) -> Vec<f32> {
    let n = points + order + if cyclic { order - 1 } else { 0 };
    (0..n).map(|i| if ends && !cyclic { (i as i64 - order as i64 + 1).clamp(0, (points + 1).saturating_sub(order) as i64) as f32 } else { i as f32 }).collect()
}
