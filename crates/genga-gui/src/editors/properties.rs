//! Properties of the active object, its data and the scene, in tabs. What each tab shows is written
//! down as text (see [`crate::panels`]).

use crate::{fields, icons::Icon, meta, panels::{all_rows, list, node_inputs, rows}, propedit::lookup, widgets::{self, Target, button, icon_button, menu_item, menu_line, menu_title, note, pick_block, section, section_with, wide_button}, *};
use egui::{Color32, Id, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use genga_core::{ConstraintKind, Kind, Mode, Modifier, ModifierKind, Object, ObjectData, props::quote};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Tool,
    Render,
    Output,
    Scene,
    World,
    Object,
    Modifiers,
    Particles,
    Physics,
    Constraints,
    Data,
    Bone,
    Material,
}
impl Tab {
    const ALL: [Tab; 13] = [Tab::Tool, Tab::Render, Tab::Output, Tab::Scene, Tab::World, Tab::Object, Tab::Modifiers, Tab::Particles, Tab::Physics, Tab::Constraints, Tab::Data, Tab::Bone, Tab::Material];
    fn label(self) -> &'static str {
        match self {
            Tab::Tool => "Tool",
            Tab::Render => "Render",
            Tab::Output => "Output",
            Tab::Scene => "Scene",
            Tab::World => "World",
            Tab::Object => "Object",
            Tab::Modifiers => "Modifiers",
            Tab::Particles => "Particles",
            Tab::Physics => "Physics",
            Tab::Constraints => "Constraints",
            Tab::Data => "Data",
            Tab::Bone => "Bone",
            Tab::Material => "Material",
        }
    }
    fn icon(self, app: &App) -> Icon {
        match self {
            Tab::Tool => Icon::Gear,
            Tab::Render => Icon::RenderTab,
            Tab::Output => Icon::Output,
            Tab::Scene => Icon::Scene,
            Tab::World => Icon::World,
            Tab::Object => Icon::Object,
            Tab::Modifiers => Icon::Modifier,
            Tab::Particles => Icon::Particles,
            Tab::Physics => Icon::Physics,
            Tab::Constraints => Icon::Constraint,
            Tab::Bone => Icon::Bone,
            Tab::Material => Icon::Material,
            Tab::Data => match active(app).map(|o| o.1.data.clone()) {
                Some(ObjectData::Curve(_)) => Icon::Curve,
                Some(ObjectData::Font(_)) => Icon::Text,
                Some(ObjectData::Light(_)) => Icon::Light,
                Some(ObjectData::Camera(_)) => Icon::Camera,
                Some(ObjectData::Armature(_)) => Icon::Armature,
                Some(ObjectData::Empty) => Icon::Empty,
                _ => Icon::Mesh,
            },
        }
    }
    /// Colour of the icon, as in Blender: scene things grey, objects orange, data green...
    fn color(self) -> Color32 {
        match self {
            Tab::Tool | Tab::Render | Tab::Output | Tab::Scene => Color32::from_gray(0xd0),
            Tab::World | Tab::Material => Color32::from_rgb(0xe0, 0x82, 0x82),
            Tab::Object => Color32::from_rgb(0xec, 0xa0, 0x5a),
            Tab::Modifiers | Tab::Particles | Tab::Physics | Tab::Constraints => Color32::from_rgb(0x7d, 0xab, 0xec),
            Tab::Data | Tab::Bone => Color32::from_rgb(0x6c, 0xcc, 0x92),
        }
    }
}
type Active = Option<(String, Arc<Object>)>;
fn active(app: &App) -> Active {
    let d = &app.session.doc;
    let n = d.selection.active.clone()?;
    let o = d.objects.get(&n)?.clone();
    Some((n, o))
}

pub struct Properties {
    tab: Tab,
    query: String,
    focus_search: bool,
}
impl Default for Properties {
    fn default() -> Self {
        Properties { tab: Tab::Object, query: String::new(), focus_search: false }
    }
}
impl Properties {
    fn tabs(app: &App) -> Vec<Tab> {
        let a = active(app);
        let geometry = a.as_ref().is_some_and(|a| a.1.data.is_geometry());
        let mesh = a.as_ref().is_some_and(|a| matches!(a.1.data, ObjectData::Mesh(_)));
        let arm = a.as_ref().is_some_and(|a| matches!(a.1.data, ObjectData::Armature(_)));
        Tab::ALL.into_iter().filter(|t| match t {
            Tab::Tool | Tab::Render | Tab::Output | Tab::Scene | Tab::World => true,
            Tab::Object | Tab::Physics | Tab::Constraints => a.is_some(),
            Tab::Modifiers | Tab::Material => geometry,
            Tab::Particles => mesh,
            Tab::Data => a.as_ref().is_some_and(|a| a.1.data != ObjectData::Empty),
            Tab::Bone => arm,
        }).collect()
    }
}
impl Editor for Properties {
    fn header(&mut self, ui: &mut Ui, app: &mut App) {
        let w = (widgets::header_width(ui) - ui.min_rect().width() - 6.0).clamp(60.0, 260.0);
        let (id, r) = ui.allocate_space(vec2(w, theme::ROW));
        let s = fields::search(ui, id, r, &mut self.query, "Search");
        if std::mem::take(&mut self.focus_search) {
            s.request_focus();
        }
        if s.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.query.clear();
        }
        let _ = app;
    }
    fn ui(&mut self, ui: &mut Ui, app: &mut App) {
        let tabs = Self::tabs(app);
        // the tab stays chosen while objects without it are active
        let tab = if tabs.contains(&self.tab) { self.tab } else if tabs.contains(&Tab::Object) { Tab::Object } else { Tab::Scene };
        let all = ui.max_rect();
        let (side, body) = all.split_left_right_at_x(all.left() + 30.0);
        ui.painter().rect_filled(side, 0.0, theme::GAP);
        let step = (side.height() / (tabs.len() as f32 + 0.8)).min(27.0);
        let mut y = side.top() + 4.0;
        for (i, t) in tabs.iter().enumerate() {
            // a little space between the groups
            if i > 0 && matches!(t, Tab::Render | Tab::Object) {
                y += step * 0.25;
            }
            let r = Rect::from_min_size(pos2(side.left() + 3.0, y), vec2(27.0, step - 1.0));
            y += step;
            let resp = ui.interact(r, Id::unique(("genga-prop-tab", app.area, t.label())), Sense::click());
            let on = *t == tab;
            resp.widget_info(|| WidgetInfo::selected(Role::Tab, true, on, t.label()));
            if on || resp.hovered() {
                ui.painter().rect_filled(r, egui::CornerRadius { nw: 4, sw: 4, ne: 0, se: 0 }, if on { theme::PANEL } else { theme::HEADER });
            }
            let c = if on || resp.hovered() { t.color() } else { theme::mix(t.color(), theme::GAP, 0.25) };
            t.icon(app).paint(ui.painter(), Rect::from_center_size(r.center(), egui::Vec2::splat(16.0f32.min(step - 4.0))), c);
            if resp.on_hover_text(t.label()).clicked() {
                self.tab = *t;
            }
        }
        let mut u = ui.new_child(egui::UiBuilder::new().id_salt(("tab", tab.label())).max_rect(body.shrink2(vec2(5.0, 0.0))));
        u.set_clip_rect(body.intersect(ui.clip_rect()));
        egui::ScrollArea::vertical().id_salt(tab.label()).auto_shrink(false).show(&mut u, |ui| {
            ui.add_space(5.0);
            ui.spacing_mut().item_spacing.y = 4.0;
            let q = self.query.trim().to_string();
            if q.is_empty() {
                show(ui, app, tab);
            } else {
                // search looks through all tabs, the open one first
                for t in std::iter::once(tab).chain(tabs.into_iter().filter(|t| *t != tab)) {
                    let before = ui.min_rect().height();
                    widgets::with_search(ui, &q, |ui| {
                        ui.push_id(t.label(), |ui| show(ui, app, t));
                    });
                    if ui.min_rect().height() > before + 22.0 {
                        ui.add_space(6.0);
                    }
                }
            }
            ui.add_space(30.0);
        });
    }
    fn command(&mut self, id: &str, _app: &mut App) -> bool {
        self.focus_search = id == "properties.search";
        self.focus_search
    }
    fn hints(&self, _app: &App) -> Vec<Hint> {
        vec![("Drag", "Change".into()), ("Shift", "Fine".into()), ("Ctrl", "Steps".into()), ("Click", "Type".into()), ("I", "Keyframe".into()), ("Backspace", "Reset".into())]
    }
    fn save(&self) -> Value {
        json!({ "tab": self.tab.label().to_lowercase() })
    }
    fn load(&mut self, v: &Value) {
        if let Some(t) = Tab::ALL.into_iter().find(|t| Some(&*t.label().to_lowercase()) == v["tab"].as_str()) {
            self.tab = t;
        }
    }
}

