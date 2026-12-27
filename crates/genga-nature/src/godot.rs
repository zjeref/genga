//! The files Godot needs: the mesh with its three steps, pictures, materials with and without wind, a scene with collision.

use crate::tree::{Part, Pictures, Tree};
use base64::Engine as _;
use genga_core::*;
use std::{fmt::Write as _, path::Path};

/// Widths in metres that may vanish: Godot takes the next step where they are smaller than a pixel. About 30 and 90 m on a screen of 1080 lines.
pub const STEPS: [f32; 2] = [0.045, 0.13];

fn turned(p: Vec3) -> Vec3 {
    vec3(p.x, p.z, -p.y)
}
/// A direction as two 16-bit numbers, the way Godot stores it.
fn octahedron(n: Vec3) -> Vec2 {
    let n = n / (n.x.abs() + n.y.abs() + n.z.abs()).max(1e-12);
    let sign = |v: f32| if v >= 0.0 { 1.0 } else { -1.0 };
    let o = if n.z >= 0.0 { vec2(n.x, n.y) } else { vec2((1.0 - n.y.abs()) * sign(n.x), (1.0 - n.x.abs()) * sign(n.y)) };
    o * 0.5 + 0.5
}
/// One surface of an ArrayMesh, as text. `material` is what stands behind "material": in the file.
pub fn surface(p: &Part, material: &str, steps: [f32; 2]) -> String {
    let n = p.points.len();
    let (mut along, mut up) = (vec![Vec3::ZERO; n], vec![Vec3::ZERO; n]);
    for t in p.near.iter().chain(&p.middle).chain(&p.far) {
        let [a, b, c] = t.map(|i| i as usize);
        let (x, y) = (p.points[b] - p.points[a], p.points[c] - p.points[a]);
        let (u, v) = (p.uvs[b] - p.uvs[a], p.uvs[c] - p.uvs[a]);
        let d = u.perp_dot(v);
        if d.abs() < 1e-14 { continue }
        let area = x.cross(y).length();
        for i in [a, b, c] { along[i] += ((x * v.y - y * u.y) / d).normalize_or_zero() * area; up[i] += ((y * u.x - x * v.x) / d).normalize_or_zero() * area; }
    }
    let mut data: Vec<u8> = p.points.iter().flat_map(|p| turned(*p).to_array()).flat_map(f32::to_le_bytes).collect();
    let mut b = Aabb::EMPTY;
    for i in 0..n {
        b.add(turned(p.points[i]));
        let normal = p.normals[i].normalize_or(Vec3::Z);
        let t = (along[i] - normal * normal.dot(along[i])).try_normalize().unwrap_or_else(|| normal.any_orthonormal_vector());
        let o = octahedron(turned(normal));
        let mut k = octahedron(turned(t));
        k.y = k.y.max(1.0 / 32767.0) * 0.5 + 0.5;
        if normal.cross(t).dot(up[i]) < 0.0 { k.y = 1.0 - k.y }
        let mut four = [o.x, o.y, k.x, k.y].map(|v| (v * 65535.0).clamp(0.0, 65535.0) as u16);
        // to Godot this pair says "compressed in another way"; the other corner is the same direction
        if four[2..] == [0, 65535] { four[2] = 65535 }
        data.extend(four.iter().flat_map(|v| v.to_le_bytes()));
    }
    let extra: Vec<u8> = (0..n).flat_map(|i| {
        let c = p.colors[i].map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
        let u = [p.uvs[i].x, 1.0 - p.uvs[i].y].map(f32::to_le_bytes);
        c.into_iter().chain(u[0]).chain(u[1])
    }).collect();
    let text = |d: &[u8]| base64::engine::general_purpose::STANDARD.encode(d);
    // Godot sees the front where the corners go clockwise
    let index = |t: &[[u32; 3]]| -> String {
        let turns = t.iter().flat_map(|t| [t[0], t[2], t[1]]);
        text(&if n <= 1 << 16 { turns.flat_map(|i| (i as u16).to_le_bytes()).collect::<Vec<u8>>() } else { turns.flat_map(u32::to_le_bytes).collect() })
    };
    let lods: Vec<String> = [&p.middle, &p.far].iter().zip(steps).filter(|(t, _)| !t.is_empty()).map(|(t, w)| format!("{w}, PackedByteArray(\"{}\")", index(t))).collect();
    let three = |v: Vec3| format!("{}, {}, {}", v.x, v.y, v.z);
    // points, normals, tangents, colours, one set of UVs, indices; second version of the layout
    format!("{{\n\"aabb\": AABB({}, {}),\n\"attribute_data\": PackedByteArray(\"{}\"),\n\"format\": 34359742495,\n\"index_count\": {},\n\"index_data\": PackedByteArray(\"{}\"),\n\"lods\": [{}],\n\"material\": {material},\n\"primitive\": 3,\n\"uv_scale\": Vector4(0, 0, 0, 0),\n\"vertex_count\": {n},\n\"vertex_data\": PackedByteArray(\"{}\")\n}}", three(b.min), three(b.size()), text(&extra), p.near.len() * 3, index(&p.near), lods.join(", "), text(&data))
}

