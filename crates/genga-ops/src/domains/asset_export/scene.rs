//! The ready scene for Godot: text that Godot itself could have written.

use super::*;

/// Numbers as Godot writes them.
fn n(x: f32) -> String {
    let x = (x as f64 * 1e5).round() / 1e5 + 0.0;
    format!("{x}")
}
/// Genga's axes -> Godot's: up is Y, the front is +Z
fn g(p: Vec3) -> Vec3 {
    vec3(p.x, p.z, -p.y)
}
fn place(m: Mat3, t: Vec3) -> String {
    let r = m.transpose();
    let v: Vec<String> = [r.x_axis, r.y_axis, r.z_axis].iter().flat_map(|r| r.to_array()).chain(t.to_array()).map(n).collect();
    format!("Transform3D({})", v.join(", "))
}
/// How bright a light of so many watts is in Godot. There light falls off with the distance and not with its square, so
/// that the place beside a lamp does not burn out; `reach` metres away both are the same.
pub fn energy(watts: f32, reach: f32) -> f32 {
    watts / (4.0 * std::f32::consts::PI * std::f32::consts::PI) / reach.max(1.0)
}
/// Metres after which the light can be forgotten.
pub fn range(watts: f32) -> f32 {
    watts.max(0.0).sqrt().clamp(0.5, 60.0)
}
pub struct GodotLight {
    pub kind: &'static str,
    pub energy: f32,
    pub range: f32,
    color: [f32; 3],
    /// half of the cone in degrees, and how sharp its edge is
    cone: Option<[f32; 2]>,
}
pub fn godot_light(l: &Light, reach: f32) -> GodotLight {
    let color = l.effective_color().map(|c| c.max(0.0));
    let top = color.iter().fold(1.0f32, |a, b| a.max(*b));
    // straight ahead a flat light is four times as bright as a bulb of the same power
    let watts = l.energy.max(0.0) * top * if l.kind == LightKind::Area { 4.0 } else { 1.0 };
    let cone = match l.kind {
        LightKind::Spot => Some([(l.spot_size * 0.5).to_degrees().clamp(1.0, 89.0), 1.0 / l.spot_blend.clamp(0.1, 1.0)]),
        LightKind::Area => Some([80.0, 1.0]),
        _ => None,
    };
    GodotLight { kind: if cone.is_some() { "SpotLight3D" } else { "OmniLight3D" }, energy: energy(watts, reach), range: range(watts), color: color.map(|c| color::linear_to_srgb(c / top)), cone }
}
pub fn lamp_name(i: usize) -> String {
    if i == 0 { "Light".into() } else { format!("Light{}", i + 1) }
}
/// One light as a node. It throws no shadow: that costs time, and most lamps have the bulb behind glass.
pub fn lamp(l: &Light, reach: f32, at: &Affine3A, name: &str, parent: &str) -> String {
    let j = godot_light(l, reach);
    let (_, turn, t) = at.to_scale_rotation_translation();
    // a bulb shines the same way to all sides
    let turn = if j.cone.is_some() { let m = Mat3::from_quat(turn); Mat3::from_cols(g(m.x_axis), g(m.y_axis), g(m.z_axis)) } else { Mat3::IDENTITY };
    let c = j.color;
    let what = if j.cone.is_some() { "spot" } else { "omni" };
    let mut out = format!("\n[node name=\"{name}\" type=\"{}\" parent=\"{parent}\"]\ntransform = {}\nlight_color = Color({}, {}, {}, 1)\nlight_energy = {}\n{what}_range = {}\n", j.kind, place(turn, g(t)), n(c[0]), n(c[1]), n(c[2]), n(j.energy), n(j.range));
    if let Some([half, sharp]) = j.cone { out += &format!("spot_angle = {}\nspot_angle_attenuation = {}\n", n(half), n(sharp)) }
    out
}
/// Names of nodes as Godot allows them.
pub fn valid(s: &str) -> String {
    s.replace(['.', ':', '@', '/', '"', '%'], "_")
}
/// Text and, for things that open, a short script.
pub fn write(a: &Asset, glb: &str, bones: &Bones, look: &Look) -> (String, Option<String>) {
    let size = a.size.size();
    let title: String = { let mut c = a.name.chars(); c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default() };
    let has = |m: &str| a.moves.iter().any(|x| x.name == m);
    let opens = has("open") && !a.walks();
    let (mut subs, mut nodes) = (String::new(), String::new());
    let drives = !a.wheels.is_empty();
    let mut count = 1 + (opens || drives) as usize + look.count;
    let kind = if drives { "VehicleBody3D" } else if a.walks() { "CharacterBody3D" } else if a.loose { "RigidBody3D" } else { "Node3D" };
    let mut head = format!("[node name=\"{title}\" type=\"{kind}\"]\n");
    if a.walks() {
        count += 1;
        let body = if a.body.is_empty() { a.size } else { a.body };
        let (wide, long, high) = (body.size().x, body.size().y, body.max.z.max(0.01));
        let mid = body.center();
        let (r, h, turn, at);
        if long > high && a.kind != Kind::Human {
            // on four legs: a capsule that lies
            (r, h) = (high / 2.0, long.max(high));
            turn = Mat3::from_rotation_x(std::f32::consts::FRAC_PI_2);
            at = vec3(mid.x, r, -mid.y);
        } else {
            r = (long / 2.0).max(high * 0.15).min(wide / 2.0).clamp(high * 0.08, high * 0.45);
            h = high;
            turn = Mat3::IDENTITY;
            at = vec3(0.0, h / 2.0, 0.0);
        }
        subs += &format!("[sub_resource type=\"CapsuleShape3D\" id=\"body\"]\nradius = {}\nheight = {}\n\n", n(r), n(h));
        nodes += &format!("\n[node name=\"Collision\" type=\"CollisionShape3D\" parent=\".\"]\ntransform = {}\nshape = SubResource(\"body\")\n", place(turn, at));
    }
    if a.loose && !a.walks() {
        let mass: f32 = a.solids.iter().map(|s| s.1.volume()).sum::<f32>() * 400.0;
        head += &format!("mass = {}\n", n(mass.clamp(0.05, 5000.0)));
        for (i, (_, h)) in a.solids.iter().enumerate() {
            count += 1;
            let p: Vec<String> = h.points.iter().flat_map(|p| g(*p).to_array()).map(n).collect();
            subs += &format!("[sub_resource type=\"ConvexPolygonShape3D\" id=\"solid{i}\"]\npoints = PackedVector3Array({})\n\n", p.join(", "));
            nodes += &format!("\n[node name=\"Collision{}\" type=\"CollisionShape3D\" parent=\".\"]\nshape = SubResource(\"solid{i}\")\n", if i == 0 { String::new() } else { (i + 1).to_string() });
        }
    }
    let spring = size.z * 0.1;
    let weight = a.solids.iter().map(|s| s.1.volume()).sum::<f32>() * 400.0;
    let weight = weight.clamp(0.05, 5000.0) * 9.8;
    // so stiff that its own weight takes a quarter of the way
    let sag = spring / 4.0;
    let stiff = 9.8 / (a.wheels.len().max(1) as f32 * sag);
    for w in &a.wheels {
        // measured in Godot 4.8: a loaded wheel sinks into the ground by sag * radius / (radius + spring)
        let radius = (0..4).fold(w.radius, |r, _| w.radius + sag * r / (r + spring));
        let at = g(w.at) + Vec3::Y * (spring - sag);
        nodes += &format!("\n[node name=\"{}\" type=\"VehicleWheel3D\" parent=\".\"]\ntransform = {}\nuse_as_traction = true\n{}wheel_radius = {}\nwheel_rest_length = {}\nsuspension_travel = {}\nsuspension_stiffness = {}\nsuspension_max_force = {}\ndamping_compression = {}\ndamping_relaxation = {}\n", w.name, place(Mat3::IDENTITY, at), if w.steers { "use_as_steering = true\n" } else { "" }, n(radius), n(spring), n(spring), n(stiff), n(weight * 3.0), n(0.6 * stiff.sqrt()), n(stiff.sqrt()));
    }
    if opens || drives { head += "script = ExtResource(\"2\")\n" }
    let facts: serde_json::Map<String, Value> = a.moves.iter().filter(|m| m.speed.is_some() || !m.marks.is_null()).map(|m| {
        let mut v = json!({});
        if let Some(s) = &m.speed { v["speed"] = s.clone() }
        if !m.marks.is_null() { v["marks"] = m.marks.clone() }
        (m.name.clone(), v)
    }).collect();
    head += &format!("metadata/kind = {}\n", json!(a.kind));
    if !facts.is_empty() { head += &format!("metadata/moves = {}\n", Value::Object(facts)) }
    let mut out = format!("[gd_scene load_steps={} format=3]\n\n[ext_resource type=\"PackedScene\" path=\"{glb}\" id=\"1\"]\n", count + 1);
    if opens || drives { out += &format!("[ext_resource type=\"Script\" path=\"{}.gd\" id=\"2\"]\n", a.name) }
    out += &look.links;
    subs += &look.materials;
    out += &format!("\n{subs}{head}\n[node name=\"Model\" parent=\".\" instance=ExtResource(\"1\")]\n{nodes}");
    let swing = springs(a, bones);
    // otherwise an eye that is half shut when the next move starts stays like that; parts that are no bones would jump to the origin
    let settles = look.settles && !a.moves.is_empty();
    if has("idle") || settles {
        out += "\n[node name=\"AnimationPlayer\" parent=\"Model\" index=\"1\"]\n";
        if settles { out += "deterministic = true\n" }
        if has("idle") { out += "autoplay = \"idle\"\n" }
    }
    out += &look.nodes;
    for (i, l) in a.lamps.iter().enumerate() {
        let parent = if l.way.is_empty() { ".".to_string() } else { format!("Model/{}", l.way.iter().map(|w| valid(w)).collect::<Vec<_>>().join("/")) };
        out += &lamp(&l.light, l.reach, &l.at, &lamp_name(i), &parent);
    }
    if has("idle") || settles || !swing.is_empty() || !look.nodes.is_empty() || a.lamps.iter().any(|l| !l.way.is_empty()) { out += &format!("{swing}\n[editable path=\"Model\"]\n") }
    let script = if drives { Some(drive(a)) } else { opens.then(|| {
        let back = if has("close") { "player.play(\"close\")" } else { "player.play_backwards(\"open\")" };
        format!("extends {kind}\n## open(), close() or toggle() from anywhere, for example when the player presses a key beside it.\n\n@onready var player: AnimationPlayer = $Model/AnimationPlayer\nvar is_open := false\n\nfunc open() -> void:\n\tif not is_open:\n\t\tis_open = true\n\t\tplayer.play(\"open\")\n\nfunc close() -> void:\n\tif is_open:\n\t\tis_open = false\n\t\t{back}\n\nfunc toggle() -> void:\n\tif is_open: close()\n\telse: open()\n")
    }) };
    (out, script)
}
fn drive(a: &Asset) -> String {
    let pairs: Vec<String> = a.wheels.iter().map(|w| format!("\t$\"{}\": $\"Model/{}/{}\",\n", w.name, a.top, w.name)).collect();
    let power = a.solids.iter().map(|s| s.1.volume()).sum::<f32>() * 400.0;
    format!("extends VehicleBody3D\n## Drives with the arrow keys. The numbers can be changed in the inspector.\n\n@export var push := {}\n@export var steer_degrees := 30.0\n## the wheels of the physics, and the wheels one sees\n@onready var wheels := {{\n{}}}\n\nfunc _physics_process(delta: float) -> void:\n\tengine_force = Input.get_axis(\"ui_down\", \"ui_up\") * push\n\tsteering = move_toward(steering, deg_to_rad(steer_degrees) * Input.get_axis(\"ui_right\", \"ui_left\"), delta * 2.0)\n\tfor wheel in wheels:\n\t\twheels[wheel].global_transform = wheel.global_transform\n", n((power * 1.5).max(1.0)), pairs.concat())
}

