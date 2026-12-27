//! What the person at the screen sees. The window takes the wish from [`Session::window`].

use super::light_camera::{side, stage};
use crate::*;
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;

/// Where the open window should look; what is `None` stays as it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Show {
    pub frame: Option<Aabb>,
    /// from the subject to the viewer
    pub direction: Option<Vec3>,
    pub camera: Option<bool>,
    pub shading: Option<String>,
    pub workspace: Option<String>,
}
pub const SHADINGS: &[&str] = &["wireframe", "solid", "material", "rendered"];
pub const WORKSPACES: &[&str] = &["Layout", "Modeling", "Sculpting", "UV", "Shading", "Animation", "Rendering", "Film", "Scripting", "Agent"];

/// Turn the 3D view of the open window to something, so that the person at the screen sees it. The document stays as it is.
///
/// To look for yourself use genga_look.
#[derive(Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ShowThis {
    /// what should fill the view; default: everything except large grounds
    #[serde(alias = "object", alias = "target")]
    objects: Option<Names>,
    /// from where: front, back, left, right, top, bottom, three_quarter, three_quarter_left, low, high, or a vector from the object to the viewer; default: as it is
    direction: Option<Value>,
    /// true: look through the camera of the scene
    camera: Option<bool>,
    /// wireframe, solid, material or rendered
    shading: Option<String>,
    /// Layout, Modeling, Sculpting, UV, Shading, Animation, Rendering, Film, Scripting or Agent
    workspace: Option<String>,
}
fn choice(what: &str, v: Option<String>, all: &[&str]) -> Result<Option<String>> {
    v.map(|v| all.iter().find(|a| a.eq_ignore_ascii_case(&v)).map(|a| a.to_string()).ok_or_else(|| Error::not_found(what, &v, all.iter().copied()))).transpose()
}
fn show(s: &mut Session, p: ShowThis) -> Result<Value> {
    if s.window.is_none() {
        return Err(Error::invalid("no window shows this document. To see it yourself use genga_look or render.image; to show it to a person open it with `genga gui <file>` and work there (genga call --live)"));
    }
    let camera = p.camera.unwrap_or(false);
    if camera && s.doc.scene.camera_at(s.doc.scene.frame_current).is_none() {
        return Err(Error::invalid("the scene has no camera: camera.frame makes one and points it at the objects"));
    }
    let only_looks = p.objects.is_none() && p.direction.is_none() && (p.shading.is_some() || p.workspace.is_some() || p.camera.is_some());
    let (frame, names) = if camera || only_looks { (None, vec![]) } else { stage(s, p.objects.as_ref()).map(|(b, n, _)| (Some(b), n))? };
    let w = Show {
        frame,
        direction: p.direction.as_ref().map(side).transpose()?,
        camera: p.camera.or(frame.map(|_| false)),
        shading: choice("shading", p.shading, SHADINGS)?,
        workspace: choice("workspace", p.workspace, WORKSPACES)?,
    };
    s.window = Some(Some(w));
    Ok(json!({ "shown": names.iter().take(20).collect::<Vec<_>>(), "camera": camera }))
}

pub(super) fn register(r: &mut Registry) {
    r.op("view.show", show).read_only();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn asks_the_window() {
        let mut s = Session::new();
        assert!(s.call("view.show", json!({})).unwrap_err().to_string().contains("no window"));
        s.window = Some(None);
        s.call("object.add", json!({ "type": "plane", "name": "Ground", "size": 5000 })).unwrap();
        s.call("view.show", json!({ "direction": "front", "shading": "Rendered" })).unwrap();
        let w = s.window.take().unwrap().unwrap();
        assert!(w.frame.unwrap().radius() < 3.0 && w.direction == Some(vec3(0.0, -1.0, 0.0)) && w.shading.as_deref() == Some("rendered"), "{w:?}");
        s.window = Some(None);
        s.call("view.show", json!({ "workspace": "animation" })).unwrap();
        assert_eq!(s.window.take().unwrap().unwrap(), Show { workspace: Some("Animation".into()), ..Default::default() });
        s.window = Some(None);
        assert!(s.call("view.show", json!({ "shading": "toon" })).unwrap_err().to_string().contains("wireframe"));
        assert_eq!(s.undo_depth(), 1, "looking is no step");
    }
}
