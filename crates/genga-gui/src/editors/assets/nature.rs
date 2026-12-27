//! Trees, plants and rocks that grow from a few numbers (`nature.tree`, `nature.plant`, `nature.rock`): their tiles
//! on the page of ready-made things, how they grow beside the window, and the few controls that matter.

use super::*;

pub struct Kind {
    pub name: &'static str,
    /// the operator, and what it calls it
    pub op: &'static str,
    kind: &'static str,
    words: &'static str,
    picture: &'static [u8],
}
macro_rules! kinds {
    ($($name:literal $op:literal $kind:literal $words:literal),* $(,)?) => {
        &[$(Kind { name: $name, op: concat!("nature.", $op), kind: $kind, words: $words, picture: include_bytes!(concat!("nature/", $kind, ".jpg")) }),*]
    };
}
pub const KINDS: &[Kind] = kinds![
    "Oak" "tree" "oak" "leaves autumn",
    "Birch" "tree" "birch" "leaves autumn",
    "Pine" "tree" "pine" "conifer needles",
    "Spruce" "tree" "spruce" "conifer needles christmas winter",
    "Willow" "tree" "willow" "leaves water",
    "Palm" "tree" "palm" "beach desert island",
    "Dead Tree" "tree" "dead" "swamp winter",
    "Sapling" "tree" "sapling" "young small",
    "Bush" "plant" "bush" "shrub hedge leaves",
    "Fern" "plant" "fern" "forest leaves",
    "Grass" "plant" "grass" "lawn",
    "Tall Grass" "plant" "tall_grass" "",
    "Daisy" "plant" "daisy" "flower white",
    "Poppy" "plant" "poppy" "flower red",
    "Cornflower" "plant" "cornflower" "flower blue",
    "Ivy" "plant" "ivy" "wall climbing leaves",
    "Mushroom" "plant" "mushroom" "forest",
    "Wheat" "plant" "wheat" "field farm crop",
    "Boulder" "rock" "boulder" "",
    "Slab" "rock" "slab" "flat",
    "Pebbles" "rock" "pebbles" "small",
    "Stalagmite" "rock" "stalagmite" "cave",
    "Crystal" "rock" "crystal" "cave gem",
];
/// Recipes from before these: they stay in the library, but do not stand beside the better ones here.
pub const OLDER: [&str; 6] = ["Tree", "Pine Tree", "Rock", "Rocks", "Flower", "Mushroom"];

impl Kind {
    pub fn found(&self, find: &[String]) -> bool {
        let general = match self.op {
            "nature.tree" => "tree plant nature outdoor forest wood",
            "nature.plant" => "plant nature outdoor garden meadow",
            _ => "rock stone nature outdoor cave",
        };
        let t = format!("{} {general} {}", self.name, self.words).to_lowercase();
        find.iter().all(|w| t.contains(w.as_str()))
    }
    pub fn about(&self) -> String {
        format!("{} {{\"kind\": \"{}\"}}: finished for a game, each one different", self.op, self.kind)
    }
    pub fn texture(&self, ctx: &egui::Context) -> Option<TextureHandle> {
        let i = image::load_from_memory(self.picture).ok()?.to_rgba8();
        Some(ctx.load_texture(self.name, egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], i.as_raw()), egui::TextureOptions::LINEAR))
    }
    pub fn params(&self, at: Value) -> Value {
        json!({ "kind": self.kind, "name": self.name, "location": at })
    }
}

/// The call that makes an object again, if it grew: the operator and its parameters without place and name.
pub fn wish(o: &genga_core::Object) -> Option<(String, Value)> {
    let (w, rock) = match (o.props.get("nature"), o.props.get("nature_rock")) {
        (Some(w), _) => (w, false),
        (_, Some(w)) => (w, true),
        _ => return None,
    };
    let mut p = w.as_object()?.clone();
    p.retain(|_, v| !v.is_null());
    if let Some(n) = p.remove("pixels") {
        p.insert("texture".into(), n);
    }
    let kind = p.get("kind")?.as_str()?.to_string();
    let op = match () {
        _ if rock => "nature.rock",
        _ if KINDS.iter().any(|k| k.op == "nature.tree" && k.kind == kind) => "nature.tree",
        _ => "nature.plant",
    };
    match op {
        "nature.tree" => _ = p.remove("collision"),
        "nature.plant" => p.retain(|k, _| ["kind", "seed", "height", "color", "collision", "texture"].contains(&&**k)),
        _ => {}
    }
    Some((op.into(), Value::Object(p)))
}
/// A small oak is a young oak, not a scaled one: the age that goes with a height. `usual`: when it is grown up.
fn age(height: f64, usual: f64) -> f64 {
    let r = height / usual.max(0.01);
    (if r < 1.0 { (r - 0.45) / 0.55 * 0.5 } else { 0.5 + (r - 1.0) / 0.15 * 0.5 }).clamp(0.0, 1.0)
}

