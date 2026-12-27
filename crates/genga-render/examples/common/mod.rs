//! Scene files of `tools/compare/scenes` as an [`EvalScene`]; the real Blender reads the same files
//! (`tools/compare/cycles.py`).

use genga_core::*;
use std::sync::Arc;

pub type Json = serde_json::Value;

/// Show what the renderer logs when GENGA_LOG is set.
#[allow(dead_code)]
pub fn show_log() {
    struct Print;
    impl log::Log for Print {
        fn enabled(&self, _: &log::Metadata) -> bool {
            true
        }
        fn log(&self, r: &log::Record) {
            eprintln!("    {}", r.args())
        }
        fn flush(&self) {}
    }
    if let Some(l) = std::env::var_os("GENGA_LOG") {
        _ = log::set_logger(&Print);
        log::set_max_level(if l == "debug" { log::LevelFilter::Debug } else { log::LevelFilter::Info });
    }
}

fn vec(v: &Json, or: Vec3) -> Vec3 {
    let n = |i: usize| v[i].as_f64().unwrap_or(0.0) as f32;
    if v.is_array() { vec3(n(0), n(1), n(2)) } else { or }
}
fn aim(at: Vec3, target: Vec3) -> Quat {
    let z = (at - target).normalize();
    let x = Vec3::Z.cross(z).normalize_or(Vec3::X);
    Quat::from_mat3(&Mat3::from_cols(x, z.cross(x), z))
}
fn place(j: &Json) -> Affine3A {
    let at = vec(&j["location"], Vec3::ZERO);
    let turn = if j["target"].is_array() {
        aim(at, vec(&j["target"], Vec3::ZERO))
    } else {
        let r = vec(&j["rotation"], Vec3::ZERO) * std::f32::consts::PI / 180.0;
        Quat::from_rotation_z(r.z) * Quat::from_rotation_y(r.y) * Quat::from_rotation_x(r.x)
    };
    Affine3A::from_scale_rotation_translation(vec(&j["scale"], Vec3::ONE), turn, at)
}
fn material(j: &Json) -> Result<Material> {
    let mut t = NodeTree::default();
    let out = t.add(Node::new("ShaderNodeOutputMaterial")?);
    let mut n = Node::new(j["node"].as_str().unwrap_or("ShaderNodeBsdfPrincipled"))?;
    for (k, v) in j["props"].as_object().into_iter().flatten() {
        n.set_prop(k, v)?;
    }
    for (k, v) in j["inputs"].as_object().into_iter().flatten() {
        // Blender calls it "Weight" / "Fac" in places; the scene files use Blender's names
        n.set_input(k, v)?;
    }
    let from = n.def().outputs[0].name.clone();
    let name = t.add(n);
    for (input, x) in j["textures"].as_object().into_iter().flatten() {
        let mut a = Node::new(x["node"].as_str().unwrap_or(""))?;
        for (k, v) in x["props"].as_object().into_iter().flatten() {
            a.set_prop(k, v)?;
        }
        for (k, v) in x["inputs"].as_object().into_iter().flatten() {
            a.set_input(k, v)?;
        }
        let a = t.add(a);
        t.link(&a, x["output"].as_str().unwrap_or("Color"), &name, input)?;
    }
    t.link(&name, &from, &out, j["socket"].as_str().unwrap_or("Surface"))?;
    Ok(Material { node_tree: t, ..Default::default() })
}

