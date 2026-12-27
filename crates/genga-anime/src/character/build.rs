//! From a description to objects in a document.

use super::{body::*, cheats, faces, game, geo::*, hair::Wig, head::{self, HeadShape, Mats}, looks::*, marks, outfit::*, paint, rig::*, spec::*};
use genga_core::*;
use rayon::prelude::*;

/// Name of the custom property on the armature that keeps the description.
pub const PROP: &str = "character";
/// Custom property on every object that belongs to a character.
pub const PART: &str = "character_part";

/// What came out.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Made {
    /// the armature object: move, pose and animate this
    pub name: String,
    /// its meshes
    pub objects: Vec<String>,
    pub height: f32,
    /// triangles of a light figure, else polygons
    pub faces: usize,
}

pub(super) struct Piece {
    pub name: String,
    pub mesh: Mesh,
    pub slots: Vec<u16>,
}

/// Everything of one character before it is in a document.
struct Kit {
    pieces: Vec<Piece>,
    shelf: Shelf,
    arm: Armature,
    height: f32,
    faces: Vec<faces::Face>,
    follow: Vec<(String, String, f32, bool)>,
    /// brows show through the hair
    through: bool,
    /// cartoon
    flat: bool,
    /// degrees between upper arm, forearm and straight down
    hang: [f32; 2],
    cheats: Vec<(String, Expression)>,
}