fn show(ui: &mut Ui, app: &mut App, tab: Tab) {
    let sc = Target { kind: Kind::Scene, name: "" };
    if matches!(tab, Tab::Tool | Tab::Render | Tab::Output | Tab::Scene | Tab::World) {
        match tab {
            Tab::Tool => rows(ui, app, sc, "", TOOL),
            Tab::Render => rows(ui, app, sc, "", RENDER),
            Tab::Output => output(ui, app, sc),
            Tab::Scene => {
                rows(ui, app, sc, "", SCENE);
                custom(ui, app, sc);
            }
            _ => world(ui, app, sc),
        }
        return;
    }
    let Some((name, o)) = active(app) else { return note(ui, "Select an object to see its properties.") };
    let t = Target { kind: Kind::Object, name: &name };
    let data = o.data.name().map(String::from);
    title(ui, app, tab, &name, &o);
    match tab {
        Tab::Object => {
            object(ui, app, t, &o);
        }
        Tab::Modifiers => modifiers(ui, app, t, &o),
        Tab::Particles => particles(ui, app, t, &o),
        Tab::Physics => physics(ui, app, t, &o),
        Tab::Constraints => match (app.mode(), &app.session.doc.selection.active_bone) {
            (Mode::Pose, Some(b)) => {
                let (b, p) = (b.clone(), format!("pose.bones[{}].", quote(b)));
                note(ui, &format!("Constraints of the bone {b}"));
                let list = o.pose.bones.get(&b).map(|p| p.constraints.clone()).unwrap_or_default();
                constraints(ui, app, t, &p, Some(&b), &list);
            }
            _ => constraints(ui, app, t, "", None, &o.constraints),
        },
        Tab::Data => {
            let Some(data) = data else { return };
            match &o.data {
                ObjectData::Mesh(_) => mesh(ui, app, t, &data, &o),
                ObjectData::Curve(_) => rows(ui, app, Target { kind: Kind::Curve, name: &data }, "", CURVE),
                ObjectData::Font(_) => rows(ui, app, Target { kind: Kind::Text, name: &data }, "", TEXT),
                ObjectData::Light(_) => rows(ui, app, Target { kind: Kind::Light, name: &data }, "", LIGHT),
                ObjectData::Camera(_) => camera(ui, app, &name, Target { kind: Kind::Camera, name: &data }),
                ObjectData::Armature(_) => armature(ui, app, t, &data),
                ObjectData::Empty => {}
            }
        }
        Tab::Bone => bone(ui, app, t, &o),
        Tab::Material => material(ui, app, t, &o),
        _ => {}
    }
}
/// "Cube > Mesh": what the tab is about; click to rename.
fn title(ui: &mut Ui, app: &mut App, tab: Tab, name: &str, o: &Object) {
    if !widgets::search_text(ui.ctx()).is_empty() {
        return;
    }
    let (_, r) = ui.allocate_space(vec2(ui.available_width(), 20.0));
    let d = &app.session.doc;
    let mut parts = vec![(Icon::of_object(d, o), Kind::Object, name.to_string())];
    if let (Tab::Data | Tab::Bone, Some(n)) = (tab, o.data.name()) {
        let k = match o.data {
            ObjectData::Mesh(_) => Kind::Mesh,
            ObjectData::Curve(_) => Kind::Curve,
            ObjectData::Font(_) => Kind::Text,
            ObjectData::Light(_) => Kind::Light,
            ObjectData::Camera(_) => Kind::Camera,
            _ => Kind::Armature,
        };
        let bone = app.session.doc.selection.active_bone.clone().filter(|_| tab == Tab::Bone);
        parts.push((tab.icon(app), k, bone.unwrap_or_else(|| n.into())));
    }
    let mut x = r.left() + 2.0;
    let n = parts.len();
    let mut rename = None;
    for (i, (icon, kind, text)) in parts.into_iter().enumerate() {
        icon.paint(ui.painter(), Rect::from_center_size(pos2(x + 8.0, r.center().y), vec2(15.0, 15.0)), theme::TEXT);
        let g = fields::cut(ui.painter(), &text, theme::font(), theme::TEXT, (r.width() / n as f32 - 30.0).max(20.0));
        let b = Rect::from_min_size(pos2(x + 18.0, r.top()), vec2(g.size().x + 4.0, r.height()));
        let resp = ui.interact(b, Id::unique(("genga-prop-title", app.area, i)), Sense::click());
        let l = format!("Name {text}");
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &l));
        ui.painter().galley(pos2(b.left() + 2.0, r.center().y - g.size().y / 2.0), g, if resp.hovered() { Color32::WHITE } else { theme::TEXT });
        // bones are renamed in the list of the data tab
        if !(tab == Tab::Bone && i == 1) && resp.on_hover_text("Click to rename").clicked() {
            rename = Some((kind, text));
        }
        x = b.right() + 6.0;
        if i + 1 < n {
            Icon::Right.paint(ui.painter(), Rect::from_center_size(pos2(x + 2.0, r.center().y), vec2(9.0, 9.0)), theme::TEXT_DIM);
            x += 10.0;
        }
    }
    if let Some((k, n)) = rename {
        app.dialog = Some(dialogs::Dialog::rename(k, &n));
    }
}

// ---------------------------------------------------------------- scene, render, output, world

const TOOL: &str = "
> Selection and Transform
  tool.transform_orientation Orientation
  tool.transform_pivot_point Pivot Point
<
> Snapping [tool.use_snap]
  tool.snap_element Snap To
<
> Proportional Editing [tool.use_proportional_edit]
  tool.proportional_falloff Falloff
  tool.proportional_size Size
<
> Mesh
  tool.use_mesh_mirror_x Mirror X
<
> Animation
  tool.use_keyframe_insert_auto Auto Keying
<";
const RENDER: &str = "
> Engine
  render.engine Engine
  render.device Device
<
> Sampling ?render.engine=PATH|FAST|TOON
  render.samples Samples
  render.preview_samples Viewport
  render.use_adaptive_sampling Adaptive Sampling
  render.adaptive_threshold Threshold ?render.use_adaptive_sampling
  render.use_denoising Denoise
  render.denoiser Denoiser ?render.use_denoising
  render.upscale Upscale ?render.use_denoising
  >- Advanced
    render.seed Seed
    render.use_animated_seed New Noise Every Frame
    render.sample_clamp_direct Clamp Direct
    render.sample_clamp_indirect Clamp Indirect
  <
<
>- Light Paths ?render.engine=PATH
  render.max_bounces Total Bounces
  render.diffuse_bounces Diffuse
  render.glossy_bounces Glossy
  render.transmission_bounces Transmission
  render.transparent_max_bounces Transparent
  render.volume_bounces Volume
  render.blur_glossy Filter Glossy
  render.use_caustics Caustics
<
>- Film
  render.film_transparent Transparent Background
  render.filter_width Filter Size
<
>- Motion Blur [render.use_motion_blur]
  render.motion_blur_shutter Shutter
  render.motion_blur_steps Steps
<
>- Drawn Lines
  line.mode Lines
  line.thickness Thickness ?line.mode=AUTO|ON
  line.color Color ?line.mode=AUTO|ON
  line.color_from_surface Surface Color ?line.mode=AUTO|ON
  > Where ?line.mode=AUTO|ON
    line.silhouette Silhouette
    line.depth Depth Steps
    line.crease Creases
    line.crease_angle Crease Angle ?line.crease
    line.material Between Materials
  <
  > Hand-Drawn Look ?line.mode=AUTO|ON
    line.distance_fade Fade with Distance
    line.wobble Wobble
    line.wobble_step Wobble Every
  <
<
> Color Management
  view.view_transform Transform
  view.look Look
  view.exposure Exposure
  view.gamma Gamma
<
>- Effects
  >- Glow
    post.bloom Bloom
    post.bloom_threshold Threshold ?post.bloom
    post.bloom_radius Radius ?post.bloom
    post.bloom_color Color ?post.bloom
    post.streaks Streaks
    post.diffusion Diffusion
  <
  >- Color
    post.contrast Contrast
    post.saturation Saturation
    post.temperature Temperature
    post.tint Tint
    post.lift Lift
    post.mid Midtones
    post.gain Gain
  <
  >- Lens
    post.vignette Vignette
    post.chromatic_aberration Color Fringes
    post.lens_distortion Distortion
    post.sharpen Sharpen
    post.letterbox Letterbox
  <
  >- Style
    post.film_grain Film Grain
    post.paper Paper
    post.posterize Posterize
    post.halftone Halftone
    post.halftone_scale Halftone Size ?post.halftone
  <
<";
const SCENE: &str = "
> Scene
  camera Camera
  world World
<
> Gravity
  gravity Gravity
<
>- 3D Cursor
  cursor_location Location
  cursor_rotation Rotation
<";
const SIZES: &[(&str, u32, u32)] = &[("Full HD 1920 × 1080", 1920, 1080), ("HD 1280 × 720", 1280, 720), ("4K 3840 × 2160", 3840, 2160), ("Vertical 1080 × 1920", 1080, 1920), ("Square 1080 × 1080", 1080, 1080), ("Portrait 1080 × 1350", 1080, 1350), ("Cinema 2048 × 858", 2048, 858)];

