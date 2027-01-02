//! What objects are made of, except meshes and nodes: lights, cameras, curves, text, pictures; and
//! the settings of the scene.

use super::{file::*, *};

// ---------------------------------------------------------------- custom properties

/// A group of custom properties as JSON.
pub fn group(x: Option<At>) -> Value {
    fn one(p: &At, depth: usize) -> Value {
        let d = p.sub("data");
        let n = p.int("len").max(0) as usize;
        match p.int("type") {
            0 => json!(d.text_at("pointer")),
            1 => json!(d.int("val")),
            2 => json!(f32::from_bits(d.int("val") as u32)),
            5 => {
                let Some(b) = d.bytes_at("pointer") else { return json!([]) };
                match p.int("subtype") {
                    1 => b.chunks_exact(4).take(n).map(|c| json!(i32::from_le_bytes(c.try_into().unwrap()))).collect(),
                    8 => b.chunks_exact(8).take(n).map(|c| json!(f64::from_le_bytes(c.try_into().unwrap()))).collect(),
                    10 => b.iter().take(n).map(|c| json!(*c != 0)).collect(),
                    _ => b.chunks_exact(4).take(n).map(|c| json!(f32::from_le_bytes(c.try_into().unwrap()))).collect(),
                }
            }
            6 if depth < 12 => Value::Object(d.list("group").iter().map(|c| (c.text("name"), one(c, depth + 1))).collect()),
            8 => json!(f64::from_bits((d.int("val") as u32 as u64) | (d.int("val2") as u32 as u64) << 32)),
            9 if depth < 12 => d.all("pointer").iter().take(n).map(|c| one(c, depth + 1)).collect(),
            10 => json!(d.int("val") != 0),
            _ => Value::Null,
        }
    }
    x.map_or(Value::Null, |x| one(&x, 0))
}
/// One of the groups that Cycles and add-ons keep on a datablock.
pub fn props(x: &At, name: &str) -> Value {
    let id = x.try_sub("id").unwrap_or(*x);
    ["system_properties", "properties"].iter().map(|f| group(id.to(f))[name].take()).find(|v| !v.is_null()).unwrap_or_default()
}
/// The custom properties that somebody added by hand.
pub fn custom(x: &At) -> serde_json::Map<String, Value> {
    match group(x.sub("id").to("properties")) {
        Value::Object(m) => m.into_iter().filter(|(k, v)| !k.starts_with('_') && !v.is_null() && !v.is_object() && !v.as_array().is_some_and(|a| a.len() > 64 || a.iter().any(|v| v.is_object()))).collect(),
        _ => Default::default(),
    }
}

/// TGA files say nothing about what they are, so they are stored as PNG.
fn known(b: Vec<u8>, path: &str) -> Vec<u8> {
    if crate::image_kind(&b).is_some() || !path.to_lowercase().ends_with(".tga") {
        return b;
    }
    let read = || {
        let mut r = image::ImageReader::with_format(std::io::Cursor::new(&b), image::ImageFormat::Tga);
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(1 << 30);
        r.limits(limits);
        let mut out = std::io::Cursor::new(vec![]);
        r.decode().ok()?.write_to(&mut out, image::ImageFormat::Png).ok()?;
        Some(out.into_inner())
    };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(read)).ok().flatten().unwrap_or(b)
}