fn kit(p: &Person) -> Kit {
    let body = Body::new(p);
    let h = HeadShape::new(p);
    let mut rig = Rig::new(&body, p.faces.is_some());
    let mut shelf = Shelf::default();
    let warm = warm(p.skin);
    // ---- materials of skin and face
    let edge = ink(p.skin);
    let skin = shelf.add("Skin", Finish { line_color: edge, shadow: 0.9, ..Finish::flat(p.skin, warm) });
    let jobs: Vec<Image> = [0usize, 1, 2, 3, 4]
        .into_par_iter()
        .map(|i| match i {
            0 => paint::face(&h, p),
            1 | 2 => paint::iris(&p.eyes, i - 1, p.style),
            3 => paint::white(p.style),
            _ => match p.hair.color2.filter(|_| p.hair.mix == "tips") {
                Some(c) => paint::hair(p.hair.color, c, 0.55, 1.0, p.seed as u32),
                // a little lighter towards the tips
                None => paint::hair(p.hair.color, std::array::from_fn(|i| p.hair.color[i] * 1.12 + 0.002), 0.50, 1.0, p.seed as u32),
            },
        })
        .collect();
    let mut jobs = jobs.into_iter();
    let mut picture = |shelf: &mut Shelf, n: &str| shelf.image(n, jobs.next().unwrap());
    let face_pic = picture(&mut shelf, "Face");
    let face = shelf.add("Face", Finish { line_color: edge, shadow: 0.0, ..Finish::picture(&face_pic, p.skin, warm) });
    let i0 = picture(&mut shelf, "Iris L");
    let i1 = picture(&mut shelf, "Iris R");
    let w = picture(&mut shelf, "Eye White");
    let hair_pic = picture(&mut shelf, "Hair");
    let one = [1.0; 3];
    let dark = ink(p.hair.color);
    let lash = std::array::from_fn(|i| lerp(dark[i] * 0.5, hex("#2a1a1c")[i], 0.5));
    let brow = p.eyes.brow_color.unwrap_or(brow_color(p.hair.color));
    let line = std::array::from_fn(|i| edge[i] * 0.8 + p.skin[i] * [0.12, 0.05, 0.05][i]);
    // drawn parts of the face; the vertices say where their line is strong
    let drawn = |f: Finish, line: f32, line_color: Rgb| Finish { line: line * p.eyes.lines, line_color, ..f.always() };
    let rim = |c: Rgb| std::array::from_fn(|i| ink(c)[i] * 0.6);
    let mats = Mats {
        skin: face,
        neck: skin,
        white: shelf.add("Eye White", Finish::picture(&w, one, one).always()),
        iris: [shelf.add("Iris L", drawn(Finish::picture(&i0, one, one), 0.7, rim(p.eyes.color[0]))), shelf.add("Iris R", drawn(Finish::picture(&i1, one, one), 0.7, rim(p.eyes.color[1])))],
        lash: shelf.add("Lashes", drawn(Finish::flat(lash, one), 0.8, lash)),
        brow: shelf.add("Brows", drawn(Finish::flat(brow, one), 0.6, brow)),
        line: shelf.add("Face Lines", drawn(Finish::flat(line, one), 0.45, line)),
        mouth: shelf.add("Mouth", Finish::flat(hex("#a4524f"), one).always()),
        teeth: shelf.add("Teeth", Finish::flat(hex("#fdfaf6"), one).always()),
        tongue: shelf.add("Tongue", Finish::flat(hex("#cc7672"), one).always()),
    };
    let shade = cool(lerp(0.75, 0.45, paint::screen(p.hair.color).dot(vec3(0.3, 0.6, 0.1))));
    let glint: Rgb = { let l = paint::screen(p.hair.color).dot(vec3(0.3, 0.6, 0.1)); std::array::from_fn(|i| p.hair.color[i] * lerp(1.0, 1.45, l) + [0.044, 0.040, 0.058][i] * (1.0 - 1.6 * l).max(0.15)) };
    let hair = shelf.add("Hair", Finish { rim: Some((glint, 0.17)), sheer: 0.30, shift: 0.12, line_color: dark, ..Finish::picture(&hair_pic, one, shade) });
    let hair2 = match p.hair.color2.filter(|_| p.hair.mix != "tips") {
        Some(c) => {
            let n = shelf.image("Hair 2", paint::hair(c, c, 0.0, 1.0, p.seed as u32));
            shelf.add("Hair 2", Finish { sheer: 0.30, shift: 0.12, line_color: ink(c), ..Finish::picture(&n, one, shade) })
        }
        None => hair,
    };
    // shaved: skin with a shade of hair
    let near = |t: f32| std::array::from_fn(|i| lerp(p.skin[i], p.hair.color[i], t));
    let stub = shelf.add("Shaved Hair", Finish { line: 0.0, ..Finish::flat(near(0.74), warm) });
    // ---- body
    let (mut s, at, neck) = body.skin(skin, body.spine[4].z);
    for i in &neck {
        s.verts[*i as usize].look[0] = 0.0;
    }
    let ring: Vec<Vec3> = neck.iter().map(|i| (s.verts[*i as usize].p - body.chin) / body.head).collect();
    // ---- the eyes turn around the middle of the ball
    for (side, n) in ["LeftEye", "RightEye"].iter().enumerate() {
        let c = h.eye_center(side) * body.head + body.chin;
        let b = &mut rig.arm.bones[*n];
        (b.head, b.tail) = (c, c - Vec3::Y * 0.12 * body.head);
        b.roll = b.roll_for_z(if p.faces.is_some() { Vec3::NEG_Z } else { Vec3::Z });
        b.use_connect = false;
    }
    // ---- hair
    let tie = shelf.add("Hair Tie", Finish::flat(hex(if p.male > 0.6 { "#2c2f3a" } else { "#d8413a" }), cool(0.5)));
    let mut wig = Wig::new(&h, &body, p, hair, hair2, stub).build(&mut rig, tie);
    wig.all(|v| v.p = v.p * body.head + body.chin);
    // ---- clothes
    let mut tailor = Tailor { b: &body, h: &h, p, shelf: &mut shelf, rig: &mut rig, hide: Hide::default(), out: vec![], below: None, swing: vec![], top_at: vec![], tuck: None, under: 0.0, wide: 0.0, inner: [0.0; 2], slit: 0.0 };
    tailor.dress();
    let (hide, clothes, wide) = (tailor.hide, tailor.out, tailor.wide);
    let hang = hang(&body, &clothes, wide);
    // skin that nobody sees goes
    let gone = |i: u32| {
        let (part, _, t) = at[i as usize];
        match part {
            Part::Trunk => t > hide.trunk[0] && t < hide.trunk[1],
            Part::Arm => t < hide.arms,
            Part::Leg => t < hide.legs || t > hide.legs_low,
            Part::Foot => hide.legs_low < 2.0,
            Part::Hand => hide.hands,
        }
    };
    s.faces.retain(|f| !f.v.iter().all(|i| gone(*i)));
    s.tidy();
    // ---- hair and clothes stay out of the body
    let r = h.bare(1.5, 0.6, 0.0).x * body.head;
    let c = body.chin;
    let k = body.head;
    let hairy = |s: &str| s.starts_with("Hair");
    rig.collider("Head", c + vec3(0.0, 0.03, 0.55) * k, c + vec3(0.0, 0.03, 0.40) * k, r * 1.02, hairy);
    rig.collider("Neck", body.spine[4], c + vec3(0.0, 0.05, 0.1) * k, body.torso_row(body.spine[4].z)[0] * 1.1, hairy);
    let [w, _, bk, y, _] = body.torso_row(body.pit);
    for (x, n) in [(0.45, "UpperChest"), (-0.45, "UpperChest")] {
        rig.collider(n, vec3(x * w, y + 0.1 * bk, body.pit + 0.01), vec3(x * w, y + 0.1 * bk, body.spine[2].z), bk * 1.12, hairy);
    }
    for (side, m) in [("Left", 1.0f32), ("Right", -1.0)] {
        let m = vec3(m, 1.0, 1.0);
        rig.collider(&format!("{side}Shoulder"), body.collar * m, body.shoulder * m, body.arm_radius(0.0)[0] * 1.05, hairy);
        rig.collider(&format!("{side}UpperArm"), body.shoulder * m, body.elbow * m, body.arm_radius(0.4)[0] * 1.1, hairy);
    }
    // locks that fall or are blown over the face go around the cheeks and stay off the eyes
    let (side, front) = (h.bare(1.5, 0.2, 0.0).x * k, c + h.bare(0.0, 0.2, 0.0) * k);
    let (deep, out) = (0.8 * side, vec3(0.2 * side, 0.0, 0.0));
    rig.room("Head", front + Vec3::Y * deep - out, front + Vec3::Y * deep + out, deep, hairy);
    let [l, r] = ["LeftEye", "RightEye"].map(|n| rig.arm.bones[n].head);
    let (wide, low) = (l.distance(r), (l + r) / 2.0 - Vec3::Z * 0.4 * l.distance(r));
    rig.room("Head", low, low + Vec3::NEG_Y * 5.0 * wide, wide, hairy);
    // ---- the face, once per expression
    let mut faces = faces::faces();
    if p.faces.is_some() {
        faces.retain(|f| game::EXPRESSIONS.contains(&f.name));
    }
    if p.eyes.shape == EyeShape::Closed {
        // the lids stay shut in a smile unless something opens them wide
        for f in faces.iter_mut().filter(|f| f.pose.wide[0] < 0.5) {
            for side in 0..2 {
                if f.pose.lid[side] < 0.9 {
                    (f.pose.lid[side], f.pose.joy[side]) = (1.0, 0.85);
                }
            }
        }
    }
    let built: Vec<Shape> = faces.par_iter().map(|f| head::build(&h, &f.pose, mats, &ring)).collect();
    let mut first = built[0].clone();
    if p.faces.is_some() {
        game::bare(&mut first, p, mats.skin);
    }
    first.all(|v| v.p = v.p * body.head + body.chin);
    let map = first.tidy();
    // ---- the beard moves with the jaw
    let mut beard = Wig::new(&h, &body, p, hair, hair2, stub).beard(&mut rig);
    let moves = with_face(&beard, &built, mats.skin);
    beard.all(|v| v.p = v.p * body.head + body.chin);
    let beard_keys: Vec<ShapeKey> = if moves.is_empty() { vec![] } else {
        std::iter::once(("Basis", &vec![Vec3::ZERO; beard.verts.len()]))
            .chain(faces.iter().skip(1).map(|f| f.name).zip(&moves))
            .filter(|(n, m)| *n == "Basis" || m.iter().any(|v| v.length() > 0.002))
            .map(|(n, m)| ShapeKey { name: n.into(), positions: beard.verts.iter().zip(m).map(|(v, m)| v.p + *m * body.head).collect::<Vec<_>>().into() })
            .collect()
    };
    let through = p.eyes.through_hair && p.hair.fringe != Fringe::OverEye;
    if let Some(budget) = p.faces {
        let mut keys: Vec<(&str, Vec<Vec3>)> = faces.iter().zip(&built).skip(1).map(|(f, s)| {
            let mut to: Vec<Vec3> = first.verts.iter().map(|v| v.p).collect();
            s.verts.iter().zip(&map).filter(|m| *m.1 != u32::MAX).for_each(|(v, i)| to[*i as usize] = v.p * body.head + body.chin);
            (f.name, to)
        }).collect();
        for (i, k) in keys.iter_mut().enumerate() {
            k.1.extend(beard.verts.iter().enumerate().map(|(n, v)| v.p + moves.get(i).map_or(Vec3::ZERO, |m| m[n] * body.head)));
        }
        first.add(&beard);
        for (_, c) in std::iter::once(&(String::new(), wig)).chain(&clothes) {
            s.add(c);
        }
        let pieces = game::pieces(budget as usize, [s, first], &keys, &mut shelf, &mut rig, p);
        return Kit { pieces, shelf, arm: rig.arm, follow: vec![], height: p.height, faces, through, flat: false, hang, cheats: vec![] };
    }
    let names = &rig.names;
    let (mut mesh, slots) = first.build(names);
    let count = mesh.vert_count();
    mesh.shape_keys = std::iter::once(ShapeKey { name: "Basis".into(), positions: mesh.positions.clone() })
        .chain(faces.iter().zip(&built).skip(1).map(|(f, s)| {
            let mut to = vec![Vec3::ZERO; count];
            for (v, i) in s.verts.iter().zip(&map).filter(|m| *m.1 != u32::MAX) {
                to[*i as usize] = v.p * body.head + body.chin;
            }
            ShapeKey { name: f.name.into(), positions: to.into() }
        }))
        .collect();
    // ---- signs of manga
    let (mut signs, to) = marks::build(&h, p, &mut shelf);
    let metres = |p: &Vec3| *p * body.head + body.chin;
    let sign_keys: Vec<ShapeKey> = std::iter::once(("Basis", signs.verts.iter().map(|v| metres(&v.p)).collect::<Vec<_>>()))
        .chain(marks::MARKS.iter().copied().zip(to.iter().map(|t| t.iter().map(metres).collect())))
        .map(|(n, p)| ShapeKey { name: n.into(), positions: p.into() })
        .collect();
    signs.all(|v| v.p = metres(&v.p));
    let mut pieces = vec![];
    let mut push = |name: &str, s: &Shape, keys: Vec<ShapeKey>| {
        if !s.faces.is_empty() {
            let (mut mesh, slots) = s.build(names);
            mesh.shape_keys = keys;
            pieces.push(Piece { name: name.into(), mesh, slots });
        }
    };
    push("Body", &s, vec![]);
    push("Hair", &wig, vec![]);
    push("Beard", &beard, beard_keys);
    push("Marks", &signs, sign_keys);
    for (n, s) in &clothes {
        push(n, s, vec![]);
    }
    pieces.insert(1, Piece { name: "Face".into(), mesh, slots });
    Kit { pieces, shelf, arm: rig.arm, follow: rig.follow, height: p.height, faces, through, flat: p.style == Style::Cartoon, hang, cheats: cheats::all(&body).collect() }
}

