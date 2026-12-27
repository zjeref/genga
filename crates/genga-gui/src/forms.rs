//! Any operator as a form, built from the JSON schema of its parameters: for F9, for the search, and
//! for actions too rare to deserve a dialog of their own.

use crate::{calc, fields::{self, Number}, icons::Icon, meta::{self, Spec}, *};
use egui::{Id, Rect, Ui, pos2, vec2};
use genga_core::Kind;
use genga_ops::{OpDef, Session, registry};
use serde_json::Map;

pub struct Form {
    pub def: &'static OpDef,
    /// only what was given; the rest is left to the operator
    values: Map<String, Value>,
    pub error: Option<String>,
    pub open: bool,
    /// parameters that are set elsewhere
    hide: &'static str,
}
/// Operators nobody wants to adjust.
const QUIET: &[&str] = &["object.select", "object.mode", "object.hide", "object.rename", "object.delete", "data.rename", "data.remove", "scene.set", "prop.set", "prop.set_many", "camera.active", "scene.clear", "mesh.select", "marker.remove"];

impl Form {
    pub fn new(op: &str, params: Value) -> Result<Form> {
        Ok(Form { def: registry().get(op)?, values: params.as_object().cloned().unwrap_or_default(), error: None, open: true, hide: "" })
    }
    /// For the last operator of the session, if it is still the last step and has settings.
    pub fn adjust(s: &Session) -> Option<Form> {
        let (op, p) = s.last_op()?;
        let (steps, undone) = s.history();
        let last = steps.len().checked_sub(undone + 1).map(|i| steps[i]);
        if undone > 0 || last != Some(op) || QUIET.contains(&&**op) || op.starts_with("file.") {
            return None;
        }
        let mut f = Form::new(op, p.clone()).ok()?;
        f.open = false;
        (!f.def.params().is_empty()).then_some(f)
    }
    /// Leave out a parameter that the caller asks for in its own way.
    pub fn without(mut self, name: &'static str) -> Form {
        self.hide = name;
        self
    }
    /// "object.add" -> "Add Object"
    pub fn title(&self) -> String {
        op_title(self.def.name)
    }
    pub fn params(&self) -> Value {
        Value::Object(self.values.clone())
    }
    /// Required parameters that are still missing.
    pub fn missing(&self) -> Vec<&'static str> {
        self.def.params().into_iter().filter(|p| p.2 && p.0 != self.hide && !self.values.contains_key(p.0)).map(|p| p.0).collect()
    }

    /// All parameters as rows. True when a value changed and the operator can run again.
    pub fn fields(&mut self, ui: &mut Ui, app: &App) -> bool {
        let mut changed = false;
        ui.spacing_mut().item_spacing.y = 3.0;
        for (name, schema, required) in self.def.params().into_iter().filter(|p| p.0 != self.hide) {
            let old = self.values.get(name).cloned();
            if let Some(new) = field(ui, app, self.def.name, name, schema, required, old.as_ref()) {
                match new {
                    Some(v) => self.values.insert(name.into(), v),
                    None => self.values.shift_remove(name),
                };
                changed = true;
            }
        }
        if let Some(e) = &self.error {
            ui.add(egui::Label::new(egui::RichText::new(e).color(theme::ERROR)).wrap());
        }
        changed && self.missing().is_empty()
    }
}
/// "object.shade" -> "Shade Object", "file.pack" -> "Pack File"
pub fn op_title(op: &str) -> String {
    let (domain, verb) = op.split_once('.').unwrap_or(("", op));
    match domain {
        "" => meta::title(verb),
        "place" | "sim" | "edit" => meta::title(verb),
        "prop" => format!("{} Property", meta::title(verb)),
        d => format!("{} {}", meta::title(verb), meta::title(d)),
    }
}

