//! Every command of the window with its key: one table for menus, key presses, the F3 search and the
//! shortcuts window. Keys and names follow Blender's defaults.
//!
//! A command is an operator with fixed parameters, a function of the window, or something an editor does
//! itself ([`Run::Editor`]: it gets the id in [`Editor::command`]). Editors add their own through
//! [`Editor::commands`]; an entry there replaces one with the same id here.

use crate::{icons::Icon, *};
use egui::{Key, Modifiers};
use genga_core::{IndexMap, Mode};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug)]
pub struct Command {
    pub id: &'static str,
    pub label: &'static str,
    /// `"Ctrl+S, F2"`; empty = none
    pub keys: &'static str,
    /// where the keys work, and which editor carries it out
    pub ctx: Ctx,
    pub icon: Option<Icon>,
    pub run: Run,
}
#[derive(Clone, Copy, Debug)]
pub enum Run {
    App(fn(&mut App)),
    /// operator and its parameters as JSON
    Op(&'static str, &'static str),
    /// ask for the parameters first
    Form(&'static str, &'static str),
    /// [`Editor::command`] of the area the command belongs to
    Editor,
}
/// Where a key works. The first match wins, from the most special to `Window`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ctx {
    Window,
    View3D,
    /// 3D view, by mode
    Object,
    Edit,
    Pose,
    Sculpt,
    Paint,
    Outliner,
    Properties,
    /// timeline, dope sheet, graph editor, sequencer
    Anim,
    Timeline,
    Dope,
    Graph,
    Nodes,
    Uv,
    Image,
    Sequencer,
    Python,
    Log,
}
impl Ctx {
    pub fn label(self) -> &'static str {
        match self {
            Ctx::Window => "Everywhere",
            Ctx::View3D => "3D Viewport",
            Ctx::Object => "Object Mode",
            Ctx::Edit => "Edit Mode",
            Ctx::Pose => "Pose Mode",
            Ctx::Sculpt => "Sculpt Mode",
            Ctx::Paint => "Paint Modes",
            Ctx::Outliner => "Outliner",
            Ctx::Properties => "Properties",
            Ctx::Anim => "Animation Editors",
            Ctx::Timeline => "Timeline",
            Ctx::Dope => "Dope Sheet",
            Ctx::Graph => "Graph Editor",
            Ctx::Nodes => "Shader Editor",
            Ctx::Uv => "UV Editor",
            Ctx::Image => "Image Viewer",
            Ctx::Sequencer => "Video Sequencer",
            Ctx::Python => "Python Console",
            Ctx::Log => "Agent & Log",
        }
    }
    /// The editors a context belongs to.
    pub fn editors(self) -> &'static [EditorKind] {
        use EditorKind::*;
        match self {
            Ctx::Window => &[],
            Ctx::View3D | Ctx::Object | Ctx::Edit | Ctx::Pose | Ctx::Sculpt | Ctx::Paint => &[View3D],
            Ctx::Outliner => &[Outliner],
            Ctx::Properties => &[Properties],
            Ctx::Anim => &[Timeline, DopeSheet, Graph, Sequencer],
            Ctx::Timeline => &[Timeline],
            Ctx::Dope => &[DopeSheet],
            Ctx::Graph => &[Graph],
            Ctx::Nodes => &[Nodes],
            Ctx::Uv => &[Uv],
            Ctx::Image => &[Image],
            Ctx::Sequencer => &[Sequencer],
            Ctx::Python => &[Python],
            Ctx::Log => &[Log],
        }
    }
    /// Contexts for an area, the most special first; `Window` is always last.
    pub fn of(kind: EditorKind, mode: Mode) -> Vec<Ctx> {
        use EditorKind::*;
        match kind {
            View3D => vec![
                match mode {
                    Mode::Object => Ctx::Object,
                    Mode::Edit => Ctx::Edit,
                    Mode::Pose => Ctx::Pose,
                    Mode::Sculpt => Ctx::Sculpt,
                    Mode::VertexPaint | Mode::WeightPaint => Ctx::Paint,
                },
                Ctx::View3D,
                Ctx::Window,
            ],
            Outliner => vec![Ctx::Outliner, Ctx::Window],
            Properties => vec![Ctx::Properties, Ctx::Window],
            Timeline => vec![Ctx::Timeline, Ctx::Anim, Ctx::Window],
            DopeSheet => vec![Ctx::Dope, Ctx::Anim, Ctx::Window],
            Graph => vec![Ctx::Graph, Ctx::Anim, Ctx::Window],
            Sequencer => vec![Ctx::Sequencer, Ctx::Anim, Ctx::Window],
            Nodes => vec![Ctx::Nodes, Ctx::Window],
            Uv => vec![Ctx::Uv, Ctx::Window],
            Image => vec![Ctx::Image, Ctx::Window],
            Python => vec![Ctx::Python, Ctx::Window],
            Log => vec![Ctx::Log, Ctx::Window],
            Assistant | History | Assets => vec![Ctx::Window],
        }
    }
}

pub const fn cmd(ctx: Ctx, id: &'static str, label: &'static str, keys: &'static str, run: Run) -> Command {
    Command { id, label, keys, ctx, icon: None, run }
}
pub const fn icon(ctx: Ctx, icon: Icon, id: &'static str, label: &'static str, keys: &'static str, run: Run) -> Command {
    Command { id, label, keys, ctx, icon: Some(icon), run }
}

use self::{Ctx as C, Run::{App as Do, Editor as Ed, Form, Op}};