fn output(ui: &mut Ui, app: &mut App, sc: Target) {
    let mut preset = None;
    let area = app.area;
    section_with(ui, "Format", "Format", None, true, |ui, r| {
        let b = fields::icon_at(ui, Id::unique(("genga-sizes", area)), Rect::from_min_size(pos2(r.right() - 20.0, r.top() + 2.0), vec2(20.0, 20.0)), Icon::Menu, "Presets", false);
        egui::Popup::menu(&b).show(|ui| {
            for (l, w, h) in SIZES {
                if menu_item(ui, None, l, "").clicked() {
                    preset = Some((*w, *h));
                }
            }
        });
    }, |ui| rows(ui, app, sc, "", "render.resolution_x Resolution X\nrender.resolution_y Y\nrender.resolution_percentage Scale\nfps Frame Rate\nfigures_every Figures Every"));
    if let Some((w, h)) = preset {
        app.edit("Change Resolution", |d| {
            let r = &mut d.scene_mut().render;
            (r.resolution_x, r.resolution_y) = (w, h);
        });
        app.finish_edit();
    }
    rows(ui, app, sc, "", "
        > Frame Range
          frame_start Start
          frame_end End
        <
        > Output
          render.filepath Folder
          render.video_quality Video Quality
        <");
    if widgets::search_text(ui.ctx()).is_empty() {
        ui.add_space(4.0);
        if wide_button(ui, Some(Icon::RenderOn), "Render Image").clicked() {
            app.command("render.image");
        }
        if wide_button(ui, Some(Icon::Film), "Render Animation").clicked() {
            app.command("render.animation");
        }
    }
}
fn world(ui: &mut Ui, app: &mut App, sc: Target) {
    rows(ui, app, sc, "", "world World");
    let Some(w) = app.session.doc.scene.world.clone() else {
        if wide_button(ui, Some(Icon::Plus), "New World").clicked() {
            app.run("world.set", json!({ "color": "#404040" }));
        }
        return;
    };
    let Some(tree) = app.session.doc.worlds.get(&w).map(|w| w.node_tree.clone()) else { return };
    let t = Target { kind: Kind::World, name: &w };
    if let Some((n, _)) = tree.surface() {
        section(ui, "Surface", true, |ui| node_inputs(ui, app, t, "world", &tree, n, 0));
    }
    rows(ui, app, t, "", "
        >- Mist [use_mist]
          mist_start Start
          mist_depth Depth
          mist_color Color
        <");
    if widgets::search_text(ui.ctx()).is_empty() {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for (l, p) in [("Sky", json!({ "sky": true })), ("Anime Sky", json!({ "anime": "day" })), ("Plain", json!({ "color": "#404040" }))] {
                if button(ui, None, l).on_hover_text("Replace the background").clicked() {
                    app.run("world.set", p);
                }
            }
            if button(ui, Some(Icon::Image), "HDRI…").on_hover_text("A 360-degree picture as surroundings").clicked() {
                app.open_dialog(files::FileFor::Hdri);
            }
        });
    }
}
/// Free properties a user or script attached.
fn custom(ui: &mut Ui, app: &mut App, t: Target) {
    let Some(b) = app.block(t.kind, t.name) else { return };
    let keys: Vec<String> = b["props"].as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default();
    let mut add = false;
    let mut gone = None;
    section_with(ui, ("custom", t.kind), "Custom Properties", None, false, |_, _| {}, |ui| {
        for k in &keys {
            ui.horizontal(|ui| {
                let w = ui.available_width();
                ui.scope(|ui| {
                    ui.set_width(w - 24.0);
                    widgets::prop(ui, app, t, &format!("props[{}]", quote(k)), k);
                });
                if icon_button(ui, Icon::Close, &format!("Remove {k}")).clicked() {
                    gone = Some(k.clone());
                }
            });
        }
        add = widgets::found(ui, "New", "") && wide_button(ui, Some(Icon::Plus), "New").clicked();
    });
    if add || gone.is_some() {
        let mut p = b["props"].as_object().cloned().unwrap_or_default();
        if let Some(g) = gone {
            p.shift_remove(&g);
        } else {
            let n = genga_core::unique_name("prop", |n| p.contains_key(n));
            p.insert(n, json!(1.0));
        }
        app.set_prop(t, "props", Value::Object(p), "Change Custom Properties");
    }
}

// ---------------------------------------------------------------- object

