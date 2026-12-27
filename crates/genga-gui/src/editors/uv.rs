//! UV editor: the layout of the active mesh over a picture, and painting on that picture.
#![allow(dropping_copy_types)]

mod paint;
mod shape;
mod topo;

use crate::{app::MessageKind, canvas::*, icons::Icon, *};
use egui::{Color32, Id, Key, PointerButton, Pos2, Rect, Stroke, Ui, pos2, vec2 as v2};
use genga_core::*;
use paint::Paint;
use rayon::prelude::*;
use shape::*;
use std::{hash::{Hash, Hasher}, sync::Arc};
use topo::*;

const PICKED: Color32 = Color32::from_rgb(0xff, 0x9d, 0x2e);
const PIN: Color32 = Color32::from_rgb(0xff, 0x3b, 0x3b);

pub struct UvEditor {
    canvas: Canvas,
    by: Element,
    sel: Chosen,
    topo: Topo,
    mode: Mode,
    /// counts the changes made here
    version: u64,
    pivot: Pivot,
    cursor: Vec2,
    snap: bool,
    snap_to: Snap,
    /// proportional editing, and how far it reaches (in UVs)
    soft: bool,
    reach: f32,
    islands: bool,
    stretch: Stretch,
    /// in edit mode: only faces that are selected in the 3D view
    only: bool,
    repeat: bool,
    picture: Picture,
    /// distance for Merge
    near: f32,
    side: bool,
    /// Home (false) or the selection
    fit: Option<bool>,
    todo: Option<Act>,
    menu: Option<(Menu, Pos2)>,
    /// name, size, grid of a picture to be made
    new: Option<(String, u32, u32, [f32; 4], bool)>,
    /// average length of a line, for hiding points when they are too close
    spacing: f32,
    /// there is a picture behind: lines get a dark edge
    edged: bool,
    /// selected points, counted for (selection, layout)
    count: ((u64, usize), usize),
    paint: Paint,
    checker: Option<egui::TextureHandle>,
}
impl Default for UvEditor {
    fn default() -> Self {
        UvEditor {
            canvas: Canvas::plane(pos2(0.5, 0.5), 400.0, 5.0, 400_000.0), by: Element::Vertex, sel: Chosen::default(), topo: Topo::default(), mode: Mode::Idle, version: 0, pivot: Pivot::Bounds, cursor: Vec2::ZERO,
            snap: false, snap_to: Snap::Vertex, soft: false, reach: 0.15, islands: true, stretch: Stretch::None, only: true, repeat: false, picture: Picture::Auto, near: 0.01, side: false, fit: Some(false), todo: None, menu: None, new: None,
            spacing: 0.0, edged: false, count: Default::default(), paint: Paint::default(), checker: None,
        }
    }
}
#[derive(Default)]
enum Mode {
    #[default]
    Idle,
    Box(BoxSelect),
    Grab(Box<Drag>),
}
/// A running G, R or S.
struct Drag {
    grab: Grab,
    label: &'static str,
    base: Vec<Vec2>,
    on: Vec<bool>,
    /// for every island its own, or one
    pivots: Vec<Vec2>,
    /// the selected point nearest to where the drag began
    handle: Vec2,
    /// distance to the selection per corner, when proportional
    far: Vec<f32>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pivot {
    Bounds,
    Median,
    Islands,
    Cursor,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Snap {
    Vertex,
    Step,
    Pixel,
}
#[derive(Clone, Debug, PartialEq)]
enum Picture {
    /// the one of the active material
    Auto,
    Nothing,
    Checker,
    Named(String),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Menu {
    Context,
    Unwrap,
    Align,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    ViewAll, ViewSelected, Side, Repeat, Only, Soft,
    By(Element), All, Nothing, Invert, Boxed, Linked, More, Less, Pinned, FromMesh, ToMesh,
    Move, Rotate, Scale, Split, Unwrap, Pack, Relax, Pin, Unpin, AlignMenu, Weld, Merge, Align(Align), Stitch, FlipX, FlipY, TurnLeft, TurnRight, Seam, Unseam, IslandSeams, Copy, Paste, AddMap,
    Paint, New, Open, Reload, Save, Radius,
}
const CMDS: &[Cmd<Act>] = &[
    Cmd(Act::ViewAll, "View", "Frame All", "Home", "frame_all"),
    Cmd(Act::ViewSelected, "View", "Frame Selected", "Period", "frame_selected"),
    Cmd(Act::Side, "View", "-Sidebar", "N", "sidebar"),
    Cmd(Act::Repeat, "View", "Repeat Picture", "", "repeat"),
    Cmd(Act::Only, "View", "Only Faces Selected in 3D", "", "only_selected"),
    Cmd(Act::All, "Select", "All", "A", "select_all"),
    Cmd(Act::Nothing, "Select", "None", "Alt+A", "select_none"),
    Cmd(Act::Invert, "Select", "Invert", "Ctrl+I", "select_invert"),
    Cmd(Act::Boxed, "Select", "-Box Select", "B", "select_box"),
    Cmd(Act::Linked, "Select", "Island Under Mouse", "L", "select_linked"),
    Cmd(Act::More, "Select", "More", "Ctrl+Plus, Ctrl+Equals", "select_more"),
    Cmd(Act::Less, "Select", "Less", "Ctrl+Minus", "select_less"),
    Cmd(Act::Pinned, "Select", "Pinned", "Shift+P", "select_pinned"),
    Cmd(Act::By(Element::Vertex), "Select", "-Vertices", "1", "mode_vertex"),
    Cmd(Act::By(Element::Edge), "Select", "Edges", "2", "mode_edge"),
    Cmd(Act::By(Element::Face), "Select", "Faces", "3", "mode_face"),
    Cmd(Act::By(Element::Island), "Select", "Islands", "4", "mode_island"),
    Cmd(Act::FromMesh, "Select", "-Take Faces From 3D View", "", "select_from_mesh"),
    Cmd(Act::ToMesh, "Select", "Select Faces in 3D View", "", "select_in_mesh"),
    Cmd(Act::New, "Image", "New…", "Alt+N", "image_new"),
    Cmd(Act::Open, "Image", "Open…", "Alt+O", "image_open"),
    Cmd(Act::Reload, "Image", "Reload From File", "Alt+R", "image_reload"),
    Cmd(Act::Save, "Image", "Save to File", "Alt+S", "image_save"),
    Cmd(Act::Paint, "Image", "-Paint", "", "paint"),
    Cmd(Act::Radius, "Image", "Brush Radius", "F", "brush_radius"),
    Cmd(Act::Move, "UV", "Move", "G", "move"),
    Cmd(Act::Rotate, "UV", "Rotate", "R", "rotate"),
    Cmd(Act::Scale, "UV", "Scale", "S", "scale"),
    Cmd(Act::Split, "UV", "Tear Off Faces", "Y", "split"),
    Cmd(Act::Soft, "UV", "Proportional Editing", "O", "proportional"),
    Cmd(Act::TurnLeft, "UV", "-Turn 90° Left", "", "turn_left"),
    Cmd(Act::TurnRight, "UV", "Turn 90° Right", "", "turn_right"),
    Cmd(Act::FlipX, "UV", "Mirror X", "Ctrl+M", "mirror_x"),
    Cmd(Act::FlipY, "UV", "Mirror Y", "", "mirror_y"),
    Cmd(Act::Unwrap, "UV", "-Unwrap…", "U", "unwrap_menu"),
    Cmd(Act::Pack, "UV", "Pack Islands", "Ctrl+P", "pack"),
    Cmd(Act::Relax, "UV", "Minimize Stretch", "", "relax"),
    Cmd(Act::Pin, "UV", "-Pin", "P", "pin"),
    Cmd(Act::Unpin, "UV", "Unpin", "Alt+P", "unpin"),
    Cmd(Act::AlignMenu, "UV", "-Weld/Align…", "Shift+W", "weld"),
    Cmd(Act::Stitch, "UV", "Stitch", "Alt+V", "stitch"),
    Cmd(Act::Seam, "UV", "-Mark Seam", "Ctrl+E", "seam"),
    Cmd(Act::Unseam, "UV", "Clear Seam", "Ctrl+Shift+E", "clear_seam"),
    Cmd(Act::IslandSeams, "UV", "Seams From Islands", "", "island_seams"),
    Cmd(Act::Copy, "UV", "-Copy UVs", "Ctrl+C", "copy"),
    Cmd(Act::Paste, "UV", "Paste UVs", "Ctrl+V", "paste"),
    Cmd(Act::AddMap, "UV", "-Add UV Map", "", "add_map"),
];
const ALIGN: &[(Act, &str)] = &[(Act::Weld, "Weld"), (Act::Merge, "Merge by Distance"), (Act::Align(Align::Auto), "Align"), (Act::Align(Align::X), "Align X"), (Act::Align(Align::Y), "Align Y"), (Act::Align(Align::Line), "Straighten")];

/// The mesh that is edited: name of the object, and its mesh.
fn target(d: &Doc) -> Option<(String, Arc<Mesh>)> {
    let o = d.selection.active.clone()?;
    let m = d.mesh_of(&o).ok()?.clone();
    Some((o, m))
}
fn layout(m: &Mesh) -> Option<&UvMap> {
    m.uv_maps.get(m.active_uv).filter(|u| u.data.len() == m.corner_count() && !u.data.is_empty())
}
fn put(d: &mut Doc, object: &str, uv: Vec<Vec2>) {
    if let Ok(m) = d.mesh_of_mut(object) {
        let a = m.active_uv;
        if let Some(u) = m.uv_maps.get_mut(a) {
            u.data = uv.into();
            m.touch();
        }
    }
}
/// Pins are a number per corner, stored with the mesh.
fn pin_name(map: &str) -> String {
    format!(".pin.{map}")
}
fn pins(m: &Mesh) -> Option<&Buf<i32>> {
    let n = pin_name(&m.uv_maps.get(m.active_uv)?.name);
    m.attributes.iter().find(|a| a.name == n && a.domain == Domain::Corner).and_then(|a| if let AttributeData::Int(b) = &a.data { (b.len() == m.corner_count()).then_some(b) } else { None })
}
/// Methods of an operator's parameter with their help.
fn choices(op: &str, param: &str) -> Vec<(String, String)> {
    fn walk(v: &Value, out: &mut Vec<(String, String)>) {
        let help = |v: &Value| v["description"].as_str().unwrap_or("").replace('\n', " ");
        if let Some(c) = v["const"].as_str() {
            out.push((c.into(), help(v)));
        }
        for e in v["enum"].as_array().into_iter().flatten().filter_map(|e| e.as_str()) {
            out.push((e.into(), String::new()));
        }
        for k in ["oneOf", "anyOf"] {
            v[k].as_array().into_iter().flatten().for_each(|v| walk(v, out));
        }
    }
    let mut out = vec![];
    if let Ok(o) = genga_ops::registry().get(op) {
        walk(&o.schema["properties"][param], &mut out);
    }
    out
}
/// The first picture in the materials of the object.
fn auto_picture(d: &Doc, object: &str) -> Option<String> {
    let o = d.objects.get(object)?;
    let m = d.mesh_of(object).ok()?;
    let slots = o.materials.len().max(m.materials.len());
    let name = |i: usize| o.materials.get(i).cloned().flatten().or_else(|| m.materials.get(i).cloned().flatten());
    (0..slots).filter_map(name).find_map(|n| {
        let t = &d.materials.get(&n)?.node_tree;
        t.nodes.values().filter(|n| n.kind == "ShaderNodeTexImage").filter_map(|n| n.props.get("image").and_then(|v| v.as_str())).find(|i| d.images.contains_key(*i)).map(String::from)
    })
}

impl UvEditor {
    fn busy(&self) -> bool {
        !matches!(self.mode, Mode::Idle)
    }
    /// One undo step that changes the layout.
    fn change(&mut self, app: &mut App, label: &str, f: impl FnOnce(&Mesh, &Topo, &Chosen, &mut Vec<Vec2>)) {
        let Some((ob, m)) = target(&app.session.doc) else { return };
        let Some(u) = layout(&m) else { return };
        let mut uv = u.data.to_vec();
        f(&m, &self.topo, &self.sel, &mut uv);
        if uv == u.data[..] {
            return;
        }
        app.finish_edit();
        app.edit(label, |d| put(d, &ob, uv));
        app.finish_edit();
        self.version += 1;
    }
    /// The chosen picture's name.
    fn picture_name(&self, d: &Doc) -> Option<String> {
        match &self.picture {
            Picture::Auto => auto_picture(d, d.selection.active.as_ref()?),
            Picture::Named(n) if d.images.contains_key(n) => Some(n.clone()),
            _ => None,
        }
    }
    fn needs_selection(&self, app: &mut App) -> bool {
        if !self.sel.any() {
            app.say(MessageKind::Info, "Select some UVs first");
        }
        self.sel.any()
    }
    /// Faces for an operator: the ones selected here; everything when nothing is.
    fn faces(&self) -> Option<Value> {
        let l: Vec<usize> = self.sel.faces.iter().enumerate().filter(|f| *f.1).map(|f| f.0).collect();
        let shown = self.topo.shown.iter().filter(|s| **s).count();
        (!l.is_empty() && l.len() < shown).then(|| json!({ "faces": l }))
    }
    fn run(&mut self, app: &mut App, op: &str, mut p: Value, missing: &str) {
        let Some((ob, _)) = target(&app.session.doc) else { return };
        if !app.has_op(op) {
            app.say(MessageKind::Warning, format!("This build cannot {missing} yet ({op})"));
            return;
        }
        p["object"] = json!(ob);
        if let Some(f) = self.faces() {
            p["select"] = f;
        }
        if app.run(op, p).is_some() {
            self.version += 1;
            self.fit = Some(false);
        }
    }

    fn start(&mut self, ui: &Ui, app: &mut App, kind: GrabKind, from: Option<Pos2>, torn: bool, id: Id) {
        let Some((_, m)) = target(&app.session.doc) else { return };
        let Some(u) = layout(&m) else { return };
        let base = u.data.to_vec();
        let on: Vec<bool> = if torn { (0..base.len()).map(|c| self.sel.faces[self.topo.face_of[c] as usize]).collect() } else { self.sel.corners.clone() };
        let Some((lo, hi)) = bounds(&base, &on) else {
            app.say(MessageKind::Info, if torn { "Select whole faces first" } else { "Select some UVs first" });
            return;
        };
        let pivots = match self.pivot {
            Pivot::Bounds => vec![(lo + hi) * 0.5],
            Pivot::Median => vec![median(&self.topo, &base, &on).unwrap_or(lo)],
            Pivot::Cursor => vec![self.cursor],
            Pivot::Islands => island_boxes(&self.topo, &base, &on).into_iter().map(|b| b.map_or(Vec2::ZERO, |b| (b.0 + b.1) * 0.5)).collect(),
        };
        let one = if self.pivot == Pivot::Islands { (lo + hi) * 0.5 } else { pivots[0] };
        let label = if torn { "Tear Off Faces" } else { match kind { GrabKind::Move => "Move UVs", GrabKind::Rotate => "Rotate UVs", GrabKind::Scale => "Scale UVs" } };
        let grab = match from {
            Some(p) => Grab::drag(ui, id, p, None),
            None => Grab::key(ui, id, kind, self.canvas.at(one.x, one.y), None),
        };
        let mouse = self.canvas.world(from.or(ui.input(|i| i.pointer.latest_pos())).unwrap_or(Pos2::ZERO));
        let near = |p: &Vec2| p.distance_squared(vec2(mouse.x, mouse.y));
        let handle = base.iter().zip(&on).filter(|p| *p.1).map(|p| *p.0).min_by(|a, b| near(a).total_cmp(&near(b))).unwrap_or(one);
        let far = if self.soft && !torn { self.topo.distances(&m, &base, &on) } else { vec![] };
        self.mode = Mode::Grab(Box::new(Drag { grab, label, base, on, pivots, handle, far }));
    }

    fn act(&mut self, ui: &Ui, app: &mut App, act: Act, id: Id) {
        let mouse = ui.input(|i| i.pointer.latest_pos()).unwrap_or(self.canvas.rect.center());
        // painting uses the view and the picture only
        if self.paint.on && !matches!(act, Act::ViewAll | Act::Side | Act::Repeat | Act::Paint | Act::New | Act::Open | Act::Reload | Act::Save | Act::Radius) {
            return;
        }
        match act {
            Act::ViewAll => self.fit = Some(false),
            Act::ViewSelected => self.fit = Some(true),
            Act::Side => self.side = !self.side,
            Act::Repeat => self.repeat = !self.repeat,
            Act::Soft => self.soft = !self.soft,
            Act::Paint => {
                self.paint.on = !self.paint.on;
                self.mode = Mode::Idle;
            }
            Act::Radius => self.paint.start_radius(ui),
            Act::New => self.new = Some(("Texture".into(), 1024, 1024, [0.8, 0.8, 0.8, 1.0], false)),
            Act::Open => ask_file(ui, app, "image"),
            Act::Reload => {
                if let Some(n) = self.picture_name(&app.session.doc) {
                    let i = app.session.doc.images[&n].clone();
                    if i.filepath.is_empty() {
                        app.say(MessageKind::Info, format!("\"{n}\" does not come from a file"));
                    } else {
                        // a new Arc makes everything read the file again
                        app.finish_edit();
                        app.edit("Reload Picture", |d| d.images[&n] = Arc::new(Image { packed: Buf::new(), ..(*i).clone() }));
                        app.finish_edit();
                    }
                }
            }
            Act::Save => match self.picture_name(&app.session.doc) {
                Some(n) => paint::save(app, &n),
                None => app.say(MessageKind::Info, "There is no picture to save"),
            },
            Act::Only => {
                self.only = !self.only;
                self.fit = Some(false);
            }
            Act::AddMap => self.add_map(app),
            _ => self.act_uv(ui, app, act, mouse, id),
        }
    }
    fn add_map(&mut self, app: &mut App) {
        let Some((ob, m)) = target(&app.session.doc) else { return };
        let mut name = "UVMap".to_string();
        let mut i = 0;
        while m.uv_maps.iter().any(|u| u.name == name) {
            i += 1;
            name = format!("UVMap.{i:03}");
        }
        // a copy of the active one, else every face fills the square
        let data: Buf<Vec2> = layout(&m).map(|u| u.data.clone()).unwrap_or_else(|| (0..m.face_count()).flat_map(|f| {
            let n = m.face_range(f).len();
            (0..n).map(move |i| match (n, i) {
                (4, i) => [vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 1.0)][i],
                _ => Vec2::splat(0.5) + Vec2::from_angle(i as f32 / n as f32 * std::f32::consts::TAU - 2.2) * 0.5,
            })
        }).collect());
        app.finish_edit();
        app.edit("Add UV Map", |d| {
            if let Ok(m) = d.mesh_of_mut(&ob) {
                m.uv_maps.push(UvMap { name, data });
                m.active_uv = m.uv_maps.len() - 1;
                m.touch();
            }
        });
        app.finish_edit();
        self.version += 1;
        self.fit = Some(false);
    }
    fn act_uv(&mut self, ui: &Ui, app: &mut App, act: Act, mouse: Pos2, id: Id) {
        let Some((ob, m)) = target(&app.session.doc) else { return };
        let Some(uv) = layout(&m).map(|u| u.data.clone()) else {
            // unwrapping makes the first map
            if act == Act::Unwrap {
                self.menu = Some((Menu::Unwrap, mouse));
            }
            return;
        };
        if !self.sel.fits(&m) || self.topo.face_of.len() != m.corner_count() {
            return;
        }
        let shown = |t: &Topo, c: usize| t.point[c] != OFF;
        match act {
            Act::By(e) => {
                let old = self.by;
                self.by = e;
                // going down keeps what was selected, going up takes what is whole
                if old != e {
                    self.sel.complete(&m, &self.topo, e);
                }
            }
            Act::All | Act::Nothing | Act::Invert => {
                let set = |v: &mut Vec<bool>, on: &dyn Fn(usize) -> bool| v.iter_mut().enumerate().for_each(|(i, s)| *s = on(i) && match act { Act::All => true, Act::Nothing => false, _ => !*s });
                set(&mut self.sel.corners, &|c| shown(&self.topo, c));
                set(&mut self.sel.edges, &|c| shown(&self.topo, c));
                set(&mut self.sel.faces, &|f| self.topo.shown[f]);
                self.sel.complete(&m, &self.topo, self.by);
            }
            Act::Boxed => self.mode = Mode::Box(BoxSelect::waiting()),
            Act::Linked => self.pick(&m, &uv, mouse, ui.input(|i| i.modifiers.shift), true),
            Act::More | Act::Less => self.sel.grow(&m, &self.topo, act == Act::More),
            Act::Pinned => {
                if let Some(p) = pins(&m) {
                    let extend = ui.input(|i| i.modifiers.shift) && self.sel.any();
                    self.by = Element::Vertex;
                    self.sel.corners.iter_mut().zip(p.iter()).for_each(|(s, p)| *s = *p != 0 || extend && *s);
                    self.sel.complete(&m, &self.topo, self.by);
                } else {
                    app.say(MessageKind::Info, "Nothing is pinned");
                }
            }
            Act::FromMesh | Act::ToMesh if act == Act::ToMesh => {
                let faces: Buf<u8> = self.sel.faces.iter().map(|f| *f as u8).collect();
                app.finish_edit();
                app.edit("Select Faces", |d| {
                    if let Ok(m) = d.mesh_of_mut(&ob) {
                        let (mut v, mut e) = (vec![0u8; m.vert_count()], vec![0u8; m.edge_count()]);
                        for c in (0..m.corner_count()).filter(|c| faces[self.topo.face_of[*c] as usize] != 0) {
                            v[m.corner_verts[c] as usize] = 1;
                            e[m.corner_edges[c] as usize] = 1;
                        }
                        (m.face_select, m.vert_select, m.edge_select) = (faces, v.into(), e.into());
                    }
                });
                app.finish_edit();
            }
            Act::FromMesh => {
                self.by = if self.by == Element::Island { Element::Face } else { self.by };
                self.sel.faces.iter_mut().enumerate().for_each(|(f, s)| *s = m.face_select.get(f).is_some_and(|s| *s != 0));
                self.sel.complete(&m, &self.topo, Element::Face);
            }
            Act::Move => self.start(ui, app, GrabKind::Move, None, false, id),
            Act::Rotate => self.start(ui, app, GrabKind::Rotate, None, false, id),
            Act::Scale => self.start(ui, app, GrabKind::Scale, None, false, id),
            Act::Split => self.start(ui, app, GrabKind::Move, None, true, id),
            Act::Unwrap => self.menu = Some((Menu::Unwrap, mouse)),
            Act::AlignMenu => self.menu = Some((Menu::Align, mouse)),
            Act::Pack => self.run(app, "mesh.uv_pack", json!({}), "pack islands"),
            Act::Relax => self.run(app, "mesh.uv_relax", json!({}), "relax UVs"),
            Act::Pin | Act::Unpin => {
                if self.needs_selection(app) {
                    let on = act == Act::Pin;
                    let mut p = pins(&m).map_or_else(|| vec![0; m.corner_count()], |p| p.to_vec());
                    p.iter_mut().zip(&self.sel.corners).filter(|p| *p.1).for_each(|(p, _)| *p = on as i32);
                    app.finish_edit();
                    app.edit(if on { "Pin UVs" } else { "Unpin UVs" }, |d| {
                        if let Ok(m) = d.mesh_of_mut(&ob) {
                            let name = pin_name(&m.uv_maps[m.active_uv].name);
                            m.attributes.retain(|a| a.name != name);
                            if p.iter().any(|p| *p != 0) {
                                m.attributes.push(Attribute { name, domain: Domain::Corner, data: AttributeData::Int(p.into()) });
                            }
                            m.touch();
                        }
                    });
                    app.finish_edit();
                    self.version += 1;
                }
            }
            Act::Weld if self.needs_selection(app) => self.change(app, "Weld UVs", |m, _, s, uv| drop(weld(m, uv, &s.corners))),
            Act::Merge if self.needs_selection(app) => {
                let near = self.near;
                let mut n = 0;
                self.change(app, "Merge UVs", |_, t, s, uv| n = merge(t, uv, &s.corners, near));
                app.say(MessageKind::Info, format!("Merged {n} points"));
            }
            Act::Align(how) if self.needs_selection(app) => self.change(app, "Align UVs", |_, t, s, uv| align(t, uv, &s.corners, how)),
            Act::Stitch if self.needs_selection(app) => {
                let mut n = 0;
                self.change(app, "Stitch UVs", |m, t, s, uv| n = stitch(m, t, uv, &s.edges));
                if n == 0 {
                    app.say(MessageKind::Info, "Select edges at the border of an island");
                }
            }
            Act::FlipX | Act::FlipY | Act::TurnLeft | Act::TurnRight if self.needs_selection(app) => {
                let (scale, angle, label) = match act {
                    Act::FlipX => (vec2(-1.0, 1.0), 0.0, "Mirror UVs"),
                    Act::FlipY => (vec2(1.0, -1.0), 0.0, "Mirror UVs"),
                    Act::TurnLeft => (Vec2::ONE, std::f32::consts::FRAC_PI_2, "Turn UVs"),
                    _ => (Vec2::ONE, -std::f32::consts::FRAC_PI_2, "Turn UVs"),
                };
                let a = vec2(self.canvas.aspect, 1.0);
                self.change(app, label, |_, _, s, uv| {
                    let Some((lo, hi)) = bounds(uv, &s.corners) else { return };
                    let p = (lo + hi) * 0.5;
                    uv.iter_mut().zip(&s.corners).filter(|u| *u.1).for_each(|(u, _)| *u = turn(*u * a, p * a, angle, scale) / a);
                });
            }
            Act::Seam | Act::Unseam | Act::IslandSeams => {
                let mut seams = m.edge_seam.to_vec();
                seams.resize(m.edge_count(), 0);
                for (i, l) in self.topo.lines.iter().enumerate() {
                    let e = m.corner_edges[l[0] as usize] as usize;
                    match act {
                        Act::Seam if self.sel.edges[l[0] as usize] => seams[e] = 1,
                        Act::Unseam if self.sel.edges[l[0] as usize] => seams[e] = 0,
                        Act::IslandSeams => seams[e] = self.topo.cut[i] as u8,
                        _ => {}
                    }
                }
                app.finish_edit();
                app.edit("Mark Seams", |d| {
                    if let Ok(m) = d.mesh_of_mut(&ob) {
                        m.edge_seam = seams.into();
                        m.touch();
                    }
                });
                app.finish_edit();
                self.version += 1;
            }
            Act::Copy => {
                let l: Vec<(usize, [f32; 2])> = uv.iter().enumerate().filter(|c| self.sel.corners[c.0]).map(|(c, p)| (c, p.to_array())).collect();
                let n = l.len();
                ui.copy_text(json!({ "genga": "uvs", "corners": m.corner_count(), "uv": l }).to_string());
                app.say(MessageKind::Info, format!("Copied {n} UVs"));
            }
            _ => {}
        }
    }
    /// UVs from another map or a mesh of the same shape.
    fn paste(&mut self, app: &mut App, text: &str) {
        let v: Value = serde_json::from_str(text).unwrap_or_default();
        if v["genga"] != "uvs" {
            return;
        }
        let Some((_, m)) = target(&app.session.doc) else { return };
        if v["corners"].as_u64() != Some(m.corner_count() as u64) {
            app.say(MessageKind::Warning, "These UVs come from a mesh with other faces");
            return;
        }
        let list: Vec<(usize, [f32; 2])> = serde_json::from_value(v["uv"].clone()).unwrap_or_default();
        self.change(app, "Paste UVs", |_, _, _, uv| list.iter().for_each(|(c, p)| if let Some(u) = uv.get_mut(*c) { *u = Vec2::from_array(*p) }));
    }

    /// Select what is at a place on the screen.
    fn pick(&mut self, m: &Mesh, uv: &[Vec2], at: Pos2, add: bool, linked: bool) {
        let w = self.canvas.world(at);
        let (w, size) = (vec2(w.x, w.y), vec2(self.canvas.scale.x, self.canvas.scale.y));
        let hit = nearest(m, &self.topo, uv, w, size, 14.0, self.by);
        let hit = if linked && hit.is_none() { nearest(m, &self.topo, uv, w, size, 14.0, Element::Face).map(|h| (h.0, true)) } else { hit.map(|h| (h.0, !matches!(self.by, Element::Vertex | Element::Edge))) };
        let old = std::mem::take(&mut self.sel);
        let v = old.version;
        self.sel = if add { old } else { Chosen::empty(m, v) };
        if let Some((h, face)) = hit {
            let t = &self.topo;
            let of = if face { h } else { t.face_of[h as usize] };
            if linked || self.by == Element::Island {
                let island = t.island[of as usize];
                let on = linked || !self.sel.faces[of as usize];
                for (f, _) in t.island.iter().enumerate().filter(|i| *i.1 == island) {
                    self.sel.faces[f] = on;
                    for c in m.face_range(f) {
                        (self.sel.corners[c], self.sel.edges[c]) = (on, on);
                    }
                }
            } else {
                match self.by {
                    Element::Vertex => {
                        let on = !self.sel.corners[h as usize];
                        t.of_point(t.point[h as usize]).iter().for_each(|c| self.sel.corners[*c as usize] = on);
                    }
                    Element::Edge => {
                        let on = !self.sel.edges[h as usize];
                        if let Some(l) = t.lines.iter().find(|l| l[0] == h) {
                            l.iter().filter(|c| **c != OFF).for_each(|c| self.sel.edges[*c as usize] = on);
                        }
                    }
                    _ => self.sel.faces[h as usize] ^= true,
                }
            }
        }
        self.sel.complete(m, &self.topo, self.by);
    }
    /// Alt+click: the line under the mouse and what goes on from it; for faces the row across it.
    fn pick_loop(&mut self, m: &Mesh, uv: &[Vec2], at: Pos2, add: bool) {
        let w = self.canvas.world(at);
        let Some((c, _)) = nearest(m, &self.topo, uv, vec2(w.x, w.y), vec2(self.canvas.scale.x, self.canvas.scale.y), 30.0, Element::Edge) else { return };
        if !add {
            self.sel = Chosen::empty(m, self.sel.version);
        }
        let t = &self.topo;
        if matches!(self.by, Element::Face | Element::Island) {
            t.face_loop(m, c).into_iter().for_each(|f| self.sel.faces[f as usize] = true);
            self.sel.complete(m, t, Element::Face);
            return;
        }
        for c in t.line_loop(m, c) {
            self.sel.edges[c as usize] = true;
            for c in [c, t.next(m, c)] {
                t.of_point(t.point[c as usize]).iter().for_each(|c| self.sel.corners[*c as usize] = true);
            }
        }
        self.sel.complete(m, t, self.by);
    }
    /// Is something selected under the mouse, so that dragging moves it?
    fn on_selected(&self, m: &Mesh, uv: &[Vec2], at: Pos2) -> bool {
        let w = self.canvas.world(at);
        let hit = nearest(m, &self.topo, uv, vec2(w.x, w.y), vec2(self.canvas.scale.x, self.canvas.scale.y), 9.0, self.by);
        hit.is_some_and(|(h, _)| match self.by {
            Element::Vertex => self.sel.corners[h as usize],
            Element::Edge => self.sel.edges[h as usize],
            _ => self.sel.faces[h as usize],
        })
    }
    fn boxed(&mut self, m: &Mesh, uv: &[Vec2], r: Rect, how: Pick) {
        let b = self.canvas.world_rect(r);
        let inside = |p: Vec2| b.contains(pos2(p.x, p.y));
        let old = std::mem::take(&mut self.sel);
        let v = old.version;
        self.sel = if how == Pick::Set { Chosen::empty(m, v) } else { old };
        let on = how != Pick::Remove;
        let t = &self.topo;
        match self.by {
            Element::Vertex => (0..uv.len()).filter(|c| t.point[*c] != OFF && inside(uv[*c])).for_each(|c| self.sel.corners[c] = on),
            Element::Edge => {
                for l in t.lines.iter().filter(|l| inside(uv[l[0] as usize]) && inside(uv[t.next(m, l[0]) as usize])) {
                    l.iter().filter(|c| **c != OFF).for_each(|c| self.sel.edges[*c as usize] = on);
                }
            }
            Element::Face => {
                for f in (0..m.face_count()).filter(|f| t.shown[*f]) {
                    let r = m.face_range(f);
                    let n = r.len() as f32;
                    if inside(r.map(|c| uv[c]).sum::<Vec2>() / n) {
                        self.sel.faces[f] = on;
                    }
                }
            }
            Element::Island => {
                let mut hit = vec![false; t.islands];
                (0..uv.len()).filter(|c| t.point[*c] != OFF && inside(uv[*c])).for_each(|c| hit[t.island[t.face_of[c] as usize] as usize] = true);
                t.island.iter().enumerate().filter(|i| *i.1 != OFF && hit[*i.1 as usize]).for_each(|(f, _)| self.sel.faces[f] = on);
            }
        }
        self.sel.complete(m, t, self.by);
    }

    /// New places while G, R or S runs.
    fn moved(&self, d: &Drag, a: &Amount, size: Option<[u32; 2]>, mouse: Pos2) -> Vec<Vec2> {
        let snap = !a.exact && (self.snap != a.snap);
        let asp = vec2(self.canvas.aspect, 1.0);
        let mut by = vec2(a.by.x, a.by.y);
        let (mut scale, mut angle) = (vec2(a.scale.x, a.scale.y), a.angle);
        if snap {
            match (d.grab.kind, self.snap_to) {
                (GrabKind::Rotate, _) => angle = (angle.to_degrees() / 5.0).round().to_radians() * 5.0,
                (GrabKind::Scale, _) => scale = (scale * 10.0).round() / 10.0,
                (_, Snap::Vertex) => {
                    // the grabbed point lands on the nearest other one
                    let mut best = (None, 16.0f32 * 16.0);
                    for p in 0..self.topo.points as u32 {
                        let c = self.topo.of_point(p)[0] as usize;
                        if !d.on[c] {
                            let q = self.canvas.at(d.base[c].x, d.base[c].y).distance_sq(mouse);
                            if q < best.1 {
                                best = (Some(d.base[c]), q);
                            }
                        }
                    }
                    if let Some(p) = best.0 {
                        by = p - d.handle;
                    }
                }
                (_, Snap::Step) => {
                    let s = 2f32.powf((14.0 / self.canvas.scale.y).log2().ceil());
                    by = (by / s).round() * s;
                }
                (_, Snap::Pixel) => {
                    let s = size.map_or(vec2(1024.0, 1024.0), |s| vec2(s[0] as f32, s[1] as f32));
                    by = ((d.handle + by) * s).round() / s - d.handle;
                }
            }
        }
        let mut uv = d.base.clone();
        let reach = self.reach.max(1e-6);
        uv.par_iter_mut().enumerate().with_min_len(4096).for_each(|(c, u)| {
            let k = if d.on[c] {
                1.0
            } else if d.far.get(c).is_some_and(|f| *f < reach) {
                let k = 1.0 - d.far[c] / reach;
                k * k * (3.0 - 2.0 * k)
            } else {
                return;
            };
            let pivot = if d.pivots.len() == 1 { d.pivots[0] } else { d.pivots[self.topo.island[self.topo.face_of[c] as usize] as usize] };
            *u = match d.grab.kind {
                GrabKind::Move => *u + by * k,
                GrabKind::Rotate => turn(*u * asp, pivot * asp, angle * k, Vec2::ONE) / asp,
                GrabKind::Scale => pivot + (*u - pivot) * (Vec2::ONE + (scale - Vec2::ONE) * k),
            };
        });
        uv
    }

    /// Everything the graphics card draws: fills and lines, then points; and how long a line is on average.
    fn shapes(&self, m: &Mesh, uv: &[Vec2]) -> (flat::Shapes, flat::Shapes, f32) {
        let t = &self.topo;
        let bad = stretch(m, t, uv, self.stretch);
        let dim = if self.paint.on { 0.45f32 } else { 1.0 };
        let at = |c: u32| uv[c as usize].to_array();
        let hue = |i: u32| {
            let c = color::hsv_to_rgb([(i as f32 * 0.618_034 + 0.55).fract(), 0.65, 0.95]);
            Color32::from_rgb((c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8)
        };
        let mut s = flat::Shapes::default();
        if !self.paint.on {
            let hues: Vec<Color32> = (0..t.islands as u32).map(|i| hue(i).gamma_multiply(0.16)).collect();
            let (picked, plain) = (PICKED.gamma_multiply(0.28), Color32::from_white_alpha(10));
            s.triangles = t.tris.par_iter().zip(&t.tri_face).with_min_len(4096).flat_map_iter(|(c, f)| {
                let on = self.sel.faces[*f as usize];
                let one = if on { picked } else if self.islands { hues[t.island[*f as usize] as usize] } else { plain };
                c.map(|k| flat::corner(at(k), if self.stretch == Stretch::None { one } else { heat(bad[k as usize]).gamma_multiply(if on { 0.85 } else { 0.6 }) }))
            }).collect();
        }
        let color = |r, g, b, k: f32| Color32::from_rgb(r, g, b).gamma_multiply(k * dim);
        let (seam, cut, inner) = (color(0xe0, 0x4a, 0x3a, 1.0), color(0xc8, 0xd2, 0xdc, 0.85), color(0xc8, 0xd2, 0xdc, 0.5));
        let mut length = 0.0f64;
        let all: Vec<(u8, flat::Line, f32)> = t.lines.par_iter().zip(&t.cut).with_min_len(4096).map(|(l, open)| {
            let d = t.next(m, l[0]);
            let (kind, c, w) = if self.sel.edges[l[0] as usize] && !self.paint.on {
                (2, PICKED, 1.8)
            } else if m.edge_seam.get(m.corner_edges[l[0] as usize] as usize).is_some_and(|s| *s != 0) {
                (1, seam, 1.5)
            } else if *open {
                (1, cut, 1.4)
            } else {
                (0, inner, 1.0)
            };
            (kind, flat::line(at(l[0]), at(d), c, w), uv[l[0] as usize].distance(uv[d as usize]))
        }).collect();
        // the important ones are drawn over the others
        s.lines.reserve(all.len() * if self.edged { 2 } else { 1 } + 1024);
        if self.edged {
            let dark = Color32::from_black_alpha(110);
            s.lines.extend(all.iter().filter(|l| l.0 < 2).map(|l| flat::line(l.1.a, l.1.b, dark, l.1.width + 1.6)));
        }
        for k in 0..3 {
            s.lines.extend(all.iter().filter(|l| l.0 == k).map(|l| l.1));
        }
        all.iter().for_each(|l| length += l.2 as f64);
        // points: the selected ones always, the others only when there is room
        let pinned = pins(m);
        let mut dots = flat::Shapes::default();
        if !self.paint.on {
            for p in 0..t.points as u32 {
                let c = t.of_point(p)[0];
                let on = self.sel.corners[c as usize];
                if pinned.is_some_and(|p| p[c as usize] != 0) {
                    s.lines.push(flat::line(at(c), at(c), PIN, 8.0));
                }
                if self.by == Element::Vertex {
                    let l = if on { &mut s.lines } else { &mut dots.lines };
                    l.push(flat::line(at(c), at(c), if on { PICKED } else { Color32::from_rgb(0x1a, 0x1c, 0x20) }, if on { 5.0 } else { 4.0 }));
                }
            }
        }
        dots.lines.shrink_to_fit();
        (s, dots, (length / t.lines.len().max(1) as f64) as f32)
    }
}

impl Editor for UvEditor {
    fn header(&mut self, ui: &mut Ui, app: &mut App) {
        if let Some(e) = widgets::icon_group(ui, self.by, &[(Element::Vertex, Icon::Vertex, "Vertices"), (Element::Edge, Icon::Edge, "Edges"), (Element::Face, Icon::Face, "Faces"), (Element::Island, Icon::Group, "Islands")]) {
            self.todo = Some(Act::By(e));
        }
        if let Some(a) = menus(ui, app, "uv", CMDS) {
            self.todo = Some(a);
        }
        ui.separator();
        // pivot, snapping
        let all = [(Pivot::Bounds, "Bounding Box"), (Pivot::Median, "Median Point"), (Pivot::Islands, "Each Island"), (Pivot::Cursor, "2D Cursor")];
        widgets::popover(ui, Icon::Pivot, "Turn and scale around", 150.0, |ui| {
            for (p, l) in all {
                if widgets::menu_item(ui, (self.pivot == p).then_some(Icon::Check), l, "").clicked() {
                    self.pivot = p;
                    ui.close();
                }
            }
        });
        if widgets::icon_toggle(ui, Icon::Snap, "Snap while moving (Ctrl does the opposite)", self.snap).clicked() {
            self.snap = !self.snap;
        }
        widgets::popover(ui, Icon::Down, "Snap to", 150.0, |ui| {
            for (p, l) in [(Snap::Vertex, "Other Points"), (Snap::Step, "Steps"), (Snap::Pixel, "Pixels")] {
                if widgets::menu_item(ui, (self.snap_to == p).then_some(Icon::Check), l, "").clicked() {
                    self.snap_to = p;
                    ui.close();
                }
            }
        });
        if widgets::icon_toggle(ui, Icon::Proportional, "Proportional editing: points nearby come along (O); wheel = how far", self.soft).clicked() {
            self.soft = !self.soft;
        }
        widgets::popover(ui, Icon::Overlay, "Overlays", 190.0, |ui| {
            check_row(ui, "Island Colors", self.islands).into_iter().for_each(|v| self.islands = v);
            let v = match self.stretch { Stretch::None => "none", Stretch::Angle => "angle", Stretch::Area => "area" };
            if let Some(v) = choice_row(ui, "Stretch", v, &[("none", "Hidden"), ("angle", "Angles"), ("area", "Sizes")]) {
                self.stretch = match &*v { "angle" => Stretch::Angle, "area" => Stretch::Area, _ => Stretch::None };
            }
            check_row(ui, "Repeat Picture", self.repeat).into_iter().for_each(|v| self.repeat = v);
            check_row(ui, "Only Faces Selected in 3D", self.only).into_iter().for_each(|v| self.only = v);
        });
        ui.separator();
        // the picture behind the layout
        let d = &app.session.doc;
        let auto = d.selection.active.as_ref().and_then(|o| auto_picture(d, o));
        let first = auto.map_or("Material: no picture".to_string(), |n| format!("Material: {n}"));
        let mut names = vec![first.clone(), "Test grid".into(), "Nothing".into()];
        names.extend(d.images.keys().cloned());
        let now = match &self.picture { Picture::Auto => first, Picture::Nothing => "Nothing".into(), Picture::Checker => "Test grid".into(), Picture::Named(n) => n.clone() };
        let (id, r) = ui.allocate_space(v2(190.0, theme::ROW));
        if let Some(p) = widgets::pick(ui, id, r, Icon::Image, Some(&now), "Picture", &names, None) {
            self.picture = match p.as_ref().and_then(|p| names.iter().position(|n| n == p)) {
                Some(0) => Picture::Auto,
                Some(1) => Picture::Checker,
                Some(2) | None => Picture::Nothing,
                Some(i) => Picture::Named(names[i].clone()),
            };
        }
        if widgets::toggle(ui, Some(Icon::Brush), "Paint", self.paint.on).on_hover_text("Paint on the picture").clicked() {
            self.todo = Some(Act::Paint);
        }
        if self.paint.on {
            self.paint.header(ui, app);
        }
    }

    fn ui(&mut self, ui: &mut Ui, app: &mut App) {
        let full = ui.max_rect();
        let id = ui.scope_id().with("uv");
        let side = if self.side { 240.0f32.min(full.width() * 0.5) } else { 0.0 };
        self.canvas.rect = full.with_max_x(full.right() - side);
        let area = self.canvas.rect;
        ui.painter().rect_filled(full, 0.0, theme::WELL);
        if let Some(p) = asked(ui, "image") {
            if let Some(n) = app.run("image.add", json!({ "path": p })).and_then(|r| r["name"].as_str().map(String::from)) {
                self.picture = Picture::Named(n);
            }
        }

        // the picture
        let name = self.picture_name(&app.session.doc);
        let mut size = None;
        let mut texture = None;
        if let Some(n) = &name {
            if let Some((t, s)) = self.paint.texture(n) {
                (texture, size) = (Some(t), Some(s));
            } else {
                match pictures::image(ui.ctx(), &app.session.doc, n) {
                    pictures::Loaded::Ready { texture: t, size: s } => (texture, size) = (Some(t), Some(s)),
                    pictures::Loaded::Loading => note(ui.painter(), area, "Loading the picture…"),
                    pictures::Loaded::Failed(e) => note(ui.painter(), area, &format!("{n}: {e}")),
                }
            }
        } else if self.picture == Picture::Checker {
            let t = self.checker.get_or_insert_with(|| {
                let p = pictures::generated(&GeneratedImage { width: 1024, height: 1024, color: [0.0, 0.0, 0.0, 1.0], uv_grid: true });
                ui.ctx().load_texture("uv grid", egui::ColorImage::from_rgba_unmultiplied([1024, 1024], p.as_raw()), egui::TextureOptions::LINEAR_REPEAT)
            });
            texture = Some(t.clone());
        }
        let aspect = size.map_or(1.0, |s: [u32; 2]| s[0] as f32 / s[1] as f32);
        if aspect != self.canvas.aspect {
            self.canvas.set_aspect(aspect);
        }
        if self.soft && matches!(self.mode, Mode::Grab(_)) {
            let turned = ui.input_mut(|i| {
                let mut n = 0.0;
                i.events.retain(|e| {
                    match e {
                        egui::Event::MouseWheel { unit, delta, .. } => n += delta.y * if *unit == egui::MouseWheelUnit::Point { 0.02 } else { 1.0 },
                        egui::Event::Key { key: Key::PageUp, pressed: true, .. } => n += 1.0,
                        egui::Event::Key { key: Key::PageDown, pressed: true, .. } => n -= 1.0,
                        _ => return true,
                    }
                    false
                });
                n
            });
            self.reach = (self.reach * 1.15f32.powf(turned)).clamp(1e-4, 100.0);
        }
        self.canvas.navigate(ui);

        // what to frame
        let target = target(&app.session.doc);
        let map = target.as_ref().and_then(|(_, m)| layout(m)).map(|u| (u.name.clone(), u.data.clone()));
        let only = self.only && app.mode() == genga_core::Mode::Edit && target.as_ref().is_some_and(|(_, m)| m.face_select.iter().any(|s| *s != 0));
        if let (Some((_, m)), Some((_, uv)), false) = (&target, &map, matches!(self.mode, Mode::Grab(_))) {
            let new = self.topo.update(m, uv, only, self.version);
            if !self.sel.fits(m) {
                self.sel = Chosen::empty(m, self.sel.version + 1);
            } else if new && self.sel.any() {
                self.sel.complete(m, &self.topo, self.by);
            }
        }
        if let Some(sel) = self.fit.take() {
            let square = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            let b = map.as_ref().filter(|(_, uv)| uv.len() == self.topo.point.len()).and_then(|(_, uv)| {
                let on: Vec<bool> = if sel && self.sel.any() { self.sel.corners.clone() } else { self.topo.point.iter().map(|p| *p != OFF).collect() };
                bounds(uv, &on)
            });
            let r = b.map(|(a, b)| Rect::from_min_max(pos2(a.x, a.y), pos2(b.x, b.y)));
            let r = if sel { r.unwrap_or(square) } else { r.map_or(square, |r| if r.is_finite() && r.size().max_elem() < 50.0 { r.union(square) } else { square }) };
            self.canvas.fit(if sel { r.expand(0.02) } else { r }, 28.0);
        }
        let c = self.canvas;
        let p = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
        let square = Rect::from_two_pos(c.at(0.0, 0.0), c.at(1.0, 1.0));
        if let Some(t) = texture {
            let r = if self.repeat { area } else { square };
            let (a, b) = (c.world(r.min), c.world(r.max));
            if size.is_some() {
                p.rect_filled(r.intersect(area), 0.0, Color32::from_gray(0x2c));
            }
            p.image(t.id(), r, Rect::from_min_max(pos2(a.x, 1.0 - a.y), pos2(b.x, 1.0 - b.y)), Color32::from_gray(if self.paint.on { 255 } else { 205 }));
        } else {
            p.rect_filled(square, 0.0, Color32::from_gray(0x27));
            let n = [64.0, 32.0, 16.0, 8.0, 4.0, 2.0].into_iter().find(|n| c.scale.y / n > 26.0).unwrap_or(2.0);
            for i in 1..n as i32 {
                let k = i as f32 / n;
                let line = Stroke::new(1.0, Color32::from_white_alpha(if i * 2 == n as i32 { 26 } else { 11 }));
                p.vline(c.x(k), square.y_range(), line);
                p.hline(square.x_range(), c.y(k), line);
            }
        }
        // tiles around, and the square itself
        let see = c.visible();
        if c.scale.y > 40.0 && see.width() < 60.0 {
            let line = Stroke::new(1.0, Color32::from_white_alpha(14));
            (see.left().floor() as i32..=see.right().ceil() as i32).for_each(|x| drop(p.vline(c.x(x as f32), area.y_range(), line)));
            (see.top().floor() as i32..=see.bottom().ceil() as i32).for_each(|y| drop(p.hline(area.x_range(), c.y(y as f32), line)));
        }
        p.rect_stroke(square, 0.0, Stroke::new(1.0, Color32::from_white_alpha(80)), egui::StrokeKind::Outside);
        self.edged = name.is_some() && size.is_some() && self.topo.lines.len() < 60_000;
        let back = back(ui, &c, id);

        let act = self.todo.take();
        match (&target, &map) {
            (Some((ob, m)), Some((_, uv))) if self.topo.point.len() == uv.len() && self.sel.fits(m) => {
                self.work(ui, app, ob, m, uv, size, &back, id);
            }
            (Some((ob, _)), None) if !self.paint.on => {
                note(&p, area, &format!("\"{ob}\" has no UV map: U unwraps it"));
            }
            (None, _) if name.is_none() => empty(&p, area, "No mesh to unwrap", "Make a mesh the active object to see its UV layout here"),
            _ => {}
        }
        if let Some(a) = act {
            self.act(ui, app, a, id);
        }
        if let Some(t) = pasted(ui, area) {
            self.paste(app, &t);
        }
        if self.paint.on {
            self.paint.update(ui, app, &c, name.as_deref(), self.repeat);
        }
        self.menus(ui, app, id);
        self.new_picture(ui, app);
        if self.side {
            self.panel(ui, app, full.with_min_x(area.right() + 1.0), name.as_deref(), size);
        }
    }

    fn hints(&self, _app: &App) -> Vec<Hint> {
        if self.paint.on {
            return [("Left mouse", "Paint"), ("Shift", "Erase"), ("Ctrl+Click", "Pick color"), ("F", "Radius"), ("Esc", "Take back")].map(|(a, b)| (a, b.to_string())).into();
        }
        match &self.mode {
            Mode::Grab(_) => {
                let mut h = Grab::hints();
                if self.soft {
                    h.insert(0, ("Wheel", "Reach".to_string()));
                }
                h
            }
            Mode::Box(_) => [("Drag", "Box"), ("Shift", "Add"), ("Ctrl", "Remove"), ("Esc", "Cancel")].map(|(a, b)| (a, b.to_string())).into(),
            Mode::Idle => [("Click", "Select"), ("Shift+Click", "Add"), ("Alt+Click", "Loop"), ("Double-click", "Island"), ("G R S", "Move, turn, scale"), ("U", "Unwrap"), ("Shift+Right mouse", "2D cursor")].map(|(a, b)| (a, b.to_string())).into(),
        }
    }
    fn commands(&self) -> &'static [keymap::Command] {
        static C: std::sync::OnceLock<Vec<keymap::Command>> = std::sync::OnceLock::new();
        C.get_or_init(|| register(keymap::Ctx::Uv, "uv", CMDS))
    }
    fn command(&mut self, id: &str, _app: &mut App) -> bool {
        let c = command(CMDS, id);
        self.todo = c.or(self.todo);
        c.is_some()
    }
    fn modal(&self) -> bool {
        self.busy() || self.paint.modal()
    }
    fn save(&self) -> Value {
        json!({ "view": self.canvas.save(), "side": self.side, "islands": self.islands, "repeat": self.repeat, "only": self.only, "snap": self.snap, "soft": self.soft, "reach": self.reach, "grid": self.picture == Picture::Checker })
    }
    fn load(&mut self, v: &Value) {
        let on = |k: &str, d: bool| v[k].as_bool().unwrap_or(d);
        self.canvas.load(&v["view"]);
        (self.side, self.islands, self.repeat, self.only, self.snap) = (on("side", false), on("islands", true), on("repeat", false), on("only", true), on("snap", false));
        if on("grid", false) {
            self.picture = Picture::Checker;
        }
        self.soft = on("soft", false);
        self.reach = v["reach"].as_f64().map_or(self.reach, |r| (r as f32).clamp(1e-4, 100.0));
        if v["view"].is_array() {
            self.fit = None;
        }
    }
}

impl UvEditor {
    /// Layout, mouse and running tools.
    #[expect(clippy::too_many_arguments)]
    fn work(&mut self, ui: &mut Ui, app: &mut App, ob: &str, m: &Mesh, uv: &Buf<Vec2>, size: Option<[u32; 2]>, back: &egui::Response, id: Id) {
        let c = self.canvas;
        let mouse = ui.input(|i| i.pointer.latest_pos()).unwrap_or(Pos2::ZERO);
        let mut now = uv.clone();
        // running tools first, so that the picture shows their result
        let mut label = None;
        match std::mem::take(&mut self.mode) {
            Mode::Idle => {}
            Mode::Box(mut b) => match b.update(ui, c.rect) {
                Boxing::Going => self.mode = Mode::Box(b),
                Boxing::Cancelled => {}
                Boxing::Done(r, how) => self.boxed(m, uv, r, how),
            },
            Mode::Grab(mut g) if g.base.len() == uv.len() => {
                let a = g.grab.update(ui, &c, id);
                let new = self.moved(&g, &a, size, mouse);
                label = Some(g.grab.label(&a));
                self.version += 1;
                match a.phase {
                    Phase::Cancelled => {
                        app.cancel_edit();
                        now = g.base.clone().into();
                    }
                    Phase::Done if new == g.base => app.cancel_edit(),
                    _ => {
                        app.edit(g.label, |d| put(d, ob, new.clone()));
                        now = new.into();
                        if a.phase == Phase::Done {
                            app.finish_edit();
                        }
                    }
                }
                if a.phase == Phase::Going {
                    self.mode = Mode::Grab(g);
                }
            }
            Mode::Grab(_) => app.cancel_edit(),
        }

        let mut h = std::hash::DefaultHasher::new();
        (self.version, uv.id(), m.edge_seam.id(), pins(m).map_or(0, |p| p.id()), self.sel.version, self.by, self.islands, self.stretch, self.paint.on, self.edged, self.topo.lines.len(), m.positions.id()).hash(&mut h);
        ob.hash(&mut h);
        let version = h.finish();
        let mut made = None;
        flat::paint(ui, &c, id.with("lines"), version, || {
            let (a, b, l) = self.shapes(m, &now);
            made = Some((b, l));
            a
        });
        let mut dots = made.take();
        if let Some((_, l)) = &dots {
            self.spacing = *l;
        }
        // its own set: only shown when there is room between the points
        let show = self.by == Element::Vertex && self.spacing * c.scale.y > 9.0;
        if show || dots.is_some() {
            flat::paint(ui, &Canvas { rect: if show { c.rect } else { Rect::from_min_size(c.rect.min, v2(1.0, 1.0)) }, ..c }, id.with("points"), version, || dots.take().map_or_else(|| self.shapes(m, &now).1, |d| d.0));
        }
        let p = ui.painter().with_clip_rect(c.rect.intersect(ui.clip_rect()));
        if self.pivot == Pivot::Cursor || self.cursor != Vec2::ZERO {
            let at = c.at(self.cursor.x, self.cursor.y);
            for (r, w, k) in [(9.0, 3.0, Color32::from_black_alpha(140)), (9.0, 1.2, Color32::from_rgb(0xff, 0x55, 0x55))] {
                p.circle_stroke(at, r * 0.6, Stroke::new(w, k));
                p.line_segment([at - v2(r, 0.0), at + v2(r, 0.0)], Stroke::new(w, k));
                p.line_segment([at - v2(0.0, r), at + v2(0.0, r)], Stroke::new(w, k));
            }
        }
        if let (Mode::Grab(g), true) = (&self.mode, self.soft) {
            let o = if g.grab.kind == GrabKind::Move { mouse } else { c.at(g.handle.x, g.handle.y) };
            for (w, k) in [(3.0, Color32::from_black_alpha(130)), (1.0, Color32::from_white_alpha(220))] {
                p.add(egui::Shape::ellipse_stroke(o, v2(self.reach * c.scale.x.abs(), self.reach * c.scale.y.abs()), Stroke::new(w, k)));
            }
        }
        // name, map, counts
        let key = (self.sel.version, self.topo.points);
        if self.count.0 != key {
            self.count = (key, (0..self.topo.points as u32).filter(|p| self.sel.corners[self.topo.of_point(*p)[0] as usize]).count());
        }
        let on = self.count.1;
        let text = label.unwrap_or_else(|| {
            let map = &m.uv_maps[m.active_uv].name;
            let s = |n: usize, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
            format!("{ob}  ›  {map}   {} of {}, {}", on, s(self.topo.points, "point"), s(self.topo.islands, "island"))
        });
        let g = p.layout_no_wrap(text, canvas::font(12.0), theme::TEXT);
        let r = Rect::from_min_size(c.rect.min + v2(8.0, 7.0), g.size() + v2(12.0, 6.0));
        p.rect_filled(r, 4.0, Color32::from_black_alpha(120));
        p.galley(r.min + v2(6.0, 3.0), g, theme::TEXT);
        if self.stretch != Stretch::None && !self.paint.on {
            let r = Rect::from_min_size(pos2(c.rect.left() + 8.0, c.rect.bottom() - 26.0), v2(150.0, 8.0));
            for i in 0..50 {
                p.rect_filled(Rect::from_min_size(r.min + v2(i as f32 * 3.0, 0.0), v2(3.0, 8.0)), 0.0, heat(i as f32 / 49.0));
            }
            p.text(r.left_top() - v2(0.0, 2.0), egui::Align2::LEFT_BOTTOM, "true", canvas::font(10.5), theme::TEXT);
            p.text(r.right_top() - v2(0.0, 2.0), egui::Align2::RIGHT_BOTTOM, "distorted", canvas::font(10.5), theme::TEXT);
        }

        // mouse
        if self.busy() || self.paint.on || label_open(ui) {
            return;
        }
        let (shift, alt) = ui.input(|i| (i.modifiers.shift, i.modifiers.alt));
        if back.clicked() && alt {
            self.pick_loop(m, uv, mouse, shift);
        } else if back.double_clicked() {
            self.pick(m, uv, mouse, shift, true);
        } else if back.clicked() {
            self.pick(m, uv, mouse, shift, false);
        } else if back.drag_started_by(PointerButton::Primary) {
            let from = ui.input(|i| i.pointer.press_origin()).unwrap_or(mouse);
            if self.on_selected(m, uv, from) {
                self.start(ui, app, GrabKind::Move, Some(from), false, id);
            } else {
                self.mode = Mode::Box(BoxSelect::from(from));
            }
        } else if back.secondary_clicked() {
            if shift {
                let w = c.world(mouse);
                self.cursor = vec2(w.x, w.y);
            } else {
                self.menu = Some((Menu::Context, mouse));
            }
        }
    }

    fn menus(&mut self, ui: &mut Ui, app: &mut App, id: Id) {
        let Some((menu, at)) = self.menu else { return };
        let mut open = true;
        let mut act = None;
        let mut how = None;
        popup(ui, id, at, &mut open, |ui| match menu {
            Menu::Context => {
                if item(ui, "Unwrap…", "U") {
                    act = Some(Act::Unwrap);
                }
                act = act.or(context(ui, app, "uv", CMDS, &["UV"]).filter(|a| *a != Act::Unwrap || act.is_none()));
            }
            Menu::Align => {
                widgets::menu_title(ui, "Weld / Align");
                for (a, l) in ALIGN {
                    if item(ui, l, "") {
                        act = Some(*a);
                    }
                }
                widgets::menu_line(ui);
                num_row(ui, "Distance", self.near as f64, "0..1 /0.0005 .4").into_iter().for_each(|v| self.near = v as f32);
            }
            Menu::Unwrap => {
                widgets::menu_title(ui, "Unwrap");
                let list = choices("mesh.uv_unwrap", "method");
                if list.is_empty() {
                    ui.label(egui::RichText::new("This build has no unwrapping yet").color(theme::TEXT_DIM));
                }
                for (m, help) in &list {
                    let r = widgets::menu_item(ui, None, &meta::title(m), "");
                    if (if help.is_empty() { r } else { r.on_hover_text(help) }).clicked() {
                        how = Some(m.clone());
                        ui.close();
                    }
                }
            }
        });
        if !open {
            self.menu = None;
        }
        if let Some(m) = how {
            self.menu = None;
            self.run(app, "mesh.uv_unwrap", json!({ "method": m }), "unwrap");
        }
        if let Some(a) = act {
            self.menu = None;
            self.act(ui, app, a, id);
        }
    }
    /// The small window that makes a picture.
    fn new_picture(&mut self, ui: &Ui, app: &mut App) {
        let Some((name, w, h, color, grid)) = &mut self.new else { return };
        let (mut open, mut go) = (true, false);
        egui::Window::new("New Picture").collapsible(false).resizable(false).open(&mut open).anchor(egui::Align2::CENTER_CENTER, v2(0.0, 0.0)).show(ui.ctx(), |ui| {
            ui.set_width(270.0);
            text_row(ui, "Name", name, "").into_iter().for_each(|v| *name = v);
            num_row(ui, "Width", *w as f64, "1..16384 px .0").into_iter().for_each(|v| *w = v as u32);
            num_row(ui, "Height", *h as f64, "1..16384 px .0").into_iter().for_each(|v| *h = v as u32);
            color_row(ui, app, "Color", *color, true).into_iter().for_each(|c| *color = c);
            check_row(ui, "Test Grid", *grid).into_iter().for_each(|v| *grid = v);
            ui.add_space(4.0);
            go = widgets::wide_button(ui, Some(Icon::Plus), "Create").clicked();
        });
        if go {
            let (name, w, h, color, grid) = self.new.take().unwrap();
            app.finish_edit();
            let n = app.edit("New Picture", |d| d.add_image(&name, Image { generated: Some(GeneratedImage { width: w, height: h, color, uv_grid: grid }), ..Default::default() }));
            app.finish_edit();
            self.picture = Picture::Named(n);
            self.fit = Some(false);
        } else if !open || ui.input(|i| i.key_pressed(Key::Escape)) {
            self.new = None;
        }
    }

    fn panel(&mut self, ui: &mut Ui, app: &mut App, r: Rect, picture: Option<&str>, size: Option<[u32; 2]>) {
        let target = target(&app.session.doc);
        side_panel(ui, r, |ui| {
            if self.paint.on {
                widgets::section(ui, "Brush", true, |ui| self.paint.panel(ui, app));
            }
            if let Some((ob, m)) = &target {
                if let (Some(u), true) = (layout(m), !self.paint.on) {
                    widgets::section(ui, "Selected UVs", true, |ui| {
                        let mid = if self.sel.corners.len() == u.data.len() { median(&self.topo, &u.data, &self.sel.corners) } else { None };
                        let Some(mid) = mid else {
                            return widgets::note(ui, "Nothing is selected");
                        };
                        let mut to = mid;
                        num_row(ui, "U", mid.x as f64, "/0.001 .4").into_iter().for_each(|v| to.x = v as f32);
                        num_row(ui, "V", mid.y as f64, "/0.001 .4").into_iter().for_each(|v| to.y = v as f32);
                        if let Some(s) = size {
                            let s = vec2(s[0] as f32, s[1] as f32);
                            num_row(ui, "X in Pixels", (mid.x * s.x) as f64, "/0.5 .1").into_iter().for_each(|v| to.x = v as f32 / s.x);
                            num_row(ui, "Y in Pixels", (mid.y * s.y) as f64, "/0.5 .1").into_iter().for_each(|v| to.y = v as f32 / s.y);
                        }
                        if to != mid {
                            let mut uv = u.data.to_vec();
                            uv.iter_mut().zip(&self.sel.corners).filter(|u| *u.1).for_each(|(u, _)| *u += to - mid);
                            app.edit("Move UVs", |d| put(d, ob, uv));
                            self.version += 1;
                        }
                    });
                }
                widgets::section(ui, "UV Maps", true, |ui| {
                    let mut change = None;
                    for (i, u) in m.uv_maps.iter().enumerate() {
                        let (id, r) = ui.allocate_space(v2(ui.available_width(), theme::ROW));
                        let (a, rest) = r.split_left_right_at_x(r.left() + 22.0);
                        let (b, x) = rest.split_left_right_at_x(r.right() - 22.0);
                        if fields::icon_at(ui, id.with("on"), a, if m.active_uv == i { Icon::Check } else { Icon::Dots }, "Use this map", m.active_uv == i).clicked() {
                            change = Some((i, None, false));
                        }
                        if let Some(n) = fields::text(ui, id.with("name"), b, &u.name, "UV map name", "").value {
                            change = Some((i, Some(n), false));
                        }
                        if fields::icon_at(ui, id.with("x"), x, Icon::Close, "Remove this map", false).clicked() {
                            change = Some((i, None, true));
                        }
                    }
                    if widgets::wide_button(ui, Some(Icon::Plus), "Add UV Map").clicked() {
                        self.todo = Some(Act::AddMap);
                    }
                    if let Some((i, name, gone)) = change {
                        app.finish_edit();
                        app.edit(if gone { "Remove UV Map" } else if name.is_some() { "Rename UV Map" } else { "Active UV Map" }, |d| {
                            let Ok(m) = d.mesh_of_mut(ob) else { return };
                            let old = pin_name(&m.uv_maps[i].name);
                            if gone {
                                m.uv_maps.remove(i);
                                m.attributes.retain(|a| a.name != old);
                                m.active_uv -= (m.active_uv > i || m.active_uv == m.uv_maps.len()) as usize * (m.active_uv > 0) as usize;
                            } else if let Some(n) = name.filter(|n| !n.is_empty() && m.uv_maps.iter().all(|u| u.name != *n)) {
                                m.attributes.iter_mut().filter(|a| a.name == old).for_each(|a| a.name = pin_name(&n));
                                m.uv_maps[i].name = n;
                            } else {
                                m.active_uv = i;
                            }
                            m.touch();
                        });
                        app.finish_edit();
                        self.version += 1;
                    }
                });
            }
            widgets::section(ui, "Picture", true, |ui| {
                let Some(n) = picture else {
                    widgets::note(ui, "No picture is shown");
                    if widgets::wide_button(ui, Some(Icon::Plus), "New…").clicked() {
                        self.todo = Some(Act::New);
                    }
                    if widgets::wide_button(ui, Some(Icon::Folder), "Open…").clicked() {
                        self.todo = Some(Act::Open);
                    }
                    return;
                };
                let i = app.session.doc.images[n].clone();
                widgets::info_row(ui, "Size", &size.map_or("…".into(), |s| format!("{} × {}", s[0], s[1])));
                let from = if !i.packed.is_empty() { format!("In the document, {} kB", i.packed.len() / 1024) } else if i.filepath.is_empty() { "Generated".into() } else { i.filepath.clone() };
                widgets::info_row(ui, "Data", &from);
                widgets::prop(ui, app, widgets::Target { kind: Kind::Image, name: n }, "colorspace", "Color Space");
                if widgets::wide_button(ui, Some(Icon::Save), "Save to File").clicked() {
                    self.todo = Some(Act::Save);
                }
            });
            if !self.paint.on {
                widgets::section(ui, "View", true, |ui| {
                    num_row(ui, "Cursor U", self.cursor.x as f64, "/0.001 .3").into_iter().for_each(|v| self.cursor.x = v as f32);
                    num_row(ui, "Cursor V", self.cursor.y as f64, "/0.001 .3").into_iter().for_each(|v| self.cursor.y = v as f32);
                });
            }
        });
    }
}
/// A menu is open: a click belongs to it.
fn label_open(ui: &Ui) -> bool {
    egui::Popup::is_any_open(ui.ctx())
}
/// Blue: true; green, yellow, red: ever more distorted.
fn heat(v: f32) -> Color32 {
    let c = color::hsv_to_rgb([(1.0 - v.clamp(0.0, 1.0)) * 0.62, 0.9, 0.95]);
    Color32::from_rgb((c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8)
}
