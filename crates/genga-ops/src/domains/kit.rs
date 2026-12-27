//! Building kits: pieces that fit together, rooms built from them, and the files Godot needs for a GridMap.

use super::{asset_finish::{CELL, COLLISION, PAINTED, SHARP}, num, recipe, xyz};
use crate::*;
use genga_core::*;
use genga_geo::edit::{Delete, delete};
use schemars::JsonSchema;
use serde::Deserialize;
use std::{fmt::Write as _, path::{Path, PathBuf}};

pub(crate) fn register(r: &mut Registry) {
    r.op("kit.make", make);
    r.op("kit.build", build);
    r.op("kit.export", export);
}

/// Half a cell: floors, walls and corners all stand on their own points of this grid.
const HALF: f32 = 1.0;
/// Half a storey, the step of the grid upwards.
const RISE: f32 = 1.5;
const PIECE: &str = "kit_piece";
/// Lighter versions of a piece for the distance leave out what is narrower than this many metres. Godot takes one when that is less than a pixel: from about 20, 60 and 140 m.
const FAR: [f32; 3] = [0.02, 0.06, 0.15];

/// Make a building kit: walls, doors, corners, floors, stairs that fit together and share their textures. `{}` makes the whole "Dungeon Kit"; `{"pieces": ["wall", "floor"], "stone": "#a08c70", "age": 0.7}` only some, with other inputs.
///
/// A kit is a recipe with an input `piece` (see recipe.info). Every piece becomes a finished asset of its own, named kit_piece ("dungeon_wall"). Then kit.build puts rooms together and kit.export writes them for Godot.
#[derive(Deserialize, JsonSchema)]
struct Make {
    /// recipe with an input `piece` (default "Dungeon Kit")
    recipe: Option<String>,
    /// name of the kit; default: first word of the recipe in small letters
    name: Option<String>,
    /// default: all the recipe has
    pieces: Option<Vec<String>>,
    /// pixels per side (default 2048) of its two sets of textures; walls and floors, which one stands in front of, are the sharpest
    texture: Option<u32>,
    /// keep the models it is made of, hidden, to change them by hand
    #[serde(default)]
    keep: bool,
    /// values for the recipe's other inputs
    #[serde(default)]
    inputs: serde_json::Map<String, Value>,
    #[serde(flatten)]
    more: serde_json::Map<String, Value>,
}
fn make(s: &mut Session, p: Make) -> Result<Value> {
    let r = recipe::find_recipe(&s.doc, p.recipe.as_deref().unwrap_or("Dungeon Kit"))?;
    let Some(choice) = r.inputs.get("piece").filter(|i| !i.options.is_empty()) else {
        return Err(Error::invalid(format!("the recipe \"{}\" is no kit: a kit has an input \"piece\" with the names of its pieces as options", r.recipe)));
    };
    let all: Vec<String> = choice.options.iter().filter_map(|o| o.as_str().map(String::from)).collect();
    let pieces = p.pieces.unwrap_or_else(|| all.clone());
    if let Some(x) = pieces.iter().find(|x| !all.contains(x)) { return Err(Error::not_found("piece", x, all.iter().map(|a| &**a))) }
    let kit = p.name.unwrap_or_else(|| r.recipe.split(' ').next().unwrap_or("kit").to_lowercase());
    let mut inputs = p.more;
    inputs.extend(p.inputs);
    let mut roots = vec![];
    for (i, piece) in pieces.iter().enumerate() {
        s.progress(0.1 * i as f32 / pieces.len() as f32, &format!("Modelling {piece}"))?;
        let mut given = inputs.clone();
        given.insert("piece".into(), json!(piece));
        // laid out in rows to look at
        let at = [(i % 5) as f32 * 4.0, (i / 5) as f32 * -6.0, 0.0];
        let out = s.sub("recipe.run", json!({ "name": r.recipe, "as": format!("{kit} model {piece}"), "location": at, "inputs": given }))?;
        let root = out["objects"][0]["name"].as_str().unwrap_or_default().to_string();
        s.doc.object_mut(&root)?.props.insert("part".into(), json!(format!("{kit}_{piece}")));
        roots.push(root);
    }
    let soft = one_of_each(s, &roots, &pieces)?;
    let mut finish = json!({ "objects": roots, "each": true, "name": kit, "texture": p.texture.unwrap_or(2048), "faces": 1500, "round": 0.012 });
    if !soft.is_empty() { finish["apart"] = json!(soft) }
    let mut out = s.sub("asset.finish", finish)?;
    let made: Vec<String> = out["assets"].as_object().map(|a| a.keys().cloned().collect()).unwrap_or_default();
    for (n, piece) in made.iter().zip(&pieces) {
        let o = s.doc.object_mut(n)?;
        o.props.insert(PIECE.into(), json!([kit, piece]));
        o.props.insert("kit_made_with".into(), json!({ "recipe": r.recipe, "inputs": inputs }));
    }
    if !p.keep { s.sub("object.delete", json!({ "objects": roots, "children": true }))?; }
    out["kit"] = json!(kit);
    out["pieces"] = json!(pieces);
    for k in ["set", "made_of"] { out.as_object_mut().unwrap().shift_remove(k); }
    Ok(out)
}
/// Every piece came with materials of its own. Equal ones become one, so that equal stones share their place in
/// the texture. Returns the materials that go into a second set of textures: both sets get about as much to hold.
fn one_of_each(s: &mut Session, roots: &[String], pieces: &[String]) -> Result<Vec<String>> {
    // what one stands in front of stays apart from the rest, and stone from everything else
    let mut kept: Vec<(String, (bool, bool))> = vec![];
    let mut area: IndexMap<(bool, bool), f32> = IndexMap::new();
    let mut counted: std::collections::HashSet<(String, usize, i32)> = Default::default();
    let mut to: IndexMap<String, String> = IndexMap::new();
    for (root, piece) in roots.iter().zip(pieces) {
        let near = piece.starts_with("wall") || piece == "floor";
        for o in s.doc.with_descendants(root) {
            let Some(m) = mesh_of(&s.doc, &o) else { continue };
            for m in m.materials.iter().flatten() {
                if to.contains_key(m) || !s.doc.materials.contains_key(m) { continue }
                let tree = &s.doc.materials[m].node_tree;
                let same = kept.iter().find(|k| k.1.0 == near && s.doc.materials[&k.0].node_tree == *tree).map(|k| k.0.clone());
                if same.is_none() { kept.push((m.clone(), (near, matches!(super::wear::kind_of(tree), super::wear::Like::Stone)))) }
                to.insert(m.clone(), same.unwrap_or_else(|| m.clone()));
            }
            // how much there is to paint; pieces of the same size share it
            let props = &s.doc.objects[&o].props;
            if [PAINTED, COLLISION, CELL].iter().any(|k| props.contains_key(*k)) { continue }
            let sharp = props.get(SHARP).and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
            let size = s.doc.objects[&o].scale;
            let all: f32 = (0..m.face_count()).map(|f| { let n = m.face_normal_raw(f); vec3(n.x * size.y * size.z, n.y * size.z * size.x, n.z * size.x * size.y).length() * 0.5 }).sum();
            let Some(k) = m.materials.iter().flatten().next().and_then(|m| to.get(m)).and_then(|m| kept.iter().find(|k| k.0 == *m)) else { continue };
            if counted.insert((k.0.clone(), m.corner_count(), (all * 1e4) as i32)) { *area.entry(k.1).or_default() += all * sharp * sharp }
        }
    }
    for o in roots.iter().flat_map(|r| s.doc.with_descendants(r)).collect::<Vec<_>>() {
        let ObjectData::Mesh(name) = s.doc.objects[&o].data.clone() else { continue };
        let old = &s.doc.meshes[&name].materials;
        let new: Vec<Option<String>> = old.iter().map(|m| m.as_ref().map(|m| to.get(m).unwrap_or(m).clone())).collect();
        if *old != new { s.doc.mesh_mut(&name)?.materials = new }
    }
    for (m, k) in &to { if m != k { s.doc.remove(Kind::Material, m)?; } }
    area.sort_by(|_, a, _, b| b.total_cmp(a));
    let (mut full, mut second) = ([0.0f32; 2], vec![]);
    for (kind, a) in &area {
        let into = (full[1] < full[0]) as usize;
        full[into] += a;
        if into == 1 { second.push(*kind) }
    }
    Ok(kept.into_iter().filter(|k| second.contains(&k.1)).map(|k| k.0).collect())
}
/// The pieces of a kit: name of the piece and its object.
fn pieces_of(d: &Doc, kit: &str) -> Result<IndexMap<String, String>> {
    let mine = |o: &Object| o.props.get(PIECE).and_then(|p| Some((p[0].as_str()?.to_string(), p[1].as_str()?.to_string())));
    let out: IndexMap<String, String> = d.objects.iter().filter_map(|(n, o)| mine(o).filter(|p| p.0 == kit).map(|p| (p.1, n.clone()))).collect();
    if out.is_empty() {
        let all: Vec<String> = d.objects.values().filter_map(|o| mine(o).map(|p| p.0)).collect::<IndexSet<_>>().into_iter().collect();
        return Err(if all.is_empty() { Error::invalid("there is no kit in this file yet: call kit.make first") } else { Error::not_found("kit", kit, all.iter().map(|a| &**a)) });
    }
    Ok(out)
}
/// The kit that is meant: the one that was named, or the only one there is. Of several none is taken silently, else a
/// village is built of the stones of a dungeon.
fn which(d: &Doc, named: Option<String>) -> Result<String> {
    if let Some(k) = named { return Ok(k) }
    let all: IndexSet<&str> = d.objects.values().filter_map(|o| o.props.get(PIECE)?[0].as_str()).collect();
    let all: Vec<&str> = all.into_iter().collect();
    match &all[..] {
        [] => Err(Error::invalid("there is no kit in this file yet: call kit.make first")),
        [one] => Ok(one.to_string()),
        [some @ .., last] => Err(Error::invalid(format!("there are {} kits, {} and {last}: say which with `kit`", all.len(), some.join(", ")))),
    }
}