/// Darker than the hair, so that it is seen on it; on black hair lighter.
fn brow_color(hair: Rgb) -> Rgb {
    let light = paint::screen(hair).dot(vec3(0.3, 0.6, 0.1));
    if light < 0.25 { hair.map(|c| c * 0.8) } else { hair.map(|c| c * lerp(0.7, 0.22, smoothstep(0.25, 0.5, light))) }
}
fn follow(p: &mut Pose, rig: &str, bone: &str, from: &str, influence: f32, twist: bool) {
    let mut c = Constraint::new(ConstraintKind::CopyRotation { target: Some(rig.into()), subtarget: from.into(), use_x: !twist, use_y: true, use_z: !twist, invert_x: false, invert_y: false, invert_z: false, mix_mode: Default::default() });
    (c.influence, c.owner_space, c.target_space) = (influence, Space::Local, Space::Local);
    p.bones.entry(bone.into()).or_default().constraints.push(c);
}

/// The elbow bends with the forearm but makes only a part of its twist.
fn elbow(p: &mut Pose, rig: &str, side: &str) {
    let aim = Constraint::new(ConstraintKind::DampedTrack { target: Some(rig.into()), subtarget: format!("{side}Hand"), track_axis: TrackAxis::Y });
    let mut turn = Constraint::new(ConstraintKind::CopyRotation { target: Some(rig.into()), subtarget: format!("{side}LowerArm"), use_x: true, use_y: true, use_z: true, invert_x: false, invert_y: false, invert_z: false, mix_mode: Default::default() });
    turn.influence = 0.3;
    p.bones.entry(format!("{side}ElbowTwist")).or_default().constraints = vec![aim, turn];
}