/// One that grows on a thread of its own.
pub struct Growing {
    pub name: String,
    op: String,
    params: Value,
    /// it takes the place of this one
    pub old: Option<String>,
    revision: u64,
    pub work: Work,
}
impl Assets {
    /// Grow a new one, or another one in the place of `old`. What was growing before stops.
    pub(super) fn grow(&mut self, app: &mut App, op: &str, mut params: Value, old: Option<String>) {
        let mut steps = vec![];
        match &old {
            Some(n) => {
                let Some(o) = app.session.doc.objects.get(n) else { return };
                let (l, r) = (o.location, o.rotation_euler);
                params["name"] = json!(n);
                params["location"] = json!([l.x, l.y, l.z]);
                params["rotation"] = json!([r.x.to_degrees(), r.y.to_degrees(), r.z.to_degrees()]);
                steps.push(("object.delete".to_string(), json!({ "objects": n, "children": true })));
            }
            None if app.untouched() => steps.push(("object.delete".to_string(), json!({ "objects": "Cube" }))),
            None => {}
        }
        steps.push((op.to_string(), params.clone()));
        let work = ask_all(app, app.session.doc.clone(), steps);
        let name = params["name"].as_str().unwrap_or("it").to_string();
        self.grows = Some(Growing { name, op: op.into(), params, old, revision: app.session.revision(), work });
    }
    /// It has grown: into the scene and on the table with it.
    pub(super) fn grown(&mut self, app: &mut App) {
        if app.editing() {
            return;
        }
        let Some((r, d)) = self.grows.as_ref().and_then(|g| g.work.poll()) else { return };
        let g = self.grows.take().unwrap();
        // one step did not work = nothing is changed
        let r = match r {
            Ok(v) if v["failed"][0].is_string() => Err(v["failed"][0].as_str().unwrap_or_default().to_string()),
            Ok(v) => Ok(v),
            Err(e) => Err(e.to_string()),
        };
        match r {
            Ok(v) if app.session.revision() == g.revision => {
                app.finish_edit();
                app.session.restore(d, &g.op);
                app.note(&g.op, g.params, "You", None);
                app.news += 1;
                let Some(o) = v["object"].as_str().map(String::from) else { return };
                match self.table.as_mut().filter(|t| g.old.is_some() && t.object == g.old) {
                    Some(t) => t.regrown(o),
                    None => {
                        let mut t = table::Table::of_scene(o);
                        t.usual = v["height"].as_f64();
                        self.put(t);
                        self.face = Face::Table;
                    }
                }
            }
            // the scene has changed meanwhile: once more there
            Ok(_) => self.grow(app, &g.op.clone(), g.params, g.old),
            Err(e) => {
                app.say(MessageKind::Error, e);
                if let Some(t) = &mut self.table {
                    t.wish = None;
                }
            }
        }
    }
}

