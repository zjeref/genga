//! The scene, its collections and its settings.

use super::*;

impl Write {
    /// Addresses of the scene and of its view layer.
    pub fn scene(&mut self) -> (To, To) {
        let s = self.doc.scene.clone();
        let mut r = self.o.rec("Scene");
        r.set("id.name", &format!("SC{}", cut(&s.name, 63)));
        let scene = r.address;
        self.ids.insert((Kind::Scene, String::new()), (scene, s.name.clone()));
        r.set("camera", self.to_some(Kind::Object, &s.camera)).set("world", self.to_some(Kind::World, &s.world));
        r.set("cursor.location", s.cursor_location).set("cursor.rotation_euler", s.cursor_rotation);
        r.set("physics_settings.gravity", s.gravity);

        // ---- time and size
        let (whole, base) = if (s.fps - s.fps.round()).abs() < 1e-4 { (s.fps.round(), 1.0) } else { (s.fps.ceil(), s.fps.ceil() / s.fps) };
        r.set("r.frs_sec", whole).set("r.frs_sec_base", base);
        r.set("r.sfra", s.frame_start).set("r.efra", s.frame_end).set("r.cfra", s.frame_current.floor()).set("r.subframe", s.frame_current.fract());
        r.set("simulation_frame_start", s.frame_start).set("simulation_frame_end", s.frame_end);
        let q = &s.render;
        r.set("r.xsch", q.resolution_x).set("r.ysch", q.resolution_y).set("r.size", q.resolution_percentage).set("r.pic", "//render/");
        r.set("r.alphamode", q.film_transparent).bit("r.mode", 16384, q.use_motion_blur).set("r.blurfac", q.motion_blur_shutter);
        let engine = match q.engine {
            Engine::Path => "CYCLES",
            Engine::Solid => "BLENDER_WORKBENCH",
            Engine::Fast | Engine::Toon => "BLENDER_EEVEE_NEXT",
        };
        r.set("r.engine", engine).set("eevee.taa_render_samples", q.samples);

        // ---- Cycles keeps its settings as custom properties
        let mut props = s.props.clone();
        props.insert("cycles".into(), json!({
            "samples": q.samples, "preview_samples": q.preview_samples, "use_adaptive_sampling": q.use_adaptive_sampling as i32, "adaptive_threshold": q.adaptive_threshold as f64,
            "use_denoising": q.use_denoising as i32, "max_bounces": q.max_bounces, "diffuse_bounces": q.diffuse_bounces, "glossy_bounces": q.glossy_bounces,
            "transmission_bounces": q.transmission_bounces, "volume_bounces": q.volume_bounces, "transparent_max_bounces": q.transparent_max_bounces,
            "sample_clamp_direct": q.sample_clamp_direct as f64, "sample_clamp_indirect": q.sample_clamp_indirect as f64, "blur_glossy": q.blur_glossy as f64, "seed": q.seed, "filter_width": q.filter_width as f64,
            "caustics_reflective": q.use_caustics as i32, "caustics_refractive": q.use_caustics as i32,
        }));
        self.props(&mut r, &props);

        // ---- colours
        let transform = serde_json::to_value(s.view.view_transform).unwrap_or_default();
        let look = serde_json::to_value(s.view.look).unwrap_or_default();
        let (transform, look) = (transform.as_str().unwrap_or("AgX"), look.as_str().unwrap_or("None"));
        let look = match (transform, look) {
            (_, "None") => "None".into(),
            ("AgX", l) => format!("AgX - {l}"),
            (_, l) => l.to_string(),
        };
        r.set("view_settings.view_transform", transform).set("view_settings.look", &look).set("view_settings.exposure", s.view.exposure).set("view_settings.gamma", s.view.gamma);
        let shutter: Vec<Rec> = [0.0, 0.5, 1.0].map(|x| { let mut p = self.o.rec("CurveMapPoint"); p.set("x", x).set("y", 1.0); p }).into();
        let shutter = self.o.array(&shutter);
        r.set("r.mblur_shutter_curve.cm[0].curve", shutter).set("r.mblur_shutter_curve.cm[0].totpoint", 3);
        let views = [("left", "_L"), ("right", "_R")].map(|(n, e)| { let mut v = self.o.rec("SceneRenderView"); v.set("name", n).set("suffix", e); v });
        self.o.list(&mut r, "r.views", views.into());
        let mut tools = self.o.rec("ToolSettings");
        tools.set("vgroup_weight", 1);
        let tools = self.o.put(&tools);
        r.set("toolsettings", tools);

        let markers = s.markers.iter().map(|m| {
            let mut t = self.o.rec("TimeMarker");
            t.set("name", m.name.as_str()).set("frame", m.frame.round()).set("camera", self.to_some(Kind::Object, &m.camera));
            t
        }).collect();
        self.o.list(&mut r, "markers", markers);
        if !s.strips.is_empty() {
            self.lacks("the strips of the film editor, which were left out", &s.name);
        }
        if s.render.engine == Engine::Toon {
            self.lacks("the anime look with its lines, which Blender does not have; EEVEE was chosen", &s.name);
        }
        self.physics(&mut r);

        // ---- what is in the scene
        let nested: HashSet<&String> = self.doc.collections.values().flat_map(|c| &c.children).collect();
        let roots: Vec<String> = self.doc.collections.keys().filter(|c| !nested.contains(c)).cloned().collect();
        let held: HashSet<&String> = self.doc.collections.values().flat_map(|c| &c.objects).collect();
        let loose: Vec<String> = self.doc.objects.keys().filter(|o| !held.contains(o)).cloned().collect();
        let mut master = self.o.rec("Collection");
        master.set("id.name", "GRScene Collection").set("id.flag", 1024).set("owner_id", scene).set("flag", 32);
        self.members(&mut master, &loose, &roots);
        let mut layer = self.o.rec("ViewLayer");
        let mut top = self.o.rec("LayerCollection");
        top.set("collection", master.address);
        self.layers(&mut top, &roots, 0);
        layer.set("active_collection", top.address);
        self.o.list(&mut layer, "layer_collections", vec![top]);
        let chosen = self.doc.selection.clone();
        let bases: Vec<(String, Rec)> = self.names(Kind::Object).into_iter().map(|n| {
            let mut b = self.o.rec("Base");
            b.set("object", self.to(Kind::Object, &n)).bit("flag", 1, chosen.objects.contains(&n));
            (n, b)
        }).collect();
        if let Some((_, b)) = bases.iter().find(|b| Some(&b.0) == chosen.active.as_ref()) {
            layer.set("basact", b.address);
        }
        self.o.list(&mut layer, "object_bases", bases.into_iter().map(|b| b.1).collect());
        let master = self.o.put(&master);
        r.set("master_collection", master);
        let first = layer.address;
        self.o.list(&mut r, "view_layers", vec![layer]);
        let anim = self.anim(Kind::Scene, "", anim::Side::Own);
        r.set("adt", anim);
        self.o.id(b"SC", &r);
        (scene, first)
    }