fn object(ui: &mut Ui, app: &mut App, t: Target, o: &Object) {
    rows(ui, app, t, "", "
        > Transform
          location Location
          rotation_euler Rotation ?rotation_mode=XYZ|XZY|YXZ|YZX|ZXY|ZYX
          rotation_quaternion Rotation ?rotation_mode=QUATERNION
          rotation_axis_angle Rotation ?rotation_mode=AXIS_ANGLE
          rotation_mode Mode
          scale Scale
        <
        > Relations
          parent Parent
          parent_bone Parent Bone ?parent_bone
          pass_index Pass Index
        <");
    section(ui, "Collections", false, |ui| {
        let all: Vec<String> = app.session.doc.collections_of(t.name).map(String::from).collect();
        let mut act = None;
        for c in &all {
            if widgets::found(ui, c, "collection") {
                widgets::row(ui, "", |ui, r| {
                    let (a, b) = r.split_left_right_at_x(r.right() - 22.0);
                    Icon::Collection.paint(ui.painter(), Rect::from_center_size(pos2(a.left() + 8.0, a.center().y), vec2(14.0, 14.0)), theme::TEXT);
                    ui.painter().text(pos2(a.left() + 20.0, a.center().y), egui::Align2::LEFT_CENTER, c, theme::font(), theme::TEXT);
                    if fields::icon_at(ui, Id::unique(("unlink", app.area, c)), b, Icon::Close, &format!("Take out of {c}"), false).clicked() {
                        act = Some(("collection.unlink", c.clone()));
                    }
                });
            }
        }
        if widgets::found(ui, "Add to Collection", "") {
            let picked = widgets::row(ui, "Add to", |ui, r| pick_block(ui, app, Id::unique(("add-to-collection", app.area)), r, Kind::Collection, None, None, None, "Add to Collection"));
            if let Some(Some(c)) = picked {
                act = Some(("collection.link", c));
            }
        }
        if let Some((op, c)) = act {
            app.run(op, json!({ "collection": c, "objects": t.name }));
        }
    });
    if o.data == ObjectData::Empty {
        rows(ui, app, t, "", "
            > Empty
              empty_display_type Display As
              empty_display_size Size
              instance_collection Instance Collection
            <");
    }
    rows(ui, app, t, "", "
        >- Animation
          animation.action Action
          animation.step Hold Frames
        <
        > Visibility
          ! hide_select Selectable
          ! hide_viewport Show in Viewports
          ! hide_render Show in Renders
          >- Ray Visibility
            visible_camera Camera
            visible_diffuse Diffuse
            visible_glossy Glossy
            visible_transmission Transmission
            visible_shadow Shadow
          <
          is_shadow_catcher Shadow Catcher
          is_holdout Holdout
        <
        >- Viewport Display
          show_name Name
          show_wire Wireframe
          show_in_front In Front
          display_type Display As
          color Color
        <");
    nla(ui, app, t, o);
    custom(ui, app, t);
}
fn nla(ui: &mut Ui, app: &mut App, t: Target, o: &Object) {
    if o.animation.nla_tracks.is_empty() {
        return;
    }
    section(ui, "Layered Animation", false, |ui| {
        for (i, k) in o.animation.nla_tracks.iter().enumerate() {
            for (j, s) in k.strips.iter().enumerate() {
                section_with(ui, ("nla", i, j), &s.name, Some(Icon::Action), false, |_, _| {}, |ui| all_rows(ui, app, t, &format!("animation.nla_tracks[{i}].strips[{j}]."), &["name", "bones"]));
            }
        }
    });
}

// ---------------------------------------------------------------- modifiers and constraints

/// The ten most used have their rows in a good order; others show all fields.
fn modifier_rows(ty: &str) -> Option<&'static str> {
    Some(match ty {
        "SUBSURF" => "subdivision_type Type
            levels Viewport
            render_levels Render
            use_creases Use Creases",
        "MIRROR" => "use_axis Axis
            use_bisect_axis Bisect
            mirror_object Mirror Object
            use_clip Clipping
            use_mirror_merge Merge
            merge_threshold Distance ?use_mirror_merge",
        "ARRAY" => "fit_type Fit Type
            count Count ?fit_type=FIXED_COUNT
            fit_length Length ?fit_type=FIT_LENGTH
            curve Curve ?fit_type=FIT_CURVE
            > Relative Offset [use_relative_offset]
              relative_offset_displace Factor
            <
            >- Constant Offset [use_constant_offset]
              constant_offset_displace Distance
            <
            >- Object Offset [use_object_offset]
              offset_object Object
            <
            >- Merge [use_merge_vertices]
              merge_threshold Distance
            <",
        "SOLIDIFY" => "thickness Thickness
            offset Offset
            use_even_offset Even Thickness
            use_rim Rim
            use_rim_only Only Rim ?use_rim
            >- Advanced
              use_flip_normals Flip Normals
              material_offset Material Offset
              vertex_group Vertex Group
            <",
        "BEVEL" => "affect Affect
            width Amount
            segments Segments
            limit_method Limit Method
            angle_limit Angle ?limit_method=ANGLE
            vertex_group Vertex Group ?limit_method=VGROUP
            >- Advanced
              profile Profile
              harden_normals Harden Normals
            <",
        "BOOLEAN" => "operation Operation\nobject Object",
        "ARMATURE" => "object Object\nuse_vertex_groups Vertex Groups\nuse_deform_preserve_volume Preserve Volume",
        "DISPLACE" => "strength Strength
            mid_level Midlevel
            direction Direction
            vertex_group Vertex Group
            > Texture
              texture.type Type
              texture.image Image ?texture.type=IMAGE
              texture.noise_scale Size ?!texture.image
              texture.noise_depth Detail ?!texture.image
              texture.offset Offset
              texture.seed Seed ?!texture.image
            <",
        "DECIMATE" => "decimate_type Type
            ratio Ratio ?decimate_type=COLLAPSE
            iterations Iterations ?decimate_type=UNSUBDIV
            angle_limit Angle Limit ?decimate_type=DISSOLVE",
        "SCATTER" => "object Object
            collection Collection
            density Density ?count=0
            count Count
            distance_min Distance
            seed Seed
            > Size and Turn
              scale_min Scale Min
              scale_max Max
              align_to_normal Follow Surface
              random_rotation Random Turn
              random_tilt Random Tilt
              offset Offset
            <
            >- Where
              vertex_group Vertex Group
            <",
        "CLOTH" => "> Material
              mass Vertex Mass
              tension_stiffness Tension
              bending_stiffness Bending
              damping Damping
            <
            > Shape
              pin_group Pin Group
              pressure Pressure
            <
            > Collisions
              collision_distance Distance
              use_self_collision Self Collision
            <
            >- Quality
              quality Steps
              air_damping Air Damping
              frame_start Start Frame
            <",
        "SIMPLE_DEFORM" => "deform_method Method
            deform_axis Axis
            angle Angle ?deform_method=TWIST|BEND
            factor Factor ?deform_method=TAPER|STRETCH
            origin Origin
            limits Limits",
        _ => return None,
    })
}
/// Category, then types, for the add menu.
fn modifier_menu() -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    let group = |ty: &str| match ty {
        "ARMATURE" | "DISPLACE" | "SIMPLE_DEFORM" | "SMOOTH" | "CAST" | "WAVE" | "SHRINKWRAP" | "CURVE" | "OCEAN" => 1,
        "CLOTH" | "COLLISION" => 2,
        _ => 0,
    };
    ["Generate", "Deform", "Physics"].into_iter().enumerate().map(|(i, t)| (t, ModifierKind::types().iter().copied().filter(|x| group(x.0) == i).collect())).collect()
}
fn modifiers(ui: &mut Ui, app: &mut App, t: Target, o: &Object) {
    if widgets::search_text(ui.ctx()).is_empty() {
        let b = wide_button(ui, Some(Icon::Plus), "Add Modifier");
        let mut add = None;
        egui::Popup::menu(&b).show(|ui| {
            ui.horizontal_top(|ui| {
                for (title, types) in modifier_menu() {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.set_width(146.0);
                        menu_title(ui, title);
                        for (ty, label) in types {
                            if menu_item(ui, Some(Icon::of_modifier(ty)), label, "").clicked() {
                                add = Some(ty);
                            }
                        }
                    });
                }
            });
        });
        if let Some(ty) = add {
            add_modifier(app, ty);
        }
    }
    let n = o.modifiers.len();
    let mut tops = vec![];
    for (i, m) in o.modifiers.iter().enumerate() {
        let prefix = format!("modifiers[{}].", quote(&m.name));
        let ty = m.kind.type_name();
        let mut act = "";
        let mut switch = None;
        let area = app.area;
        let top = ui.cursor().top();
        section_with(ui, ("modifier", t.name, &m.name), &m.name, Some(Icon::of_modifier(ty)), true, |ui, r| {
            let mut x = r.right();
            let mut slot = |w: f32| {
                x -= w;
                Rect::from_min_size(pos2(x, r.top() + 2.0), vec2(w, 20.0))
            };
            let id = Id::unique(("modifier-head", area, t.name, &m.name));
            grip(ui, id.with("grip"), slot(18.0), Stack { area, what: "modifiers", at: i });
            if fields::icon_at(ui, id.with("x"), slot(20.0), Icon::Close, &format!("Remove {}", m.name), false).clicked() {
                act = "remove";
            }
            let more = fields::icon_at(ui, id.with("more"), slot(18.0), Icon::Down, &format!("{} Menu", m.name), false);
            egui::Popup::menu(&more).show(|ui| {
                ui.set_min_width(170.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                let mut item = |ui: &mut Ui, i, l, on: bool, a| {
                    ui.add_enabled_ui(on, |ui| if menu_item(ui, i, l, "").clicked() { act = a });
                };
                item(ui, Some(Icon::Check), "Apply", true, "apply");
                item(ui, Some(Icon::Copy), "Duplicate", true, "duplicate");
                item(ui, Some(Icon::Rename), "Rename…", true, "rename");
                menu_line(ui);
                item(ui, Some(Icon::Up), "Move Up", i > 0, "up");
                item(ui, Some(Icon::Down), "Move Down", i + 1 < n, "down");
                item(ui, None, "Move to First", i > 0, "first");
                item(ui, None, "Move to Last", i + 1 < n, "last");
            });
            for (path, on, off, tip) in [("show_render", Icon::RenderOn, Icon::RenderOff, "Show in Renders"), ("show_viewport", Icon::Desktop, Icon::EyeOff, "Show in Viewport")] {
                let v = if path == "show_render" { m.show_render } else { m.show_viewport };
                if fields::icon_at(ui, id.with(path), slot(20.0), if v { on } else { off }, &format!("{}: {tip}", m.name), false).clicked() {
                    switch = Some((path, !v, tip));
                }
            }
        }, |ui| match modifier_rows(ty) {
            Some(l) => rows(ui, app, t, &prefix, l),
            None => all_rows(ui, app, t, &prefix, &["name", "type", "show_viewport", "show_render"]),
        });
        if let Some((path, v, tip)) = switch {
            app.set_prop(t, &format!("{prefix}{path}"), json!(v), &format!("Change {tip}"));
            app.finish_edit();
        }
        tops.push((top, ui.cursor().top()));
        let name = m.name.clone();
        match act {
            "" => {}
            "apply" if app.has_op("modifier.apply") => drop(app.run("modifier.apply", json!({ "objects": t.name, "modifier": name }))),
            "apply" => app.say(app::MessageKind::Info, "Applying modifiers is not in this build"),
            "rename" => app.dialog = Some(dialogs::Dialog::rename_item(t, &format!("modifiers[{}].name", quote(&name)), &name)),
            a => stack_edit(app, t, "modifiers", i, a, &format!("{} Modifier", meta::title(a))),
        }
    }
    drop_line(ui, app, t, "modifiers", &tops);
}
/// Add a modifier to the selected objects.
pub fn add_modifier(app: &mut App, ty: &str) {
    if app.has_op("modifier.add") {
        let sel: Vec<String> = app.session.doc.selection.objects.iter().cloned().chain(app.session.doc.selection.active.clone()).collect::<genga_core::IndexSet<_>>().into_iter().collect();
        app.run("modifier.add", json!({ "objects": sel, "type": ty }));
        return;
    }
    let (Some(n), Ok(k)) = (app.session.doc.selection.active.clone(), ModifierKind::from_type(ty)) else { return };
    app.edit("Add Modifier", |d| {
        if let Ok(o) = d.object_mut(&n) {
            let mut m = Modifier::new(k);
            m.name = genga_core::unique_name(&m.name, |x| o.modifiers.iter().any(|m| m.name == x));
            o.modifiers.push(m);
        }
    });
    app.finish_edit();
}
/// Remove, copy or move an entry of a list of the document (modifiers, constraints, particle systems).
fn stack_edit(app: &mut App, t: Target, path: &str, i: usize, act: &str, label: &str) {
    let Some(b) = app.block(t.kind, t.name) else { return };
    let Some(mut a) = lookup(&b, path).and_then(|v| v.as_array().cloned()) else { return };
    if i >= a.len() {
        return;
    }
    match act {
        "remove" => drop(a.remove(i)),
        "duplicate" => {
            let mut c = a[i].clone();
            let n = genga_core::unique_name(c["name"].as_str().unwrap_or("Copy"), |x| a.iter().any(|m| m["name"] == x));
            c["name"] = json!(n);
            a.insert(i + 1, c);
        }
        _ => {
            let to = match act {
                "up" => i.saturating_sub(1),
                "down" => i + 1,
                "first" => 0,
                "last" => a.len() - 1,
                n => n.parse().unwrap_or(i),
            };
            let x = a.remove(i);
            a.insert(to.min(a.len()), x);
        }
    }
    app.set_prop(t, path, Value::Array(a), label);
    app.finish_edit();
}
/// An entry being dragged to another place in its stack.
#[derive(Clone, Copy)]
struct Stack {
    area: u64,
    what: &'static str,
    at: usize,
}
fn grip(ui: &mut Ui, id: Id, r: Rect, s: Stack) {
    let resp = ui.interact(r, id, Sense::drag());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Drag to Reorder"));
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    resp.dnd_set_drag_payload(s);
    Icon::Grip.paint(ui.painter(), Rect::from_center_size(r.center(), vec2(13.0, 13.0)), if resp.hovered() || resp.dragged() { theme::TEXT } else { theme::TEXT_DIM });
}
/// While an entry is dragged: a line where it will go.
fn drop_line(ui: &mut Ui, app: &mut App, t: Target, path: &str, tops: &[(f32, f32)]) {
    let Some(s) = egui::DragAndDrop::payload::<Stack>(ui.ctx()).filter(|s| s.area == app.area && path.ends_with(s.what)) else { return };
    let Some(p) = ui.input(|i| i.pointer.latest_pos()) else { return };
    let to = tops.iter().filter(|(a, b)| p.y > (a + b) / 2.0).count();
    let y = tops.get(to).map(|t| t.0).or(tops.last().map(|t| t.1)).unwrap_or(0.0) - 2.0;
    ui.painter().hline(ui.max_rect().x_range(), y, egui::Stroke::new(2.0, theme::ACCENT));
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    if ui.input(|i| i.pointer.any_released()) {
        egui::DragAndDrop::clear_payload(ui.ctx());
        let to = if to > s.at { to - 1 } else { to };
        if to != s.at {
            stack_edit(app, t, path, s.at, &to.to_string(), "Reorder");
        }
    }
}

