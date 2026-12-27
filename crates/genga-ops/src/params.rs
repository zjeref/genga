//! Parameter types shared by operators.

use genga_core::{Vec3, color};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize};
use std::borrow::Cow;

/// One name, a list of names, or a pattern: `"Cube"`, `["Cube", "Ball"]`, `"Tree*"`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Names {
    One(String),
    Many(Vec<String>),
}
impl Names {
    pub fn list(&self) -> &[String] {
        match self {
            Names::One(s) => std::slice::from_ref(s),
            Names::Many(v) => v,
        }
    }
}
impl From<&str> for Names {
    fn from(s: &str) -> Self {
        Names::One(s.into())
    }
}
impl JsonSchema for Names {
    fn schema_name() -> Cow<'static, str> {
        "Names".into()
    }
    fn inline_schema() -> bool {
        true
    }
    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": ["string", "array"], "items": { "type": "string" }, "description": "name, list of names, or pattern like \"Tree*\"" })
    }
}

/// A linear colour. Written as `"#rrggbb"`, a colour name, or linear `[r, g, b]` / `[r, g, b, a]`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Color(pub [f32; 4]);
impl Color {
    pub fn rgb(self) -> [f32; 3] {
        [self.0[0], self.0[1], self.0[2]]
    }
}
impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = genga_core::Value::deserialize(d)?;
        color::parse_color(&v).map(Color).map_err(serde::de::Error::custom)
    }
}
impl JsonSchema for Color {
    fn schema_name() -> Cow<'static, str> {
        "Color".into()
    }
    fn inline_schema() -> bool {
        true
    }
    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": ["string", "array"], "items": { "type": "number" }, "description": "\"#rrggbb\", a colour name, or linear [r, g, b]" })
    }
}

/// Three numbers, or one number for all three.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Xyz(pub Vec3);
impl<'de> Deserialize<'de> for Xyz {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged, expecting = "expected [x, y, z] or one number")]
        enum E {
            One(f32),
            Three([f32; 3]),
        }
        Ok(Xyz(match E::deserialize(d)? {
            E::One(x) => Vec3::splat(x),
            E::Three(v) => v.into(),
        }))
    }
}
impl JsonSchema for Xyz {
    fn schema_name() -> Cow<'static, str> {
        "Xyz".into()
    }
    fn inline_schema() -> bool {
        true
    }
    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": ["array", "number"], "items": { "type": "number" }, "minItems": 3, "maxItems": 3, "description": "[x, y, z], or one number for all three" })
    }
}

/// Three numbers where `null` means "leave as it is": `[null, null, 2]` only sets z.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Axes(pub [Option<f32>; 3]);
impl Axes {
    /// `now` with the given components replaced.
    pub fn over(self, now: Vec3) -> Vec3 {
        Vec3::from_array(std::array::from_fn(|i| self.0[i].unwrap_or(now[i])))
    }
}
impl<'de> Deserialize<'de> for Axes {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged, expecting = "expected [x, y, z]; use null for a component that should stay")]
        enum E {
            One(f32),
            Three([Option<f32>; 3]),
        }
        Ok(Axes(match E::deserialize(d)? {
            E::One(x) => [Some(x); 3],
            E::Three(v) => v,
        }))
    }
}
impl JsonSchema for Axes {
    fn schema_name() -> Cow<'static, str> {
        "Axes".into()
    }
    fn inline_schema() -> bool {
        true
    }
    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": "array", "items": { "type": ["number", "null"] }, "description": "[x, y, z]; null leaves a component as it is" })
    }
}

/// Does `name` match a pattern with `*` wildcards?
pub fn matches(pattern: &str, name: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or("");
    let Some(mut rest) = name.strip_prefix(first) else { return false };
    let tail: Vec<&str> = parts.collect();
    let Some((last, mid)) = tail.split_last() else { return rest.is_empty() };
    for m in mid {
        match rest.find(m) {
            Some(i) => rest = &rest[i + m.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn patterns() {
        for (p, n, want) in [("Tree*", "Tree.001", true), ("Tree*", "BigTree", false), ("*Tree*", "BigTree1", true), ("*", "x", true), ("A*C", "ABC", true), ("A*C", "ABD", false), ("Cube", "Cube", true), ("Cube", "Cube1", false)] {
            assert_eq!(matches(p, n), want, "{p} {n}");
        }
    }
}