impl<'a> Import<'a> {
    pub fn object_data(&mut self, ob: &At<'a>, name: &str) -> ObjectData {
        let address = ob.address("data");
        let Some((code, d)) = self.f.datablock(address) else { return ObjectData::Empty };
        let known = self.names.get(&address).cloned();
        let label = id_name(&d);
        match (ob.int("type"), &code) {
            (1, b"ME") => match self.mesh(address, ob) {
                Some(n) => return ObjectData::Mesh(n),
                None => return ObjectData::Empty,
            },
            (4, b"CU") => {
                let n = known.unwrap_or_else(|| {
                    let t = self.text(&d);
                    self.doc.add_text(&label, t)
                });
                self.names.insert(address, n.clone());
                return ObjectData::Font(n);
            }
            (2, b"CU") => {
                let n = known.unwrap_or_else(|| {
                    let c = self.curve(&d);
                    self.doc.add_curve(&label, c)
                });
                self.names.insert(address, n.clone());
                return ObjectData::Curve(n);
            }
            (10, b"LA") => {
                let n = known.unwrap_or_else(|| {
                    let l = self.light(&d, name);
                    self.doc.add_light(&label, l)
                });
                self.names.insert(address, n.clone());
                return ObjectData::Light(n);
            }
            (11, b"CA") => {
                let n = known.unwrap_or_else(|| {
                    let c = self.camera(&d);
                    self.doc.add_camera(&label, c)
                });
                self.names.insert(address, n.clone());
                return ObjectData::Camera(n);
            }
            (25, b"AR") => {
                let n = known.unwrap_or_else(|| {
                    let a = self.armature(&d);
                    self.doc.add_armature(&label, a)
                });
                self.names.insert(address, n.clone());
                return ObjectData::Armature(n);
            }
            _ => {}
        }
        if &code == b"ID" {
            self.lacks("linked from another file, so its shape is missing", name);
            return ObjectData::Empty;
        }
        let what = match ob.int("type") {
            0 => "", // an image to look at
            3 => "a NURBS surface",
            5 => "metaballs",
            12 => "a speaker",
            13 => "a light probe",
            22 => "a lattice",
            26 | 30 => "a grease pencil drawing",
            27 => "hair curves",
            28 => "a point cloud",
            29 => "a volume",
            _ => "a kind of object that Genga does not know",
        };
        if matches!(ob.int("type"), 3 | 5) {
            self.lacks(format!("{what}, which came in as an empty: convert it to a mesh in Blender first"), name);
        } else if !matches!(ob.int("type"), 0 | 12 | 13) {
            self.lacks(format!("{what}, which came in as an empty"), name);
        }
        ObjectData::Empty
    }

    /// The material of every slot.
    pub fn slots(&mut self, x: &At<'a>) -> Vec<Option<String>> {
        let n = x.int("totcol").clamp(0, 32767) as usize;
        let list: Vec<u64> = x.array_addresses("mat").into_iter().take(n).collect();
        list.into_iter().map(|a| self.material(a)).collect()
    }

    fn light(&mut self, l: &At<'a>, who: &str) -> Light {
        let kind = match l.int("type") {
            1 => LightKind::Sun,
            2 => LightKind::Spot,
            4 => LightKind::Area,
            _ => LightKind::Point,
        };
        let size = l.f("area_size");
        // from 5.0 on an area light of the same number is a little brighter
        let change = if kind == LightKind::Area && !l.has("energy_new") { std::f32::consts::FRAC_PI_4 } else { 1.0 };
        let mut out = Light {
            color: l.floats::<4>("r").first().map(|r| [*r, l.f("g"), l.f("b")]).unwrap(),
            energy: l.f_or("energy_new", l.f("energy")) * l.f("exposure").clamp(-32.0, 32.0).exp2() * change,
            use_temperature: l.on("mode", 16777216),
            temperature: l.f_or("temperature", 6500.0),
            // before 2.81 the radius of a point light was in the size of area lights
            shadow_soft_size: l.f_or("radius", size).max(0.0),
            angle: l.f("sun_angle"),
            spot_size: l.f("spotsize"),
            spot_blend: l.f("spotblend"),
            shape: match l.int("area_shape") {
                1 => AreaShape::Rectangle,
                4 => AreaShape::Disk,
                5 => AreaShape::Ellipse,
                _ => AreaShape::Square,
            },
            size,
            size_y: l.f("area_sizey"),
            use_shadow: l.on("mode", 1),
            diffuse_factor: l.f_or("diff_fac", 1.0),
            specular_factor: l.f_or("spec_fac", 1.0),
            ..Light::new(kind)
        };
        if l.int("use_nodes") != 0 {
            let (color, strength, kelvin, more) = l.to("nodetree").map_or(([1.0; 3], 1.0, None, false), |t| nodes::emission(&t));
            out.energy *= strength;
            (0..3).for_each(|i| out.color[i] *= color[i]);
            if let Some(k) = kelvin {
                (out.use_temperature, out.temperature) = (true, k);
            }
            if more {
                self.lacks("a light with a pattern made of nodes (gobo, IES), which Genga's lights do not have", who);
            }
        }
        out
    }