pub fn load(j: &Json, samples: Option<u32>) -> Result<(EvalScene, u32, u32)> {
    let mut s = EvalScene::default();
    let (w, h) = j["size"].as_array().map_or((128, 128), |a| (a[0].as_u64().unwrap() as u32, a[1].as_u64().unwrap() as u32));
    let mut sc = Scene::default();
    let b = j["bounces"].as_u64().unwrap_or(12) as u32;
    let r = &mut sc.render;
    (r.resolution_x, r.resolution_y) = (w, h);
    (r.samples, r.use_adaptive_sampling, r.use_denoising, r.sample_clamp_direct, r.sample_clamp_indirect, r.blur_glossy) = (samples.unwrap_or(j["samples"].as_u64().unwrap_or(256) as u32), false, false, 0.0, 0.0, 0.0);
    let few = |kind: &str| j["cycles"][format!("{kind}_bounces")].as_u64().map_or(b, |v| v as u32);
    (r.max_bounces, r.diffuse_bounces, r.glossy_bounces, r.transmission_bounces, r.volume_bounces, r.transparent_max_bounces) = (b, few("diffuse"), few("glossy"), few("transmission"), few("volume"), 32);
    r.film_transparent = j["transparent"].as_bool().unwrap_or(false);
    s.scene = Arc::new(sc);

    let c = &j["camera"];
    let mut data = c["data"].clone();
    if let Some(dof) = c["dof"].as_object() {
        data["dof"] = Json::Object(dof.clone());
    }
    let camera: Camera = if data.is_object() { serde_json::from_value(data).map_err(|e| Error::invalid(e.to_string()))? } else { Camera::default() };
    let t = place(c);
    let focus = camera.dof.focus_distance;
    s.camera = Some(EvalCamera { object: "C".into(), camera: Arc::new(camera), transform: t, prev_transform: t, focus_distance: focus });
    let world = vec(&j["world"], Vec3::ZERO);
    let mut sky = NodeTree::world_color(world.into(), j["world_strength"].as_f64().unwrap_or(1.0) as f32);
    if j["world_volume"].is_object() {
        let mut n = Node::new(j["world_volume"]["node"].as_str().unwrap_or(""))?;
        for (k, v) in j["world_volume"]["inputs"].as_object().into_iter().flatten() {
            n.set_input(k, v)?;
        }
        let from = n.def().outputs[0].name.clone();
        let (n, out) = (sky.add(n), sky.nodes.iter().find(|n| n.1.kind == "ShaderNodeOutputWorld").unwrap().0.clone());
        sky.link(&n, &from, &out, "Volume")?;
    }
    s.world = Some(Arc::new(World { node_tree: sky, ..Default::default() }));
    for (k, l) in j["lights"].as_array().into_iter().flatten().enumerate() {
        let mut d = if l["data"].is_object() { l["data"].clone() } else { serde_json::json!({}) };
        d["type"] = l["type"].clone();
        s.lights.push(EvalLight { object: format!("L{k}").into(), light: Arc::new(serde_json::from_value(d).map_err(|e| Error::invalid(e.to_string()))?), transform: place(l) });
    }
    for (k, o) in j["objects"].as_array().into_iter().flatten().enumerate() {
        let n = |key: &str, or: u32| o[key].as_u64().map_or(or, |v| v as u32);
        let mesh = match o["type"].as_str().unwrap_or("") {
            "plane" => Primitive::Plane { size: 2.0 }.build(),
            "cube" => Primitive::Cube { size: 2.0 }.build(),
            "cylinder" => Primitive::Cylinder { vertices: n("segments", 128), radius: 1.0, depth: 2.0, caps: true }.build(),
            "torus" => {
                let mut m = Primitive::Torus { major_segments: n("segments", 128), minor_segments: n("rings", 48), major_radius: 1.0, minor_radius: o["minor"].as_f64().unwrap_or(0.35) as f32 }.build();
                m.set_smooth(true);
                m
            }
            "sphere" => {
                let mut m = Primitive::UvSphere { segments: n("segments", 128), rings: n("rings", 64), radius: 1.0 }.build();
                m.set_smooth(true);
                m
            }
            t => return Err(Error::invalid(format!("unknown object type {t}"))),
        };
        let name = format!("M{k}");
        s.materials.insert(name.clone(), Arc::new(material(&o["material"])?));
        let t = place(o);
        let mut see = Visibility::ALL.0;
        for (key, bit) in [("visible_camera", Visibility::CAMERA), ("visible_diffuse", Visibility::DIFFUSE), ("visible_glossy", Visibility::GLOSSY), ("visible_transmission", Visibility::TRANSMISSION), ("visible_shadow", Visibility::SHADOW)] {
            if o["set"][key] == Json::Bool(false) {
                see &= !bit;
            }
        }
        if o["set"]["is_shadow_catcher"] == Json::Bool(true) {
            see |= Visibility::SHADOW_CATCHER;
        }
        if o["set"]["is_holdout"] == Json::Bool(true) {
            see |= Visibility::HOLDOUT;
        }
        s.instances.push(EvalInstance {
            object: format!("O{k}").into(), mesh: Arc::new(RenderMesh::from_mesh(&mesh)), transform: t, prev_transform: t, prev_mesh: None, materials: vec![Some(name)].into(), visibility: Visibility(see), color: [1.0; 4], random: 0.0,
            pass_index: 0, display_type: DisplayType::default(), particle_age: -1.0,
        });
    }
    Ok((s, w, h))
}