/// Build a room or a whole floor from a small map: `{"plan": ["#####", "#...#", "#.P.D", "#...#", "##W##"]}`. Seen from above, north is up, one letter is a cell of 2 x 2 m.
///
/// `#` or space: rock. `.` floor. `D` door, `A` open arch (cells between two rooms, or at the rim of the map: the way out). `W` rock with a window towards the floor beside it. `P` floor with a pillar. `^ v < >` stairs up in this direction, they take this cell and the next. `_` nothing: a hole, with a railing around it. Walls and corners come by themselves. Copies are linked: change the kit and the room follows.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Build {
    /// rows of the map, from north to south, as a list or as one text with line breaks
    plan: Plan,
    /// its name ("village"); needed when there are several kits in this file
    kit: Option<String>,
    /// default "Room"
    name: Option<String>,
    /// middle of the map (default 0, 0, 0)
    location: Option<Xyz>,
    /// 0 is the ground, 1 the storey above it
    #[serde(default)]
    storey: i32,
    /// boards and beams above. Default: only below a roof, else one can look in
    ceiling: Option<bool>,
    /// a saddle roof over the whole map, its ridge along the longer side; the shorter side must be an even number of floor cells. Default false
    #[serde(default)]
    roof: bool,
}
#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
enum Plan {
    Text(String),
    Rows(Vec<String>),
}
/// A piece on the half grid: x to the east, y to the north, z in half storeys; turned by so many quarters.
#[derive(Clone, Debug, PartialEq)]
struct Item {
    piece: &'static str,
    at: [i32; 3],
    turn: i32,
}
struct Map {
    rows: Vec<Vec<char>>,
}
impl Map {
    fn at(&self, x: i32, y: i32) -> char {
        if x < 0 || y < 0 { return '#' }
        self.rows.get(y as usize).and_then(|r| r.get(x as usize)).copied().unwrap_or('#')
    }
    fn open(&self, x: i32, y: i32) -> bool {
        !matches!(self.at(x, y), '#' | ' ' | 'W' | '_')
    }
    /// A door in the outer wall: a room on one side, the end of the map or a space on the other.
    fn way_out(&self, x: i32, y: i32) -> bool {
        let outside = |x: i32, y: i32| x < 0 || y < 0 || self.rows.get(y as usize).and_then(|r| r.get(x as usize)).is_none_or(|c| *c == ' ');
        matches!(self.at(x, y), 'D' | 'A') && WAYS.iter().any(|d| self.open(x + d.0, y + d.1) && outside(x - d.0, y - d.1))
    }
    fn floor(&self, x: i32, y: i32) -> bool {
        self.open(x, y) && !self.way_out(x, y)
    }
    /// The way through a door: 0 = north and south, 1 = west and east.
    fn passage(&self, x: i32, y: i32) -> Option<usize> {
        if self.floor(x, y - 1) && self.floor(x, y + 1) { Some(0) } else if self.floor(x - 1, y) && self.floor(x + 1, y) { Some(1) } else { None }
    }
}
/// North, east, south, west in the rows of the text, where y goes down.
const WAYS: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