    fn camera(&mut self, c: &At<'a>) -> Camera {
        let d = c.sub("dof");
        let mut out = Camera {
            kind: match c.int("type") {
                1 => CameraKind::Ortho,
                2 => CameraKind::Pano,
                _ => CameraKind::Persp,
            },
            lens: c.f_or("lens", 50.0).max(0.1),
            sensor_width: c.f_or("sensor_x", 36.0).max(0.1),
            sensor_height: c.f_or("sensor_y", 24.0).max(0.1),
            sensor_fit: match c.int("sensor_fit") {
                1 => SensorFit::Horizontal,
                2 => SensorFit::Vertical,
                _ => SensorFit::Auto,
            },
            ortho_scale: c.f("ortho_scale").max(1e-4),
            clip_start: c.f("clipsta").max(1e-6),
            clip_end: c.f("clipend").max(1e-3),
            shift_x: c.f("shiftx"),
            shift_y: c.f("shifty"),
            dof: Dof {
                use_dof: d.on("flag", 1),
                focus_object: self.name_at(&d, "focus_object"),
                focus_distance: d.f_or("focus_distance", 10.0),
                aperture_fstop: d.f_or("aperture_fstop", 2.8).max(0.01),
                aperture_blades: d.int("aperture_blades").clamp(0, 16) as u32,
                aperture_rotation: d.f("aperture_rotation"),
                aperture_ratio: d.f_or("aperture_ratio", 1.0),
            },
            ..Default::default()
        };
        if !c.has("dof") {
            // before 2.80 the size of the lens was a setting of Cycles, mostly as a radius
            let p = props(c, "cycles");
            let get = |k: &str| p[k].as_f64().map(|v| v as f32);
            let radius = get("aperture_size").unwrap_or(0.0);
            let by_stop = get("aperture_type") == Some(1.0);
            out.dof = Dof {
                use_dof: by_stop || radius > 0.0,
                focus_object: self.name_at(c, "dof_ob"),
                focus_distance: c.f_or("YF_dofdist", 0.0),
                aperture_fstop: if by_stop { get("aperture_fstop").unwrap_or(5.6) } else { out.lens * 1e-3 / (2.0 * radius.max(1e-6)) }.max(0.01),
                aperture_blades: get("aperture_blades").unwrap_or(0.0).clamp(0.0, 16.0) as u32,
                aperture_rotation: get("aperture_rotation").unwrap_or(0.0),
                aperture_ratio: get("aperture_ratio").unwrap_or(1.0),
            };
        }
        if out.kind == CameraKind::Pano && c.int("panorama_type") != 0 && props(c, "cycles")["panorama_type"].as_i64() != Some(0) && c.has("panorama_type") {
            self.lacks("a panoramic camera that is not equirectangular; Genga uses that projection", &id_name(c));
        }
        out
    }

