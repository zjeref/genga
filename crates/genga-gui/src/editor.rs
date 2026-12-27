//! What can be shown in an area of the window.

use crate::*;

/// One editor instance. Every area has its own, so two 3D views can look at different things.
pub trait Editor {
    /// Menus and buttons in the area's header bar, right of the editor switcher. Draw from left to
    /// right ([`widgets::menu`], [`widgets::icon_toggle`]...); what belongs to the right end goes into
    /// [`widgets::right`]. When the area is too narrow, the mouse wheel scrolls the header.
    fn header(&mut self, _ui: &mut egui::Ui, _app: &mut App) {}
    /// Everything below the header. `ui` covers the whole area.
    fn ui(&mut self, ui: &mut egui::Ui, app: &mut App);
    /// What mouse and keys do here at this moment, for the status bar.
    fn hints(&self, _app: &App) -> Vec<Hint> {
        vec![]
    }
    /// Commands with keys that only this editor has ([`keymap`] already holds Blender's usual ones;
    /// an entry with the same id replaces that one).
    fn commands(&self) -> &'static [keymap::Command] {
        &[]
    }
    /// Carry out a command of [`keymap::Run::Editor`], from a key, a menu or the search. Called right
    /// after everything is drawn. Return false for ids you do not know.
    fn command(&mut self, _id: &str, _app: &mut App) -> bool {
        false
    }
    /// True while keys and mouse belong to a running tool (G, R, S, a knife...): the window then
    /// leaves all keys to this editor.
    fn modal(&self) -> bool {
        false
    }
    /// Settings that are kept with the layout (view angle, filters...). The ready workspaces pass
    /// `{"shading": "solid" | "material" | "rendered", "camera": true}` to 3D views and
    /// `{"tab": "render"}` to the properties: take what you know, ignore the rest.
    fn save(&self) -> Value {
        Value::Null
    }
    fn load(&mut self, _saved: &Value) {}
}

/// ("G", "Move"), ("Middle mouse", "Orbit")
pub type Hint = (&'static str, String);

macro_rules! kinds {
    ($($id:ident $label:literal $make:expr;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum EditorKind { $($id),* }
        impl EditorKind {
            pub fn icon(self) -> icons::Icon {
                use icons::Icon as I;
                match self {
                    EditorKind::View3D => I::View3D,
                    EditorKind::Outliner => I::Outliner,
                    EditorKind::Properties => I::Properties,
                    EditorKind::Timeline => I::Timeline,
                    EditorKind::DopeSheet => I::DopeSheet,
                    EditorKind::Graph => I::Graph,
                    EditorKind::Nodes => I::Nodes,
                    EditorKind::Uv => I::Uv,
                    EditorKind::Image => I::Image,
                    EditorKind::Sequencer => I::Sequencer,
                    EditorKind::Python => I::Python,
                    EditorKind::Log => I::Log,
                    EditorKind::Assistant => I::Agent,
                    EditorKind::History => I::Clock,
                    EditorKind::Assets => I::Package,
                }
            }
            pub const ALL: &'static [EditorKind] = &[$(EditorKind::$id),*];
            pub fn label(self) -> &'static str {
                match self { $(EditorKind::$id => $label),* }
            }
            /// For saved layouts.
            pub fn id(self) -> &'static str {
                match self { $(EditorKind::$id => stringify!($id)),* }
            }
            pub fn from_id(id: &str) -> Option<EditorKind> {
                Self::ALL.iter().copied().find(|k| k.id() == id)
            }
            pub fn make(self) -> Box<dyn Editor> {
                match self { $(EditorKind::$id => Box::new($make)),* }
            }
        }
    };
}
kinds! {
    View3D "3D Viewport" viewport::Viewport::default();
    Outliner "Outliner" editors::outliner::Outliner::default();
    Properties "Properties" editors::properties::Properties::default();
    Timeline "Timeline" editors::timeline::Timeline::default();
    DopeSheet "Dope Sheet" editors::dope::DopeSheet::default();
    Graph "Graph Editor" editors::graph::GraphEditor::default();
    Nodes "Shader Editor" editors::nodes::NodeEditor::default();
    Uv "UV Editor" editors::uv::UvEditor::default();
    Image "Image Viewer" editors::image::ImageEditor::default();
    Sequencer "Video Sequencer" editors::sequencer::Sequencer::default();
    Python "Python Console" editors::python::PythonConsole::default();
    Log "Agent & Log" editors::log::Log::default();
    Assistant "Assistant" editors::assistant::Assistant::default();
    History "History & Library" editors::history::History::default();
    Assets "Asset Maker" editors::assets::Assets::default();
}