/// What the vertices of `s` do in every expression when they stick to the face below them.
fn with_face(s: &Shape, faces: &[Shape], skin: u16) -> Vec<Vec<Vec3>> {
    let used: IndexSet<u32> = faces[0].faces.iter().filter(|f| f.mat == skin).flat_map(|f| f.v).collect();
    let rest: Vec<(u32, Vec3)> = used.into_iter().map(|i| (i, faces[0].verts[i as usize].p)).filter(|v| v.1.y < 0.1 && v.1.z < 0.5).collect();
    let near: Vec<Vec<(u32, f32)>> = s
        .verts
        .par_iter()
        .map(|v| {
            let mut d: Vec<(u32, f32)> = rest.iter().map(|r| (r.0, r.1.distance_squared(v.p))).collect();
            let n = 6.min(d.len());
            if n < d.len() {
                d.select_nth_unstable_by(n, |a, b| a.1.total_cmp(&b.1));
            }
            d.truncate(n);
            let sum: f32 = d.iter().map(|d| 1.0 / (d.1 + 1e-5)).sum();
            d.into_iter().map(|(i, d)| (i, 1.0 / (d + 1e-5) / sum)).collect()
        })
        .collect();
    if s.verts.is_empty() {
        return vec![];
    }
    faces[1..].iter().map(|f| near.iter().map(|n| n.iter().map(|(i, w)| (f.verts[*i as usize].p - faces[0].verts[*i as usize].p) * *w).sum()).collect()).collect()
}

