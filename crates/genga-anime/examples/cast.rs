//! Characters from a list of descriptions into one file, for looking at them:
//! `cast people.json out.genga` with `[{"preset": "girl", "hair": {..}, "name": "A", "at": [0, 0, 0], "turn": 30, "face_is": {"happy": 1}}]`.
use genga_anime::character::{self, presets, spec, words};
use genga_core::*;

fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let [_, from, to] = &a[..] else { return Err(Error::invalid("cast people.json out.genga")) };
    let list: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(from).map_err(|e| Error::io(from, e))?)?;
    let mut d = Doc::default();
    let all = presets::cast();
    for (i, mut v) in list.into_iter().enumerate() {
        let o = v.as_object_mut().ok_or_else(|| Error::invalid("a list of descriptions"))?;
        let mut take = |k: &str| o.remove(k).unwrap_or(Value::Null);
        let (name, at, turn, shows, preset) = (take("name"), take("at"), take("turn"), take("face_is"), take("preset"));
        let mut s = match preset.as_str() {
            Some(p) => all.get(p).cloned().ok_or_else(|| Error::not_found("character preset", p, all.keys().copied()))?,
            None => json!({}),
        };
        words::unfold(&mut v)?;
        spec::merge(&mut s, &v);
        let m = character::create(&mut d, name.as_str().unwrap_or(&format!("P{i}")), &words::read(s)?)?;
        println!("{} {} faces", m.name, m.faces);
        let o = d.object_mut(&m.name)?;
        let n = |i: usize| at[i].as_f64().unwrap_or(0.0) as f32;
        o.location = vec3(n(0), n(1), n(2));
        o.rotation_euler.z = (turn.as_f64().unwrap_or(0.0) as f32).to_radians();
        for (k, w) in shows.as_object().into_iter().flatten() {
            o.expressions.insert(k.clone(), w.as_f64().unwrap_or(1.0) as f32);
        }
    }
    file::save(&d, to)
}