#[derive(PartialEq, Debug)]
enum Shape {
    Bool,
    Number { whole: bool },
    Text,
    /// (value, label)
    Choice(Vec<(String, String)>),
    /// so many numbers
    Vector(usize),
    Color,
    /// names of objects
    Names,
    Json,
}
fn shape(name: &str, s: &Value) -> Shape {
    let doc = s["description"].as_str().unwrap_or("");
    let mut types = vec![];
    let mut options: Vec<(String, String)> = vec![];
    let mut nested = false;
    fn walk(s: &Value, types: &mut Vec<String>, options: &mut Vec<(String, String)>, nested: &mut bool) {
        match &s["type"] {
            Value::String(t) => types.push(t.clone()),
            Value::Array(a) => types.extend(a.iter().filter_map(|t| t.as_str()).map(String::from)),
            _ => {}
        }
        for v in s["enum"].as_array().into_iter().flatten().chain(s.get("const")) {
            if let Some(v) = v.as_str() {
                options.push((v.into(), meta::title(v)));
            }
        }
        for k in ["anyOf", "oneOf"] {
            for v in s[k].as_array().into_iter().flatten() {
                walk(v, types, options, nested);
            }
        }
        *nested |= s.get("properties").is_some() || s["items"].get("properties").is_some() || matches!(&s["items"]["type"], Value::String(t) if t == "array");
    }
    walk(s, &mut types, &mut options, &mut nested);
    let has = |t: &str| types.iter().any(|x| x == t);
    let items = &s["items"]["type"];
    if has("string") && has("array") && items == "number" {
        Shape::Color
    } else if has("string") && has("array") && items == "string" {
        Shape::Names
    } else if !options.is_empty() && !has("number") && !has("object") {
        Shape::Choice(options)
    } else if nested || has("object") {
        Shape::Json
    } else if has("boolean") && types.iter().filter(|t| *t != "null").count() == 1 {
        Shape::Bool
    } else if has("array") {
        let n = s["minItems"].as_u64().or(s["maxItems"].as_u64()).map(|n| n as usize);
        match (n, items == "number" || items == "integer") {
            (Some(n @ 1..=4), true) => Shape::Vector(n),
            (None, true) if doc.contains("[x, y, z]") || ["location", "rotation", "scale", "move", "rotate", "offset", "center", "size", "resize", "cursor"].contains(&name) => Shape::Vector(3),
            _ => Shape::Json,
        }
    } else if has("number") || has("integer") {
        if has("string") { Shape::Text } else { Shape::Number { whole: !has("number") } }
    } else if has("string") {
        Shape::Text
    } else {
        Shape::Json
    }
}
/// Optional parameters tell their default in words: "count (default 1)".
fn told_default(help: &str) -> Option<Value> {
    let w = help.split("default ").nth(1)?.split([' ', ',', ';', ')']).next()?.trim_end_matches('.');
    serde_json::from_str(w).ok().filter(|v: &Value| v.is_boolean() || v.is_number())
}
/// Units by the name: parameters of operators use degrees and metres.
fn unit(name: &str) -> Spec {
    let has = |l: &[&str]| l.iter().any(|w| name.split('_').any(|n| n == *w));
    let s = match () {
        _ if has(&["rotation", "rotate", "angle", "arc", "start", "elevation"]) => "degrees",
        _ if has(&["location", "move", "offset", "distance", "width", "gap", "radius", "spacing", "depth", "thickness", "center", "margin", "height", "cursor"]) => "m",
        _ if has(&["roughness", "metallic", "alpha", "transmission", "factor", "blend", "volume", "probability", "strength"]) => "0.. ~0..1",
        _ if has(&["lens"]) => "mm",
        _ if has(&["energy"]) => "W",
        _ if has(&["temperature"]) => "K",
        _ if name.starts_with("frame") => "fr",
        _ => "",
    };
    Spec::parse(s, "")
}
fn reference(op: &str, name: &str) -> Option<(Kind, Option<&'static str>)> {
    Some(match name {
        "material" => (Kind::Material, None),
        "image" => (Kind::Image, None),
        "action" => (Kind::Action, None),
        "camera" => (Kind::Object, Some("CAMERA")),
        "armature" => (Kind::Object, Some("ARMATURE")),
        "collection" | "source" => (Kind::Collection, None),
        "object" | "target" | "parent" | "into" | "onto" | "with" => (Kind::Object, None),
        "to" | "a" | "b" if op.starts_with("place.") => (Kind::Object, None),
        _ => return None,
    })
}