fn lay_out(rows: Vec<Vec<char>>, ceiling: bool, roof: bool) -> Result<Vec<Item>> {
    let m = Map { rows };
    let (w, h) = (m.rows.iter().map(|r| r.len()).max().unwrap_or(0) as i32, m.rows.len() as i32);
    let known = "# .DAWP^v<>_";
    for (y, r) in m.rows.iter().enumerate() {
        if let Some((x, c)) = r.iter().enumerate().find(|(_, c)| !known.contains(**c)) {
            return Err(Error::invalid(format!("'{c}' in row {}, column {} of the plan means nothing; use # . D A W P ^ v < > _", y + 1, x + 1)));
        }
    }
    if !(0..h).any(|y| (0..w).any(|x| m.floor(x, y))) {
        return Err(Error::invalid("the plan has no floor: mark floor cells with '.', for example [\"####\", \"#..#\", \"####\"]"));
    }
    // cell x, y stands at 2x, -2y of the half grid, the middle of the map near 0
    let (mx, my) = (w / 2, h / 2);
    let place = |x: i32, y: i32, dx: i32, dy: i32, z: i32| [(x - mx) * 2 + dx, (my - y) * 2 - dy, z];
    let mut out: Vec<Item> = vec![];
    let mut stairs = std::collections::HashSet::new();
    let mut doors: std::collections::HashMap<[i32; 3], &'static str> = Default::default();
    for y in 0..h {
        for x in 0..w {
            match m.at(x, y) {
                c @ ('^' | '>' | 'v' | '<') => {
                    let k = "^>v<".find(c).unwrap();
                    let (nx, ny) = (x + WAYS[k].0, y + WAYS[k].1);
                    if !m.floor(nx, ny) { return Err(Error::invalid(format!("the stairs '{c}' in row {}, column {} need a floor cell behind them, they are two cells long", y + 1, x + 1))) }
                    stairs.extend([(x, y), (nx, ny)]);
                    out.push(Item { piece: "stairs", at: place(x, y, 0, 0, 0), turn: -(k as i32) });
                }
                'D' | 'A' if m.way_out(x, y) => {}
                c @ ('D' | 'A') => {
                    let Some(way) = m.passage(x, y) else { return Err(Error::invalid(format!("the '{c}' in row {}, column {} leads nowhere: a door is a cell with floor on two opposite sides, or on one side and the end of the map on the other", y + 1, x + 1))) };
                    // on the side of the bigger room
                    let open = |k: usize| { let (nx, ny) = (x + WAYS[k].0, y + WAYS[k].1); WAYS.iter().filter(|d| m.floor(nx + d.0, ny + d.1)).count() };
                    let (a, b) = if way == 0 { (0, 2) } else { (3, 1) };
                    let k = if open(b) > open(a) { b } else { a };
                    doors.insert(place(x, y, WAYS[k].0, WAYS[k].1, 0), if c == 'D' { "wall_door" } else { "wall_arch" });
                }
                _ => {}
            }
        }
    }
    for y in 0..h {
        for x in 0..w {
            if !m.floor(x, y) { continue }
            if !stairs.contains(&(x, y)) { out.push(Item { piece: "floor", at: place(x, y, 0, 0, 0), turn: (x * 7 + y * 3).rem_euclid(2) * 2 }) }
            if m.at(x, y) == 'P' { out.push(Item { piece: "pillar", at: place(x, y, 0, 0, 0), turn: 0 }) }
            if ceiling && !stairs.contains(&(x, y)) {
                out.push(Item { piece: "ceiling", at: place(x, y, 0, 0, 0), turn: 0 });
                out.push(Item { piece: "beam", at: place(x, y, 0, 0, 0), turn: 0 });
            }
            for (k, d) in WAYS.iter().enumerate() {
                let at = place(x, y, d.0, d.1, 0);
                let next = m.at(x + d.0, y + d.1);
                // the front of a wall looks to the south, into a room below it
                let piece = if let Some(d) = doors.remove(&at) { d } else if next == '_' { "railing" } else if m.floor(x + d.0, y + d.1) { continue } else {
                    match next { 'W' => "wall_window", 'D' => "wall_door", 'A' => "wall_arch", _ => "wall" }
                };
                out.push(Item { piece, at, turn: -(k as i32) });
            }
        }
    }
    // corners: how many of the four cells around a point are floor
    for y in 0..=h {
        for x in 0..=w {
            // north-east, north-west, south-west, south-east
            let around = [(x, y - 1), (x - 1, y - 1), (x - 1, y), (x, y)];
            if around.iter().any(|c| m.at(c.0, c.1) == '_') { continue }
            let f = around.map(|c| m.floor(c.0, c.1));
            let at = place(x, y, -1, -1, 0);
            match f.iter().filter(|f| **f).count() {
                // the piece as it is made has its room in the south-west
                1 => out.push(Item { piece: "corner_in", at, turn: f.iter().position(|f| *f).unwrap() as i32 - 2 }),
                // and its rock in the north-east
                3 => out.push(Item { piece: "corner_out", at, turn: f.iter().position(|f| !*f).unwrap() as i32 }),
                2 if f[0] == f[2] => out.push(Item { piece: "corner_in", at, turn: f.iter().position(|f| *f).unwrap() as i32 - 2 }),
                _ => {}
            }
        }
    }
    if roof {
        let cells: Vec<(i32, i32)> = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).filter(|(x, y)| m.floor(*x, *y)).collect();
        let (x0, x1) = (cells.iter().map(|c| c.0).min().unwrap(), cells.iter().map(|c| c.0).max().unwrap());
        let (y0, y1) = (cells.iter().map(|c| c.1).min().unwrap(), cells.iter().map(|c| c.1).max().unwrap());
        let (a, b) = (place(x0, y1, 0, 0, 0), place(x1, y0, 0, 0, 0));
        saddle([(a[0] + b[0]) / 2, (a[1] + b[1]) / 2], [x1 - x0 + 1, y1 - y0 + 1], &mut out)?;
    }
    for i in &mut out { i.turn = i.turn.rem_euclid(4) }
    Ok(out)
}
/// Two slopes over a rectangle of cells. Slopes stand on cells, everything else on the lines between them.
fn saddle(mid: [i32; 2], size: [i32; 2], out: &mut Vec<Item>) -> Result<()> {
    let along_x = size[0] >= size[1] && size[1] % 2 == 0 || size[0] % 2 == 1;
    let (long, across) = if along_x { (size[0], size[1]) } else { (size[1], size[0]) };
    if across % 2 == 1 { return Err(Error::invalid(format!("a roof over {} x {} cells has no middle line for its ridge: make one side of the house an even number of floor cells", size[0], size[1]))) }
    let mut put = |piece: &'static str, u: i32, v: i32, z: i32, turn: i32| {
        let (dx, dy, t) = if along_x { (u, v, turn) } else { (-v, u, turn + 1) };
        out.push(Item { piece, at: [mid[0] + dx, mid[1] + dy, 2 + z], turn: t });
    };
    for i in 0..across / 2 {
        let v = across - 1 - 2 * i;
        for u in (0..long).map(|a| 2 * a - long + 1) { put("roof", u, -v, i, 0); put("roof", u, v, i, 2); }
        // seen from outside the left half of a gable rises to the right
        for (u, turn, near, far) in [(long, 1, "gable_left", "gable_right"), (-long, 3, "gable_right", "gable_left")] {
            put(near, u, -v, i, turn);
            put(far, u, v, i, turn);
            for below in 0..i { put("gable_fill", u, -v, below, turn); put("gable_fill", u, v, below, turn); }
        }
    }
    for u in (0..long).map(|a| 2 * a - long + 1) { put("eave", u, -across, 0, 0); put("eave", u, across, 0, 2); put("ridge", u, 0, across / 2, 0); }
    put("ridge_end", long, 0, across / 2, 1);
    put("ridge_end", -long, 0, across / 2, 3);
    Ok(())
}
fn build(s: &mut Session, p: Build) -> Result<Value> {
    let kit = which(&s.doc, p.kit)?;
    let pieces = pieces_of(&s.doc, &kit)?;
    let rows: Vec<Vec<char>> = match p.plan { Plan::Text(t) => t.trim_matches('\n').lines().map(|l| l.chars().collect()).collect(), Plan::Rows(r) => r.iter().map(|l| l.chars().collect()).collect() };
    let items = lay_out(rows, p.ceiling.unwrap_or(p.roof), p.roof)?;
    let missing: IndexSet<&str> = items.iter().map(|i| i.piece).filter(|i| !pieces.contains_key(*i)).collect();
    if !missing.is_empty() { s.note(format!("the kit \"{kit}\" has no {}, so these places stay empty; make them with kit.make {{\"pieces\": ...}}", missing.iter().copied().collect::<Vec<_>>().join(", "))) }
    let name = p.name.unwrap_or_else(|| "Room".into());
    let up = p.storey * 2;
    let root = s.doc.add_object(&name, Object { location: p.location.map_or(Vec3::ZERO, |l| l.0), ..Object::new(ObjectData::Empty) });
    let (mut placed, mut triangles, mut far) = (IndexMap::<&str, usize>::new(), 0, 0);
    let mut lights: IndexMap<String, usize> = IndexMap::new();
    let mut list = vec![];
    for i in &items {
        let Some(from) = pieces.get(i.piece) else { continue };
        let mut names: IndexMap<String, String> = IndexMap::new();
        for n in s.doc.with_descendants(from) {
            if n.contains("_collision") { continue }
            let mut o = (*s.doc.objects[&n]).clone();
            if let Some(m) = mesh_of(&s.doc, &n) {
                triangles += m.tri_count();
                far += *lights.entry(n.clone()).or_insert_with(|| genga_geo::finish::without_slivers(&RenderMesh::from_mesh(&m), FAR[FAR.len() - 1]).len());
            }
            for k in [PIECE, "kit_made_with", "asset_kind", "asset_made_of", "asset_look", "asset_set"] { o.props.shift_remove(k); }
            (o.hide_viewport, o.hide_render) = (false, false);
            o.parent = Some(match o.parent.as_ref().and_then(|p| names.get(p)) { Some(p) => p.clone(), None => {
                o.location = vec3(i.at[0] as f32 * HALF, i.at[1] as f32 * HALF, (i.at[2] + up) as f32 * RISE);
                o.rotation_euler = vec3(0.0, 0.0, i.turn as f32 * std::f32::consts::FRAC_PI_2);
                root.clone()
            }});
            let new = s.doc.add_object(&n, o);
            names.insert(n, new);
        }
        *placed.entry(i.piece).or_default() += 1;
        list.push(json!([i.piece, i.at[0], i.at[1], i.at[2] + up, i.turn]));
    }
    s.doc.object_mut(&root)?.props.insert("kit_room".into(), json!({ "kit": kit, "items": list }));
    // the pieces themselves lay there only to look at
    for n in pieces.values() { let o = s.doc.object_mut(n)?; (o.hide_viewport, o.hide_render) = (true, true); }
    for n in pieces.values().flat_map(|n| s.doc.with_descendants(n)).collect::<Vec<_>>() { let o = s.doc.object_mut(&n)?; (o.hide_viewport, o.hide_render) = (true, true); }
    s.sub("object.select", json!({ "objects": root }))?;
    let b = s.bounds(&root)?;
    Ok(json!({ "object": root, "kit": kit, "pieces": placed, "triangles": triangles, "triangles_far": far, "size": xyz(b.size()) }))
}