/// Hair and skirts that swing by themselves in the game.
fn springs(a: &Asset, bones: &Bones) -> String {
    let Some(ObjectData::Armature(rig)) = a.doc.objects.get(&a.top).map(|o| &o.data) else { return String::new() };
    let rig = &a.doc.armatures[rig];
    let called = |b: &str| bones.names.get(b).map_or_else(|| b.to_string(), |n| n.to_string());
    let chains: Vec<&SpringChain> = rig.springs.iter().filter(|s| !s.bones.is_empty() && s.bones.iter().all(|b| rig.bones.contains_key(b))).collect();
    if chains.is_empty() { return String::new() }
    let mut shapes: Vec<SpringCollider> = vec![];
    // bone, and how far it may turn in and out
    let mut limits: Vec<(String, [f32; 2])> = vec![];
    let at = "Model/Armature/Skeleton3D";
    let mut out = format!("\n[node name=\"Swing\" type=\"SpringBoneSimulator3D\" parent=\"{at}\"]\nsetting_count = {}\n", chains.len());
    for (i, s) in chains.iter().enumerate() {
        let last = &rig.bones[s.bones.last().unwrap()];
        let mut set = |k: &str, v: String| out += &format!("settings/{i}/{k} = {v}\n");
        set("root_bone_name", format!("\"{}\"", called(&s.bones[0])));
        set("end_bone_name", format!("\"{}\"", called(s.bones.last().unwrap())));
        set("extend_end_bone", "true".into());
        // along the bone itself
        set("end_bone/direction", "2".into());
        set("end_bone/length", n(last.head.distance(last.tail)));
        set("radius/value", n(s.radius));
        set("stiffness/value", n(s.stiffness));
        set("drag/value", n(s.drag.clamp(0.0, 1.0)));
        set("gravity/value", n(s.gravity));
        let d = g(s.gravity_dir);
        set("gravity/direction", format!("Vector3({}, {}, {})", n(d.x), n(d.y), n(d.z)));
        set("enable_all_child_collisions", "false".into());
        if s.limit > 0.0 {
            // a skirt opens and closes but does not slide sideways, and does not feel how fast the figure is moved
            set("rotation_axis", "0".into());
            set("center_from", "1".into());
            set("center_node", "NodePath(\"..\")".into());
            limits.extend(s.bones.iter().enumerate().map(|(k, b)| (called(b), if k == 0 { [-60.0, s.limit] } else { [-20.0, 20.0] })));
        }
        let own: Vec<usize> = s.colliders.iter().filter(|c| rig.bones.contains_key(&c.bone)).map(|c| {
            let mut c = c.clone();
            // only the ends of the bones are held out, so a knee would come through the cloth between two of them
            if s.limit > 0.0 && c.offset.length() > 0.3 * c.tail.length() { c.radius *= 1.28 }
            c
        }).map(|c| shapes.iter().position(|x| *x == c).unwrap_or_else(|| { shapes.push(c); shapes.len() - 1 })).collect();
        set("collision_count", own.len().to_string());
        for (k, c) in own.iter().enumerate() { set(&format!("collisions/{k}"), format!("NodePath(\"Solid{}\")", c + 1)) }
    }
    for (i, c) in shapes.iter().enumerate() {
        let turn = bones.turns.get(&called(&c.bone)).or(bones.turns.get(&c.bone)).copied().unwrap_or(Quat::IDENTITY).inverse();
        let (from, to) = (turn * c.offset, turn * c.tail);
        let long = from.distance(to);
        let round = long < 1e-4;
        let mid = (from + to) / 2.0;
        out += &format!("\n[node name=\"Solid{}\" type=\"SpringBoneCollision{}3D\" parent=\"{at}/Swing\"]\nbone_name = \"{}\"\nposition_offset = Vector3({}, {}, {})\n", i + 1, if round { "Sphere" } else { "Capsule" }, called(&c.bone), n(mid.x), n(mid.y), n(mid.z));
        if !round {
            let q = Quat::from_rotation_arc(Vec3::Y, (to - from) / long);
            out += &format!("rotation_offset = Quaternion({}, {}, {}, {})\n", n(q.x), n(q.y), n(q.z), n(q.w));
        }
        out += &format!("radius = {}\n", n(c.radius));
        // Godot measures a capsule with its round ends
        if !round { out += &format!("height = {}\n", n(long + 2.0 * c.radius)) }
    }
    if !limits.is_empty() {
        out += &format!("\n[node name=\"Limit\" type=\"ConvertTransformModifier3D\" parent=\"{at}\"]\nsetting_count = {}\n", limits.len());
        for (i, (bone, range)) in limits.iter().enumerate() {
            out += &format!("settings/{i}/apply_bone_name = \"{bone}\"\nsettings/{i}/reference_bone_name = \"{bone}\"\n");
            for side in ["apply", "reference"] {
                out += &format!("settings/{i}/{side}/transform_mode = 1\nsettings/{i}/{side}/axis = 0\nsettings/{i}/{side}/range_min = {}\nsettings/{i}/{side}/range_max = {}\n", n(range[0].to_radians()), n(range[1].to_radians()));
            }
        }
    }
    out
}