/// `Some(None)` = back to the operator's default.
fn field(ui: &mut Ui, app: &App, op: &str, name: &str, schema: &Value, required: bool, value: Option<&Value>) -> Option<Option<Value>> {
    let label = meta::title(name) + if required { " *" } else { "" };
    let help = schema["description"].as_str().unwrap_or("");
    let id = Id::unique(("form", op, name)).with(ui.scope_id());
    let kind = shape(name, schema);
    let given = value.is_some();
    let default = schema.get("default").filter(|d| !d.is_null()).cloned().or_else(|| told_default(help));
    let (l, v, _) = widgets::columns(ui, false);
    widgets::row_label(ui, l, &label, "");
    if !help.is_empty() {
        ui.interact(l, id.with("label"), egui::Sense::hover()).on_hover_text(help);
    }
    // a value that was set can be taken back
    let r = if given && !required { v.with_max_x(v.right() - 20.0) } else { v };
    let mut out = None;
    if r != v && fields::icon_at(ui, id.with("unset"), Rect::from_min_max(pos2(r.right() + 2.0, v.top()), v.max), Icon::Undo, &format!("Default {label}"), false).clicked() {
        out = Some(None);
    }
    let v = value.or(default.as_ref());
    let spec = unit(name);
    let dim = if given { None } else { Some(theme::mix(theme::FIELD, theme::PANEL, 0.5)) };
    match kind {
        Shape::Bool => {
            let on = v.and_then(|v| v.as_bool()).unwrap_or(false);
            if fields::check_at(ui, id, r, on, "", None).clicked() {
                out = Some(Some(json!(!on)));
            }
        }
        Shape::Choice(options) => {
            let now = v.and_then(|v| v.as_str()).unwrap_or("Default");
            if let Some(v) = fields::choice(ui, id, r, now, &options, &label, None).value {
                out = Some(Some(json!(v)));
            }
        }
        Shape::Number { whole } => match v.and_then(|v| v.as_f64()) {
            Some(x) => {
                if let Some(x) = fields::number(ui, id, r, x, &Number { whole, tint: dim, ..Number::new(&label, &spec) }).value {
                    out = Some(Some(if whole { json!(x.round() as i64) } else { json!(x) }));
                }
            }
            None => {
                if let Some(t) = fields::text(ui, id, r, "", &label, "Automatic").value {
                    if let Some(x) = calc::eval(&t, spec.unit) {
                        let x = x / spec.unit.scale();
                        out = Some(Some(if whole { json!(x.round() as i64) } else { json!(x) }));
                    }
                }
            }
        },
        Shape::Vector(n) => {
            let start = if name.contains("scale") || name.contains("resize") { 1.0 } else { 0.0 };
            let mut a: Vec<f64> = match v {
                Some(Value::Array(a)) => a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect(),
                Some(Value::Number(x)) => vec![x.as_f64().unwrap_or(0.0); n],
                _ => vec![start; n],
            };
            a.resize(n, start);
            let w = r.width() / n as f32;
            for i in 0..n {
                let c = Rect::from_min_size(pos2(r.left() + w * i as f32, r.top()), vec2(w - 1.0, r.height()));
                let l = format!("{label} {}", ["X", "Y", "Z", "W"][i]);
                if let Some(x) = fields::number(ui, id.with(i), c, a[i], &Number { tint: dim, round: fields::ends(i == 0, i + 1 == n), ..Number::new(&l, &spec) }).value {
                    a[i] = x;
                    out = Some(Some(json!(a)));
                }
            }
        }
        Shape::Color => {
            let c = v.and_then(|v| genga_core::color::parse_color(v).ok());
            match c {
                Some(c) => {
                    if let Some(c) = fields::color(ui, id, r, c, false, &label, None, &|| widgets::palette(&app.session.doc)).value {
                        out = Some(Some(json!([c[0], c[1], c[2]])));
                    }
                }
                None => {
                    if fields::button_at(ui, id, r, None, "Automatic", false, theme::ROUND.into()).clicked() {
                        out = Some(Some(json!([0.8, 0.8, 0.8])));
                    }
                }
            }
        }
        Shape::Names => {
            let now = match v {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", "),
                _ => String::new(),
            };
            let hint = if required { "Names, or Tree*" } else { "Selected objects" };
            if let Some(t) = fields::text(ui, id, r, &now, &label, hint).value {
                let l: Vec<&str> = t.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
                out = Some(match l[..] {
                    [] => None,
                    [one] => Some(json!(one)),
                    _ => Some(json!(l)),
                });
            }
        }
        Shape::Text => {
            let now = match v {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Null) | None => String::new(),
                Some(v) => v.to_string(),
            };
            if let Some((k, f)) = reference(op, name) {
                if let Some(v) = widgets::pick_block(ui, app, id, r, k, f, None, Some(&*now).filter(|n| !n.is_empty()), &label) {
                    out = Some(v.map(|v| json!(v)));
                }
            } else if let Some(t) = fields::text(ui, id, r, &now, &label, if required { "" } else { "Automatic" }).value {
                let t = t.trim();
                // "3" where a number or a name may stand
                let number = schema["type"].as_array().is_some_and(|a| a.iter().any(|t| t == "number" || t == "integer"));
                out = Some(if t.is_empty() { None } else if let (true, Ok(x)) = (number, t.parse::<f64>()) { Some(json!(x)) } else { Some(json!(t)) });
            }
        }
        Shape::Json => {
            let now = v.map(|v| if let Value::String(s) = v { s.clone() } else { v.to_string() }).unwrap_or_default();
            if let Some(t) = fields::text(ui, id, r, &now, &label, "JSON").value {
                let t = t.trim();
                out = Some(if t.is_empty() { None } else { Some(t.parse().unwrap_or_else(|_| json!(t))) });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_parameter_gets_a_widget() {
        let s = |op: &str, p: &str| shape(p, &registry().get(op).unwrap().schema["properties"][p]);
        assert!(matches!(s("object.add", "location"), Shape::Vector(3)));
        assert_eq!(s("object.add", "color"), Shape::Color);
        assert_eq!(s("object.delete", "objects"), Shape::Names);
        assert_eq!(s("object.duplicate", "linked"), Shape::Bool);
        assert_eq!(told_default("write the shape after modifiers (default true)"), Some(json!(true)));
        assert_eq!(told_default("copies, default 1.5."), Some(json!(1.5)));
        assert_eq!(told_default("default depends on the shape"), None);
        assert_eq!(s("object.duplicate", "count"), Shape::Number { whole: true });
        // what is left to JSON should be the exception
        let all: Vec<(String, Shape)> = registry().iter().flat_map(|d| d.params().into_iter().map(|p| (format!("{}.{}", d.name, p.0), shape(p.0, p.1))).collect::<Vec<_>>()).collect();
        let odd: Vec<_> = all.iter().filter(|p| p.1 == Shape::Json).map(|p| &*p.0).collect();
        assert!(odd.len() * 6 < all.len(), "{} of {}: {odd:?}", odd.len(), all.len());
    }
    #[test]
    fn adjusting_needs_the_last_step() {
        let mut s = Session::new();
        assert!(Form::adjust(&s).is_none());
        s.call("object.add", json!({ "type": "sphere" })).unwrap();
        assert_eq!(Form::adjust(&s).unwrap().title(), "Add Object");
        s.undo();
        assert!(Form::adjust(&s).is_none());
    }
}