/// How far upper arm and forearm must be from straight down (degrees) to lie beside hips and clothes.
fn hang(b: &Body, clothes: &[(String, Shape)], wide: f32) -> [f32; 2] {
    let (s, u) = (b.shoulder, b.u);
    let [upper, lower] = [s.distance(b.elbow), b.elbow.distance(b.wrist)];
    // cloth around the arm itself, as it is at rest
    let (sin, cos) = SLOPE.to_radians().sin_cos();
    let sleeve_at = |p: &[f32; 2]| { let (x, y) = (p[0] - s.x, p[1]); x > 0.0 && (y * cos - x * sin).abs() < 0.056 * u * b.fat.max(1.0) + wide };
    let skin = (0..16).map(|i| { let z = lerp(b.split, b.spine[2].z, i as f32 / 15.0); vec3(b.torso_row(z)[0], 0.0, z) });
    let points: Vec<[f32; 2]> = skin.chain(clothes.iter().filter(|c| matches!(&*c.0, "Top" | "Bottom" | "Over")).flat_map(|c| c.1.verts.iter().map(|v| v.p))).map(|p| [p.x.abs(), s.z - p.z]).filter(|p| !sleeve_at(p)).collect();
    // from a joint at `x`, `down` below the shoulder
    let clear = |x: f32, down: f32, from: f32, to: f32, thick: f32| {
        points.iter().filter(|p| p[1] > from && p[1] < to).map(|p| (p[0] + thick - x) / (p[1] - down)).fold(-0.03, f32::max)
    };
    // cloth gives way a little
    let sleeve = -0.006 * u;
    let a = clear(s.x, 0.0, upper * 0.6, upper * 1.1, b.arm_radius(0.9)[0] + sleeve).atan().clamp(0.05, 0.42);
    let (x, down) = (s.x + upper * a.sin(), upper * a.cos());
    let f = clear(x, down, down + lower * 0.4, down + lower, b.arm_radius(1.6)[0] + sleeve).max(clear(x, down, down + lower, down + lower + 0.075 * b.hand, 0.010 * b.hand));
    [a.to_degrees(), f.atan().clamp(-0.03, 0.42).to_degrees()]
}
/// The way a new character stands: arms down, elbows a little bent, hands at ease.
fn stand(pose: &mut Pose, arm: &Armature, raise: [f32; 2]) {
    for (side, m) in [("Left", 1.0f32), ("Right", -1.0)] {
        let way = |n: &str| arm.bones.get(&format!("{side}{n}")).map(|b| (b.tail - b.head).normalize_or(Vec3::X));
        let mut turn = |n: &str, axis: Vec3, degrees: f32| {
            let n = format!("{side}{n}");
            if let Some(b) = arm.bones.get(&n) {
                let r = b.rest_rotation();
                let p = pose.bones.entry(n).or_default();
                p.rotation_quaternion = (p.rotation_quaternion * r.inverse() * Quat::from_axis_angle(axis.normalize_or(Vec3::Y), degrees.to_radians()) * r).normalize();
            }
        };
        let (Some(along), Some(hand)) = (way("UpperArm"), way("Hand")) else { continue };
        turn("UpperArm", Vec3::Y * m, 90.0 - SLOPE - raise[0]);
        turn("LowerArm", Vec3::Y * m, raise[0] - raise[1]);
        turn("LowerArm", along.cross(Vec3::NEG_Y), 13.0);
        // the palm looks down at rest
        let palm = Vec3::Y.cross(hand) * m;
        let palm = if palm.z > 0.0 { -palm } else { palm };
        for (f, bend) in [("Index", [18.0, 25.0, 13.0]), ("Middle", [24.0, 30.0, 15.0]), ("Ring", [30.0, 34.0, 17.0]), ("Little", [36.0, 36.0, 18.0])] {
            for (part, a) in ["Proximal", "Intermediate", "Distal"].iter().zip(bend) {
                turn(&format!("{f}{part}"), way(&format!("{f}{part}")).unwrap_or(hand).cross(palm), a);
            }
        }
        let thumb = way("ThumbProximal").unwrap_or(hand);
        turn("ThumbMetacarpal", thumb.cross(Vec3::NEG_Y), 9.0);
        turn("ThumbMetacarpal", thumb.cross(palm), 14.0);
        turn("ThumbMetacarpal", thumb.cross(hand), 26.0);
        turn("ThumbDistal", thumb.cross(palm), 12.0);
    }
}