fn constraints(ui: &mut Ui, app: &mut App, t: Target, prefix: &str, bone: Option<&str>, all: &[genga_core::Constraint]) {
    if widgets::search_text(ui.ctx()).is_empty() {
        let b = wide_button(ui, Some(Icon::Plus), if bone.is_some() { "Add Bone Constraint" } else { "Add Object Constraint" });
        let mut add = None;
        egui::Popup::menu(&b).show(|ui| {
            ui.horizontal_top(|ui| {
                for (title, types) in [
                    ("Transform", &["COPY_LOCATION", "COPY_ROTATION", "COPY_SCALE", "COPY_TRANSFORMS", "LIMIT_LOCATION", "LIMIT_ROTATION", "LIMIT_SCALE", "LIMIT_DISTANCE"][..]),
                    ("Tracking", &["TRACK_TO", "DAMPED_TRACK", "LOCKED_TRACK", "STRETCH_TO", "IK"]),
                    ("Relationship", &["CHILD_OF", "FOLLOW_PATH", "FLOOR", "SHRINKWRAP"]),
                ] {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.set_width(150.0);
                        menu_title(ui, title);
                        for ty in types {
                            let Ok(k) = ConstraintKind::from_type(ty) else { continue };
                            if (*ty != "IK" || bone.is_some()) && menu_item(ui, Some(Icon::Constraint), k.label(), "").clicked() {
                                add = Some(*ty);
                            }
                        }
                    });
                }
            });
        });
        if let Some(ty) = add {
            if app.has_op("constraint.add") {
                let mut p = json!({ "object": t.name, "type": ty });
                if let Some(b) = bone {
                    p["bone"] = json!(b);
                }
                app.run("constraint.add", p);
            } else if let Ok(k) = ConstraintKind::from_type(ty) {
                let (n, bone) = (t.name.to_string(), bone.map(String::from));
                app.edit("Add Constraint", |d| {
                    let Ok(o) = d.object_mut(&n) else { return };
                    let list = match &bone {
                        Some(b) => &mut o.pose.bones.entry(b.clone()).or_default().constraints,
                        None => &mut o.constraints,
                    };
                    let mut c = genga_core::Constraint::new(k);
                    c.name = genga_core::unique_name(&c.name, |x| list.iter().any(|c| c.name == x));
                    list.push(c);
                });
                app.finish_edit();
            }
        }
    }
    let path = format!("{prefix}constraints");
    let mut tops = vec![];
    for (i, c) in all.iter().enumerate() {
        let p = format!("{path}[{}].", quote(&c.name));
        let (mut act, mut switch) = ("", false);
        let area = app.area;
        let top = ui.cursor().top();
        section_with(ui, ("constraint", t.name, bone, &c.name), &c.name, Some(Icon::Constraint), true, |ui, r| {
            let id = Id::unique(("constraint-head", area, t.name, bone, &c.name));
            let slot = |k: f32| Rect::from_min_size(pos2(r.right() - 20.0 * k, r.top() + 2.0), vec2(20.0, 20.0));
            grip(ui, id.with("grip"), slot(1.0), Stack { area, what: "constraints", at: i });
            if fields::icon_at(ui, id.with("x"), slot(2.0), Icon::Close, &format!("Remove {}", c.name), false).clicked() {
                act = "remove";
            }
            if fields::icon_at(ui, id.with("copy"), slot(3.0), Icon::Copy, &format!("Duplicate {}", c.name), false).clicked() {
                act = "duplicate";
            }
            if fields::icon_at(ui, id.with("on"), slot(4.0), if c.mute { Icon::EyeOff } else { Icon::Eye }, &format!("Enable {}", c.name), false).clicked() {
                switch = true;
            }
        }, |ui| {
            // only armatures have a bone to point at
            let v = app.block(t.kind, t.name).and_then(|b| lookup(&b, p.trim_end_matches('.')).cloned()).unwrap_or_default();
            let arm = |k: &str| v[k].as_str().and_then(|n| app.session.doc.objects.get(n)).is_some_and(|o| matches!(o.data, ObjectData::Armature(_)));
            let mut skip = vec!["name", "type", "mute", "influence", "inverse_matrix"];
            skip.extend([("target", "subtarget"), ("pole_target", "pole_subtarget")].iter().filter(|x| !arm(x.0)).map(|x| x.1));
            all_rows(ui, app, t, &p, &skip);
            widgets::prop(ui, app, t, &format!("{p}influence"), "Influence");
        });
        tops.push((top, ui.cursor().top()));
        if switch {
            app.set_prop(t, &format!("{p}mute"), json!(!c.mute), "Enable Constraint");
            app.finish_edit();
        }
        if !act.is_empty() {
            stack_edit(app, t, &path, i, act, &format!("{} Constraint", meta::title(act)));
        }
    }
    drop_line(ui, app, t, &path, &tops);
}

// ---------------------------------------------------------------- particles and physics