impl table::Table {
    /// Another one stands where it stood.
    fn regrown(&mut self, object: String) {
        self.object = Some(object);
        (self.check, self.checking, self.exported, self.cured) = (None, None, None, None);
        self.tried = false;
    }
    /// It grew from numbers: the few that matter. A change makes it anew as soon as the mouse is up.
    pub(super) fn numbers(&mut self, ui: &mut Ui, app: &App) {
        let growing = self.growing;
        let now = app.session.revision();
        if !self.changed && growing.is_none() && self.wish.as_ref().is_none_or(|w| w.0 != now) {
            let made = self.object.as_ref().and_then(|o| wish(app.session.doc.objects.get(o)?));
            self.wish = made.map(|(op, p)| (now, op, p));
        }
        let tall = self.stage.size().0.z as f64;
        let k = if tall < 1.0 { 1000.0 } else { 100.0 };
        let tall = (tall * k).round() / k;
        let Some((_, op, p)) = &mut self.wish else { return };
        let (op, usual) = (op.clone(), self.usual);
        let mut changed = false;
        ui.horizontal(|ui| {
            if widgets::button(ui, Some(Icon::Refresh), "Another One").on_hover_text("The next one of its kind: another `seed`").clicked() {
                p["seed"] = json!(p["seed"].as_u64().unwrap_or(1) % 999 + 1);
                changed = true;
            }
            if let Some(k) = growing {
                ui.label(egui::RichText::new(if k > 0.0 { format!("Growing, {:.0} %", k * 100.0) } else { "Growing".into() }).color(theme::TEXT_DIM));
                ui.ctx().request_repaint_after(Duration::from_millis(150));
            }
        });
        let id = Id::unique("assets-nature");
        let (size, spec, name) = match &*op {
            "nature.tree" => ("height", "0.5..40 m .1", "Height"),
            "nature.plant" => ("height", "0.05..4 m .2", "Height"),
            _ => ("size", "0.1..12 m .2", "Size"),
        };
        let spec = meta::Spec::parse(spec, "");
        widgets::row(ui, name, |ui, r| {
            if let Some(v) = fields::number(ui, id.with(0), r, p[size].as_f64().unwrap_or(tall), &fields::Number::new(name, &spec)).value {
                p[size] = json!(v);
                if let Some(u) = usual.filter(|_| op == "nature.tree") {
                    p["age"] = json!(age(v, u));
                }
                changed = true;
            }
        });
        if op == "nature.tree" {
            // a dead one looks the same all year
            if p["kind"] != "dead" {
                let all: Vec<(String, String)> = ["Spring", "Summer", "Autumn", "Winter"].map(|s| (s.to_lowercase(), s.to_string())).to_vec();
                widgets::row(ui, "Season", |ui, r| {
                    if let Some(v) = fields::choice(ui, id.with(1), r, p["season"].as_str().unwrap_or("summer"), &all, "Season", None).value {
                        p["season"] = json!(v);
                        changed = true;
                    }
                });
            }
            widgets::row(ui, "", |ui, r| {
                let on = p["style"] == "low_poly";
                if fields::check_at(ui, id.with(2), r, on, "Low Poly", None).on_hover_text("Closed crowns in flat colours").clicked() {
                    p["style"] = json!(if on { "natural" } else { "low_poly" });
                    changed = true;
                }
            });
        }
        if op == "nature.rock" && p["kind"] != "crystal" {
            let spec = meta::Spec::parse("0..1 .2", "");
            widgets::row(ui, "Moss", |ui, r| {
                if let Some(v) = fields::number(ui, id.with(3), r, p["moss"].as_f64().unwrap_or(0.3), &fields::Number::new("Moss", &spec)).value {
                    p["moss"] = json!(v);
                    changed = true;
                }
            });
        }
        self.changed |= changed;
        ui.add_space(12.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn found_by_the_old_words() {
        let n = |w: &str| KINDS.iter().filter(|k| k.found(&[w.to_string()])).count();
        assert_eq!((n("tree"), n("flower"), n("stone")), (8, 3, 5));
        assert!(n("oak") == 1 && n("nothing") == 0);
    }
    #[test]
    fn made_again_from_what_it_remembers() {
        let mut s = Session::with(Doc::empty());
        for k in KINDS.iter().filter(|k| ["birch", "daisy"].contains(&k.kind)) {
            let mut p = k.params(json!([1, 0, 0]));
            p["texture"] = json!(64);
            let first = s.call(k.op, p).unwrap().result;
            let (op, mut p) = wish(&s.doc.objects[first["object"].as_str().unwrap()]).unwrap();
            assert_eq!((op.as_str(), &p["kind"], &p["texture"]), (k.op, &json!(k.kind), &json!(64)));
            assert_eq!(s.call(&op, p.clone()).unwrap().result["triangles"], first["triangles"]);
            p["height"] = json!(1.5);
            s.call(&op, p).unwrap();
        }
        assert_eq!((age(4.05, 9.0), age(9.0, 9.0), age(20.0, 9.0)), (0.0, 0.5, 1.0));
    }
}