const TABLE: &[Command] = &[
    // ---- file
    icon(C::Window, Icon::FileNew, "file.new", "New", "Ctrl+N", Do(|a| a.new_file("general"))),
    cmd(C::Window, "file.new_empty", "New Empty File", "", Do(|a| a.new_file("empty"))),
    icon(C::Window, Icon::Folder, "file.open", "Open…", "Ctrl+O, F1", Do(|a| a.open_dialog(dialogs::FileFor::Open))),
    cmd(C::Window, "file.recent", "Open Recent…", "Ctrl+Shift+O", Do(|a| a.search("recent"))),
    cmd(C::Window, "file.revert", "Revert", "", Do(App::revert)),
    icon(C::Window, Icon::Save, "file.save", "Save", "Ctrl+S, Ctrl+W", Do(App::save)),
    cmd(C::Window, "file.save_as", "Save As…", "Ctrl+Shift+S", Do(|a| a.open_dialog(dialogs::FileFor::SaveAs))),
    cmd(C::Window, "file.save_copy", "Save Copy…", "", Do(|a| a.open_dialog(dialogs::FileFor::SaveCopy))),
    cmd(C::Window, "file.append", "Append…", "", Do(|a| a.open_dialog(dialogs::FileFor::Append))),
    icon(C::Window, Icon::Import, "file.import", "Import…", "", Do(|a| a.open_dialog(dialogs::FileFor::Import))),
    icon(C::Window, Icon::Export, "file.export", "Export…", "", Do(|a| a.open_dialog(dialogs::FileFor::Export))),
    icon(C::Window, Icon::Package, "file.pack", "Pack Pictures and Sounds", "", Op("file.pack", "{}")),
    icon(C::Window, Icon::Trash, "file.purge", "Remove Unused Data", "", Op("file.purge", "{}")),
    cmd(C::Window, "app.quit", "Quit", "Ctrl+Q", Do(App::quit)),
    // ---- edit
    icon(C::Window, Icon::Undo, "edit.undo", "Undo", "Ctrl+Z", Do(App::undo)),
    icon(C::Window, Icon::Redo, "edit.redo", "Redo", "Ctrl+Shift+Z, Ctrl+Y", Do(App::redo)),
    cmd(C::Window, "edit.history", "Undo History…", "Ctrl+Alt+Z", Do(|a| a.search("history"))),
    cmd(C::Window, "edit.adjust_last", "Adjust Last Operation…", "F9", Do(App::adjust_last)),
    cmd(C::Window, "edit.repeat_last", "Repeat Last", "Shift+R", Do(App::repeat_last)),
    icon(C::Window, Icon::Search, "app.search", "Search…", "F3", Do(|a| a.search(""))),
    icon(C::Window, Icon::Rename, "object.rename", "Rename Active Object…", "F2", Do(App::rename_dialog)),
    icon(C::Window, Icon::Gear, "app.preferences", "Preferences…", "Ctrl+Comma", Do(|a| a.dialog = Some(dialogs::Dialog::Preferences(Default::default())))),
    // ---- render
    icon(C::Window, Icon::RenderOn, "render.image", "Render Image", "F12", Do(App::render_image)),
    icon(C::Window, Icon::Film, "render.animation", "Render Animation", "Ctrl+F12", Do(App::render_film)),
    icon(C::Window, Icon::Image, "render.view", "View Render", "F11", Do(App::view_render)),
    cmd(C::Window, "render.cancel", "Stop Rendering", "", Do(App::cancel_jobs)),
    icon(C::Window, Icon::Folder, "render.open_folder", "Open Output Folder", "", Do(App::open_output_folder)),
    // ---- window
    icon(C::Window, Icon::Maximize, "screen.maximize", "Maximize Area", "Ctrl+Space, Ctrl+Up", Do(|a| a.layout.toggle_maximize())),
    cmd(C::Window, "screen.fullscreen", "Full Screen", "Alt+F11", Do(App::toggle_fullscreen)),
    cmd(C::Window, "screen.next_workspace", "Next Workspace", "Ctrl+PageDown", Do(|a| a.layout.step_workspace(1))),
    cmd(C::Window, "screen.previous_workspace", "Previous Workspace", "Ctrl+PageUp", Do(|a| a.layout.step_workspace(-1))),
    cmd(C::Window, "screen.reset", "Reset Layout", "", Do(|a| a.layout.reset())),
    cmd(C::Window, "screen.bigger", "Larger Interface", "Ctrl+Equals, Ctrl+Plus", Do(|a| a.set_scale(a.prefs.scale + 0.1))),
    cmd(C::Window, "screen.smaller", "Smaller Interface", "Ctrl+Minus", Do(|a| a.set_scale(a.prefs.scale - 0.1))),
    cmd(C::Window, "screen.normal", "Normal Interface Size", "Ctrl+0", Do(|a| a.set_scale(1.0))),
    // ---- help
    icon(C::Window, Icon::Help, "help.shortcuts", "Keyboard Shortcuts", "Ctrl+F1", Do(|a| a.dialog = Some(dialogs::Dialog::Shortcuts(Default::default())))),
    icon(C::Window, Icon::Agent, "help.agent", "Connect an AI Agent…", "", Do(|a| a.dialog = Some(dialogs::Dialog::Agent))),
    icon(C::Window, Icon::Info, "help.about", concat!("About ", product!()), "", Do(|a| a.dialog = Some(dialogs::Dialog::About))),
    // ---- playback
    icon(C::Window, Icon::Play, "anim.play", "Play", "Space", Do(|a| a.play(a.playing.is_none()))),
    icon(C::Window, Icon::PlayBack, "anim.play_reverse", "Play Backwards", "Ctrl+Shift+Space", Do(App::play_reverse)),
    icon(C::Window, Icon::First, "anim.first", "Jump to Start", "Shift+Left", Do(|a| a.jump(app::Jump::First))),
    icon(C::Window, Icon::Last, "anim.last", "Jump to End", "Shift+Right", Do(|a| a.jump(app::Jump::Last))),
    cmd(C::Window, "anim.previous_frame", "Previous Frame", "Left", Do(|a| a.jump(app::Jump::Frame(-1)))),
    cmd(C::Window, "anim.next_frame", "Next Frame", "Right", Do(|a| a.jump(app::Jump::Frame(1)))),
    icon(C::Window, Icon::PrevKey, "anim.previous_key", "Previous Keyframe", "Down", Do(|a| a.jump(app::Jump::Key(-1)))),
    icon(C::Window, Icon::NextKey, "anim.next_key", "Next Keyframe", "Up", Do(|a| a.jump(app::Jump::Key(1)))),
    icon(C::Window, Icon::Marker, "marker.add", "Add Marker", "", Do(App::add_marker)),
    icon(C::Anim, Icon::Marker, "marker.add_here", "Add Marker", "M", Do(App::add_marker)),
    cmd(C::Anim, "marker.bind_camera", "Bind Camera to Marker", "Ctrl+B", Do(App::bind_camera)),
    // ---- 3D view: looking
    cmd(C::View3D, "view3d.toolbar", "Toolbar", "T", Ed),
    cmd(C::View3D, "view3d.sidebar", "Sidebar", "N", Ed),
    icon(C::View3D, Icon::Home, "view3d.frame_all", "Frame All", "Home", Ed),
    cmd(C::View3D, "view3d.frame_selected", "Frame Selected", "Period", Ed),
    icon(C::View3D, Icon::Camera, "view3d.camera", "Camera View", "0", Ed),
    cmd(C::View3D, "view3d.camera_to_view", "Align Camera to View", "Ctrl+Alt+0", Ed),
    cmd(C::View3D, "view3d.front", "Front", "1", Ed),
    cmd(C::View3D, "view3d.back", "Back", "Ctrl+1", Ed),
    cmd(C::View3D, "view3d.right", "Right", "3", Ed),
    cmd(C::View3D, "view3d.left", "Left", "Ctrl+3", Ed),
    cmd(C::View3D, "view3d.top", "Top", "7", Ed),
    cmd(C::View3D, "view3d.bottom", "Bottom", "Ctrl+7", Ed),
    cmd(C::View3D, "view3d.opposite", "Opposite Side", "9", Ed),
    cmd(C::View3D, "view3d.perspective", "Perspective/Orthographic", "5", Ed),
    cmd(C::View3D, "view3d.orbit_left", "Orbit Left", "4", Ed),
    cmd(C::View3D, "view3d.orbit_right", "Orbit Right", "6", Ed),
    cmd(C::View3D, "view3d.orbit_up", "Orbit Up", "8", Ed),
    cmd(C::View3D, "view3d.orbit_down", "Orbit Down", "2", Ed),
    cmd(C::View3D, "view3d.view_pie", "View Menu", "Backtick", Ed),
    cmd(C::View3D, "view3d.fly", "Fly", "Shift+Backtick", Ed),
    cmd(C::View3D, "view3d.quad", "Quad View", "Ctrl+Alt+Q", Ed),
    cmd(C::View3D, "view3d.local", "Local View", "Slash", Ed),
    cmd(C::View3D, "view3d.shading_pie", "Shading Menu", "Z", Ed),
    icon(C::View3D, Icon::Wire, "view3d.wireframe", "Wireframe", "Shift+Z", Ed),
    icon(C::View3D, Icon::XRay, "view3d.xray", "X-Ray", "Alt+Z", Ed),
    icon(C::View3D, Icon::Overlay, "view3d.overlays", "Overlays", "Shift+Alt+Z", Ed),
    cmd(C::View3D, "view3d.mode_pie", "Mode Menu", "Ctrl+Tab", Ed),
    cmd(C::View3D, "view3d.cursor_pie", "Snap Menu", "Shift+S", Ed),
    icon(C::View3D, Icon::Cursor, "view3d.cursor_reset", "Reset Cursor and View All", "Shift+C", Ed),
    cmd(C::View3D, "view3d.pivot_pie", "Pivot Menu", "Shift+Period", Ed),
    cmd(C::View3D, "view3d.orientation_pie", "Orientation Menu", "Comma", Ed),
    icon(C::View3D, Icon::Snap, "view3d.snap", "Snapping", "Shift+Tab", Ed),
    icon(C::View3D, Icon::Proportional, "view3d.proportional", "Proportional Editing", "O", Ed),
    cmd(C::View3D, "view3d.falloff_pie", "Falloff Menu", "Shift+O", Ed),
    // ---- 3D view: in all modes
    icon(C::View3D, Icon::Move, "view3d.move", "Move", "G", Ed),
    icon(C::View3D, Icon::Rotate, "view3d.rotate", "Rotate", "R", Ed),
    icon(C::View3D, Icon::Scale, "view3d.scale", "Scale", "S", Ed),
    cmd(C::View3D, "view3d.select_all", "Select All", "A", Ed),
    cmd(C::View3D, "view3d.select_none", "Select None", "Alt+A", Ed),
    cmd(C::View3D, "view3d.select_invert", "Invert Selection", "Ctrl+I", Ed),
    icon(C::View3D, Icon::SelectBox, "view3d.select_box", "Box Select", "B", Ed),
    icon(C::View3D, Icon::SelectCircle, "view3d.select_circle", "Circle Select", "C", Ed),
    icon(C::View3D, Icon::SelectLasso, "view3d.select_lasso", "Lasso Select", "", Ed),
    cmd(C::View3D, "view3d.add_menu", "Add Menu", "Shift+A", Ed),
    cmd(C::View3D, "view3d.context_menu", "Context Menu", "W", Ed),
    icon(C::View3D, Icon::Measure, "view3d.measure", "Measure", "", Ed),
    // ---- object mode
    icon(C::Object, Icon::Key, "anim.key_menu", "Insert Keyframe", "I", Do(|a| a.key_transforms(false))),
    icon(C::Object, Icon::KeyOff, "anim.unkey_menu", "Delete Keyframes", "Alt+I", Do(|a| a.key_transforms(true))),
    icon(C::Object, Icon::Copy, "object.duplicate", "Duplicate Objects", "Shift+D", Ed),
    icon(C::Object, Icon::Copy, "object.duplicate_linked", "Duplicate Linked", "Alt+D", Ed),
    icon(C::Object, Icon::Trash, "object.delete", "Delete", "X, Delete", Op("object.delete", "{}")),
    cmd(C::Object, "object.edit_mode", "Edit Mode", "Tab", Ed),
    cmd(C::Object, "object.join", "Join", "Ctrl+J", Op("object.join", "{}")),
    cmd(C::Object, "object.parent_menu", "Parent…", "Ctrl+P", Ed),
    cmd(C::Object, "object.unparent", "Clear Parent", "Alt+P", Op("object.unparent", "{}")),
    cmd(C::Object, "object.apply_menu", "Apply…", "Ctrl+A", Ed),
    icon(C::Object, Icon::Collection, "object.collection_menu", "Move to Collection…", "M", Ed),
    icon(C::Object, Icon::EyeOff, "object.hide", "Hide Selected", "H", Op("object.hide", "{}")),
    cmd(C::Object, "object.hide_others", "Hide Others", "Shift+H", Ed),
    icon(C::Object, Icon::Eye, "object.show", "Show Hidden Objects", "Alt+H", Op("object.hide", r#"{"objects": "*", "hide": false}"#)),
    cmd(C::Object, "object.link_menu", "Link/Transfer Data…", "Ctrl+L", Ed),
    cmd(C::Object, "object.clear_location", "Clear Location", "Alt+G", Op("object.transform", r#"{"location": [0, 0, 0]}"#)),
    cmd(C::Object, "object.clear_rotation", "Clear Rotation", "Alt+R", Op("object.transform", r#"{"rotation": [0, 0, 0]}"#)),
    cmd(C::Object, "object.clear_scale", "Clear Scale", "Alt+S", Op("object.transform", r#"{"scale": [1, 1, 1]}"#)),
    cmd(C::Object, "object.select_grouped", "Select Grouped…", "Shift+G", Ed),
    cmd(C::Object, "object.select_linked", "Select Linked…", "Shift+L", Ed),
    cmd(C::Object, "object.select_children", "Select Children", "Shift+BracketRight", Op("object.select", r#"{"action": "add", "children": true}"#)),
    cmd(C::Object, "object.shade_smooth", "Shade Smooth", "", Op("object.shade", r#"{"smooth": true}"#)),
    cmd(C::Object, "object.shade_flat", "Shade Flat", "", Op("object.shade", r#"{"smooth": false}"#)),
    cmd(C::Object, "object.shade_auto", "Shade Smooth by Angle", "", Op("object.shade", r#"{"smooth": true, "angle": 30}"#)),
    cmd(C::Object, "object.origin_geometry", "Origin to Geometry", "", Op("object.origin", r#"{"to": "center"}"#)),
    cmd(C::Object, "object.origin_cursor", "Origin to 3D Cursor", "", Op("object.origin", r#"{"to": "cursor"}"#)),
    cmd(C::Object, "object.mirror", "Mirror…", "Ctrl+M", Form("object.mirror", "{}")),
    icon(C::Object, Icon::Subsurf, "object.subdivision", "Add Subdivision", "Ctrl+2", Op("modifier.add", r#"{"type": "SUBSURF", "settings": {"levels": 2}}"#)),
    cmd(C::Object, "place.drop", "Drop to Ground", "End", Op("place.drop", "{}")),
    // ---- edit mode
    cmd(C::Edit, "mesh.object_mode", "Object Mode", "Tab", Ed),
    icon(C::Edit, Icon::Vertex, "mesh.mode_vertex", "Vertices", "1", Ed),
    icon(C::Edit, Icon::Edge, "mesh.mode_edge", "Edges", "2", Ed),
    icon(C::Edit, Icon::Face, "mesh.mode_face", "Faces", "3", Ed),
    icon(C::Edit, Icon::Extrude, "mesh.extrude", "Extrude", "E", Ed),
    cmd(C::Edit, "mesh.extrude_menu", "Extrude Menu", "Alt+E", Ed),
    icon(C::Edit, Icon::Inset, "mesh.inset", "Inset Faces", "I", Ed),
    icon(C::Edit, Icon::Bevel, "mesh.bevel", "Bevel", "Ctrl+B", Ed),
    cmd(C::Edit, "mesh.bevel_vertices", "Bevel Vertices", "Ctrl+Shift+B", Ed),
    icon(C::Edit, Icon::LoopCut, "mesh.loop_cut", "Loop Cut and Slide", "Ctrl+R", Ed),
    icon(C::Edit, Icon::Knife, "mesh.knife", "Knife", "K", Ed),
    cmd(C::Edit, "mesh.rip", "Rip", "V", Ed),
    cmd(C::Edit, "mesh.fill", "Make Edge/Face", "F", Ed),
    cmd(C::Edit, "mesh.merge_menu", "Merge…", "M", Ed),
    icon(C::Edit, Icon::Trash, "mesh.delete_menu", "Delete…", "X, Delete", Ed),
    cmd(C::Edit, "mesh.dissolve", "Dissolve", "Ctrl+X", Ed),
    cmd(C::Edit, "mesh.separate_menu", "Separate…", "P", Ed),
    cmd(C::Edit, "mesh.split", "Split", "Y", Ed),
    cmd(C::Edit, "mesh.duplicate", "Duplicate", "Shift+D", Ed),
    cmd(C::Edit, "mesh.normals_outside", "Recalculate Normals", "Shift+N", Ed),
    cmd(C::Edit, "mesh.shrink_fatten", "Shrink/Fatten", "Alt+S", Ed),
    cmd(C::Edit, "mesh.crease", "Edge Crease", "Shift+E", Ed),
    cmd(C::Edit, "mesh.edge_menu", "Edge Menu", "Ctrl+E", Ed),
    cmd(C::Edit, "mesh.face_menu", "Face Menu", "Ctrl+F", Ed),
    cmd(C::Edit, "mesh.vertex_menu", "Vertex Menu", "Ctrl+V", Ed),
    icon(C::Edit, Icon::Uv, "mesh.uv_menu", "Unwrap…", "U", Ed),
    cmd(C::Edit, "mesh.select_linked", "Select Linked Under Mouse", "L", Ed),
    cmd(C::Edit, "mesh.select_linked_all", "Select Linked", "Ctrl+L", Ed),
    cmd(C::Edit, "mesh.select_more", "Select More", "Ctrl+Plus, Ctrl+Equals", Ed),
    cmd(C::Edit, "mesh.select_less", "Select Less", "Ctrl+Minus", Ed),
    cmd(C::Edit, "mesh.select_similar", "Select Similar…", "Shift+G", Ed),
    icon(C::Edit, Icon::EyeOff, "mesh.hide", "Hide", "H", Ed),
    cmd(C::Edit, "mesh.hide_others", "Hide Others", "Shift+H", Ed),
    icon(C::Edit, Icon::Eye, "mesh.show", "Show Hidden", "Alt+H", Ed),
    cmd(C::Edit, "mesh.parent_vertices", "Hook/Parent", "Ctrl+P", Ed),
    // ---- pose mode
    cmd(C::Pose, "pose.object_mode", "Object Mode", "Tab", Ed),
    icon(C::Pose, Icon::Key, "pose.key", "Insert Keyframe", "I", Ed),
    cmd(C::Pose, "pose.unkey", "Delete Keyframes", "Alt+I", Ed),
    cmd(C::Pose, "pose.clear_location", "Clear Location", "Alt+G", Ed),
    cmd(C::Pose, "pose.clear_rotation", "Clear Rotation", "Alt+R", Ed),
    cmd(C::Pose, "pose.clear_scale", "Clear Scale", "Alt+S", Ed),
    cmd(C::Pose, "pose.copy", "Copy Pose", "Ctrl+C", Ed),
    cmd(C::Pose, "pose.paste", "Paste Pose", "Ctrl+V", Ed),
    cmd(C::Pose, "pose.paste_flipped", "Paste Pose Flipped", "Ctrl+Shift+V", Ed),
    // ---- sculpt and paint
    cmd(C::Sculpt, "sculpt.object_mode", "Object Mode", "Tab", Ed),
    cmd(C::Sculpt, "sculpt.size", "Brush Size", "F", Ed),
    cmd(C::Sculpt, "sculpt.strength", "Brush Strength", "Shift+F", Ed),
    cmd(C::Sculpt, "sculpt.draw", "Draw Brush", "V", Ed),
    cmd(C::Sculpt, "sculpt.clay", "Clay Brush", "C", Ed),
    cmd(C::Sculpt, "sculpt.grab", "Grab Brush", "G", Ed),
    cmd(C::Sculpt, "sculpt.smooth", "Smooth Brush", "S", Ed),
    cmd(C::Sculpt, "sculpt.inflate", "Inflate Brush", "I", Ed),
    cmd(C::Sculpt, "sculpt.crease", "Crease Brush", "Shift+C", Ed),
    cmd(C::Sculpt, "sculpt.mask", "Mask Brush", "M", Ed),
    cmd(C::Sculpt, "sculpt.smaller", "Smaller Brush", "BracketLeft", Ed),
    cmd(C::Sculpt, "sculpt.larger", "Larger Brush", "BracketRight", Ed),
    cmd(C::Paint, "paint.object_mode", "Object Mode", "Tab", Ed),
    cmd(C::Paint, "paint.size", "Brush Size", "F", Ed),
    cmd(C::Paint, "paint.strength", "Brush Strength", "Shift+F", Ed),
    // ---- outliner
    cmd(C::Outliner, "outliner.select_all", "Select All", "A", Op("object.select", r#"{"objects": "*"}"#)),
    cmd(C::Outliner, "outliner.select_none", "Select None", "Alt+A", Op("object.select", r#"{"action": "none"}"#)),
    icon(C::Outliner, Icon::Trash, "outliner.delete", "Delete", "X, Delete", Ed),
    icon(C::Outliner, Icon::EyeOff, "outliner.hide", "Hide Selected", "H", Op("object.hide", "{}")),
    icon(C::Outliner, Icon::Eye, "outliner.show", "Show All", "Alt+H", Op("object.hide", r#"{"objects": "*", "hide": false}"#)),
    cmd(C::Outliner, "outliner.show_active", "Show Active", "Period", Ed),
    cmd(C::Outliner, "outliner.collapse", "Collapse One Level", "Minus", Ed),
    cmd(C::Outliner, "outliner.expand", "Expand One Level", "Plus, Equals", Ed),
    cmd(C::Outliner, "outliner.expand_all", "Expand All", "Shift+A", Ed),
    icon(C::Outliner, Icon::Search, "outliner.search", "Search", "Ctrl+F", Ed),
    icon(C::Outliner, Icon::Collection, "outliner.new_collection", "New Collection", "C", Ed),
    cmd(C::Outliner, "outliner.to_collection", "Move to Collection…", "M", Ed),
    icon(C::Properties, Icon::Search, "properties.search", "Search", "Ctrl+F", Ed),
    // ---- timeline
    icon(C::Timeline, Icon::Home, "timeline.frame_all", "Frame All", "Home", Ed),
    cmd(C::Timeline, "timeline.frame_selected", "Frame Selected", "Period", Ed),
    cmd(C::Timeline, "timeline.preview_range", "Set Preview Range", "P", Ed),
    cmd(C::Timeline, "timeline.clear_preview", "Clear Preview Range", "Alt+P", Ed),
    cmd(C::Timeline, "timeline.set_start", "Set Start Frame", "Ctrl+Home", Ed),
    cmd(C::Timeline, "timeline.set_end", "Set End Frame", "Ctrl+End", Ed),
    cmd(C::Timeline, "timeline.select_all", "Select All Keys", "A", Ed),
    cmd(C::Timeline, "timeline.select_none", "Select None", "Alt+A", Ed),
    cmd(C::Timeline, "timeline.move", "Move Keys", "G", Ed),
    cmd(C::Timeline, "timeline.duplicate", "Duplicate Keys", "Shift+D", Ed),
    icon(C::Timeline, Icon::Trash, "timeline.delete", "Delete Keys", "X, Delete", Ed),
    icon(C::Timeline, Icon::Key, "timeline.key", "Insert Keyframe", "I", Do(|a| a.key_transforms(false))),
    // ---- dope sheet, graph editor, sequencer
    cmd(C::Dope, "dope.frame_all", "Frame All", "Home", Ed),
    cmd(C::Dope, "dope.frame_selected", "Frame Selected", "Period", Ed),
    cmd(C::Dope, "dope.select_all", "Select All", "A", Ed),
    cmd(C::Dope, "dope.select_none", "Select None", "Alt+A", Ed),
    cmd(C::Dope, "dope.select_box", "Box Select", "B", Ed),
    cmd(C::Dope, "dope.move", "Move", "G", Ed),
    cmd(C::Dope, "dope.scale", "Scale", "S", Ed),
    cmd(C::Dope, "dope.duplicate", "Duplicate", "Shift+D", Ed),
    cmd(C::Dope, "dope.delete", "Delete", "X, Delete", Ed),
    cmd(C::Dope, "dope.interpolation", "Interpolation…", "T", Ed),
    cmd(C::Dope, "dope.handles", "Handle Type…", "V", Ed),
    cmd(C::Dope, "dope.copy", "Copy", "Ctrl+C", Ed),
    cmd(C::Dope, "dope.paste", "Paste", "Ctrl+V", Ed),
    cmd(C::Graph, "graph.frame_all", "Frame All", "Home", Ed),
    cmd(C::Graph, "graph.frame_selected", "Frame Selected", "Period", Ed),
    cmd(C::Graph, "graph.select_all", "Select All", "A", Ed),
    cmd(C::Graph, "graph.select_none", "Select None", "Alt+A", Ed),
    cmd(C::Graph, "graph.select_box", "Box Select", "B", Ed),
    cmd(C::Graph, "graph.move", "Move", "G", Ed),
    cmd(C::Graph, "graph.rotate", "Rotate", "R", Ed),
    cmd(C::Graph, "graph.scale", "Scale", "S", Ed),
    cmd(C::Graph, "graph.duplicate", "Duplicate", "Shift+D", Ed),
    cmd(C::Graph, "graph.delete", "Delete", "X, Delete", Ed),
    cmd(C::Graph, "graph.interpolation", "Interpolation…", "T", Ed),
    cmd(C::Graph, "graph.handles", "Handle Type…", "V", Ed),
    cmd(C::Graph, "graph.extrapolation", "Extrapolation…", "Shift+E", Ed),
    cmd(C::Graph, "graph.sidebar", "Sidebar", "N", Ed),
    cmd(C::Graph, "graph.copy", "Copy", "Ctrl+C", Ed),
    cmd(C::Graph, "graph.paste", "Paste", "Ctrl+V", Ed),
    cmd(C::Sequencer, "sequencer.frame_all", "Frame All", "Home", Ed),
    cmd(C::Sequencer, "sequencer.frame_selected", "Frame Selected", "Period", Ed),
    cmd(C::Sequencer, "sequencer.add_menu", "Add…", "Shift+A", Ed),
    cmd(C::Sequencer, "sequencer.select_all", "Select All", "A", Ed),
    cmd(C::Sequencer, "sequencer.select_none", "Select None", "Alt+A", Ed),
    cmd(C::Sequencer, "sequencer.select_box", "Box Select", "B", Ed),
    cmd(C::Sequencer, "sequencer.move", "Move", "G", Ed),
    cmd(C::Sequencer, "sequencer.split", "Split", "K", Ed),
    cmd(C::Sequencer, "sequencer.mute", "Mute", "H", Ed),
    cmd(C::Sequencer, "sequencer.duplicate", "Duplicate", "Shift+D", Ed),
    cmd(C::Sequencer, "sequencer.delete", "Delete", "X, Delete", Ed),
    cmd(C::Sequencer, "sequencer.sidebar", "Sidebar", "N", Ed),
    // ---- shader editor
    cmd(C::Nodes, "nodes.frame_all", "Frame All", "Home", Ed),
    cmd(C::Nodes, "nodes.frame_selected", "Frame Selected", "Period", Ed),
    cmd(C::Nodes, "nodes.add_menu", "Add Node…", "Shift+A", Ed),
    cmd(C::Nodes, "nodes.select_all", "Select All", "A", Ed),
    cmd(C::Nodes, "nodes.select_none", "Select None", "Alt+A", Ed),
    cmd(C::Nodes, "nodes.select_box", "Box Select", "B", Ed),
    cmd(C::Nodes, "nodes.move", "Move", "G", Ed),
    cmd(C::Nodes, "nodes.duplicate", "Duplicate", "Shift+D", Ed),
    cmd(C::Nodes, "nodes.delete", "Delete", "X, Delete", Ed),
    cmd(C::Nodes, "nodes.delete_reconnect", "Delete and Reconnect", "Ctrl+X", Ed),
    cmd(C::Nodes, "nodes.mute", "Mute", "M", Ed),
    cmd(C::Nodes, "nodes.collapse", "Collapse", "H", Ed),
    cmd(C::Nodes, "nodes.link", "Link Selected", "F", Ed),
    cmd(C::Nodes, "nodes.frame", "Put in Frame", "Ctrl+J", Ed),
    cmd(C::Nodes, "nodes.group", "Make Group", "Ctrl+G", Ed),
    cmd(C::Nodes, "nodes.ungroup", "Ungroup", "Ctrl+Alt+G", Ed),
    cmd(C::Nodes, "nodes.enter_group", "Enter/Leave Group", "Tab", Ed),
    cmd(C::Nodes, "nodes.sidebar", "Sidebar", "N", Ed),
    cmd(C::Nodes, "nodes.copy", "Copy", "Ctrl+C", Ed),
    cmd(C::Nodes, "nodes.paste", "Paste", "Ctrl+V", Ed),
    // ---- UV editor
    cmd(C::Uv, "uv.frame_all", "Frame All", "Home", Ed),
    cmd(C::Uv, "uv.frame_selected", "Frame Selected", "Period", Ed),
    icon(C::Uv, Icon::Vertex, "uv.mode_vertex", "Vertices", "1", Ed),
    icon(C::Uv, Icon::Edge, "uv.mode_edge", "Edges", "2", Ed),
    icon(C::Uv, Icon::Face, "uv.mode_face", "Faces", "3", Ed),
    icon(C::Uv, Icon::Group, "uv.mode_island", "Islands", "4", Ed),
    cmd(C::Uv, "uv.select_all", "Select All", "A", Ed),
    cmd(C::Uv, "uv.select_none", "Select None", "Alt+A", Ed),
    cmd(C::Uv, "uv.select_box", "Box Select", "B", Ed),
    cmd(C::Uv, "uv.select_linked", "Select Linked", "L", Ed),
    cmd(C::Uv, "uv.move", "Move", "G", Ed),
    cmd(C::Uv, "uv.rotate", "Rotate", "R", Ed),
    cmd(C::Uv, "uv.scale", "Scale", "S", Ed),
    cmd(C::Uv, "uv.unwrap_menu", "Unwrap…", "U", Ed),
    cmd(C::Uv, "uv.pin", "Pin", "P", Ed),
    cmd(C::Uv, "uv.unpin", "Unpin", "Alt+P", Ed),
    cmd(C::Uv, "uv.weld", "Weld/Align…", "Shift+W", Ed),
    cmd(C::Uv, "uv.stitch", "Stitch", "Alt+V", Ed),
    cmd(C::Uv, "uv.pack", "Pack Islands", "Ctrl+P", Ed),
    // ---- image viewer
    cmd(C::Image, "image.fit", "Fit in View", "Home", Ed),
    cmd(C::Image, "image.actual", "Actual Size", "1", Ed),
    cmd(C::Image, "image.next_slot", "Next Slot", "J", Ed),
    cmd(C::Image, "image.previous_slot", "Previous Slot", "Alt+J", Ed),
    cmd(C::Image, "image.compare", "Compare with Other Slot", "C", Ed),
    icon(C::Image, Icon::Save, "image.save", "Save Picture As…", "Shift+Alt+S", Ed),
    // ---- python and log
    cmd(C::Python, "python.run", "Run Script", "Alt+P", Ed),
    cmd(C::Python, "python.clear", "Clear Console", "Ctrl+L", Ed),
];

/// All commands by id, with the keys the user chose instead of the defaults.
pub struct Keymap {
    commands: IndexMap<&'static str, Command>,
    keys: IndexMap<&'static str, Vec<Shortcut>>,
}
pub type Shortcut = (Modifiers, Key);

impl Keymap {
    /// `changed`: command id -> keys, from the preferences.
    pub fn new(changed: &IndexMap<String, String>) -> Keymap {
        let commands = commands().clone();
        let keys = commands.values().map(|c| (c.id, parse(changed.get(c.id).map_or(c.keys, |k| k)))).collect();
        Keymap { commands, keys }
    }
    pub fn get(&self, id: &str) -> Option<&Command> {
        self.commands.get(id)
    }
    pub fn iter(&self) -> impl Iterator<Item = &Command> {
        self.commands.values()
    }
    pub fn keys(&self, id: &str) -> &[Shortcut] {
        self.keys.get(id).map_or(&[], |k| k)
    }
    /// "Ctrl+S" for menus and tooltips; empty when there is no key.
    pub fn shortcut(&self, id: &str) -> String {
        self.keys(id).first().map(|k| show(*k)).unwrap_or_default()
    }
    /// What a key press means in these contexts.
    pub fn find(&self, contexts: &[Ctx], m: Modifiers, k: Key) -> Option<&Command> {
        contexts.iter().find_map(|c| self.commands.values().find(|x| x.ctx == *c && self.keys[x.id].iter().any(|s| s.1 == k && same_mods(s.0, m))))
    }
    /// Other commands with the same key in the same place.
    pub fn conflicts(&self, id: &str) -> Vec<&Command> {
        let Some(c) = self.get(id) else { return vec![] };
        self.commands.values().filter(|o| o.id != id && o.ctx == c.ctx && self.keys(id).iter().any(|k| self.keys(o.id).contains(k))).collect()
    }
}
fn same_mods(a: Modifiers, b: Modifiers) -> bool {
    (a.ctrl || a.command, a.shift, a.alt) == (b.ctrl || b.command, b.shift, b.alt)
}

/// The table above plus what the editors add.
fn commands() -> &'static IndexMap<&'static str, Command> {
    static ALL: OnceLock<IndexMap<&'static str, Command>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut m: IndexMap<_, _> = TABLE.iter().map(|c| (c.id, *c)).collect();
        for k in EditorKind::ALL {
            m.extend(k.make().commands().iter().map(|c| (c.id, *c)));
        }
        m
    })
}

/// `"Ctrl+Shift+S, F2"` -> key combinations. Unknown names are left out.
pub fn parse(s: &str) -> Vec<Shortcut> {
    s.split(',').filter_map(|s| {
        let mut m = Modifiers::NONE;
        let mut key = None;
        for p in s.trim().split('+') {
            match p.trim() {
                "Ctrl" => m = m | Modifiers::COMMAND,
                "Shift" => m = m | Modifiers::SHIFT,
                "Alt" => m = m | Modifiers::ALT,
                "BracketLeft" => key = Some(Key::OpenBracket),
                "BracketRight" => key = Some(Key::CloseBracket),
                n => key = Key::from_name(n),
            }
        }
        Some((m, key?))
    }).collect()
}
/// Text for people: "Ctrl+Shift+S", "Alt+.".
pub fn show((m, k): Shortcut) -> String {
    let mut s = String::new();
    for (on, n) in [(m.ctrl || m.command, "Ctrl+"), (m.shift, "Shift+"), (m.alt, "Alt+")] {
        if on {
            s += n;
        }
    }
    s + match k {
        Key::Backtick => "`",
        Key::Period => ".",
        Key::Comma => ",",
        Key::Slash => "/",
        Key::Minus => "-",
        Key::Plus => "+",
        Key::Equals => "=",
        Key::OpenBracket => "[",
        Key::CloseBracket => "]",
        Key::Delete => "Del",
        Key::Escape => "Esc",
        Key::PageUp => "PgUp",
        Key::PageDown => "PgDn",
        Key::ArrowLeft => "Left",
        Key::ArrowRight => "Right",
        Key::ArrowUp => "Up",
        Key::ArrowDown => "Down",
        k => k.name(),
    }
}
/// The same in the form [`parse`] reads.
pub fn store((m, k): Shortcut) -> String {
    let mut s = String::new();
    for (on, n) in [(m.ctrl || m.command, "Ctrl+"), (m.shift, "Shift+"), (m.alt, "Alt+")] {
        if on {
            s += n;
        }
    }
    s + match k {
        Key::OpenBracket => "BracketLeft",
        Key::CloseBracket => "BracketRight",
        k => k.name(),
    }
}

impl App {
    /// Run a command by id, from a menu, a key or the search.
    pub fn command(&mut self, id: &str) {
        let Some(c) = self.keymap.get(id).copied() else {
            self.say(app::MessageKind::Error, format!("no command \"{id}\""));
            return;
        };
        match c.run {
            Run::App(f) => f(self),
            Run::Op(op, p) => drop(self.run(op, p.parse().unwrap_or(Value::Null))),
            Run::Form(op, p) => self.open_form(op, p.parse().unwrap_or(json!({}))),
            // the editors are being drawn right now: the layout hands it over afterwards
            Run::Editor => self.commands.push(c.id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keys_parse_and_do_not_clash() {
        let m = Keymap::new(&IndexMap::new());
        for c in m.iter() {
            let n = c.keys.split(',').filter(|k| !k.trim().is_empty()).count();
            assert_eq!(m.keys(c.id).len(), n, "{}: cannot read \"{}\"", c.id, c.keys);
            // frame selected is numpad ".", the pivot menu "."; egui cannot tell them apart
            let clash: Vec<_> = m.conflicts(c.id).iter().map(|c| c.id).filter(|i| !i.contains("pivot") && !c.id.contains("pivot")).collect();
            assert!(clash.is_empty(), "{} and {clash:?} share a key", c.id);
            assert_eq!(parse(&m.keys(c.id).iter().map(|k| store(*k)).collect::<Vec<_>>().join(", ")), m.keys(c.id), "{}", c.id);
        }
    }
    #[test]
    fn the_mode_decides() {
        let m = Keymap::new(&IndexMap::new());
        let at = |mode| m.find(&Ctx::of(EditorKind::View3D, mode), Modifiers::NONE, Key::Num1).unwrap().id;
        assert_eq!((at(Mode::Object), at(Mode::Edit)), ("view3d.front", "mesh.mode_vertex"));
        let save = m.find(&Ctx::of(EditorKind::Outliner, Mode::Object), Modifiers::CTRL, Key::S).unwrap();
        assert_eq!((save.id, &*m.shortcut("file.save")), ("file.save", "Ctrl+S"));
        let mut own = IndexMap::new();
        own.insert("file.save".to_string(), "F5".to_string());
        assert_eq!(Keymap::new(&own).shortcut("file.save"), "F5");
    }
    #[test]
    fn operators_in_the_table_have_valid_parameters() {
        for c in commands().values() {
            if let Run::Op(op, p) | Run::Form(op, p) = c.run {
                let p: Value = p.parse().unwrap_or_else(|e| panic!("{}: {e}", c.id));
                // operators other builders are still writing are not checked
                if let Ok(d) = genga_ops::registry().get(op) {
                    for k in p.as_object().unwrap().keys() {
                        assert!(d.params().iter().any(|x| x.0 == k), "{}: {op} has no parameter {k}", c.id);
                    }
                }
            }
        }
    }
}