    fn curve(&mut self, c: &At<'a>) -> Curve {
        let name = id_name(c);
        let fine = c.int("resolu_ren");
        let mut out = Curve {
            dimensions: if c.on("flag", 1) { CurveDimensions::ThreeD } else { CurveDimensions::TwoD },
            splines: vec![],
            resolution_u: (if fine > 0 { fine } else { c.int("resolu") }).clamp(1, 1024) as u32,
            bevel_depth: c.f("ext2"),
            bevel_resolution: c.int("bevresol").clamp(0, 32) as u32,
            bevel_object: self.name_at(c, "bevobj"),
            taper_object: self.name_at(c, "taperobj"),
            extrude: c.f("ext1"),
            offset: c.f_or("width", 1.0) - 1.0,
            use_fill_caps: c.on("flag", 16384),
            bevel_factor_start: c.f("bevfac1"),
            bevel_factor_end: c.f_or("bevfac2", 1.0),
            materials: self.slots(c),
            animation: Default::default(),
        };
        if out.bevel_object.is_some() {
            out.bevel_depth = 0.0;
        }
        if c.int("bevel_mode") == 2 {
            self.lacks("a curve with a custom bevel profile; Genga uses a round one", &name);
        }
        for n in c.list("nurb") {
            if n.int("pntsv") > 1 {
                self.lacks("a NURBS surface inside a curve, which was left out", &name);
                continue;
            }
            let count = n.int("pntsu").max(0) as usize;
            let kind = match n.int("type") & 7 {
                0 => SplineKind::Poly,
                1 => SplineKind::Bezier,
                _ => SplineKind::Nurbs,
            };
            let handle = |h: i64| match h {
                0 => HandleType::Free,
                2 => HandleType::Vector,
                3 => HandleType::Aligned,
                _ => HandleType::Auto,
            };
            let points: Vec<CurvePoint> = if kind == SplineKind::Bezier {
                n.all_as("bezt", "BezTriple").iter().take(count).map(|b| {
                    let v = b.floats::<9>("vec");
                    let at = |i: usize| vec3(v[i], v[i + 1], v[i + 2]);
                    CurvePoint { handle_left: at(0), co: at(3), handle_right: at(6), handle_left_type: handle(b.int("h1")), handle_right_type: handle(b.int("h2")), radius: b.f_or("radius", 1.0), tilt: b.f("tilt") + b.f("alfa"), weight: 1.0 }
                }).collect()
            } else {
                n.all_as("bp", "BPoint").iter().take(count).map(|b| {
                    let [x, y, z, w] = b.floats("vec");
                    let co = vec3(x, y, z);
                    CurvePoint { co, handle_left: co, handle_right: co, radius: b.f_or("radius", 1.0), tilt: b.f("tilt") + b.f("alfa"), weight: if w > 0.0 { w } else { 1.0 }, ..Default::default() }
                }).collect()
            };
            if !points.is_empty() {
                out.splines.push(Spline { kind, points, use_cyclic: n.on("flagu", 1), order: n.int("orderu").clamp(2, 6) as u32, use_endpoint: n.on("flagu", 2) });
            }
        }
        out
    }

    fn text(&mut self, c: &At<'a>) -> TextData {
        let font = c.to("vfont");
        let file = font.map(|f| if f.has("name") { f.text("name") } else { f.text("filepath") }).filter(|f| !f.is_empty() && f != "<builtin>");
        let ours = file.as_ref().is_some_and(|f| f.ends_with(super::write::data::BUILT_IN));
        let grow = if ours { genga_geo::text::font_file(&TextData::default()).map_or(1.0, |f| f.grow) } else { 1.0 };
        let file = file.filter(|_| !ours);
        let font = file.map(|f| match self.place(&f).filter(|p| p.is_file()) {
            Some(p) => p.to_string_lossy().into_owned(),
            None => {
                let last = f.replace('\\', "/").rsplit('/').next().unwrap_or("").to_string();
                self.warn(format!("the font \"{last}\" is not on this computer; the built-in one is used"));
                String::new()
            }
        }).filter(|f| !f.is_empty());
        if c.address("textoncurve") != 0 {
            self.lacks("text that follows a curve, which stays straight in Genga", &id_name(c));
        }
        TextData {
            body: c.text_at("str").chars().take(100_000).collect(),
            font,
            size: c.f_or("fsize", 1.0) / grow,
            align_x: match c.int("spacemode") {
                1 => AlignX::Center,
                2 => AlignX::Right,
                _ => AlignX::Left,
            },
            align_y: match c.int("align_y") {
                1 => AlignY::Top,
                2 => AlignY::Center,
                3 | 4 => AlignY::Bottom,
                _ => AlignY::TopBaseline,
            },
            space_character: c.f_or("spacing", 1.0),
            space_word: c.f_or("wordspace", 1.0),
            space_line: c.f_or("linedist", 1.0) * grow,
            shear: c.f("shear"),
            offset: c.f_or("width", 1.0) - 1.0,
            extrude: c.f("ext1"),
            bevel_depth: c.f("ext2"),
            bevel_resolution: c.int("bevresol").clamp(0, 32) as u32,
            width: c.all("tb").first().map_or(0.0, |b| b.f("w")),
            materials: self.slots(c),
            ..Default::default()
        }
    }