/// Write a kit for Godot: a MeshLibrary for GridMap with collision, its material and textures, and every room of kit.build as a scene with GridMaps and doors that open. `{"path": "game/dungeon"}`.
///
/// In Godot: open the room scene, or add a GridMap, give it the library and set cell size 1, 1.5, 1 with all "center" switches off. Floors stand on even cells, walls between two floors, corners between four, so every piece has a cell of its own. Single pieces: asset.export.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Export {
    /// folder inside the game project; made when missing
    path: String,
    /// its name ("village"); needed when there are several kits in this file
    kit: Option<String>,
    /// default: all rooms built with this kit
    rooms: Option<Names>,
}
fn export(s: &mut Session, p: Export) -> Result<Value> {
    let kit = which(&s.doc, p.kit)?;
    let pieces = pieces_of(&s.doc, &kit)?;
    let folder = PathBuf::from(&p.path);
    let mut files = vec![];
    let mut save = |name: String, data: &[u8]| -> Result<()> {
        std::fs::create_dir_all(&folder).and_then(|_| std::fs::write(folder.join(&name), data)).map_err(|e| Error::other(format!("cannot write {}: {e}", folder.join(&name).display())))?;
        files.push(name);
        Ok(())
    };
    // a material with its pictures, or two of them
    let look = s.doc.object(&pieces[0])?.props.get("asset_look").cloned().unwrap_or_default();
    let looks: Vec<Value> = std::iter::once(look.clone()).chain(look["more"].as_array().cloned().unwrap_or_default()).collect();
    let mut materials: Vec<(String, String)> = vec![];
    for (i, look) in looks.iter().enumerate() {
        let base = if i == 0 { kit.clone() } else { format!("{kit}_{}", i + 1) };
        let named = look["material"].as_str().unwrap_or_default();
        if let Some(f) = super::asset_export::film(&s.doc, named) {
            let [r, g, b, a] = f.color;
            let cull = if look["closed"] == true { 0 } else { 2 };
            save(format!("{base}_material.tres"), format!("[gd_resource type=\"StandardMaterial3D\" format=3]\n\n[resource]\n{}cull_mode = {cull}\nroughness = {:.3}\n", super::asset_export::laid([r, g, b], a, a), f.rough).as_bytes())?;
            materials.push((named.into(), base));
            continue;
        }
        let picture = |k: &str| look["images"].as_array().into_iter().flatten().filter_map(|i| i.as_str()).find(|n| n.contains(&format!(" {k}"))).and_then(|n| s.doc.images.get(n)).and_then(|i| image::load_from_memory(&i.packed).ok()).map(|i| i.to_rgb8());
        let (Some(color), Some(normal), Some(rough), Some(metal), Some(ao)) = (picture("color"), picture("normal"), picture("roughness"), picture("metallic"), picture("ao")) else {
            return Err(Error::invalid(format!("the pictures of \"{kit}\" are gone; make the kit again with kit.make")));
        };
        let orm = image::RgbImage::from_fn(color.width(), color.height(), |x, y| image::Rgb([ao[(x, y)][0], rough[(x, y)][0], metal[(x, y)][0]]));
        for (what, i, kind) in [("color", &color, 2), ("normal", &normal, 1), ("orm", &orm, 2)] {
            let mut data = std::io::Cursor::new(vec![]);
            i.write_to(&mut data, image::ImageFormat::Png).map_err(|e| Error::other(e.to_string()))?;
            save(format!("{base}_{what}.png"), data.get_ref())?;
            save(format!("{base}_{what}.png.import"), format!("[remap]\n\nimporter=\"texture\"\ntype=\"CompressedTexture2D\"\n\n[deps]\n\n[params]\n\ncompress/mode=2\ncompress/normal_map={kind}\nmipmaps/generate=true\ndetect_3d/compress_to=0\n").as_bytes())?;
        }
        save(format!("{base}_material.tres"), format!("[gd_resource type=\"ORMMaterial3D\" format=3]\n\n[ext_resource type=\"Texture2D\" path=\"{base}_color.png\" id=\"1\"]\n[ext_resource type=\"Texture2D\" path=\"{base}_normal.png\" id=\"2\"]\n[ext_resource type=\"Texture2D\" path=\"{base}_orm.png\" id=\"3\"]\n\n[resource]\nalbedo_texture = ExtResource(\"1\")\norm_texture = ExtResource(\"3\")\nnormal_enabled = true\nnormal_texture = ExtResource(\"2\")\nao_enabled = true\ntexture_filter = 5\n").as_bytes())?;
        materials.push((look["material"].as_str().unwrap_or_default().into(), base));
    }

    // the library
    let known: String = materials.iter().enumerate().map(|(i, m)| format!("[ext_resource type=\"Material\" path=\"{}_material.tres\" id=\"{i}\"]\n", m.1)).collect();
    let mut head = format!("[gd_resource type=\"MeshLibrary\" format=4]\n\n{known}\n");
    let mut tail = String::from("[resource]\n");
    let mut doors: IndexMap<String, (String, Vec3, f32)> = IndexMap::new();
    for (id, (piece, object)) in pieces.iter().enumerate() {
        let mesh = mesh_of(&s.doc, object).ok_or_else(|| Error::invalid(format!("\"{object}\" has no model")))?;
        write!(head, "[sub_resource type=\"ArrayMesh\" id=\"mesh_{piece}\"]\nresource_name = \"{piece}\"\n{}\n", surfaces(&mesh, &materials)).unwrap();
        let mut shapes = vec![];
        let children: Vec<String> = s.doc.children_of(object).map(String::from).collect();
        for c in &children {
            let o = &s.doc.objects[c];
            let Some(m) = mesh_of(&s.doc, c) else { continue };
            if c.contains("_collision") {
                let points: Vec<Vec3> = m.positions.iter().map(|p| turned(o.location + *p)).collect();
                write!(head, "[sub_resource type=\"ConvexPolygonShape3D\" id=\"shape_{piece}_{}\"]\npoints = PackedVector3Array({})\n\n", shapes.len(), points.iter().map(|p| triple(*p)).collect::<Vec<_>>().join(", ")).unwrap();
                shapes.push(format!("SubResource(\"shape_{piece}_{}\"), Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0)", shapes.len()));
            } else if let Some(axis) = o.props.get("axis") {
                // a grid cannot move, so what turns becomes a scene
                let most = o.props.get("max").and_then(|m| m.as_f64()).unwrap_or(100.0) as f32 * if axis[2].as_f64().unwrap_or(1.0) < 0.0 { -1.0 } else { 1.0 };
                let points: Vec<Vec3> = genga_geo::finish::hull(&m.positions).map(|h| h.positions.iter().map(|p| turned(*p)).collect()).unwrap_or_default();
                let file = format!("{kit}_{piece}_leaf");
                save(format!("{file}.gd"), format!("extends AnimatableBody3D\n## A door of the kit: open() and close(), or toggle().\n@export var degrees := {most}\n@export var seconds := 0.8\nvar is_open := false\nvar _from := 0.0\n\nfunc _ready() -> void:\n\t_from = rotation.y\n\nfunc open() -> void:\n\t_turn(true)\n\nfunc close() -> void:\n\t_turn(false)\n\nfunc toggle() -> void:\n\t_turn(not is_open)\n\nfunc _turn(to: bool) -> void:\n\tis_open = to\n\tcreate_tween().set_trans(Tween.TRANS_SINE).tween_property(self, \"rotation:y\", _from + (deg_to_rad(degrees) if to else 0.0), seconds)\n").as_bytes())?;
                save(format!("{file}.tscn"), format!("[gd_scene format=4]\n\n{}[ext_resource type=\"Script\" path=\"{file}.gd\" id=\"script\"]\n\n[sub_resource type=\"ArrayMesh\" id=\"mesh\"]\n{}\n[sub_resource type=\"ConvexPolygonShape3D\" id=\"shape\"]\npoints = PackedVector3Array({})\n\n[node name=\"Door\" type=\"AnimatableBody3D\"]\nscript = ExtResource(\"script\")\n\n[node name=\"Model\" type=\"MeshInstance3D\" parent=\".\"]\nmesh = SubResource(\"mesh\")\n\n[node name=\"Shape\" type=\"CollisionShape3D\" parent=\".\"]\nshape = SubResource(\"shape\")\n", known, surfaces(&m, &materials), points.iter().map(|p| triple(*p)).collect::<Vec<_>>().join(", ")).as_bytes())?;
                doors.insert(piece.clone(), (file, o.location, most));
            }
        }
        writeln!(tail, "item/{id}/name = \"{piece}\"\nitem/{id}/mesh = SubResource(\"mesh_{piece}\")\nitem/{id}/shapes = [{}]", shapes.join(", ")).unwrap();
    }
    save(format!("{kit}_library.tres"), (head + &tail).as_bytes())?;

    // rooms
    let rooms: Vec<String> = match &p.rooms { Some(r) => s.targets(Some(r))?, None => s.doc.objects.iter().filter(|(_, o)| o.props.get("kit_room").is_some_and(|r| r["kit"] == *kit)).map(|(n, _)| n.clone()).collect() };
    for room in &rooms {
        let items: Vec<(String, i32, i32, i32, i32)> = s.doc.objects[room].props.get("kit_room").and_then(|r| serde_json::from_value(r["items"].clone()).ok()).ok_or_else(|| Error::invalid(format!("\"{room}\" was not made with kit.build")))?;
        let mut layers = [("Floor", vec![]), ("Walls", vec![]), ("Ceiling", vec![]), ("Roof", vec![])];
        let mut leaves = String::new();
        let mut n = 0;
        for (piece, x, y, z, turn) in &items {
            let Some(id) = pieces.get_index_of(piece) else { continue };
            // quarter turns as a GridMap counts them
            let turned_by = [0, 16, 10, 22][turn.rem_euclid(4) as usize];
            let layer = match piece.as_str() { "floor" | "stairs" => 0, "ceiling" => 2, p if ["roof", "ridge", "ridge_end", "eave", "gable_left", "gable_right", "gable_fill"].contains(&p) => 3, _ => 1 };
            let short = |v: i32| (v as i16 as u16) as i32;
            layers[layer].1.extend([short(*x) | short(*z) << 16, short(-*y), id as i32 | turned_by << 16]);
            if let Some((file, hinge, _)) = doors.get(piece) {
                n += 1;
                let a = *turn as f32 * std::f32::consts::FRAC_PI_2;
                let at = turned(vec3(*x as f32 * HALF, *y as f32 * HALF, *z as f32 * RISE) + Quat::from_rotation_z(a) * *hinge);
                let (c, sn) = (a.cos().round(), a.sin().round());
                writeln!(leaves, "[node name=\"Door{n}\" parent=\".\" instance=ExtResource(\"{file}\")]\ntransform = Transform3D({}, 0, {}, 0, 1, 0, {}, 0, {}, {})\n", c, sn, -sn, c, triple(at)).unwrap();
            }
        }
        let mut t = format!("[gd_scene format=3]\n\n[ext_resource type=\"MeshLibrary\" path=\"{kit}_library.tres\" id=\"library\"]\n");
        for (file, ..) in doors.values() { writeln!(t, "[ext_resource type=\"PackedScene\" path=\"{file}.tscn\" id=\"{file}\"]").unwrap() }
        let title: String = room.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
        write!(t, "\n[node name=\"{title}\" type=\"Node3D\"]\n\n").unwrap();
        for (l, cells) in layers.iter().filter(|l| !l.1.is_empty()) {
            write!(t, "[node name=\"{l}\" type=\"GridMap\" parent=\".\"]\nmesh_library = ExtResource(\"library\")\ncell_size = Vector3({HALF}, {RISE}, {HALF})\ncell_center_x = false\ncell_center_y = false\ncell_center_z = false\ndata = {{\n\"cells\": PackedInt32Array({})\n}}\n\n", cells.iter().map(|c: &i32| c.to_string()).collect::<Vec<_>>().join(", ")).unwrap();
        }
        save(format!("{}.tscn", title.to_lowercase()), (t + &leaves).as_bytes())?;
    }
    let folder: &Path = &folder;
    Ok(json!({ "kit": kit, "path": folder, "files": files, "pieces": pieces.keys().collect::<Vec<_>>(), "rooms": rooms, "cell_size": [num(HALF), num(RISE), num(HALF)] }))
}
fn mesh_of(d: &Doc, object: &str) -> Option<std::sync::Arc<Mesh>> {
    match &d.objects.get(object)?.data {
        ObjectData::Mesh(m) => d.meshes.get(m).cloned(),
        _ => None,
    }
}
/// Z up to Y up.
fn turned(p: Vec3) -> Vec3 {
    vec3(p.x, p.z, -p.y)
}
fn triple(p: Vec3) -> String {
    format!("{}, {}, {}", p.x, p.y, p.z)
}
/// A direction as two 16-bit numbers, the way Godot stores it.
fn octahedron(n: Vec3) -> Vec2 {
    let n = n / (n.x.abs() + n.y.abs() + n.z.abs()).max(1e-12);
    let sign = |v: f32| if v >= 0.0 { 1.0 } else { -1.0 };
    let o = if n.z >= 0.0 { vec2(n.x, n.y) } else { vec2((1.0 - n.y.abs()) * sign(n.x), (1.0 - n.x.abs()) * sign(n.y)) };
    o * 0.5 + 0.5
}
/// The surfaces of an ArrayMesh in a text resource, one for each material.
fn surfaces(m: &Mesh, materials: &[(String, String)]) -> String {
    let id = |slot: usize| m.materials.get(slot).and_then(|m| m.as_ref()).and_then(|m| materials.iter().position(|k| k.0 == *m)).unwrap_or(0);
    let list: Vec<String> = (0..m.materials.len().max(1)).filter_map(|slot| {
        let others: Vec<u32> = (0..m.face_count()).filter(|f| m.material_of(*f) as usize != slot).map(|f| f as u32).collect();
        if others.len() == m.face_count() { return None }
        Some(if others.is_empty() { surface(m, id(slot)) } else { surface(&delete(m, Delete::Faces, &others).mesh, id(slot)) })
    }).collect();
    format!("_surfaces = [{}]\n", list.join(", "))
}
fn surface(m: &Mesh, material: usize) -> String {
    use base64::Engine as _;
    let r = RenderMesh::from_mesh(m);
    let n = r.positions.len();
    // along the picture's x, straightened against the normal; the sign says where its y goes
    let (mut along, mut up) = (vec![Vec3::ZERO; n], vec![Vec3::ZERO; n]);
    for t in r.indices.iter() {
        let [a, b, c] = t.map(|i| i as usize);
        let (p, q) = (r.positions[b] - r.positions[a], r.positions[c] - r.positions[a]);
        let (u, v) = (r.uvs[b] - r.uvs[a], r.uvs[c] - r.uvs[a]);
        let d = u.perp_dot(v);
        if d.abs() < 1e-14 { continue }
        let area = p.cross(q).length();
        let (x, y) = ((p * v.y - q * u.y) / d, (q * u.x - p * v.x) / d);
        for i in [a, b, c] { along[i] += x.normalize_or_zero() * area; up[i] += y.normalize_or_zero() * area; }
    }
    let mut data: Vec<u8> = r.positions.iter().flat_map(|p| turned(*p).to_array()).flat_map(f32::to_le_bytes).collect();
    let mut b = Aabb::EMPTY;
    for i in 0..n {
        b = b.union(&Aabb::from_points(&[turned(r.positions[i])]));
        let normal = r.normals[i].normalize_or(Vec3::Z);
        let t = (along[i] - normal * normal.dot(along[i])).try_normalize().unwrap_or_else(|| normal.any_orthonormal_vector());
        let left = normal.cross(t).dot(up[i]) < 0.0;
        let o = octahedron(turned(normal));
        let mut k = octahedron(turned(t));
        k.y = k.y.max(1.0 / 32767.0) * 0.5 + 0.5;
        if left { k.y = 1.0 - k.y }
        let mut four = [o.x, o.y, k.x, k.y].map(|v| (v * 65535.0).clamp(0.0, 65535.0) as u16);
        // to Godot this pair says "compressed in another way"; the other corner is the same direction
        if four[2..] == [0, 65535] { four[2] = 65535 }
        data.extend(four.iter().flat_map(|v| v.to_le_bytes()));
    }
    let uv: Vec<u8> = r.uvs.iter().flat_map(|u| [u.x, 1.0 - u.y]).flat_map(f32::to_le_bytes).collect();
    // Godot sees the front where the corners go clockwise
    let index = |t: &[[u32; 3]]| -> Vec<u8> {
        let turns = t.iter().flat_map(|t| [t[0], t[2], t[1]]);
        if n <= 1 << 16 { turns.flat_map(|i| (i as u16).to_le_bytes()).collect() } else { turns.flat_map(u32::to_le_bytes).collect() }
    };
    let text = |d: &[u8]| base64::engine::general_purpose::STANDARD.encode(d);
    let mut lods: Vec<String> = vec![];
    let mut last = r.indices.len();
    for width in FAR {
        let t = genga_geo::finish::without_slivers(&r, width);
        // Godot wants at least one triangle, and a step that is worth it
        if t.is_empty() || t.len() * 10 > last * 9 { continue }
        last = t.len();
        lods.push(format!("{width}, PackedByteArray(\"{}\")", text(&index(&t))));
    }
    let lods = if lods.is_empty() { String::new() } else { format!("\"lods\": [{}],\n", lods.join(", ")) };
    let size = b.size();
    format!("{{\n\"aabb\": AABB({}, {}),\n\"attribute_data\": PackedByteArray(\"{}\"),\n\"format\": 34359742487,\n\"index_count\": {},\n\"index_data\": PackedByteArray(\"{}\"),\n{lods}\"material\": ExtResource(\"{material}\"),\n\"primitive\": 3,\n\"uv_scale\": Vector4(0, 0, 0, 0),\n\"vertex_count\": {n},\n\"vertex_data\": PackedByteArray(\"{}\")\n}}", triple(b.min), triple(size), text(&uv), r.indices.len() * 3, text(&index(&r.indices)), text(&data))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn count(rows: &[&str]) -> IndexMap<&'static str, usize> {
        let mut out = IndexMap::new();
        for i in lay_out(rows.iter().map(|r| r.chars().collect()).collect(), false, false).unwrap() { *out.entry(i.piece).or_default() += 1 }
        out
    }
    #[test]
    fn rooms() {
        let c = count(&["####", "#..#", "#..#", "####"]);
        assert_eq!((c["floor"], c["wall"], c["corner_in"]), (4, 8, 4));
        // a door at the rim leads out
        let c = count(&["#D#", "#.#", "#A#"]);
        assert_eq!((c["floor"], c["wall"], c["wall_door"], c["wall_arch"], c["corner_in"]), (1, 2, 1, 1, 4));
        // an L has one corner that points into the room
        let c = count(&["#####", "#..##", "#...#", "#####"]);
        assert_eq!((c["floor"], c["wall"], c["corner_in"], c["corner_out"]), (5, 10, 5, 1));
        // door between two rooms, no wall in its way
        let c = count(&["#######", "#..D..#", "#######"]);
        assert_eq!((c["wall_door"], c["wall"], c["floor"]), (1, 12, 5));
        assert!(lay_out(vec!["#D#".chars().collect()], false, false).is_err());
        assert!(lay_out(vec!["#x#".chars().collect()], false, false).is_err());
    }
    /// Slopes rise to the ridge from both sides, and the halves of a gable meet in its middle.
    #[test]
    fn roof_over_a_house() {
        for (rows, along_x) in [(vec!["......", "......", "......", "......"], true), (vec!["..", "..", ".."], false)] {
            let items = lay_out(rows.iter().map(|r| r.chars().collect()).collect(), false, true).unwrap();
            let of = |p: &str| items.iter().filter(|i| i.piece == p).cloned().collect::<Vec<_>>();
            let across = if along_x { 1 } else { 0 };
            let ridge = of("ridge");
            assert_eq!(ridge.len(), if along_x { 6 } else { 3 });
            let middle = ridge[0].at[across];
            assert_eq!((of("ridge_end").len(), of("ridge_end")[0].at[across]), (2, middle));
            for i in of("roof") {
                let rise = Quat::from_rotation_z(i.turn as f32 * std::f32::consts::FRAC_PI_2) * Vec3::Y;
                let to = middle - i.at[across];
                assert!(rise[across] * to as f32 > 0.9, "{i:?}");
                // higher the nearer it is to the ridge
                assert_eq!(i.at[2], ridge[0].at[2] - 1 - (to.abs() - 1) / 2);
            }
            for (piece, side) in [("gable_left", 1.0), ("gable_right", -1.0)] {
                for i in of(piece) {
                    let q = Quat::from_rotation_z(i.turn as f32 * std::f32::consts::FRAC_PI_2);
                    let (rise, out) = (q * Vec3::X * side, q * -Vec3::Y);
                    assert!(rise[across] * (middle - i.at[across]) as f32 > 0.9, "{i:?}");
                    let far = 1 - across;
                    assert!(out[far] * (i.at[far] - ridge.iter().map(|r| r.at[far]).sum::<i32>() / ridge.len() as i32) as f32 > 0.9, "{i:?} looks inwards");
                }
            }
        }
        assert!(lay_out(vec!["...".chars().collect()], false, true).is_err());
    }
    /// The room is where the piece expects it.
    #[test]
    fn walls_look_into_the_room() {
        let items = lay_out(["###", "#.#", "###"].iter().map(|r| r.chars().collect()).collect(), false, false).unwrap();
        let floor = items.iter().find(|i| i.piece == "floor").unwrap().at;
        for i in items.iter().filter(|i| i.piece == "wall" || i.piece == "corner_in") {
            let front = Quat::from_rotation_z(i.turn as f32 * std::f32::consts::FRAC_PI_2) * if i.piece == "wall" { vec3(0.0, -1.0, 0.0) } else { vec3(-1.0, -1.0, 0.0) };
            for k in 0..2 { assert_eq!(i.at[k] + front[k].round() as i32, floor[k], "{i:?}") }
        }
    }
}
