//! What the window knows about properties beyond their JSON type: ranges, units, choices, what a name
//! refers to, and a line of help. Without an entry a field still works, just plainer.

use crate::calc::Unit;
use genga_core::{Kind, Value, props};
use std::{collections::HashMap, sync::OnceLock};

#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub what: What,
    pub min: f64,
    pub max: f64,
    /// shown as a slider over this range (typing may go beyond it)
    pub slider: Option<(f64, f64)>,
    /// change per pixel of dragging; 0 = by the size of the value
    pub step: f64,
    pub decimals: usize,
    pub unit: Unit,
    pub help: &'static str,
}
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// by the JSON type
    Auto,
    /// a switch that shows the opposite: "Show in Renders" for `hide_render`
    Not,
    Color,
    /// (value, label)
    Choice { options: Vec<(String, String)>, row: bool },
    /// name of a datablock, optionally only objects of one type ("MESH")
    Ref(Kind, Option<&'static str>),
    /// a bone of the object named in the neighbouring `target` or of this armature
    Bone,
    /// a vertex group of the object
    Group,
    Font,
    File(&'static str),
    Long,
}
impl Default for Spec {
    fn default() -> Self {
        Spec { what: What::Auto, min: f64::NEG_INFINITY, max: f64::INFINITY, slider: None, step: 0.0, decimals: 3, unit: Unit::None, help: "" }
    }
}
impl Spec {
    /// `"0..10 ~0..1 m /0.01 .2"`: hard range, slider range, unit, step per pixel, decimals;
    /// `"=A:Label|B"` choices (`row` shows them side by side); `"@object:MESH"` a reference.
    pub fn parse(s: &'static str, help: &'static str) -> Spec {
        let mut o = Spec { help, ..Default::default() };
        let range = |t: &str| {
            let (a, b) = t.split_once("..").unwrap_or((t, ""));
            (a.parse().unwrap_or(f64::NEG_INFINITY), b.parse().unwrap_or(f64::INFINITY))
        };
        for t in s.split_whitespace() {
            match t.as_bytes()[0] {
                b'~' => o.slider = Some(range(&t[1..])),
                b'/' => o.step = t[1..].parse().unwrap_or(0.0),
                b'=' => {
                    let options = t[1..].split('|').map(|c| match c.split_once(':') {
                        Some((v, l)) => (v.into(), l.replace('_', " ")),
                        // a value with small letters is its own label
                        None if c.contains(|c: char| c.is_ascii_lowercase()) => (c.replace('_', " "), c.replace('_', " ")),
                        None => (c.into(), title(c)),
                    }).collect();
                    o.what = What::Choice { options, row: false };
                }
                b'@' => {
                    let (k, f) = t[1..].split_once(':').map_or((&t[1..], None), |(k, f)| (k, Some(f)));
                    o.what = match k {
                        "bone" => What::Bone,
                        "group" => What::Group,
                        "font" => What::Font,
                        "long" => What::Long,
                        "file" => What::File(f.unwrap_or("")),
                        k => What::Ref(Kind::parse(k).expect("datablock kind"), f),
                    };
                }
                _ if t.contains("..") => (o.min, o.max) = range(t),
                b'.' => o.decimals = t[1..].parse().unwrap_or(3),
                _ => match t {
                    "m" => o.unit = Unit::Length,
                    "deg" => (o.unit, o.decimals) = (Unit::Angle, 2),
                    "degrees" => (o.unit, o.decimals) = (Unit::Degrees, 2),
                    "%" => (o.unit, o.decimals) = (Unit::Percent, 1),
                    "pct" => (o.unit, o.decimals) = (Unit::Hundred, 0),
                    "px" => (o.unit, o.decimals) = (Unit::Pixels, 2),
                    "fr" => (o.unit, o.decimals) = (Unit::Frames, 1),
                    "s" => o.unit = Unit::Seconds,
                    "W" => (o.unit, o.decimals) = (Unit::Watts, 2),
                    "K" => (o.unit, o.decimals) = (Unit::Kelvin, 0),
                    "mm" => (o.unit, o.decimals) = (Unit::Millimetres, 1),
                    "kg" => o.unit = Unit::Mass,
                    "m/s" => o.unit = Unit::Speed,
                    "color" => o.what = What::Color,
                    "row" => {
                        if let What::Choice { row, .. } = &mut o.what {
                            *row = true;
                        }
                    }
                    t => unreachable!("spec {s}: {t}"),
                },
            }
        }
        if o.unit == Unit::Length {
            o.decimals = 4;
        }
        o
    }
}

/// "NEAREST_SURFACEPOINT" -> "Nearest Surfacepoint", "use_auto_x" -> "Auto X"
pub fn title(s: &str) -> String {
    let s = s.strip_prefix("use_").unwrap_or(s);
    s.split(['_', ' ']).filter(|w| !w.is_empty()).map(|w| {
        let l = w.to_lowercase();
        l[..1].to_uppercase() + &l[1..]
    }).collect::<Vec<_>>().join(" ")
}

/// What a person calls the thing at a path: `...inputs["Base Color"]` -> "Base Color",
/// `render.use_denoising` -> "Denoising", `location.x` -> "Location X".
pub fn label(path: &str) -> String {
    use props::Seg;
    let segs = props::parse_path(path).unwrap_or_default();
    let mut end = segs.len();
    let mut tail = String::new();
    while end > 0 {
        end -= 1;
        match &segs[end] {
            Seg::Key(k) => return format!("{k}{tail}"),
            Seg::Index(i) => tail = format!(" {}{tail}", i + 1),
            Seg::Name(n) if end > 0 && matches!(&**n, "x" | "y" | "z" | "w" | "default_value") => {
                if n != "default_value" {
                    tail = format!(" {}{tail}", n.to_uppercase());
                }
            }
            Seg::Name(n) => return title(n) + &tail,
        }
    }
    title(path)
}

/// Look up the entry for a path. `block` is the datablock's JSON (to see types of modifiers and nodes).
pub fn spec(kind: Kind, block: &Value, path: &str) -> Spec {
    use props::Seg;
    let Ok(segs) = props::parse_path(path) else { return Spec::default() };
    let mut names: Vec<&str> = segs.iter().filter_map(|s| if let Seg::Name(n) = s { Some(&**n) } else { None }).collect();
    // one axis of a vector is like the whole
    if names.len() > 1 && matches!(names.last(), Some(&("x" | "y" | "z" | "w"))) {
        names.pop();
    }
    // sockets carry their own range
    if let [Seg::Name(t), Seg::Name(ns), Seg::Key(node), Seg::Name(io), Seg::Key(socket), ..] = &segs[..] {
        if t == "node_tree" && ns == "nodes" {
            let ty = block["node_tree"]["nodes"][node]["type"].as_str().unwrap_or("");
            if let Ok(d) = genga_core::node_def(ty) {
                let s = if io == "outputs" { d.output(socket) } else { d.input(socket) };
                if let Some(s) = s {
                    return socket_spec(s);
                }
            }
        }
    }
    let field = names.last().copied().unwrap_or("");
    let ty = match &segs[..] {
        [Seg::Name(l), at, ..] if matches!(&**l, "modifiers" | "constraints" | "strips") => {
            let list = &block[l.as_str()];
            let item = match at {
                Seg::Index(i) => list.get(*i),
                Seg::Key(n) => list.as_array().and_then(|a| a.iter().find(|m| m["name"] == **n)),
                _ => None,
            };
            item.and_then(|m| m["type"].as_str()).unwrap_or("")
        }
        _ => "",
    };
    let t = table();
    let path = names.join(".");
    [format!("{ty}.{field}"), format!("{}.{path}", kind.label()), path, field.to_string()].iter().find_map(|k| t.get(&**k)).cloned().unwrap_or_default()
}
pub fn socket_spec(s: &genga_core::SocketDef) -> Spec {
    let mut o = Spec { min: s.min as f64, max: s.max as f64, ..Default::default() };
    if s.kind == genga_core::SocketKind::Color {
        o.what = What::Color;
    }
    if s.max.is_finite() && s.min.is_finite() && s.max - s.min <= 1.001 {
        o.slider = Some((o.min, o.max));
    }
    if matches!(&*s.name, "Rotation" | "Angle" | "Hue Shift") {
        (o.unit, o.decimals) = (Unit::Angle, 2);
    }
    o
}

fn table() -> &'static HashMap<&'static str, Spec> {
    static T: OnceLock<HashMap<&'static str, Spec>> = OnceLock::new();
    T.get_or_init(|| TABLE.iter().map(|(k, s, h)| (*k, Spec::parse(s, h))).collect())
}

/// path (or `TYPE.field`, or `kind.path`), how to show it, help
const TABLE: &[(&str, &str, &str)] = &[
    // object
    ("location", "m", "Place of the object, relative to its parent"),
    ("rotation_euler", "deg", "Turn around the X, Y and Z axis"),
    ("rotation_quaternion", "-1..1", "Rotation as a quaternion (W, X, Y, Z)"),
    ("rotation_axis_angle", "", "Angle, then the axis"),
    ("rotation_mode", "=XYZ:XYZ_Euler|XZY:XZY_Euler|YXZ:YXZ_Euler|YZX:YZX_Euler|ZXY:ZXY_Euler|ZYX:ZYX_Euler|QUATERNION:Quaternion_(WXYZ)|AXIS_ANGLE:Axis_Angle", "In which order the turns are applied"),
    ("scale", "", "Size factor along each axis"),
    ("parent", "@object", "This object moves with its parent"),
    ("parent_bone", "@bone", "Attach to this bone of the parent"),
    ("hide_viewport", "", "Do not show it in the 3D view"),
    ("hide_render", "", "Leave it out of renders"),
    ("hide_select", "", "Clicks in the 3D view go through it"),
    ("visible_camera", "", "The camera sees it directly"),
    ("visible_diffuse", "", "It adds to bounced light"),
    ("visible_glossy", "", "It shows in reflections"),
    ("visible_transmission", "", "It shows through glass"),
    ("visible_shadow", "", "It casts shadows"),
    ("is_shadow_catcher", "", "Only the shadows and reflections on it show: for putting things into footage"),
    ("is_holdout", "", "It cuts a hole into the picture"),
    ("object.color", "color", "Used by the Object Info node and the solid view's object colours"),
    ("pass_index", "0..32767", "A number that materials can read"),
    ("display_type", "=TEXTURED|SOLID|WIRE|BOUNDS", "How it is drawn in the 3D view"),
    ("empty_display_type", "=PLAIN_AXES|ARROWS|SINGLE_ARROW|CIRCLE|CUBE|SPHERE|CONE", "How the empty looks"),
    ("empty_display_size", "0.0001.. m", "How big the empty is drawn"),
    ("instance_collection", "@collection", "Show a copy of a whole collection here"),
    ("animation.step", "0..24", "Hold every pose for this many frames: 2 is the classic anime look, 0 is smooth"),
    ("animation.action", "@action", "The animation that plays"),
    // mesh
    ("active_uv", "", ""),
    // modifiers
    ("SUBSURF.levels", "0..6 ~0..6", "Subdivisions in the 3D view"),
    ("SUBSURF.render_levels", "0..8 ~0..6", "Subdivisions in renders"),
    ("SUBSURF.subdivision_type", "=CATMULL_CLARK:Catmull-Clark|SIMPLE:Simple row", "Smooth the shape, or only add polygons"),
    ("MIRROR.merge_threshold", "0.. m /0.0005", "Points closer than this to the mirror plane are joined"),
    ("mirror_object", "@object", "Mirror at this object's origin instead of the own one"),
    ("ARRAY.fit_type", "=FIXED_COUNT:Fixed_Count|FIT_LENGTH:Fit_Length|FIT_CURVE:Fit_Curve", "How many copies are made"),
    ("ARRAY.count", "1..10000 ~1..50", "Number of copies"),
    ("fit_length", "0.. m", "Fill this length with copies"),
    ("ARRAY.curve", "@object:CURVE", "Fill the length of this curve"),
    ("constant_offset_displace", "m", ""),
    ("offset_object", "@object", "Each copy moves, turns and scales like this object"),
    ("merge_threshold", "0.. m /0.0005", "Join points closer than this"),
    ("SOLIDIFY.thickness", "m /0.001", "Thickness of the shell"),
    ("SOLIDIFY.offset", "-1..1 ~-1..1", "-1 grows inwards, 1 outwards"),
    ("vertex_group", "@group", "Limit the effect to this vertex group"),
    ("BEVEL.width", "0.. m /0.001", "Size of the bevel"),
    ("BEVEL.segments", "1..100 ~1..10", "More segments make a round bevel"),
    ("BEVEL.profile", "0..1 ~0..1", "0.5 is round, 1 is square"),
    ("BEVEL.limit_method", "=NONE|ANGLE|WEIGHT|VGROUP:Vertex_Group", "Which edges are bevelled"),
    ("BEVEL.affect", "=EDGES|VERTICES row", ""),
    ("angle_limit", "0..3.1416 deg", "Only edges sharper than this"),
    ("split_angle", "0..3.1416 deg", ""),
    ("BOOLEAN.operation", "=INTERSECT|UNION|DIFFERENCE row", "Keep the overlap, join both, or cut the other object out"),
    ("BOOLEAN.object", "@object:MESH", "The other object"),
    ("decimate_type", "=COLLAPSE|UNSUBDIV:Un-Subdivide|DISSOLVE:Planar row", "How polygons are removed"),
    ("DECIMATE.ratio", "0..1 ~0..1", "Share of the triangles that stays"),
    ("DECIMATE.iterations", "0..20", ""),
    ("voxel_size", "0.0001.. m /0.001", "Smaller keeps more detail and makes more polygons"),
    ("WIREFRAME.thickness", "0.. m /0.001", ""),
    ("SCREW.angle", "deg", "How far it is turned"),
    ("SCREW.screw_offset", "m", "Rise per turn"),
    ("SCREW.iterations", "1..1000", "Number of turns"),
    ("SCREW.steps", "2..1024", "Steps per turn"),
    ("axis", "=X|Y|Z row", ""),
    ("SKIN.radius", "0.. m", ""),
    ("branch_smoothing", "0..1 ~0..1", ""),
    ("BUILD.frame_start", "fr", ""),
    ("frame_duration", "1.. fr", ""),
    ("threshold", "0..1 ~0..1", ""),
    ("SCATTER.object", "@object", "The object that is spread over the surface"),
    ("SCATTER.collection", "@collection", "Pick at random from this collection"),
    ("density", "0.. /0.05", "Copies per square metre"),
    ("SCATTER.count", "0..10000000", "Exact number of copies; 0 uses the density"),
    ("distance_min", "0.. m", "Copies keep at least this distance"),
    ("scale_min", "0..", ""),
    ("scale_max", "0..", ""),
    ("align_to_normal", "0..1 ~0..1", "0 stands upright, 1 follows the surface"),
    ("random_rotation", "0..6.2832 deg", "Random turn around the own axis"),
    ("random_tilt", "0..3.1416 deg", ""),
    ("SCATTER.offset", "m", ""),
    ("ARMATURE.object", "@object:ARMATURE", "The skeleton that moves this mesh"),
    ("use_deform_preserve_volume", "", "Keeps elbows and knees from collapsing"),
    ("DISPLACE.strength", "", "How far points move"),
    ("mid_level", "0..1 ~0..1", "Texture value that does not move anything"),
    ("DISPLACE.direction", "=NORMAL|X|Y|Z|RGB:RGB_to_XYZ", ""),
    ("texture.type", "=CLOUDS|VORONOI|MUSGRAVE|WOOD|MARBLE|STUCCI|IMAGE|NONE", ""),
    ("texture.noise_scale", "0.0001.. /0.005", "Size of the pattern"),
    ("texture.noise_depth", "0..24", "Fine detail"),
    ("texture.image", "@image", ""),
    ("deform_method", "=TWIST|BEND|TAPER|STRETCH row", ""),
    ("deform_axis", "=X|Y|Z row", ""),
    ("SIMPLE_DEFORM.angle", "deg", ""),
    ("origin", "@object", "Bend around this object"),
    ("limits", "0..1", "Part of the shape that is changed"),
    ("SMOOTH.factor", "", ""),
    ("SMOOTH.iterations", "0..1000 ~0..30", ""),
    ("cast_type", "=SPHERE|CYLINDER|CUBOID row", ""),
    ("WAVE.height", "m", ""),
    ("WAVE.width", "m", ""),
    ("SHRINKWRAP.target", "@object:MESH", "The surface to wrap onto"),
    ("wrap_method", "=NEAREST_SURFACEPOINT:Nearest_Surface_Point|PROJECT|NEAREST_VERTEX", ""),
    ("SHRINKWRAP.offset", "m", "Distance from the surface"),
    ("CURVE.object", "@object:CURVE", "Bend along this curve"),
    ("OCEAN.resolution", "1..32 ~1..16", "Detail of the surface"),
    ("choppiness", "0..4 ~0..4", ""),
    ("wind_velocity", "0.. m/s", ""),
    ("spatial_size", "0.. m", ""),
    ("pin_group", "@group", "Points of this group stay where they are"),
    ("CLOTH.quality", "1..80 ~1..20", "Steps per frame: more is stiffer and slower"),
    ("CLOTH.mass", "0.. kg", "Per point"),
    ("tension_stiffness", "0..", ""),
    ("bending_stiffness", "0..", "Low for silk, high for leather"),
    ("collision_distance", "0.. m /0.0005", ""),
    ("COLLISION.thickness", "0.. m /0.001", ""),
    ("COLLISION.friction", "0..1 ~0..1", ""),
    // constraints
    ("influence", "0..1 ~0..1", "0 switches it off, 1 is full strength"),
    ("target", "@object", "The object this follows"),
    ("subtarget", "@bone", "A bone of the target"),
    ("pole_target", "@object", "Where the knee or elbow points"),
    ("pole_subtarget", "@bone", ""),
    ("pole_angle", "deg", ""),
    ("chain_count", "0..255", "How many bones bend; 0 = up to the root"),
    ("limit_mode", "=LIMITDIST_INSIDE:Inside|LIMITDIST_OUTSIDE:Outside|LIMITDIST_ONSURFACE:On_Surface", ""),
    ("track_axis", "=X|Y|Z|NEGATIVE_X:-X|NEGATIVE_Y:-Y|NEGATIVE_Z:-Z row", "The axis that points at the target"),
    ("up_axis", "=X|Y|Z|NEGATIVE_X:-X|NEGATIVE_Y:-Y|NEGATIVE_Z:-Z row", "The axis that stays up"),
    ("lock_axis", "=X|Y|Z|NEGATIVE_X:-X|NEGATIVE_Y:-Y|NEGATIVE_Z:-Z row", ""),
    ("forward_axis", "=X|Y|Z|NEGATIVE_X:-X|NEGATIVE_Y:-Y|NEGATIVE_Z:-Z row", ""),
    ("FOLLOW_PATH.target", "@object:CURVE", "The curve to ride along"),
    ("offset_factor", "0..1 ~0..1", "Place on the curve: animate this"),
    ("distance", "0.. m", ""),
    ("rest_length", "0.. m", "0 measures it at rest"),
    ("FLOOR.offset", "m", ""),
    // physics
    ("rigid_body.type", "=ACTIVE|PASSIVE row", "Active bodies move, passive ones are only hit"),
    ("rigid_body.mass", "0.001.. kg", ""),
    ("collision_shape", "=BOX|SPHERE|CAPSULE|CYLINDER|CONE|CONVEX_HULL|MESH", "Simple shapes are fast; use Mesh for hollow things"),
    ("friction", "0.. ~0..1", ""),
    ("restitution", "0..1 ~0..1", "Bounciness"),
    ("linear_damping", "0..1 ~0..1", ""),
    ("angular_damping", "0..1 ~0..1", ""),
    ("kinematic", "", "Follow the animation until this is switched off"),
    ("initial_velocity", "m/s", "Speed at the first frame"),
    ("initial_angular_velocity", "deg", "Spin at the first frame, per second"),
    ("force_field.type", "=FORCE|WIND|VORTEX|TURBULENCE|DRAG", ""),
    ("falloff_power", "0..10", "0 = the same everywhere"),
    ("distance_max", "0.. m", "0 = unlimited"),
    // particles
    ("particle_systems.count", "0..10000000", "How many are made"),
    ("lifetime", "1.. fr", ""),
    ("lifetime_random", "0..1 ~0..1", ""),
    ("emit_from", "=VERT:Vertices|FACE:Faces|VOLUME row", ""),
    ("normal_velocity", "m/s", "Speed away from the surface"),
    ("object_velocity", "m/s", "Speed along the object's axes"),
    ("random_velocity", "0.. m/s", ""),
    ("angular_velocity", "deg", "Spin per second"),
    ("particle_systems.gravity", "~-1..1", "Share of the scene's gravity"),
    ("drag", "0..1 ~0..1", ""),
    ("particle_systems.size", "0.. m /0.001", ""),
    ("size_random", "0..1 ~0..1", ""),
    ("grow", "0..1 ~0..1", "Share of the life spent growing"),
    ("shrink", "0..1 ~0..1", "Share of the life spent shrinking"),
    ("instance_object", "@object", "Draw this object at every particle"),
    ("particle_systems.shape", "=SPHERE|CUBE|PETAL|BILLBOARD|STREAK", ""),
    ("particle_systems.material", "@material", ""),
    ("bounce", "0..1 ~0..1", ""),
    ("frame_start", "fr", ""),
    ("frame_end", "fr", ""),
    // light
    ("light.type", "=POINT|SUN|SPOT|AREA row", ""),
    ("light.color", "color", ""),
    ("energy", "0.. W /0.5", "Power of the lamp; for a sun, watts per square metre"),
    ("temperature", "800..20000 K ~1000..12000", "3200 is a warm lamp, 6500 daylight, 9000 blue sky"),
    ("shadow_soft_size", "0.. m /0.005", "Bigger lamps make softer shadows"),
    ("light.angle", "0..3.1416 deg", "Size of the sun in the sky: bigger makes softer shadows"),
    ("spot_size", "0.0175..3.1416 deg", "Width of the cone"),
    ("spot_blend", "0..1 ~0..1", "Softness of the edge"),
    ("light.shape", "=SQUARE|RECTANGLE|DISK|ELLIPSE", ""),
    ("light.size", "0.. m /0.005", ""),
    ("light.size_y", "0.. m /0.005", ""),
    ("diffuse_factor", "0.. ~0..1", ""),
    ("specular_factor", "0.. ~0..1", ""),
    // camera
    ("camera.type", "=PERSP:Perspective|ORTHO:Orthographic|PANO:Panoramic row", ""),
    ("lens", "1..5000 mm /0.2", "24 is wide, 50 normal, 85 a portrait, 200 far away"),
    ("sensor_width", "1.. mm", ""),
    ("sensor_height", "1.. mm", ""),
    ("sensor_fit", "=AUTO|HORIZONTAL|VERTICAL", ""),
    ("ortho_scale", "0.0001.. m", "Size of what is visible"),
    ("clip_start", "0.0001.. m", ""),
    ("clip_end", "0.001.. m /0.5", ""),
    ("shift_x", "", ""),
    ("shift_y", "", ""),
    ("focus_object", "@object", "Keep this sharp"),
    ("focus_distance", "0.. m", "What is this far away is sharp"),
    ("aperture_fstop", "0.1.. ~0.5..16", "Small numbers blur more"),
    ("aperture_blades", "0..16", "0 is round"),
    ("aperture_rotation", "deg", ""),
    ("aperture_ratio", "0.01..", "2 stretches the blur like an anamorphic lens"),
    // curve and text
    ("dimensions", "=2D:2D|3D:3D row", "Flat with a filled inside, or free in space"),
    ("bones.head", "m", "Where the bone begins, in the armature's own space"),
    ("bones.tail", "m", "Where the bone ends"),
    ("bones.roll", "deg", "Turn around the bone's own length"),
    ("bones.parent", "@bone", "The bone that carries this one"),
    ("springs.radius", "0.. m", "Thickness of the chain when it touches a collider"),
    ("springs.gravity", "0..", "Pull downwards"),
    ("springs.colliders.bone", "@bone", "The bone that carries the ball"),
    ("springs.colliders.offset", "m", "Middle of the ball, seen from the bone"),
    ("springs.colliders.tail", "m", "Other end when it is a capsule; the same as the offset for a ball"),
    ("springs.colliders.radius", "0.. m", ""),
    ("resolution_u", "1..1024 ~1..64", "Points between two control points"),
    ("bevel_depth", "0.. m /0.001", "Radius of the tube"),
    ("bevel_resolution", "0..32 ~0..12", ""),
    ("bevel_object", "@object:CURVE", "Use this curve as the cross-section"),
    ("taper_object", "@object:CURVE", "This curve sets the thickness along the way"),
    ("extrude", "0.. m /0.001", ""),
    ("curve.offset", "m /0.001", ""),
    ("bevel_factor_start", "0..1 ~0..1", "Draw from here"),
    ("bevel_factor_end", "0..1 ~0..1", "Draw up to here: animate it to grow the line"),
    ("body", "@long", "The text"),
    ("font", "@font", ""),
    ("text.size", "0.0001.. m", ""),
    ("align_x", "=LEFT|CENTER|RIGHT row", ""),
    ("align_y", "=TOP_BASELINE|TOP|CENTER|BOTTOM", ""),
    ("space_character", "0..10", ""),
    ("space_line", "0..10", ""),
    ("text.width", "0.. m", "Wrap lines at this width; 0 = never"),
    ("segments", "3..2048", ""),
    ("rings", "3..2048", ""),
    ("mesh.primitive.vertices", "3..4096", "Corners around"),
    ("mesh.primitive.size", "0.0001.. m", ""),
    ("subdivisions", "0..8", ""),
    ("radius1", "0.. m", ""),
    ("radius2", "0.. m", ""),
    ("major_radius", "0.0001.. m", ""),
    ("minor_radius", "0.0001.. m", ""),
    ("major_segments", "3..2048", ""),
    ("minor_segments", "3..2048", ""),
    // material and world
    ("use_backface_culling", "", "Do not draw the back of surfaces"),
    ("diffuse_color", "color", "Colour in the solid view"),
    ("mist_start", "0.. m", "The fog begins this far from the camera"),
    ("mist_depth", "0.. m", "Things vanish this much further away"),
    ("mist_color", "color", ""),
    // scene
    ("scene.frame_start", "", "First frame of the film"),
    ("scene.frame_end", "", "Last frame of the film"),
    ("frame_current", "", ""),
    ("fps", "1..240", "24 for film and anime, 30 for social media, 60 for games"),
    ("figures_every", "1..12", "Figures get a new drawing only every so many frames, while the camera moves in every one: 2 as in anime, 1 = off. Seen while playing and in renders"),
    ("scene.camera", "@object:CAMERA", "The camera that renders"),
    ("scene.world", "@world", ""),
    ("gravity", "", "Metres per second squared"),
    ("cursor_location", "m", ""),
    ("render.engine", "=PATH:Path_Tracer|FAST:Fast|TOON:Anime_(Toon)|SOLID:Solid", "Path Tracer is realistic, Fast is a quick version of it, Anime draws cel shading with ink lines"),
    ("render.device", "=AUTO:Automatic|OPTIX:RTX_(OptiX)|CUDA|CPU", "Which hardware renders"),
    ("resolution_x", "1..16384 px /1", ""),
    ("resolution_y", "1..16384 px /1", ""),
    ("resolution_percentage", "1..400 ~1..100 pct", "Render smaller for a quick test"),
    ("render.samples", "1..65536 /1", "Rays per pixel in final pictures: more is cleaner and slower"),
    ("preview_samples", "1..65536 /1", "Rays per pixel in the 3D view"),
    ("use_adaptive_sampling", "", "Stop early where the picture is already clean"),
    ("adaptive_threshold", "0..1 /0.0005 .4", "Smaller is cleaner"),
    ("use_denoising", "", "Remove the last noise"),
    ("denoiser", "=AUTO:Automatic|OPTIX|BUILTIN:Built_in", ""),
    ("upscale", "=AUTO:For_films|ON|OFF", "Trace a quarter of the pixels and let the AI draw the full size: PATH is 10 to 20 times faster (NVIDIA RTX)"),
    ("max_bounces", "0..1024 ~0..32", "How often light bounces"),
    ("diffuse_bounces", "0..1024 ~0..32", ""),
    ("glossy_bounces", "0..1024 ~0..32", ""),
    ("transmission_bounces", "0..1024 ~0..32", "Raise it when glass looks black"),
    ("transparent_max_bounces", "0..1024 ~0..32", ""),
    ("volume_bounces", "0..1024 ~0..32", ""),
    ("sample_clamp_direct", "0..", "Limits bright dots; 0 = off"),
    ("sample_clamp_indirect", "0..", "Limits bright dots from bounced light; 0 = off"),
    ("blur_glossy", "0..100", ""),
    ("use_caustics", "", "Bright patterns of light through glass and off mirrors"),
    ("seed", "0..4294967295 /0.2", ""),
    ("use_animated_seed", "", "Different noise every frame"),
    ("filter_width", "0.01..10 px", "Softness of the picture"),
    ("film_transparent", "", "No background: the picture gets an alpha channel"),
    ("motion_blur_shutter", "0.. ~0..1", "How much of a frame the shutter is open"),
    ("motion_blur_steps", "1..64", ""),
    ("render.filepath", "@file:folder", "Where films and picture sequences go"),
    ("video_quality", "0..51 ~0..51", "0 is best, 18 looks lossless, 28 is small"),
    ("view_transform", "=AgX:AgX|Filmic:Filmic|Standard:Standard|Raw:Raw", "AgX for realistic pictures, Standard for exact colours (anime, graphics)"),
    ("look", "=None:None|Very_High_Contrast|High_Contrast|Medium_High_Contrast|Medium_Low_Contrast|Low_Contrast|Punchy|Greyscale", ""),
    ("exposure", "~-5..5", "Brighter or darker, in stops"),
    ("gamma", "0..5 ~0..5", ""),
    ("line.mode", "=AUTO:Automatic|ON|OFF row", "Automatic draws lines with the anime engine only"),
    ("line.thickness", "0.. ~0..10 px", "At 1080p; other sizes scale along"),
    ("line.color", "color", ""),
    ("color_from_surface", "0..1 ~0..1", "Tint the lines with the colour of the surface"),
    ("crease_angle", "0..3.1416 deg", ""),
    ("distance_fade", "0..1 ~0..1", "Thinner lines far away"),
    ("wobble", "0.. ~0..5 px", "Hand-drawn shake"),
    ("wobble_step", "1..24", "Frames until the lines are redrawn"),
    ("bloom", "0.. ~0..1", "Glow around bright things"),
    ("bloom_threshold", "0..", ""),
    ("bloom_radius", "0..1 ~0..0.5", ""),
    ("bloom_color", "color", ""),
    ("streaks", "0.. ~0..1", ""),
    ("chromatic_aberration", "0.. ~0..1", ""),
    ("lens_distortion", "-1..1 ~-1..1", ""),
    ("vignette", "0..1 ~0..1", ""),
    ("sharpen", "0.. ~0..1", ""),
    ("contrast", "-1..1 ~-1..1", ""),
    ("saturation", "-1..1 ~-1..1", ""),
    ("post.temperature", "-1..1 ~-1..1", "Blue to orange"),
    ("tint", "-1..1 ~-1..1", ""),
    ("lift", "", ""),
    ("gain", "0..", ""),
    ("diffusion", "0..1 ~0..1", "Soft light over the picture, like anime compositing"),
    ("film_grain", "0..1 ~0..1", ""),
    ("paper", "0..1 ~0..1", ""),
    ("posterize", "0..64", "Colour levels; 0 = off"),
    ("halftone", "0..1 ~0..1", "Comic dots in the shadows"),
    ("halftone_scale", "1..100 px", ""),
    ("letterbox", "0..10", "Cinema bars: 2.39 is wide screen, 0 = off"),
    // tools
    ("snap_element", "=INCREMENT|VERTEX|EDGE|FACE|GRID", ""),
    ("proportional_falloff", "=SMOOTH|SPHERE|ROOT|SHARP|LINEAR|CONSTANT", ""),
    ("proportional_size", "0.0001.. m", ""),
    ("transform_pivot_point", "=BOUNDING_BOX_CENTER|CURSOR:3D_Cursor|INDIVIDUAL_ORIGINS|MEDIAN_POINT|ACTIVE_ELEMENT", ""),
    ("transform_orientation", "=GLOBAL|LOCAL|NORMAL|VIEW|CURSOR", ""),
    ("use_keyframe_insert_auto", "", "Changing a value sets a key"),
    // images and strips
    ("colorspace", "=sRGB:sRGB|Non-Color:Non-Color|Linear_Rec.709", "Non-Color for normal maps, roughness and masks"),
    ("filepath", "@file:", ""),
    ("volume", "0.. ~0..2", ""),
    ("pan", "-1..1 ~-1..1", ""),
    ("opacity", "0..1 ~0..1", ""),
    ("duck", "0..1 ~0..1", "Go quiet while speech plays"),
    ("fade_in", "0.. fr", ""),
    ("fade_out", "0.. fr", ""),
];

#[cfg(test)]
mod tests {
    #[test]
    fn labels_from_paths() {
        for (p, l) in [("node_tree.nodes[\"Principled BSDF\"].inputs[\"Base Color\"]", "Base Color"), ("node_tree.nodes[\"A\"].inputs[\"Roughness\"].default_value", "Roughness"), ("location.x", "Location X"), ("render.use_denoising", "Denoising"), ("shape_keys[\"Smile\"]", "Smile")] {
            assert_eq!(super::label(p), l);
        }
    }

    use super::*;
    use genga_core::*;
    #[test]
    fn specs_are_found_by_type_kind_and_field() {
        let mut d = Doc::startup();
        d.object_mut("Cube").unwrap().modifiers.push(Modifier::new(ModifierKind::from_type("SOLIDIFY").unwrap()));
        let v = d.to_value(Kind::Object, "Cube").unwrap();
        let s = spec(Kind::Object, &v, "modifiers[\"Solidify\"].offset");
        assert_eq!((s.min, s.max, s.slider), (-1.0, 1.0, Some((-1.0, 1.0))));
        assert_eq!(spec(Kind::Object, &v, "rotation_euler").unit, Unit::Angle);
        let l = d.to_value(Kind::Light, "Light").unwrap();
        assert_eq!(spec(Kind::Light, &l, "color").what, What::Color);
        let m = d.to_value(Kind::Material, "Material").unwrap();
        let s = spec(Kind::Material, &m, "node_tree.nodes[\"Principled BSDF\"].inputs[\"Roughness\"].default_value");
        assert_eq!(s.slider, Some((0.0, 1.0)));
    }
    /// Every choice in the table must be one the data model accepts.
    #[test]
    fn choices_match_the_data_model() {
        let check = |kind: Kind, mut root: Value, path: &str| {
            let spec = spec(kind, &root, path);
            let What::Choice { options, .. } = &spec.what else { panic!("{path} has no choices") };
            let mut d = Doc::startup();
            let name = d.names(kind)[0].to_string();
            for (v, _) in options {
                let at = path.split('.').fold(&mut root, |r, s| match s.parse::<usize>() {
                    Ok(i) => &mut r[i],
                    _ => &mut r[s],
                });
                *at = json!(v);
                d.set_value(kind, &name, root.clone()).unwrap_or_else(|e| panic!("{path} = {v}: {e}"));
            }
        };
        let d = Doc::startup();
        let scene = d.to_value(Kind::Scene, "").unwrap();
        for p in ["render.engine", "render.device", "render.denoiser", "render.upscale", "view.view_transform", "view.look", "line.mode", "tool.snap_element", "tool.proportional_falloff", "tool.transform_pivot_point", "tool.transform_orientation"] {
            check(Kind::Scene, scene.clone(), p);
        }
        for p in ["rotation_mode", "display_type", "empty_display_type"] {
            check(Kind::Object, d.to_value(Kind::Object, "Cube").unwrap(), p);
        }
        for p in ["type", "shape"] {
            check(Kind::Light, d.to_value(Kind::Light, "Light").unwrap(), p);
        }
        for p in ["type", "sensor_fit"] {
            check(Kind::Camera, d.to_value(Kind::Camera, "Camera").unwrap(), p);
        }
    }
}