    /// Where a path of the file is on this computer: "//" is the folder of the .blend.
    fn place(&self, path: &str) -> Option<std::path::PathBuf> {
        let p = path.replace('\\', "/");
        if p.is_empty() || p.contains('\0') {
            return None;
        }
        let dir = self.path.parent().unwrap_or(Path::new("."));
        Some(match p.strip_prefix("//") {
            Some(rest) => dir.join(rest),
            None => Path::new(&p).to_path_buf(),
        })
    }

    pub fn image(&mut self, address: u64) -> Option<String> {
        if let Some(n) = self.names.get(&address) {
            return Some(n.clone()).filter(|n| !n.is_empty());
        }
        let (_, i) = self.f.datablock(address).filter(|(c, _)| c == b"IM")?;
        let name = id_name(&i);
        let path = if i.has("name") { i.text("name") } else { i.text("filepath") };
        let source = i.int("source");
        let space = i.sub("colorspace_settings").text("name");
        let colorspace = match &*space.to_lowercase() {
            s if s.contains("non-colo") || s.contains("raw") || s.contains("generic data") => ColorSpace::NonColor,
            s if s.starts_with("linear") || s.starts_with("scene_linear") => ColorSpace::Linear,
            _ => ColorSpace::Srgb,
        };
        let mut out = Image { colorspace, ..Default::default() };
        let pack = |p: Option<At>| p.and_then(|p| Some(p.bytes_at("data")?.get(..p.int("size").max(0) as usize)?.to_vec()));
        let size = |p: Option<At>| p.map_or(0, |p| p.int("size").max(0) as usize);
        let bytes = size(i.to("packedfile")).max(size(i.list("packedfiles").first().and_then(|p| p.to("packedfile"))));
        if !self.spend(bytes) {
            return None;
        }
        let packed = pack(i.to("packedfile")).or_else(|| pack(i.list("packedfiles").first().and_then(|p| p.to("packedfile"))));
        let found = match (source, packed) {
            (4, _) => {
                let [width, height] = [i.int("gen_x"), i.int("gen_y")].map(|v| v.clamp(1, 8192) as u32);
                out.generated = Some(GeneratedImage { width, height, color: i.floats("gen_color"), uv_grid: i.int("gen_type") != 0 });
                true
            }
            (3, _) => {
                self.warn(format!("\"{name}\" is a film used as a picture; Genga needs a sequence of pictures instead"));
                false
            }
            (_, Some(b)) => {
                out.packed = known(b, &path).into();
                true
            }
            _ => {
                let tile = if source == 6 { path.replace("<UDIM>", "1001").replace("<UVTILE>", "u1_v1") } else { path.clone() };
                let last = tile.replace('\\', "/").rsplit('/').next().unwrap_or("").to_string();
                let read = |p: std::path::PathBuf| crate::read_file(&p).ok().filter(|_| p.is_file());
                // moved to another computer: look for it next to the .blend
                match self.place(&tile).and_then(read).or_else(|| crate::read_sibling(self.path, &last, true).ok()) {
                    Some(b) => {
                        if source == 2 {
                            // a sequence stays outside: every frame is another file
                            out.filepath = self.place(&tile).unwrap_or_default().to_string_lossy().into_owned();
                        } else {
                            out.packed = known(b, &path).into();
                        }
                        true
                    }
                    None => {
                        self.lacks("pictures that were not found; pack them into the .blend in Blender (File > External Data > Pack Resources)", &last);
                        false
                    }
                }
            }
        };
        if source == 6 {
            self.lacks("pictures in several UDIM tiles, of which Genga shows the first", &name);
        }
        if found && !out.packed.is_empty() && crate::image_kind(&out.packed).is_none() && crate::decode_picture(&out.packed).is_none() {
            self.warn(format!("the picture \"{name}\" is in a format that Genga cannot read"));
            self.names.insert(address, String::new());
            return None;
        }
        // a missing one stays as a name, so that the file can be put in its place
        if !found {
            out.filepath = path;
        }
        let n = self.doc.add_image(&name, out);
        self.names.insert(address, n.clone());
        Some(n)
    }

