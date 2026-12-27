//! Scenes that `genga new --example` builds: lists of operators from `examples/agent/`.

use genga_core::{Doc, Error, Result, Value, json};
use genga_ops::{Session, registry};

/// Name, what it shows, steps.
pub const ALL: &[(&str, &str, &str)] = &[
    ("room", "a furnished living room in evening light", include_str!("../../../examples/agent/room.json")),
    ("product", "a perfume bottle photographed for a shop", include_str!("../../../examples/agent/product.json")),
    ("village", "a small village with trees and a pond", include_str!("../../../examples/agent/village.json")),
    ("logo", "a word that falls into place, animated", include_str!("../../../examples/agent/logo.json")),
    ("solar-system", "planets on their orbits, animated", include_str!("../../../examples/agent/solar-system.json")),
];

pub fn build(name: &str) -> Result<Session> {
    let (_, _, text) = ALL.iter().find(|e| e.0 == name).ok_or_else(|| Error::not_found("example", name, ALL.iter().map(|e| e.0)))?;
    let steps: Vec<Value> = serde_json::from_str(text)?;
    let steps: Vec<(String, Value)> = steps.iter().map(genga_agent::tools::step).collect::<Result<_>>()?;
    let mut missing: Vec<&str> = steps.iter().map(|s| &*s.0).filter(|n| registry().get(n).is_err()).collect();
    missing.dedup();
    if !missing.is_empty() {
        return Err(Error::Unsupported(format!("the example {name} needs operators that this build of Genga does not have: {}", missing.join(", "))));
    }
    let mut s = Session::with(Doc::empty());
    s.batch(&format!("example {name}"), &steps)?;
    s.call("scene.set", json!({ "name": name }))?;
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn examples_build() {
        for (name, ..) in ALL {
            match build(name) {
                Ok(s) => assert!(s.doc.objects.len() > 3, "{name}"),
                Err(Error::Unsupported(w)) => println!("{w}"),
                Err(e) => panic!("{name}: {e}"),
            }
        }
    }
}