const WIND: &str = r#"
// How strong the wind blows, where to (east, south) and how fast it changes.
uniform float wind_strength : hint_range(0.0, 2.0) = 0.5;
uniform vec2 wind_direction = vec2(1.0, 0.35);
uniform float wind_speed : hint_range(0.0, 3.0) = 1.0;

// The colours of the points: r = sway of the whole tree, g = phase of the branch, b = sway of the branch, a = light from the sky.
vec3 wind(vec3 at, vec4 color, mat4 model, float leaf) {
	vec3 origin = model[3].xyz;
	vec2 to = normalize(wind_direction + vec2(0.0001));
	float t = TIME * wind_speed + dot(origin.xz, vec2(0.37, 0.61));
	// gusts roll over the land in the direction of the wind
	float gust = 0.6 + 0.4 * sin(t * 0.43 - dot(origin.xz, to) * 0.12) * sin(t * 0.29 + 1.7);
	float whole = color.r * (0.55 + 0.45 * sin(t * 0.9)) * 0.22;
	float own = color.g * 6.2832;
	float branch = color.b * (0.25 + sin(t * 1.7 + own) * 0.5 + sin(t * 2.9 + own * 2.3) * 0.25) * 0.24;
	vec3 push = vec3(to.x, 0.0, to.y) * (whole + branch) * gust;
	push.y = color.b * sin(t * 2.1 + own * 1.7) * 0.07 * gust;
	// every leaf trembles for itself
	push += leaf * color.b * sin(vec3(5.3, 6.1, 4.7) * t + at.yzx * 7.0) * 0.022 * gust;
	return at + inverse(mat3(model)) * (push * wind_strength);
}
"#;
fn shaders() -> [(&'static str, String); 2] {
    [("tree_leaves.gdshader", format!(r#"shader_type spatial;
render_mode cull_disabled;
// Leaves of Genga's trees: they move in the wind, take light from behind and keep their size far away.
uniform sampler2D picture : source_color, filter_linear_mipmap_anisotropic, repeat_disable;
uniform sampler2D relief : hint_normal, filter_linear_mipmap, repeat_disable;
uniform vec4 tint : source_color = vec4(1.0);
uniform float cut : hint_range(0.0, 1.0) = 0.42;
// how much light comes through a leaf, and how much of the sun still finds its way into the shade of the crown
uniform float glow : hint_range(0.0, 1.0) = 0.38;
uniform float through : hint_range(0.0, 1.0) = 0.22;
uniform vec3 through_color : source_color = vec3(1.0, 0.98, 0.62);
{WIND}
// the two cards with the picture of the whole tree
varying flat float whole_tree;
varying flat float flower;
void vertex() {{
	whole_tree = COLOR.b < 0.001 && COLOR.a > 0.999 ? 1.0 : 0.0;
	flower = COLOR.b > 0.01 && COLOR.a > 0.999 ? 1.0 : 0.0;
	VERTEX = wind(VERTEX, COLOR, MODEL_MATRIX, 1.0);
}}
void fragment() {{
	vec4 c = texture(picture, UV);
	// smaller copies of the picture lose thin leaves; give back what they covered
	vec2 size = vec2(textureSize(picture, 0));
	vec2 a = dFdx(UV) * size, b = dFdy(UV) * size;
	float level = max(0.0, 0.5 * log2(max(dot(a, a), dot(b, b))));
	// a card that is seen from its side goes away before it becomes a line
	vec3 flat_way = normalize(cross(dFdx(VERTEX), dFdy(VERTEX)));
	float facing = abs(dot(flat_way, VIEW));
	ALPHA = c.a * (1.0 + level * 0.22) * max(flower, mix(smoothstep(0.17, 0.48, facing), smoothstep(0.42, 0.62, facing), whole_tree));
	ALPHA_SCISSOR_THRESHOLD = cut;
	ALBEDO = c.rgb * tint.rgb * mix(0.82, 1.0, COLOR.a);
	AO = mix(0.62, 1.0, COLOR.a);
	NORMAL_MAP = texture(relief, UV).xyz;
	NORMAL_MAP_DEPTH = 0.8;
	ROUGHNESS = 0.78;
	SPECULAR = 0.25;
	// both sides are lit by the crown they belong to
	if (!FRONT_FACING) {{ NORMAL = -NORMAL; }}
}}
void light() {{
	float n = dot(NORMAL, LIGHT);
	// a crown is never quite dark inside: the sun comes through leaf after leaf, and gets warmer
	float open = ATTENUATION;
	vec3 color = LIGHT_COLOR;
	if (LIGHT_IS_DIRECTIONAL) {{ open = mix(through, 1.0, ATTENUATION); color *= mix(through_color, vec3(1.0), ATTENUATION); }}
	float front = clamp((n + 0.3) / 1.3, 0.0, 1.0);
	float behind = clamp(0.35 - n * 0.65, 0.0, 1.0) * glow;
	DIFFUSE_LIGHT += color / PI * open * (front + behind * through_color);
	float shine = pow(max(dot(NORMAL, normalize(LIGHT + VIEW)), 0.0), 24.0);
	SPECULAR_LIGHT += LIGHT_COLOR / PI * ATTENUATION * shine * 0.05;
}}
"#)), ("tree_bark.gdshader", format!(r#"shader_type spatial;
// Bark of Genga's trees, moving with the leaves.
uniform sampler2D picture : source_color, filter_linear_mipmap_anisotropic, repeat_enable;
uniform sampler2D relief : hint_normal, filter_linear_mipmap, repeat_enable;
uniform sampler2D orm : hint_default_white, filter_linear_mipmap, repeat_enable;
// moss on the side that the sun does not reach, up to this height in metres
uniform float moss : hint_range(0.0, 1.0) = 0.6;
uniform float moss_height = 1.6;
// snow on what looks to the sky
uniform float snow : hint_range(0.0, 1.0) = 0.0;
uniform vec4 moss_color : source_color = vec4(0.36, 0.42, 0.17, 1.0);
{WIND}
varying vec3 place;
float dice(vec3 p) {{ p = fract(p * vec3(0.1031, 0.1030, 0.0973)); p += dot(p, p.yxz + 33.33); return fract((p.x + p.y) * p.z); }}
float cloud(vec3 p) {{
	vec3 i = floor(p), f = fract(p); f = f * f * (3.0 - 2.0 * f);
	return mix(mix(mix(dice(i), dice(i + vec3(1, 0, 0)), f.x), mix(dice(i + vec3(0, 1, 0)), dice(i + vec3(1, 1, 0)), f.x), f.y),
		mix(mix(dice(i + vec3(0, 0, 1)), dice(i + vec3(1, 0, 1)), f.x), mix(dice(i + vec3(0, 1, 1)), dice(i + vec3(1, 1, 1)), f.x), f.y), f.z);
}}
varying float shady;
varying float upward;
void vertex() {{
	place = VERTEX;
	upward = (mat3(MODEL_MATRIX) * NORMAL).y / length(mat3(MODEL_MATRIX) * NORMAL);
	shady = dot(normalize(mat3(MODEL_MATRIX) * NORMAL), normalize(vec3(-0.45, 0.35, -0.85)));
	VERTEX = wind(VERTEX, COLOR, MODEL_MATRIX, 0.0);
}}
void fragment() {{
	vec3 m = texture(orm, UV).rgb;
	vec3 c = texture(picture, UV).rgb;
	float patches = cloud(place * 2.6) * 0.55 + cloud(place * 9.0) * 0.45;
	float green = pow(clamp(1.0 - place.y / moss_height, 0.0, 1.0), 0.8) * smoothstep(-0.6, 0.8, shady);
	// thin at its rim: there it only fills the furrows
	green = clamp((green * (0.45 + moss) + patches * 0.9 - 0.82) * 2.2, 0.0, 1.0) * step(0.01, moss);
	green *= mix(smoothstep(0.95, 0.65, m.r), 1.0, green);
	c = mix(c, moss_color.rgb * mix(0.62, 1.2, cloud(place * 31.0)), green * 0.85);
	c = mix(c, vec3(0.86, 0.89, 0.93), snow * smoothstep(0.2, 0.6, upward + patches * 0.3 - 0.15));
	ALBEDO = c * mix(0.7, 1.0, smoothstep(0.0, 0.6, COLOR.a));
	NORMAL_MAP = texture(relief, UV).xyz;
	AO = m.r * mix(0.75, 1.0, COLOR.a);
	ROUGHNESS = m.g;
	SPECULAR = 0.3;
}}
"#))]
}

/// Writes one tree or plant. Gives the names of the files; `<name>.tscn` is the one to put into a level.
/// Trees with the same bark share its files.
pub fn write(folder: &Path, name: &str, t: &Tree, p: &Pictures) -> Result<Vec<String>> {
    let mut files = vec![];
    let mut save = |file: String, data: &[u8]| -> Result<()> {
        std::fs::create_dir_all(folder).and_then(|_| std::fs::write(folder.join(&file), data)).map_err(|e| Error::other(format!("cannot write {}: {e}", folder.join(&file).display())))?;
        files.push(file);
        Ok(())
    };
    let bark = &t.bark_name;
    let mut pictures = vec![];
    if !t.wood.near.is_empty() { pictures.extend([(format!("{bark}_color"), p.bark.color_png(), 2), (format!("{bark}_normal"), p.bark.normal_png(), 1), (format!("{bark}_orm"), p.bark_orm.clone(), 2)]) }
    if let Some(l) = &p.leaves { pictures.extend([(format!("{name}_leaves_color"), l.color_png(), 2), (format!("{name}_leaves_normal"), l.normal_png(), 1)]) }
    for (what, data, kind) in pictures {
        save(format!("{what}.png"), &data)?;
        save(format!("{what}.png.import"), import(kind).as_bytes())?;
    }
    for (file, text) in shaders() { if if file.contains("bark") { !t.wood.near.is_empty() } else { p.leaves.is_some() } { save(file.into(), text.as_bytes())? } }

    // every surface: its pictures, a plain material for the mesh, one with wind for the scene
    struct Look { part: String, plain: String, wind: String, pictures: String }
    let picture = |file: &str, id: &str| format!("[ext_resource type=\"Texture2D\" path=\"{file}.png\" id=\"{id}\"]\n");
    let mut looks: Vec<Look> = vec![];
    if !t.wood.near.is_empty() {
        let own = picture(&format!("{bark}_color"), "bark1") + &picture(&format!("{bark}_normal"), "bark2") + &picture(&format!("{bark}_orm"), "bark3");
        looks.push(Look {
            part: surface(&t.wood, "ExtResource(\"bark\")", t.steps), plain: format!("{bark}.tres"),
            wind: format!("shader = ExtResource(\"bark_shader\")\nshader_parameter/picture = ExtResource(\"bark1\")\nshader_parameter/relief = ExtResource(\"bark2\")\nshader_parameter/orm = ExtResource(\"bark3\")\nshader_parameter/moss = {}\nshader_parameter/moss_height = {}\nshader_parameter/snow = {}\n", t.moss, t.height * 0.3, t.snow as u8),
            pictures: own.clone() + "[ext_resource type=\"Shader\" path=\"tree_bark.gdshader\" id=\"bark_shader\"]\n",
        });
        save(format!("{bark}.tres"), format!("[gd_resource type=\"ORMMaterial3D\" format=3]\n\n{own}\n[resource]\nalbedo_texture = ExtResource(\"bark1\")\norm_texture = ExtResource(\"bark3\")\nnormal_enabled = true\nnormal_texture = ExtResource(\"bark2\")\n").as_bytes())?;
    }
    if p.leaves.is_some() {
        let own = picture(&format!("{name}_leaves_color"), "leaves1") + &picture(&format!("{name}_leaves_normal"), "leaves2");
        looks.push(Look {
            part: surface(&t.leaves, "ExtResource(\"leaves\")", t.steps), plain: format!("{name}_leaves.tres"),
            wind: "shader = ExtResource(\"leaves_shader\")\nshader_parameter/picture = ExtResource(\"leaves1\")\nshader_parameter/relief = ExtResource(\"leaves2\")\n".into(),
            pictures: own.clone() + "[ext_resource type=\"Shader\" path=\"tree_leaves.gdshader\" id=\"leaves_shader\"]\n",
        });
        save(format!("{name}_leaves.tres"), format!("[gd_resource type=\"StandardMaterial3D\" format=3]\n\n{own}\n[resource]\ntransparency = 2\nalpha_scissor_threshold = 0.35\ncull_mode = 2\nalbedo_texture = ExtResource(\"leaves1\")\nmetallic_specular = 0.25\nroughness = 0.78\nnormal_enabled = true\nnormal_scale = 0.8\nnormal_texture = ExtResource(\"leaves2\")\nbacklight_enabled = true\nbacklight = Color(0.34, 0.38, 0.15, 1)\ntexture_repeat = false\n").as_bytes())?;
    }
    let ids: Vec<&str> = [(!t.wood.near.is_empty(), "bark"), (p.leaves.is_some(), "leaves")].iter().filter(|x| x.0).map(|x| x.1).collect();
    // plain materials belong to the mesh: whoever takes only the mesh gets a tree that stands still
    let mut mesh = String::from("[gd_resource type=\"ArrayMesh\" format=4]\n\n");
    for (l, id) in looks.iter().zip(&ids) { writeln!(mesh, "[ext_resource type=\"Material\" path=\"{}\" id=\"{id}\"]", l.plain).unwrap() }
    writeln!(mesh, "\n[resource]\nresource_name = \"{name}\"\n_surfaces = [{}]", looks.iter().map(|l| l.part.as_str()).collect::<Vec<_>>().join(", ")).unwrap();
    save(format!("{name}_mesh.tres"), mesh.as_bytes())?;

    let title: String = { let mut c = name.chars(); c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default() };
    let mut head = format!("[gd_scene format=3]\n\n[ext_resource type=\"ArrayMesh\" path=\"{name}_mesh.tres\" id=\"mesh\"]\n");
    for l in &looks { head += &l.pictures }
    for (l, id) in looks.iter().zip(&ids) { write!(head, "\n[sub_resource type=\"ShaderMaterial\" id=\"{id}_wind\"]\n{}", l.wind).unwrap() }
    let over: String = ids.iter().enumerate().map(|(i, id)| format!("surface_material_override/{i} = SubResource(\"{id}_wind\")\n")).collect();
    let model = format!("[node name=\"Model\" type=\"MeshInstance3D\" parent=\".\"]\nmesh = ExtResource(\"mesh\")\n{over}");
    let scene = if let Some((r, free)) = t.trunk {
        // it starts where the roots end, so that it also stops a ball on a slope
        let low = t.wood.points.iter().chain(&t.leaves.points).map(|p| p.z).fold(0.0, f32::min);
        let h = free - low;
        format!("{head}\n[sub_resource type=\"CylinderShape3D\" id=\"trunk\"]\nradius = {r}\nheight = {h}\n\n[node name=\"{title}\" type=\"StaticBody3D\"]\nmetadata/kind = \"plant\"\n\n{model}\n[node name=\"Trunk\" type=\"CollisionShape3D\" parent=\".\"]\ntransform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 0, {}, 0)\nshape = SubResource(\"trunk\")\n", low + h / 2.0)
    } else {
        format!("{head}\n[node name=\"{title}\" type=\"Node3D\"]\nmetadata/kind = \"plant\"\nmetadata/collision = \"none\"\n\n{model}")
    };
    save(format!("{name}.tscn"), scene.as_bytes())?;
    Ok(files)
}

/// Ground as a material that repeats (`<name>.tres`) and a flat piece of `size` metres with it to stand on (`<name>.tscn`).
pub fn ground(folder: &Path, name: &str, g: &crate::Ground, size: f32) -> Result<Vec<String>> {
    let mut files = vec![];
    let mut save = |file: String, data: &[u8]| -> Result<()> {
        std::fs::create_dir_all(folder).and_then(|_| std::fs::write(folder.join(&file), data)).map_err(|e| Error::other(format!("cannot write {}: {e}", folder.join(&file).display())))?;
        files.push(file);
        Ok(())
    };
    let mut own = String::new();
    for (what, data, kind) in [("color", g.picture.color_png(), 2), ("normal", g.picture.normal_png(), 1), ("orm", g.orm_png(), 2)] {
        save(format!("{name}_{what}.png"), &data)?;
        save(format!("{name}_{what}.png.import"), import(kind).as_bytes())?;
        own += &format!("[ext_resource type=\"Texture2D\" path=\"{name}_{what}.png\" id=\"{what}\"]\n");
    }
    save(format!("{name}.tres"), format!("[gd_resource type=\"ORMMaterial3D\" format=3]\n\n{own}\n[resource]\nalbedo_texture = ExtResource(\"color\")\norm_texture = ExtResource(\"orm\")\nnormal_enabled = true\nnormal_texture = ExtResource(\"normal\")\ntexture_filter = 5\n").as_bytes())?;
    // the piece has a material of its own, because one picture covers so many metres
    let k = size / g.wide;
    save(format!("{name}.tscn"), format!("[gd_scene format=3]\n\n{own}\n[sub_resource type=\"ORMMaterial3D\" id=\"ground\"]\nalbedo_texture = ExtResource(\"color\")\norm_texture = ExtResource(\"orm\")\nnormal_enabled = true\nnormal_texture = ExtResource(\"normal\")\ntexture_filter = 5\nuv1_scale = Vector3({k}, {k}, 1)\n\n[sub_resource type=\"PlaneMesh\" id=\"plane\"]\nmaterial = SubResource(\"ground\")\nsize = Vector2({size}, {size})\n\n[sub_resource type=\"BoxShape3D\" id=\"box\"]\nsize = Vector3({size}, 0.5, {size})\n\n[node name=\"Ground\" type=\"StaticBody3D\"]\n\n[node name=\"Model\" type=\"MeshInstance3D\" parent=\".\"]\nmesh = SubResource(\"plane\")\n\n[node name=\"Shape\" type=\"CollisionShape3D\" parent=\".\"]\ntransform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 0, -0.25, 0)\nshape = SubResource(\"box\")\n").as_bytes())?;
    Ok(files)
}
/// How Godot takes in a picture. 1: it holds directions, 2: it does not.
fn import(kind: u8) -> String {
    format!("[remap]\n\nimporter=\"texture\"\ntype=\"CompressedTexture2D\"\n\n[deps]\n\n[params]\n\ncompress/mode=2\ncompress/normal_map={kind}\nmipmaps/generate=true\nprocess/fix_alpha_border=true\ndetect_3d/compress_to=0\n")
}

/// A piece of meadow: one plant many times on `wide` x `wide` metres as a MultiMesh, drawn in one go. Its file is `<name>_patch.tscn`.
/// `count`: how many; without it grass covers the ground, and flowers leave room for grass (`apart` of the plant).
pub fn patch(folder: &Path, name: &str, t: &Tree, wide: f32, count: Option<usize>, seed: u64) -> Result<String> {
    if t.leaves.near.is_empty() || !t.wood.near.is_empty() { return Err(Error::invalid(format!("only plants of cards make a patch (grass, flowers, fern, reeds); \"{}\" has a surface of wood", t.kind))) }
    let b = Aabb::from_points(&t.leaves.points);
    let size = (b.size().x + b.size().y) / 2.0;
    let apart = crate::plant::Plant::named(&t.kind).map_or(1.0, |p| p.apart).max(0.3);
    let n = count.unwrap_or(((wide / (size * 0.72 * apart)).powi(2)) as usize).clamp(1, 20_000);
    let mut r = Rng::new(seed ^ 0x6A55);
    let row = (n as f32).sqrt().ceil() as usize;
    let step = wide / row as f32;
    let mut all: Vec<f32> = vec![];
    for i in 0..n {
        // one in every cell, somewhere in it: no rows, no holes
        let at = vec2((i % row) as f32 + r.range(0.05, 0.95), (i / row) as f32 + r.range(0.05, 0.95)) * step - wide / 2.0;
        let (turn, k) = (r.range(0.0, std::f32::consts::TAU), r.range(0.72, 1.22));
        let (s, c) = (turn.sin() * k, turn.cos() * k);
        all.extend([c, 0.0, s, at.x, 0.0, k * r.range(0.85, 1.15), 0.0, 0.0, -s, 0.0, c, at.y]);
    }
    let numbers: Vec<String> = all.iter().map(|v| { let t = format!("{v:.4}"); t.trim_end_matches('0').trim_end_matches('.').to_string() }).collect();
    let file = format!("{name}_patch.tscn");
    let picture = |what: &str, id: u32| format!("[ext_resource type=\"Texture2D\" path=\"{name}_leaves_{what}.png\" id=\"{id}\"]\n");
    // from further away than 60 times its height nobody sees single plants
    let end = (t.height * 60.0).clamp(18.0, 120.0);
    let text = format!("[gd_scene format=3]\n\n[ext_resource type=\"ArrayMesh\" path=\"{name}_mesh.tres\" id=\"mesh\"]\n[ext_resource type=\"Shader\" path=\"tree_leaves.gdshader\" id=\"shader\"]\n{}{}\n[sub_resource type=\"ShaderMaterial\" id=\"wind\"]\nshader = ExtResource(\"shader\")\nshader_parameter/picture = ExtResource(\"1\")\nshader_parameter/relief = ExtResource(\"2\")\n\n[sub_resource type=\"MultiMesh\" id=\"many\"]\ntransform_format = 1\ninstance_count = {n}\nmesh = ExtResource(\"mesh\")\nbuffer = PackedFloat32Array({})\n\n[node name=\"Patch\" type=\"MultiMeshInstance3D\"]\nmetadata/kind = \"plant\"\nmetadata/collision = \"none\"\nmaterial_override = SubResource(\"wind\")\ncast_shadow = 0\nvisibility_range_end = {end}\nvisibility_range_end_margin = 4.0\nmultimesh = SubResource(\"many\")\n", picture("color", 1), picture("normal", 2), numbers.join(", "));
    std::fs::write(folder.join(&file), text).map_err(|e| Error::other(format!("cannot write {}: {e}", folder.join(&file).display())))?;
    Ok(file)
}