    /// The old kind of texture, which modifiers still use.
    pub fn texture(&mut self, m: &At<'a>, who: &str) -> Value {
        let Some(t) = m.to("texture") else { return Value::Null };
        let kind = match t.int("type") {
            1 => "CLOUDS",
            2 => "WOOD",
            3 => "MARBLE",
            6 => "STUCCI",
            8 => "IMAGE",
            11 => "MUSGRAVE",
            12 => "VORONOI",
            0 => "NONE",
            _ => {
                self.lacks("a modifier with a kind of texture that Genga does not have; it uses Clouds", who);
                "CLOUDS"
            }
        };
        let image = if kind == "IMAGE" { self.image(t.address("ima")) } else { None };
        json!({ "type": kind, "noise_scale": t.f("noisesize"), "noise_depth": t.int("noisedepth").clamp(0, 24), "image": image })
    }

    // ------------------------------------------------------------ scene

    pub fn scene(&mut self, s: &At<'a>) {
        let r = s.sub("r");
        let world = s.address("world");
        let world = self.world(world);
        let mut out = (*self.doc.scene).clone();
        out.name = id_name(s);
        (out.frame_start, out.frame_end) = (r.int("sfra") as i32, r.int("efra") as i32);
        out.frame_current = r.int("cfra") as f32 + r.f("subframe");
        out.fps = (r.f_or("frs_sec", 24.0) / r.f_or("frs_sec_base", 1.0).max(1e-3)).clamp(0.01, 1000.0);
        out.camera = self.name_at(s, "camera");
        out.world = world;
        let physics = s.sub("physics_settings");
        if physics.has("gravity") {
            out.gravity = if physics.on("flag", 1) { physics.vec3("gravity") } else { Vec3::ZERO };
        }
        let cursor = s.sub("cursor");
        out.cursor_location = cursor.vec3("location");
        out.markers = s.list("markers").iter().map(|m| Marker { name: m.text("name"), frame: m.f("frame"), camera: self.name_at(m, "camera") }).collect();
        out.props = custom(s);

        let v = s.sub("view_settings");
        out.view.exposure = v.f("exposure");
        out.view.gamma = v.f_or("gamma", 1.0);
        let look = v.text("look");
        if v.on("flag", 1) {
            self.warn("the colour curves of the scene's colour management were left out; use Genga's grading instead".into());
        }
        out.view.view_transform = match &*v.text("view_transform") {
            "Standard" | "Default" => ViewTransform::Standard,
            "Raw" => ViewTransform::Raw,
            "Filmic" => ViewTransform::Filmic,
            "AgX" => ViewTransform::AgX,
            other => {
                self.warn(format!("Genga does not have the view transform \"{other}\"; AgX is used"));
                ViewTransform::AgX
            }
        };
        // "AgX - Punchy" in newer files
        let short = look.rsplit(" - ").next().unwrap_or("").to_string();
        match serde_json::from_value(json!(short)) {
            Ok(l) => out.view.look = l,
            // the neutral ones
            Err(_) if matches!(&*short, "" | "Medium Contrast" | "Base Contrast") => {}
            Err(_) => self.warn(format!("Genga does not have the look \"{look}\"")),
        }

        let c = props(s, "cycles");
        let e = props(s, "eevee");
        let number = |v: &Value| v.as_f64().or(v.as_bool().map(|b| b as u8 as f64));
        let q = &mut out.render;
        let engine = r.text("engine");
        q.engine = match &*engine {
            "CYCLES" => Engine::Path,
            "BLENDER_WORKBENCH" => Engine::Solid,
            _ => Engine::Fast,
        };
        q.resolution_x = r.int("xsch").clamp(1, 65536) as u32;
        q.resolution_y = r.int("ysch").clamp(1, 65536) as u32;
        q.resolution_percentage = r.int("size").clamp(1, 1000) as u32;
        self.simplify = r.on("mode", 16777216).then(|| [r.int("simplify_subsurf"), r.int("simplify_subsurf_render")].map(|l| l.clamp(0, 6) as u32));
        q.film_transparent = r.on("alphamode", 1);
        q.use_motion_blur = r.on("mode", 16384);
        q.motion_blur_shutter = r.f_or("blurfac", 0.5);
        let count = |v: &Value, or: u32| number(v).map_or(or, |v| v.clamp(0.0, 1e6) as u32);
        if q.engine == Engine::Path {
            let old = self.f.version < 300;
            // a file only says what differs from Blender's defaults, which are far higher
            q.samples = count(&c["samples"], if old { 128 } else { 4096 }).max(1);
            q.use_adaptive_sampling = number(&c["use_adaptive_sampling"]).map_or(!old, |v| v != 0.0);
            q.adaptive_threshold = number(&c["adaptive_threshold"]).map_or(q.adaptive_threshold, |v| v as f32);
            q.use_denoising = number(&c["use_denoising"]).map_or(!old, |v| v != 0.0);
            q.preview_samples = count(&c["preview_samples"], q.preview_samples).clamp(1, 1024);
        } else {
            let taa = s.sub("eevee").int("taa_render_samples");
            q.samples = count(&e["taa_render_samples"], if taa > 0 { taa as u32 } else { 64 }).max(1);
        }
        q.max_bounces = count(&c["max_bounces"], q.max_bounces);
        q.diffuse_bounces = count(&c["diffuse_bounces"], q.diffuse_bounces);
        q.glossy_bounces = count(&c["glossy_bounces"], q.glossy_bounces);
        q.transmission_bounces = count(&c["transmission_bounces"], q.transmission_bounces);
        q.volume_bounces = count(&c["volume_bounces"], q.volume_bounces);
        q.transparent_max_bounces = count(&c["transparent_max_bounces"], q.transparent_max_bounces);
        let float = |v: &Value, or: f32| number(v).map_or(or, |v| v as f32);
        q.sample_clamp_direct = float(&c["sample_clamp_direct"], q.sample_clamp_direct);
        q.sample_clamp_indirect = float(&c["sample_clamp_indirect"], q.sample_clamp_indirect);
        q.blur_glossy = float(&c["blur_glossy"], q.blur_glossy);
        q.seed = count(&c["seed"], q.seed);
        q.filter_width = float(&c["filter_width"], q.filter_width);
        if s.int("use_nodes") != 0 && s.to("nodetree").or(s.to("compositing_node_group")).is_some_and(|t| t.list("nodes").len() > 2) {
            self.warn("the compositor's nodes were left out: use Genga's post settings (glow, grading, grain) instead".into());
        }
        if s.to("ed").is_some_and(|e| !e.list("seqbase").is_empty()) {
            self.warn("the strips of the video sequencer were left out".into());
        }
        *self.doc.scene_mut() = out;
    }

    fn world(&mut self, address: u64) -> Option<String> {
        let (_, w) = self.f.datablock(address).filter(|(c, _)| c == b"WO")?;
        let name = id_name(&w);
        let color = [w.f("horr"), w.f("horg"), w.f("horb")];
        // from 5.0 on a world always uses its nodes
        let node_tree = match w.to("nodetree").filter(|_| w.int("use_nodes") != 0 || self.f.version >= 500) {
            Some(t) => self.tree(&t, &name),
            None => NodeTree::world_color(color, 1.0),
        };
        // in Blender mist is only a pass; it is not in the picture
        let v = World { node_tree, mist_start: w.f("miststa"), mist_depth: w.f_or("mistdist", 25.0), mist_color: color, ..Default::default() };
        let n = self.doc.add_world(&name, v);
        self.names.insert(address, n.clone());
        Some(n)
    }
}