/// Put a new character into the document. Its feet are at the armature's origin, it looks to -Y,
/// arms down; without a pose the skeleton stands with its arms 40 degrees below a T.
pub fn create(d: &mut Doc, name: &str, spec: &Spec) -> Result<Made> {
    let p = spec.person()?;
    let data = d.add_armature(name, Armature::default());
    let obj = d.add_object(name, Object::new(ObjectData::Armature(data)));
    let kit = kit(&p);
    let hang = kit.hang;
    let made = fill(d, &obj, spec, kit)?;
    if let ObjectData::Armature(a) = &d.object(&obj)?.data {
        let mut pose = d.object(&obj)?.pose.clone();
        stand(&mut pose, d.armature(a)?, hang);
        d.object_mut(&obj)?.pose = pose;
    }
    Ok(made)
}
/// Make an existing character anew from another description. Place, pose, animation and things that
/// other people attached stay.
pub fn update(d: &mut Doc, name: &str, spec: &Spec) -> Result<Made> {
    let p = spec.person()?;
    spec_of(d, name)?;
    let kit = kit(&p);
    for o in parts(d, name) {
        let data = d.object(&o)?.data.clone();
        let mats: Vec<String> = d.mesh_of(&o).map(|m| m.materials.iter().flatten().cloned().collect()).unwrap_or_default();
        d.remove(Kind::Object, &o)?;
        if let ObjectData::Mesh(m) = data {
            let _ = d.remove(Kind::Mesh, &m);
        }
        for m in mats {
            // pictures first: only the material knows them
            let pics: Vec<String> = d.material(&m).map(|m| m.node_tree.nodes.values().filter_map(|n| n.props.get("image").and_then(|v| v.as_str().map(String::from))).collect()).unwrap_or_default();
            if d.contains(Kind::Material, &m) {
                let _ = d.remove(Kind::Material, &m);
            }
            for i in pics {
                if d.contains(Kind::Image, &i) {
                    let _ = d.remove(Kind::Image, &i);
                }
            }
        }
    }
    fill(d, name, spec, kit)
}
fn fill(d: &mut Doc, obj: &str, spec: &Spec, kit: Kit) -> Result<Made> {
    let mut pics: IndexMap<String, String> = IndexMap::new();
    for (n, i) in kit.shelf.images {
        let full = d.add_image(&format!("{obj} {n}"), i);
        pics.insert(n, full);
    }
    let mut mats: Vec<Option<String>> = vec![None; kit.shelf.looks.len()];
    let mut made = Made { name: obj.into(), objects: vec![], height: kit.height, faces: 0 };
    let used: IndexSet<u16> = kit.pieces.iter().flat_map(|p| p.slots.iter().copied()).collect();
    for (i, (n, mut look)) in kit.shelf.looks.into_iter().enumerate() {
        if used.contains(&(i as u16)) {
            if kit.flat {
                // a drawn cartoon: thick lines, hardly any shade
                look.line *= 1.35;
                look.shade = look.shade.map(|c| lerp(c, 1.0, 0.55));
                look.shine = None;
            }
            if let Paint::Picture(p, _) = &mut look.paint {
                *p = pics[&*p].clone();
            }
            if let Some(p) = &mut look.atlas {
                *p = pics[&*p].clone();
            }
            let full = d.add_material(&format!("{obj} {n}"), look.material());
            if matches!(&*n, "Lashes" | "Brows") && kit.through {
                // seen through the hair, where the renderer knows how
                let _ = props::set(d, Kind::Material, &full, "show_through", json!(true));
            }
            mats[i] = Some(full);
        }
    }
    // objects with shapes for the expressions
    let mut shapes: Vec<(String, Vec<String>)> = vec![];
    for mut p in kit.pieces {
        p.mesh.materials = p.slots.iter().map(|s| mats[*s as usize].clone()).collect();
        // a light figure is counted in triangles
        made.faces += if spec.faces.is_some_and(|n| n > 0) { p.mesh.corner_count() - 2 * p.mesh.face_count() } else { p.mesh.face_count() };
        let full = format!("{obj} {}", p.name);
        let keys: Vec<String> = p.mesh.shape_keys.iter().skip(1).map(|k| k.name.clone()).collect();
        let mesh = d.add_mesh(&full, p.mesh);
        let mut o = Object::new(ObjectData::Mesh(mesh));
        o.parent = Some(obj.into());
        o.modifiers.push(Modifier::new(ModifierKind::Armature { object: Some(obj.into()), use_vertex_groups: true, use_deform_preserve_volume: spec.faces.is_none() }));
        o.props.insert(PART.into(), json!(p.name));
        let n = d.add_object(&full, o);
        if !keys.is_empty() {
            shapes.push((n.clone(), keys));
        }
        made.objects.push(n);
    }
    let mut arm = kit.arm;
    let bind = |key: &str, weight: f32| shapes.iter().filter(|s| s.1.iter().any(|k| k == key)).map(move |s| ShapeBind { object: s.0.clone(), shape_key: s.1.iter().find(|k| *k == key).cloned().unwrap_or_default(), weight }).collect::<Vec<_>>();
    arm.expressions = kit
        .faces
        .iter()
        .map(|f| {
            let mut keys = bind(f.name, 1.0);
            keys.extend(marks::WITH.iter().filter(|w| w.0 == f.name).flat_map(|w| bind(w.1, w.2)));
            (f.name.to_string(), Expression { shape_keys: keys, override_blink: f.blink, override_mouth: f.mouth, ..Default::default() })
        })
        .chain(marks::MARKS.iter().map(|m| (m.to_string(), Expression { shape_keys: bind(m, 1.0), ..Default::default() })))
        .chain(kit.cheats)
        .collect();
    let ObjectData::Armature(data) = d.object(obj)?.data.clone() else { return Err(Error::invalid(format!("\"{obj}\" is not an armature"))) };
    let known: IndexSet<String> = arm.bones.keys().cloned().collect();
    *d.armature_mut(&data)? = arm;
    let o = d.object_mut(obj)?;
    // helpers of an earlier version go
    o.pose.bones.retain(|b, _| known.contains(b));
    for f in &kit.follow {
        if let Some(b) = o.pose.bones.get_mut(&*f.0) {
            b.constraints.clear();
        }
    }
    for (bone, from, share, twist) in &kit.follow {
        follow(&mut o.pose, obj, bone, from, *share, *twist);
    }
    for side in ["Left", "Right"].iter().filter(|s| known.contains(&format!("{s}ElbowTwist"))) {
        elbow(&mut o.pose, obj, side);
    }
    o.props.insert(PROP.into(), serde_json::to_value(spec)?);
    Ok(made)
}

/// The meshes of a character.
pub fn parts(d: &Doc, name: &str) -> Vec<String> {
    d.children_of(name).filter(|o| d.object(o).is_ok_and(|o| o.props.contains_key(PART))).map(String::from).collect()
}
/// The description a character was made from.
pub fn spec_of(d: &Doc, name: &str) -> Result<Spec> {
    let v = d.object(name)?.props.get(PROP).ok_or_else(|| Error::not_found("character", name, all(d).iter().map(|s| &**s)))?;
    Ok(serde_json::from_value(v.clone())?)
}
/// Names of all characters.
pub fn all(d: &Doc) -> Vec<String> {
    d.objects.iter().filter(|o| o.1.props.contains_key(PROP)).map(|o| o.0.to_string()).collect()
}