fn particles(ui: &mut Ui, app: &mut App, t: Target, o: &Object) {
    let id = Id::unique(("genga-particles", app.area));
    let at = ui.data(|d| d.get_temp::<usize>(id)).unwrap_or(0).min(o.particle_systems.len().saturating_sub(1));
    let items: Vec<_> = o.particle_systems.iter().map(|p| (Some(Icon::Particles), p.name.clone())).collect();
    if widgets::search_text(ui.ctx()).is_empty() {
        let e = list(ui, "particles", "Particle System", &items, (!items.is_empty()).then_some(at), false, true, |_, _, _| {});
        if let Some(i) = e.pick {
            ui.data_mut(|d| d.insert_temp(id, i));
        }
        if e.add {
            if app.has_op("particles.add") {
                app.run("particles.add", json!({ "object": t.name }));
            } else {
                let n = t.name.to_string();
                app.edit("Add Particle System", |d| {
                    if let Ok(o) = d.object_mut(&n) {
                        let name = genga_core::unique_name("Particles", |x| o.particle_systems.iter().any(|p| p.name == x));
                        o.particle_systems.push(genga_core::ParticleSystem { name, ..Default::default() });
                    }
                });
                app.finish_edit();
            }
        }
        if e.remove {
            stack_edit(app, t, "particle_systems", at, "remove", "Remove Particle System");
        }
        if let Some((i, n)) = e.rename {
            app.set_prop(t, &format!("particle_systems[{i}].name"), json!(n), "Rename Particle System");
        }
    }
    if o.particle_systems.get(at).is_none() {
        return note(ui, "Particles: sparks, rain, snow, petals, smoke. Press + to add a system.");
    }
    rows(ui, app, t, &format!("particle_systems[{at}]."), "
        > Emission
          count Number
          seed Seed
          frame_start Frame Start
          frame_end End
          lifetime Lifetime
          lifetime_random Randomness
          emit_from Emit From
        <
        > Velocity
          normal_velocity Normal
          object_velocity Object Axes
          random_velocity Randomize
          angular_velocity Spin
        <
        > Forces
          gravity Gravity
          drag Drag
          turbulence Turbulence
          turbulence_scale Turbulence Size ?turbulence
        <
        > Look
          instance_object Object
          shape Shape ?!instance_object
          material Material ?!instance_object
          size Size
          size_random Randomness
          grow Grow In
          shrink Shrink Out
        <
        >- Collisions [collide]
          bounce Bounce
        <");
}
fn physics(ui: &mut Ui, app: &mut App, t: Target, o: &Object) {
    let has = |ty: &str| o.modifiers.iter().find(|m| m.kind.type_name() == ty).map(|m| m.name.clone());
    let (cloth, collision) = (has("CLOTH"), has("COLLISION"));
    let mesh = matches!(o.data, ObjectData::Mesh(_));
    if widgets::search_text(ui.ctx()).is_empty() {
        let mut act: Option<(&str, bool)> = None;
        egui::Grid::new(("physics", app.area)).num_columns(2).spacing(vec2(4.0, 4.0)).min_col_width((ui.available_width() - 4.0) / 2.0).show(ui, |ui| {
            for (i, (label, icon, on, ok)) in [("Rigid Body", Icon::Physics, o.rigid_body.is_some(), mesh), ("Force Field", Icon::Wave, o.force_field.is_some(), true), ("Cloth", Icon::Cloth, cloth.is_some(), mesh), ("Collision", Icon::Object, collision.is_some(), mesh)].into_iter().enumerate() {
                ui.add_enabled_ui(ok, |ui| {
                    let (id, r) = ui.allocate_space(vec2((ui.available_width()).max(60.0), 22.0));
                    if fields::button_at(ui, id, r, Some(icon), label, on, theme::ROUND.into()).on_hover_text(if on { "Click to remove" } else { "Click to add" }).clicked() {
                        act = Some((label, !on));
                    }
                });
                if i % 2 == 1 {
                    ui.end_row();
                }
            }
        });
        match act {
            Some(("Rigid Body", true)) if app.has_op("rigidbody.add") => drop(app.run("rigidbody.add", json!({ "objects": t.name }))),
            Some(("Rigid Body", on)) => drop(app.set_prop(t, "rigid_body", if on { json!({}) } else { Value::Null }, "Change Rigid Body")),
            Some(("Force Field", on)) => drop(app.set_prop(t, "force_field", if on { json!({}) } else { Value::Null }, "Change Force Field")),
            Some(("Cloth" | "Collision", true)) => add_modifier(app, if act.is_some_and(|a| a.0 == "Cloth") { "CLOTH" } else { "COLLISION" }),
            Some((l, false)) => {
                let n = if l == "Cloth" { &cloth } else { &collision };
                if let Some(i) = o.modifiers.iter().position(|m| Some(&m.name) == n.as_ref()) {
                    stack_edit(app, t, "modifiers", i, "remove", &format!("Remove {l}"));
                }
            }
            _ => {}
        }
        ui.add_space(2.0);
    }
    if o.rigid_body.is_some() {
        rows(ui, app, t, "rigid_body.", "
            > Rigid Body
              type Type
              mass Mass ?type=ACTIVE
              kinematic Animated
              enabled Dynamic ?type=ACTIVE
              collision_shape Shape
              > Surface
                friction Friction
                restitution Bounciness
              <
              >- Dynamics
                linear_damping Damping
                angular_damping Rotation Damping
                initial_velocity Start Speed
                initial_angular_velocity Start Spin
              <
            <");
    }
    if o.force_field.is_some() {
        rows(ui, app, t, "force_field.", "
            > Force Field
              type Type
              strength Strength
              flow Flow
              noise Noise
              falloff_power Falloff
              distance_max Max Distance
              seed Seed ?noise
            <");
    }
    for (n, ty) in [(cloth, "CLOTH"), (collision, "COLLISION")] {
        if let Some(n) = n {
            let p = format!("modifiers[{}].", quote(&n));
            section_with(ui, ("physics-mod", ty), &meta::title(ty), Some(Icon::of_modifier(ty)), true, |_, _| {}, |ui| match modifier_rows(ty) {
                Some(l) => rows(ui, app, t, &p, l),
                None => all_rows(ui, app, t, &p, &["name", "type", "show_viewport", "show_render"]),
            });
        }
    }
    if widgets::search_text(ui.ctx()).is_empty() && app.has_op("sim.bake") {
        ui.add_space(4.0);
        if wide_button(ui, Some(Icon::Record), "Bake to Keyframes…").clicked() {
            app.open_form("sim.bake", json!({}));
        }
    }
}

// ---------------------------------------------------------------- data

const CURVE: &str = "
> Shape
  dimensions Dimensions
  resolution_u Resolution
  use_fill_caps Fill Caps
<
> Geometry
  bevel_depth Radius
  bevel_resolution Roundness
  bevel_object Cross-Section
  taper_object Taper
  extrude Extrude
  offset Offset
<
>- Start and End
  bevel_factor_start Start
  bevel_factor_end End
<";
const TEXT: &str = "
> Text
  body Text
  font Font
  bold Bold
  italic Italic
  size Size
<
> Geometry
  extrude Extrude
  bevel_depth Bevel
  bevel_resolution Bevel Roundness ?bevel_depth
<
> Paragraph
  align_x Alignment
  align_y Vertical
  width Wrap Width
  space_character Letter Spacing
  space_line Line Spacing
<";
const LIGHT: &str = "
> Light
  type Type
  color Color
  use_temperature Use Temperature
  temperature Temperature ?use_temperature
  energy Power ?type=POINT|SPOT|AREA
  energy Strength ?type=SUN
  shadow_soft_size Radius ?type=POINT|SPOT
  angle Angle ?type=SUN
  shape Shape ?type=AREA
  size Size ?type=AREA
  size_y Size Y ?shape=RECTANGLE|ELLIPSE
<
> Spot Shape ?type=SPOT
  spot_size Cone
  spot_blend Blend
<
>- Influence
  use_shadow Shadow
  diffuse_factor Diffuse
  specular_factor Glossy
<";
fn camera(ui: &mut Ui, app: &mut App, object: &str, t: Target) {
    rows(ui, app, t, "", "
        > Lens
          type Type
          lens Focal Length ?type=PERSP
          ortho_scale Orthographic Scale ?type=ORTHO
          shift_x Shift X
          shift_y Shift Y
          clip_start Clip Start
          clip_end Clip End
        <
        > Depth of Field [dof.use_dof]
          dof.focus_object Focus On
          dof.focus_distance Distance ?!dof.focus_object
          dof.aperture_fstop F-Stop
          >- Bokeh
            dof.aperture_blades Blades
            dof.aperture_rotation Rotation
            dof.aperture_ratio Ratio
          <
        <
        >- Sensor
          sensor_fit Sensor Fit
          sensor_width Width
          sensor_height Height ?sensor_fit=VERTICAL
        <");
    if widgets::search_text(ui.ctx()).is_empty() && app.session.doc.scene.camera.as_deref() != Some(object) && wide_button(ui, Some(Icon::Camera), "Make Active Camera").clicked() {
        app.run("camera.active", json!({ "camera": object }));
    }
}
fn mesh(ui: &mut Ui, app: &mut App, t: Target, data: &str, o: &Object) {
    let Some(m) = app.session.doc.meshes.get(data).cloned() else { return };
    let mt = Target { kind: Kind::Mesh, name: data };
    if m.primitive.is_some() {
        section(ui, "Shape", true, |ui| {
            all_rows(ui, app, mt, "primitive.", &["shape"]);
            note(ui, "Editing the mesh turns it into plain polygons.");
        });
    }
    let searching = !widgets::search_text(ui.ctx()).is_empty();
    section(ui, "Vertex Groups", !m.vertex_groups.is_empty(), |ui| {
        if searching {
            return;
        }
        let id = Id::unique(("genga-vgroup", app.area));
        let at = ui.data(|d| d.get_temp::<usize>(id)).unwrap_or(0).min(m.vertex_groups.len().saturating_sub(1));
        let items: Vec<_> = m.vertex_groups.iter().map(|g| (Some(Icon::VertexGroup), g.clone())).collect();
        let e = list(ui, "vgroups", "Vertex Group", &items, (!items.is_empty()).then_some(at), false, true, |_, _, _| {});
        if let Some(i) = e.pick {
            ui.data_mut(|d| d.insert_temp(id, i));
        }
        let data = data.to_string();
        if e.add {
            app.edit("Add Vertex Group", |d| {
                if let Ok(m) = d.mesh_mut(&data) {
                    let n = genga_core::unique_name("Group", |x| m.vertex_groups.iter().any(|g| g == x));
                    m.vertex_groups.push(n);
                }
            });
            app.finish_edit();
        } else if e.remove && app.has_op("mesh.group") {
            app.run("mesh.group", json!({ "object": t.name, "name": items[at].1, "action": "remove" }));
        } else if let Some((i, n)) = e.rename {
            app.edit("Rename Vertex Group", |d| {
                if let Ok(m) = d.mesh_mut(&data) {
                    m.vertex_groups[i] = n;
                }
            });
            app.finish_edit();
        }
    });
    section(ui, "Shape Keys", !m.shape_keys.is_empty(), |ui| {
        if m.shape_keys.is_empty() && !searching {
            note(ui, "Shape keys morph the mesh between forms, for faces and expressions.");
        }
        for k in &m.shape_keys {
            widgets::prop_with(ui, app, t, &format!("shape_keys[{}]", quote(&k.name)), &k.name, &meta::Spec::parse("0..1 ~0..1", ""));
        }
        if !searching && app.has_op("mesh.shape_key") && wide_button(ui, Some(Icon::Plus), "Add Shape Key").clicked() {
            app.run("mesh.shape_key", json!({ "object": t.name, "name": "Key" }));
        }
    });
    for (title, icon, names, active, what) in [
        ("UV Maps", Icon::Uv, m.uv_maps.iter().map(|u| u.name.clone()).collect::<Vec<_>>(), m.active_uv, 0),
        ("Color Attributes", Icon::Paint, m.colors.iter().map(|c| c.name.clone()).collect(), m.active_color, 1),
    ] {
        section(ui, title, !names.is_empty() && what == 0, |ui| {
            if searching {
                return;
            }
            let items: Vec<_> = names.iter().map(|n| (Some(icon), n.clone())).collect();
            let e = list(ui, title, title.trim_end_matches('s'), &items, (!items.is_empty()).then_some(active), false, true, |_, _, _| {});
            let data = data.to_string();
            let label = format!("Change {title}");
            if e.pick.is_some() || e.add || e.remove || e.rename.is_some() {
                app.edit(&label, |d| {
                    let Ok(m) = d.mesh_mut(&data) else { return };
                    let corners = m.corner_verts.len();
                    if let Some(i) = e.pick {
                        *(if what == 0 { &mut m.active_uv } else { &mut m.active_color }) = i;
                    }
                    if e.add && what == 0 {
                        let name = genga_core::unique_name("UVMap", |x| m.uv_maps.iter().any(|u| u.name == x));
                        let data = m.uv_maps.get(m.active_uv).map(|u| u.data.clone()).unwrap_or_else(|| vec![Default::default(); corners].into());
                        m.uv_maps.push(genga_core::UvMap { name, data });
                        m.active_uv = m.uv_maps.len() - 1;
                    } else if e.add {
                        let name = genga_core::unique_name("Color", |x| m.colors.iter().any(|u| u.name == x));
                        m.colors.push(genga_core::ColorAttribute { name, domain: genga_core::Domain::Corner, data: vec![[1.0; 4]; corners].into() });
                        m.active_color = m.colors.len() - 1;
                    }
                    if e.remove && what == 0 {
                        m.uv_maps.remove(m.active_uv);
                        m.active_uv = m.active_uv.min(m.uv_maps.len().saturating_sub(1));
                    } else if e.remove {
                        m.colors.remove(m.active_color);
                        m.active_color = m.active_color.min(m.colors.len().saturating_sub(1));
                    }
                    if let Some((i, n)) = e.rename {
                        *(if what == 0 { &mut m.uv_maps[i].name } else { &mut m.colors[i].name }) = n;
                    }
                });
                app.finish_edit();
            }
        });
    }
    section(ui, "Size", false, |ui| {
        widgets::info_row(ui, "Vertices", &menus::count(m.positions.len()));
        widgets::info_row(ui, "Edges", &menus::count(m.edges.len()));
        widgets::info_row(ui, "Faces", &menus::count(m.face_offsets.len().saturating_sub(1)));
        widgets::info_row(ui, "Users", &app.session.doc.objects.values().filter(|x| x.data == o.data).count().to_string());
    });
}
fn armature(ui: &mut Ui, app: &mut App, t: Target, data: &str) {
    let Some(a) = app.session.doc.armatures.get(data).cloned() else { return };
    let at = Target { kind: Kind::Armature, name: data };
    let searching = !widgets::search_text(ui.ctx()).is_empty();
    section(ui, "Bones", true, |ui| {
        if searching {
            return;
        }
        let items: Vec<_> = a.bones.keys().map(|b| (Some(Icon::Bone), b.clone())).collect();
        let now = app.session.doc.selection.active_bone.clone();
        let e = list(ui, "bones", "Bone", &items, now.and_then(|b| a.bones.get_index_of(&b)), false, false, |_, _, _| {});
        if let Some(i) = e.pick {
            let b = items[i].1.clone();
            let s = &mut app.session.doc.selection;
            s.active_bone = Some(b.clone());
            s.bones = [b].into_iter().collect();
        }
        if e.add {
            app.open_form("armature.edit", json!({ "object": t.name }));
        }
        if e.remove {
            if let Some(b) = app.session.doc.selection.active_bone.clone() {
                app.run("armature.edit", json!({ "object": t.name, "remove": [b] }));
            }
        }
    });
    if !a.expressions.is_empty() {
        section(ui, "Expressions", true, |ui| expressions(ui, app, t, &a));
    }
    if !a.springs.is_empty() {
        section(ui, "Swinging Hair and Clothes", false, |ui| {
            let mut act: Option<(usize, Option<usize>)> = None;
            for (i, s) in a.springs.iter().enumerate() {
                let n = if s.name.is_empty() { format!("Chain {}", i + 1) } else { s.name.clone() };
                section_with(ui, ("spring", i), &n, None, false, |_, _| {}, |ui| {
                    rows(ui, app, at, &format!("springs[{i}]."), "stiffness Stiffness\ndrag Drag\ngravity Gravity\ngravity_dir Direction\nradius Radius");
                    for (k, c) in s.colliders.iter().enumerate() {
                        let title = if c.bone.is_empty() { format!("Collider {}", k + 1) } else { format!("Collider on {}", c.bone) };
                        section_with(ui, ("spring-collider", i, k), &title, None, false, |ui, r| {
                            let x = Rect::from_min_max(pos2(r.right() - 20.0, r.top() + 2.0), pos2(r.right(), r.bottom() - 2.0));
                            if fields::icon_at(ui, Id::unique(("spring-collider-x", i, k)), x, Icon::Close, "Remove Collider", false).clicked() {
                                act = Some((i, Some(k)));
                            }
                        }, |ui| {
                            let path = format!("springs[{i}].colliders[{k}].");
                            rows(ui, app, at, &path, "bone Bone\noffset Offset\ntail Tail\nradius Radius");
                        });
                    }
                    if wide_button(ui, Some(Icon::Plus), "Add Collider").on_hover_text("A ball or capsule on a bone that hair and clothes cannot enter").clicked() {
                        act = Some((i, None));
                    }
                });
            }
            if let Some((i, k)) = act {
                let head = a.humanoid.get("head").cloned().or_else(|| a.bones.keys().next().cloned()).unwrap_or_default();
                let name = at.name.to_string();
                app.edit(if k.is_some() { "Remove Collider" } else { "Add Collider" }, |d| {
                    if let Some(s) = d.armature_mut(&name).ok().and_then(|a| a.springs.get_mut(i)) {
                        match k {
                            Some(k) => drop(s.colliders.remove(k)),
                            None => s.colliders.push(genga_core::SpringCollider { bone: head, radius: 0.1, ..Default::default() }),
                        }
                    }
                });
                app.finish_edit();
            }
        });
    }
    if !a.humanoid.is_empty() {
        section(ui, "Human Bones", false, |ui| {
            for (k, b) in &a.humanoid {
                widgets::info_row(ui, k, b);
            }
        });
    }
}
/// Sliders for faces of anime characters: each sets the shape keys the expression is made of.
fn expressions(ui: &mut Ui, app: &mut App, t: Target, a: &genga_core::Armature) {
    for (name, e) in &a.expressions {
        if !widgets::found(ui, name, "expression") {
            continue;
        }
        // the value shown is that of its strongest shape key
        let now = e.shape_keys.iter().filter(|b| b.weight > 0.0).map(|b| {
            let v = app.session.doc.objects.get(&b.object).and_then(|o| o.shape_keys.get(&b.shape_key)).copied().unwrap_or(0.0);
            v / b.weight
        }).fold(0.0f32, f32::max);
        let spec = meta::Spec::parse("0..1 ~0..1", "");
        let id = Id::unique(("expression", app.area, t.name, name));
        let r = widgets::row(ui, name, |ui, r| fields::number(ui, id, r, now as f64, &fields::Number::new(name, &spec)));
        if let Some(v) = r.value {
            let v = if e.is_binary { v.round() } else { v } as f32;
            app.edit(&format!("Expression {name}"), |d| {
                for b in &e.shape_keys {
                    if let Ok(o) = d.object_mut(&b.object) {
                        o.shape_keys.insert(b.shape_key.clone(), v * b.weight);
                    }
                }
            });
        }
    }
}
fn bone(ui: &mut Ui, app: &mut App, t: Target, o: &Object) {
    let Some(b) = app.session.doc.selection.active_bone.clone() else {
        return note(ui, "Choose a bone in the 3D view (pose mode), the outliner or the list in the data tab.");
    };
    let ObjectData::Armature(a) = &o.data else { return };
    // a bone at rest has no entry of its own yet: ask the value, not the JSON
    let turn = match o.pose.bones.get(&b).map(|p| p.rotation_mode).unwrap_or(genga_core::PoseBone::default().rotation_mode) {
        genga_core::RotationMode::Quaternion => "rotation_quaternion",
        genga_core::RotationMode::AxisAngle => "rotation_axis_angle",
        _ => "rotation_euler",
    };
    rows(ui, app, t, &format!("pose.bones[{}].", quote(&b)), &format!("
        > Pose
          location Location
          {turn} Rotation
          rotation_mode Mode
          scale Scale
        <"));
    rows(ui, app, Target { kind: Kind::Armature, name: a }, &format!("bones[{}].", quote(&b)), "
        > Bone at Rest
          head Head
          tail Tail
          roll Roll
          parent Parent
          use_connect Connected
          use_deform Deform
          hide Hide
        <");
}

// ---------------------------------------------------------------- material

fn material(ui: &mut Ui, app: &mut App, t: Target, o: &Object) {
    let id = Id::unique(("genga-slot", app.area, t.name));
    let own: Vec<Option<String>> = match &o.data {
        ObjectData::Mesh(m) => app.session.doc.meshes.get(m).map(|m| m.materials.clone()),
        ObjectData::Curve(c) => app.session.doc.curves.get(c).map(|c| c.materials.clone()),
        ObjectData::Font(f) => app.session.doc.texts.get(f).map(|f| f.materials.clone()),
        _ => None,
    }.unwrap_or_default();
    let n = own.len().max(o.materials.len());
    let slots: Vec<Option<String>> = (0..n).map(|i| o.material_slot(&own, i).map(String::from)).collect();
    let at = ui.data(|d| d.get_temp::<usize>(id)).unwrap_or(0).min(n.saturating_sub(1));
    let searching = !widgets::search_text(ui.ctx()).is_empty();
    if !searching {
        let items: Vec<_> = slots.iter().map(|s| (Some(Icon::Material), s.clone().unwrap_or("Empty Slot".into()))).collect();
        let colors: Vec<Option<Color32>> = slots.iter().map(|s| s.as_ref().and_then(|s| app.session.doc.materials.get(s)).map(|m| m.preview_color()).map(|c| theme::show_color([c[0], c[1], c[2]]))).collect();
        let e = list(ui, "slots", "Material Slot", &items, (n > 0).then_some(at), true, false, |ui, i, r| {
            if let Some(c) = colors[i] {
                ui.painter().circle_filled(pos2(r.right() - 12.0, r.center().y), 6.0, c);
            }
        });
        if let Some(i) = e.pick {
            ui.data_mut(|d| d.insert_temp(id, i));
        }
        if e.add {
            app.run("material.assign", json!({ "objects": t.name, "material": Value::Null, "slot": n }));
            ui.data_mut(|d| d.insert_temp(id, n));
        }
        if e.remove || e.up || e.down {
            slot_edit(app, t.name, at, if e.remove { 0 } else if e.up { -1 } else { 1 });
            ui.data_mut(|d| d.insert_temp(id, if e.up { at - 1 } else if e.down { at + 1 } else { at }));
        }
        let now = slots.get(at).cloned().flatten();
        ui.horizontal(|ui| {
            let (_, r) = ui.allocate_space(vec2(ui.available_width() - 28.0, theme::ROW));
            if let Some(m) = pick_block(ui, app, id.with("pick"), r, Kind::Material, None, None, now.as_deref(), "Material") {
                app.run("material.assign", json!({ "objects": t.name, "material": m, "slot": at }));
            }
            let b = icon_button(ui, Icon::Plus, "New Material");
            let mut add = None;
            egui::Popup::menu(&b).show(|ui| {
                ui.set_min_width(150.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                for (l, i, p) in [("Plain", Icon::Material, json!({})), ("Anime (Toon)", Icon::Paint, json!({ "preset": "toon" }))] {
                    if menu_item(ui, Some(i), l, "").clicked() {
                        add = Some(p);
                    }
                }
                menu_line(ui);
                menu_title(ui, "Presets");
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    for p in presets() {
                        if menu_item(ui, None, &meta::title(p), "").clicked() {
                            add = Some(json!({ "preset": p, "name": meta::title(p) }));
                        }
                    }
                });
                if let (true, Some(m)) = (now.is_some(), &now) {
                    menu_line(ui);
                    if menu_item(ui, Some(Icon::Copy), "Copy of This One", "").clicked() {
                        add = Some(json!({ "copy": m }));
                    }
                }
            });
            if let Some(p) = add {
                new_material(app, t.name, at, p);
            }
        });
        if now.is_none() {
            return note(ui, "This slot has no material. Pick one or press +.");
        }
    }
    let Some(m) = slots.get(at).cloned().flatten() else { return };
    let Some(tree) = app.session.doc.materials.get(&m).map(|m| m.node_tree.clone()) else { return };
    let mt = Target { kind: Kind::Material, name: &m };
    let owner = if m == "world" { "material:world".to_string() } else { m.clone() };
    match tree.surface() {
        Some((s, node)) => {
            let title = node.def().label.clone();
            let mut to = None;
            section_with(ui, "Surface", "Surface", None, true, |_, _| {}, |ui| {
                if !searching {
                    let options: Vec<(String, String)> = genga_core::node_defs().values().filter(|d| d.category == "shader").map(|d| (d.kind.clone(), d.label.clone())).collect();
                    let e = widgets::row(ui, "Shader", |ui, r| fields::choice(ui, id.with("shader"), r, &node.kind, &options, "Shader", None));
                    to = e.value;
                }
                let _ = title;
                node_inputs(ui, app, mt, &owner, &tree, s, 0);
            });
            if let Some(k) = to {
                change_shader(app, &m, s, &k);
            }
        }
        None => note(ui, "Nothing is connected to the Material Output. Open the Shader Editor to build it."),
    }
    rows(ui, app, mt, "", "
        >- Settings
          use_backface_culling Backface Culling
          diffuse_color Viewport Color
          pass_index Pass Index
        <");
}
/// Names of the material presets.
fn presets() -> &'static [String] {
    static P: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    if let Some(p) = P.get() {
        return p;
    }
    // asked before the cell is filled: operators may run on several threads, which must not happen
    // inside an initialiser
    let r = genga_ops::Session::new().call("material.presets", json!({})).map(|r| r.result).unwrap_or_default();
    let names = match r.get("presets").unwrap_or(&r) {
        Value::Object(o) => o.keys().cloned().collect(),
        Value::Array(a) => a.iter().filter_map(|x| x.as_str().or(x["name"].as_str()).map(String::from)).collect(),
        _ => vec![],
    };
    P.get_or_init(|| names)
}
fn new_material(app: &mut App, object: &str, slot: usize, p: Value) {
    if let Some(from) = p["copy"].as_str().map(String::from) {
        let object = object.to_string();
        app.edit("Copy Material", |d| {
            let Some(m) = d.materials.get(&from).cloned() else { return };
            let n = d.add_material(&from, m);
            let _ = genga_core::props::set(d, Kind::Object, &object, &format!("materials[{slot}]"), json!(n));
        });
        app.finish_edit();
        return;
    }
    let depth = app.session.undo_depth();
    let made = app.run("material.add", p);
    let name = made.as_ref().and_then(|v| v["material"].as_str().or(v["name"].as_str())).map(String::from);
    if let Some(n) = name {
        app.run("material.assign", json!({ "objects": object, "material": n, "slot": slot }));
        app.session.squash_undo(depth, "New Material");
        app.adjust = None;
    }
}
/// Remove a slot (0) or move it (-1, 1), with the faces that use it.
fn slot_edit(app: &mut App, object: &str, at: usize, by: i32) {
    let object = object.to_string();
    app.edit("Change Material Slots", |d| {
        let Some(o) = d.objects.get(&object).cloned() else { return };
        let to = (at as i32 + by) as usize;
        let change = |v: &mut Vec<Option<String>>| {
            if by == 0 {
                if at < v.len() {
                    v.remove(at);
                }
            } else if at.max(to) < v.len() {
                v.swap(at, to);
            }
        };
        if let Ok(o) = d.object_mut(&object) {
            change(&mut o.materials);
        }
        if let ObjectData::Mesh(m) = &o.data {
            if let Ok(m) = d.mesh_mut(m) {
                change(&mut m.materials);
                let f: Vec<u32> = m.face_material.iter().map(|x| {
                    let x = *x as usize;
                    (if by == 0 { if x > at || x == at && at > 0 { x - 1 } else { x } } else if x == at { to } else if x == to { at } else { x }) as u32
                }).collect();
                m.face_material = f.into();
            }
        }
    });
    app.finish_edit();
}
/// Another shader in place of this one; inputs with the same name keep their value and links.
fn change_shader(app: &mut App, material: &str, node: &str, kind: &str) {
    let (material, node) = (material.to_string(), node.to_string());
    app.edit("Change Shader", |d| {
        let Ok(m) = d.material_mut(&material) else { return };
        let t = &mut m.node_tree;
        let (Some(old), Ok(mut new)) = (t.nodes.get(&node).cloned(), genga_core::Node::new(kind)) else { return };
        new.location = old.location;
        for (k, v) in &old.inputs {
            if let Some(s) = new.inputs.get_mut(k).filter(|s| std::mem::discriminant(*s) == std::mem::discriminant(v)) {
                *s = v.clone();
            }
        }
        let def = new.def();
        let name = genga_core::unique_name(&def.label, |k| k != node && t.nodes.contains_key(k));
        let out = def.outputs.first().map(|o| o.name.clone()).unwrap_or_default();
        t.links.retain(|l| l.to_node != node || def.input(&l.to_socket).is_some());
        for l in &mut t.links {
            if l.to_node == node {
                l.to_node = name.clone();
            }
            if l.from_node == node {
                (l.from_node, l.from_socket) = (name.clone(), out.clone());
            }
        }
        let at = t.nodes.get_index_of(&node).unwrap_or(0);
        t.nodes.shift_remove(&node);
        t.nodes.shift_insert(at.min(t.nodes.len()), name, new);
    });
    app.finish_edit();
}
