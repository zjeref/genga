//! Properties by their Blender names, through the table in `fields.txt`.

use super::{file::At, write::out::Rec};
use serde_json::{Map, Value, json};
use std::{collections::HashMap, sync::OnceLock};

enum How {
    Plain,
    Text,
    /// set bits, and whether a set bit means yes
    Bits(Vec<i64>, bool),
    Choice(Vec<(&'static str, i64)>),
}
struct Row {
    name: &'static str,
    path: &'static str,
    how: How,
}

fn table() -> &'static HashMap<&'static str, Vec<Row>> {
    static TABLE: OnceLock<HashMap<&'static str, Vec<Row>>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut out: HashMap<&str, Vec<Row>> = HashMap::new();
        let mut kind = "";
        for line in include_str!("fields.txt").lines().filter(|l| !l.starts_with('#') && !l.is_empty()) {
            let Some(rest) = line.strip_prefix(' ') else {
                kind = line;
                out.entry(kind).or_default();
                continue;
            };
            let w: Vec<&str> = rest.split(' ').collect();
            let bits = |w: &[&str]| w.iter().map(|w| w.parse().expect("a number in fields.txt")).collect();
            let how = match w.get(2).copied() {
                None => How::Plain,
                Some("text") => How::Text,
                Some("bit" | "each") => How::Bits(bits(&w[3..]), true),
                Some("notbit") => How::Bits(bits(&w[3..]), false),
                Some(_) => How::Choice(w[2..].iter().map(|c| c.split_once('=').expect("NAME=number in fields.txt")).map(|(n, v)| (n, v.parse().unwrap())).collect()),
            };
            out.get_mut(kind).unwrap().push(Row { name: w[0], path: w[1], how });
        }
        out
    })
}

/// All properties that the table has for this kind of thing and the file has fields for.
pub fn read(kind: &str, x: &At) -> Map<String, Value> {
    let mut out = Map::new();
    for r in table().get(kind).into_iter().flatten() {
        // "uv_offset[0]": one place of an array
        let (path, index) = match r.path.split_once('[') {
            Some((p, i)) => (p, i.trim_end_matches(']').parse::<usize>().ok()),
            None => (r.path, None),
        };
        let Some((at, field)) = x.walk(path).filter(|(at, field)| at.has(field)) else { continue };
        let v = match &r.how {
            How::Plain => match index {
                Some(i) => at.value(field).get(i).cloned().unwrap_or_default(),
                None => at.value(field),
            },
            How::Text => json!(at.text(field)),
            How::Bits(bits, yes) => {
                let v = at.int(field);
                let on = |b: &i64| (v & b != 0) == *yes;
                if let [b] = &bits[..] { json!(on(b)) } else { bits.iter().map(on).collect() }
            }
            How::Choice(all) => {
                let v = at.int(field);
                // some fields hold other switches besides the choice
                let found = all.iter().find(|c| c.1 == v).or_else(|| all.iter().filter(|c| c.1 > 0 && v & c.1 == c.1).max_by_key(|c| c.1)).or_else(|| all.iter().find(|c| c.1 == 0));
                match found {
                    Some(c) => json!(c.0),
                    None => continue,
                }
            }
        };
        out.insert(r.name.into(), v);
    }
    out
}

/// The other way round: properties into the fields of a record. Fields behind a pointer named `inner`
/// ("storage", "data") are in the second record.
pub fn write(kind: &str, v: &Map<String, Value>, main: &mut Rec, inner: &str, mut second: Option<&mut Rec>) {
    for r in table().get(kind).into_iter().flatten() {
        let Some(v) = v.get(r.name).filter(|v| !v.is_null()) else { continue };
        let (to, path) = match r.path.strip_prefix(inner).and_then(|p| p.strip_prefix('.')) {
            Some(p) => match second.as_deref_mut() {
                Some(s) => (s, p),
                None => continue,
            },
            None => (&mut *main, r.path),
        };
        if !to.has(path) {
            continue;
        }
        match &r.how {
            How::Plain => match v {
                Value::Array(a) => _ = to.set(path, &a.iter().map(|v| v.as_f64().unwrap_or(0.0) as f32).collect::<Vec<_>>()[..]),
                Value::Bool(b) => _ = to.set(path, *b),
                v => _ = to.set(path, v.as_f64().unwrap_or(0.0)),
            },
            How::Text => _ = to.set(path, v.as_str().unwrap_or("")),
            How::Bits(bits, yes) => {
                let on = |i: usize| v.as_bool().or_else(|| v.get(i)?.as_bool()).unwrap_or(false) == *yes;
                bits.iter().enumerate().for_each(|(i, b)| _ = to.bit(path, *b, on(i)));
            }
            How::Choice(all) => {
                let s = v.as_str().unwrap_or("");
                // "TRACK_X" is X in Genga
                let found = all.iter().find(|c| c.0 == s).or_else(|| all.iter().find(|c| c.0.split_once('_').is_some_and(|c| c.1 == s)));
                if let Some(c) = found {
                    to.set(path, c.1);
                }
            }
        }
    }
}

#[test]
fn the_table_reads() {
    assert!(table().len() > 60);
    assert!(table()["MOD_MIRROR"].iter().any(|r| r.name == "use_axis" && matches!(&r.how, How::Bits(b, true) if b.len() == 3)));
}