    fn layers(&mut self, parent: &mut Rec, children: &[String], depth: usize) {
        if depth > 32 {
            return;
        }
        let all = children.iter().map(|c| {
            let mut l = self.o.rec("LayerCollection");
            let it = self.doc.collections.get(c);
            l.set("collection", self.to(Kind::Collection, c)).bit("flag", 16, it.is_some_and(|c| hidden(c)));
            let inner = it.map(|c| c.children.clone()).unwrap_or_default();
            self.layers(&mut l, &inner, depth + 1);
            l
        }).collect();
        self.o.list(parent, "layer_collections", all);
    }
    fn members(&mut self, r: &mut Rec, objects: &[String], children: &[String]) {
        let one = |w: &mut Self, structure: &str, field: &str, to: To| {
            let mut m = w.o.rec(structure);
            m.set(field, to);
            m
        };
        let objects: Vec<To> = objects.iter().map(|o| self.to(Kind::Object, o)).filter(|t| t.0 != 0).collect();
        let all = objects.into_iter().map(|t| one(self, "CollectionObject", "ob", t)).collect();
        self.o.list(r, "gobject", all);
        let children: Vec<To> = children.iter().map(|o| self.to(Kind::Collection, o)).filter(|t| t.0 != 0).collect();
        let all = children.into_iter().map(|t| one(self, "CollectionChild", "collection", t)).collect();
        self.o.list(r, "children", all);
    }
    pub fn collection(&mut self, name: &str) {
        let c = self.doc.collections[name].clone();
        let mut r = self.start(Kind::Collection, name, "Collection", "GR");
        let some = !hidden(&c);
        r.bit("flag", 1, some && c.hide_viewport).bit("flag", 8, some && c.hide_render).set("dupli_ofs", c.instance_offset);
        self.members(&mut r, &c.objects, &c.children);
        self.o.id(b"GR", &r);
    }

    /// The world of rigid bodies; the bodies themselves are on the objects.
    fn physics(&mut self, r: &mut Rec) {
        let bodies: Vec<String> = self.doc.objects.iter().filter(|o| o.1.rigid_body.is_some()).map(|o| o.0.clone()).collect();
        if bodies.is_empty() {
            return;
        }
        let (start, end) = (self.doc.scene.frame_start, self.doc.scene.frame_end);
        // the bodies of a world are the members of a collection
        let name = self.doc.add_collection("RigidBodyWorld", Collection { objects: bodies.clone(), ..Default::default() });
        let group = self.o.rec("Link").address;
        self.ids.insert((Kind::Collection, name.clone()), (group, name));
        let mut cache = self.o.rec("PointCache");
        cache.set("startframe", start).set("endframe", end).set("step", 1);
        let mut shared = self.o.rec("RigidBodyWorld_Shared");
        shared.set("pointcache", cache.address);
        self.o.list(&mut shared, "ptcaches", vec![cache]);
        let shared = self.o.put(&shared);
        let weights = self.o.rec("EffectorWeights");
        let weights = self.o.put(&weights);
        let mut w = self.o.rec("RigidBodyWorld");
        w.set("group", group).set("shared", shared).set("effector_weights", weights).set("numbodies", bodies.len());
        let w = self.o.put(&w);
        r.set("rigidbody_world", w);
    }
}

/// Hidden everywhere. Blender calls it excluded: it can still be instanced, as in Genga.
fn hidden(c: &Collection) -> bool {
    c.hide_viewport && c.hide_render
}