/// Materials that the scene has itself: files beside it (the toon shader), and the lines that give them to the model.
#[derive(Default)]
pub struct Look {
    pub files: Vec<(String, Vec<u8>)>,
    links: String,
    materials: String,
    nodes: String,
    count: usize,
    /// what a clip leaves out may go back to its rest
    pub settles: bool,
}
const LINE: &str = "shader_type spatial;
// The line around the figure: the model once more, a little larger and seen from inside.
render_mode unshaded, cull_front, shadows_disabled;

uniform vec3 line : source_color = vec3(0.0);
uniform float width = 0.001; // metres
uniform float least = 0.0012; // for every metre of distance, so that the line can be seen from far away
uniform sampler2D width_map : hint_default_white; // thinner where its green is darker

void vertex() {
	float far = length((MODELVIEW_MATRIX * vec4(VERTEX, 1.0)).xyz);
	VERTEX += NORMAL * max(width, far * least) * textureLod(width_map, UV, 0.0).g;
}
void fragment() {
	ALBEDO = line;
}
";
fn shader(cut: bool, see_through: bool, both: bool) -> String {
    let alpha = match (cut, see_through) { (true, _) => "\tALPHA = c.a;\n\tALPHA_SCISSOR_THRESHOLD = cut;\n", (_, true) => "\tALPHA = c.a;\n", _ => "" };
    format!("shader_type spatial;
// Two steps of light: `color` where a lamp shines on it, `shade` where not. Every lamp of the level counts.
render_mode {};

uniform sampler2D color : source_color, filter_linear_mipmap, hint_default_white;
uniform sampler2D shade : source_color, filter_linear_mipmap, hint_default_white;
uniform vec4 color_tint : source_color = vec4(1.0);
uniform vec3 shade_tint : source_color = vec3(0.7);
uniform float strength : hint_range(0.0, 2.0) = 0.8; // of the lamps
uniform float sky : hint_range(0.0, 1.0) = 0.4; // how much of the light of the sky it takes
uniform float shift : hint_range(-1.0, 1.0) = 0.0; // larger: less shadow
uniform float soft : hint_range(0.005, 1.0) = 0.05; // edge of the shadow
{}varying vec3 dark;

void fragment() {{
	vec4 c = texture(color, UV) * color_tint;
	ALBEDO = c.rgb;
	ROUGHNESS = 1.0;
	SPECULAR = 0.0;
	AO = sky;
	dark = texture(shade, UV).rgb * shade_tint / max(c.rgb, vec3(0.004));
{alpha}}}

void light() {{
	float lit = smoothstep(-soft, soft, dot(NORMAL, LIGHT) + shift);
	float near = ATTENUATION;
	if (LIGHT_IS_DIRECTIONAL) {{
		// the shadow of another thing is as hard and as dark as its own
		lit *= smoothstep(0.4, 0.6, ATTENUATION);
		near = 1.0;
	}}
	DIFFUSE_LIGHT += mix(dark, vec3(1.0), lit) * LIGHT_COLOR * near * strength / PI;
}}
", if both { "cull_disabled" } else { "cull_back" }, if cut { "uniform float cut = 0.5;\n" } else { "" })
}
/// How clear glass is laid over what is behind it: the reflections in full, its own colour only as much as it covers.
pub fn laid(color: [f32; 3], covers: f32, alpha: f32) -> String {
    let c = color.map(|v| color::linear_to_srgb(v * covers));
    format!("transparency = 1\nblend_mode = 4\nalbedo_color = Color({}, {}, {}, {})\n", n(c[0]), n(c[1]), n(c[2]), n(alpha))
}
/// Clear glass. Godot reads BLEND from a .glb as a material whose shadow is solid, and no sun would come in through a
/// window; this one throws none. `map` gives the name of a picture.
fn pane(m: &Value, covers: f32, map: &mut dyn FnMut(&Value) -> Option<String>) -> String {
    let p = &m["pbrMetallicRoughness"];
    let numbers = |v: &Value| -> Vec<f32> { v.as_array().into_iter().flatten().filter_map(|v| Some(v.as_f64()? as f32)).collect() };
    let number = |v: &Value| n(v.as_f64().unwrap_or(1.0) as f32);
    let (own, alpha) = if let [r, g, b, a] = numbers(&p["baseColorFactor"])[..] { ([r, g, b], a) } else { ([1.0; 3], 1.0) };
    let mut out = format!("resource_name = {}\n{}", m["name"], laid(own, covers, alpha));
    if m["doubleSided"] == true { out += "cull_mode = 2\n" }
    if let Some(x) = map(&p["baseColorTexture"]) { out += &format!("albedo_texture = {x}\n") }
    out += &format!("metallic = {}\nroughness = {}\n", number(&p["metallicFactor"]), number(&p["roughnessFactor"]));
    if let Some(x) = map(&p["metallicRoughnessTexture"]) { out += &format!("roughness_texture = {x}\nroughness_texture_channel = 1\n") }
    // on a plain pane there is nothing to see of it
    if !p["baseColorTexture"].is_null() && let Some(x) = map(&m["normalTexture"]) { out += &format!("normal_enabled = true\nnormal_texture = {x}\n") }
    let glow = numbers(&m["emissiveFactor"]);
    if glow.len() == 3 && glow.iter().any(|v| *v > 0.0) {
        let c = [0, 1, 2].map(|i| n(color::linear_to_srgb(glow[i])));
        let light = format!("Color({}, {}, {}, 1)", c[0], c[1], c[2]);
        out += &format!("emission_enabled = true\nemission = {}\nemission_energy_multiplier = {}\n", light, number(&m["extensions"]["KHR_materials_emissive_strength"]["emissiveStrength"]));
        if let Some(x) = map(&m["emissiveTexture"]) { out += &format!("emission_operator = 1\nemission_texture = {x}\n") }
    }
    out
}
/// What the scene paints itself: the light of drawn figures, when wanted, and the materials of clear glass.
pub fn look(a: &Asset, m: &Made, toon: bool, clear: &[(String, f32)]) -> Look {
    let mut l = Look::default();
    let mut all = gltf::toons(m);
    let mut own: Vec<usize> = all.iter().map(|t| t.material).collect();
    let glass = |x: &Value| clear.iter().find(|c| x["name"] == *c.0).map(|c| c.1);
    let panes: Vec<(usize, &Value, f32)> = m.json["materials"].as_array().into_iter().flatten().enumerate().filter(|(i, _)| !own.contains(i)).filter_map(|(i, x)| Some((i, x, glass(x)?))).collect();
    if !toon { (all, own) = (vec![], vec![]) }
    for (i, x, covers) in panes {
        let mut map = |t: &Value| {
            let image = m.json["textures"][t["index"].as_u64()? as usize]["source"].as_u64()? as usize;
            let (bytes, ext) = gltf::picture(m, image)?;
            let (id, file) = (format!("glass{image}"), format!("textures/{}_{}.{ext}", a.name, plain(m.json["images"][image]["name"].as_str().unwrap_or("glass"))));
            if !l.files.iter().any(|f| f.0 == file) {
                l.links += &format!("[ext_resource type=\"Texture2D\" path=\"{file}\" id=\"{id}\"]\n");
                l.count += 1;
                l.files.push((file, bytes.to_vec()));
            }
            Some(format!("ExtResource(\"{id}\")"))
        };
        let text = pane(x, covers, &mut map);
        l.materials += &format!("[sub_resource type=\"StandardMaterial3D\" id=\"look{i}\"]\n{text}\n");
        l.count += 1;
        own.push(i);
    }
    if own.is_empty() { return l }
    let base = &a.name;
    let paint = |c: [f32; 3]| { let c = c.map(color::linear_to_srgb); format!("Color({}, {}, {}, 1)", n(c[0]), n(c[1]), n(c[2])) };
    // one shader for each kind of material, mostly one for all
    let mut kinds: IndexMap<(bool, bool, bool), String> = IndexMap::new();
    let mut pictures: IndexMap<usize, String> = IndexMap::new();
    let link = |l: &mut Look, kind: &str, file: String, id: &str, bytes: Vec<u8>| {
        l.links += &format!("[ext_resource type=\"{kind}\" path=\"{file}\" id=\"{id}\"]\n");
        l.count += 1;
        l.files.push((file, bytes));
    };
    if all.iter().any(|t| t.width > 0.0) { link(&mut l, "Shader", format!("{base}_line.gdshader"), "line", LINE.into()) }
    for t in &all {
        let key = (t.cut.is_some(), t.see_through, t.both_sides);
        if !kinds.contains_key(&key) {
            let id = if kinds.is_empty() { "toon".to_string() } else { format!("toon{}", kinds.len() + 1) };
            link(&mut l, "Shader", format!("{base}_{id}.gdshader"), &id, shader(key.0, key.1, key.2).into());
            kinds.insert(key, id);
        }
        for (p, what) in t.pictures.iter().zip(["Color", "Shade", "Line"]) {
            let Some((i, (bytes, ext))) = p.filter(|i| !pictures.contains_key(i)).and_then(|i| Some((i, gltf::picture(m, i)?))) else { continue };
            let stem = if all.len() == 1 { format!("{base}_{what}") } else { format!("{base}_{}_{what}", plain(&t.name)) };
            let id = format!("picture{}", pictures.len() + 1);
            link(&mut l, "Texture2D", format!("textures/{stem}.{ext}"), &id, bytes.to_vec());
            pictures.insert(i, id);
        }
        let map = |k: usize| t.pictures[k].and_then(|i| pictures.get(&i)).map(|id| format!("ExtResource(\"{id}\")"));
        let mut own = String::new();
        if t.width > 0.0 {
            l.materials += &format!("[sub_resource type=\"ShaderMaterial\" id=\"line{0}\"]\nshader = ExtResource(\"line\")\nshader_parameter/line = {1}\nshader_parameter/width = {2}\n", t.material, paint(t.line), n(t.width));
            if let Some(p) = map(2) { l.materials += &format!("shader_parameter/width_map = {p}\n") }
            l.materials += "\n";
            l.count += 1;
            own += &format!("next_pass = SubResource(\"line{}\")\n", t.material);
        }
        own += &format!("shader = ExtResource(\"{}\")\n", kinds[&key]);
        for (k, name) in ["color", "shade"].iter().enumerate() { if let Some(p) = map(k) { own += &format!("shader_parameter/{name} = {p}\n") } }
        let c = t.color;
        own += &format!("shader_parameter/color_tint = {}\nshader_parameter/shade_tint = {}\nshader_parameter/shift = {}\nshader_parameter/soft = {}\n", paint([c[0], c[1], c[2]]).replace(", 1)", &format!(", {})", n(c[3]))), paint(t.shade), n(t.shift), n(t.soft));
        if let Some(c) = t.cut { own += &format!("shader_parameter/cut = {}\n", n(c)) }
        l.materials += &format!("[sub_resource type=\"ShaderMaterial\" id=\"look{}\"]\nresource_name = \"{}\"\n{own}\n", t.material, t.name);
        l.count += 1;
    }
    let mut bent = 0;
    let mut last = String::new();
    for (place, part, material) in gltf::drawn(m) {
        let (parent, name, index) = match place {
            Ok(way) => { let way: Vec<String> = way.iter().map(|w| valid(w.strip_suffix("-col").unwrap_or(w))).collect(); (["Model"].into_iter().map(String::from).chain(way[..way.len() - 1].iter().cloned()).collect::<Vec<_>>().join("/"), way[way.len() - 1].clone(), String::new()) }
            Err(name) => {
                let name = valid(&name);
                if last != name { bent += 1; last = name.clone() }
                ("Model/Armature/Skeleton3D".to_string(), name, format!(" index=\"{}\"", bent - 1))
            }
        };
        if !own.contains(&material) { continue }
        let head = format!("[node name=\"{name}\" parent=\"{parent}\"{index}]\n");
        if !l.nodes.contains(&head) { l.nodes += &format!("\n{head}") }
        l.nodes += &format!("surface_material_override/{part} = SubResource(\"look{material}\")\n");
    }
    l
}
fn plain(s: &str) -> String {
    s.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect()
}
/// Five lines for whoever opens the folder.
pub fn readme(a: &Asset) -> String {
    let names: Vec<String> = a.moves.iter().map(|m| if m.r#loop { format!("{} (goes round)", m.name) } else { m.name.clone() }).collect();
    let play = a.moves.iter().find(|m| m.name == "walk").or(a.moves.first());
    let how = match play {
        Some(_) if !a.wheels.is_empty() => "The script on the top node drives it with the arrow keys.".to_string(),
        Some(_) if a.moves.iter().any(|m| m.name == "open") && !a.walks() => "Open and close it from any script: open(), close() or toggle() on the top node.".to_string(),
        Some(m) => format!("Play one from a script on the top node: $Model/AnimationPlayer.play(\"{}\")", m.name),
        None if !a.wheels.is_empty() => "The script on the top node drives it with the arrow keys.".to_string(),
        None if a.loose => "It falls, rolls and can be pushed: it needs a floor with a collision shape below it.".to_string(),
        None => "It stands still, there is nothing to play.".to_string(),
    };
    let solid = if a.walks() { "Collision shape: the node Collision right below the top node, a capsule. Hair and skirts swing only in the .tscn, not in the bare .glb." }
        else if a.loose { "Collision shapes: the nodes Collision... right below the top node." }
        else if !a.exact.is_empty() { "Collision shape: every triangle of what stands still, inside Model (a StaticBody3D below each part), so one can walk through its openings." }
        else if a.solids.is_empty() { "Collision shape: none." }
        else { "Collision shapes: inside Model, a StaticBody3D below each part, so they move along." };
    let light = if a.lamps.is_empty() { "" } else { "6. Light: the nodes Light... of the .tscn, not of the bare .glb. Off: $Light.visible = false. They throw no shadow until you tick it.\n" };
    format!("1. Copy this folder into your Godot project.\n2. Drag {}.tscn into your level.\n3. Moves: {}\n4. {how}\n5. {solid}\n{light}", a.name, if names.is_empty() { "none".into() } else { names.join(", ") })
}
