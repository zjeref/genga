use crate::*;
use genga_core::IndexMap;
use schemars::{JsonSchema, generate::SchemaSettings};
use serde::{Serialize, de::DeserializeOwned};
use std::sync::OnceLock;

type Run = Box<dyn Fn(&mut Session, Value) -> Result<Value> + Send + Sync>;

pub struct OpDef {
    /// "domain.verb"
    pub name: &'static str,
    /// help text: the doc comment of the parameter struct
    pub doc: String,
    /// JSON Schema of the parameters
    pub schema: Value,
    /// does not change the document: no undo step
    pub read_only: bool,
    run: Run,
}
impl OpDef {
    pub fn read_only(&mut self) -> &mut Self {
        self.read_only = true;
        self
    }
    /// First sentence of the help text.
    pub fn summary(&self) -> &str {
        let line = self.doc.split("\n\n").next().unwrap_or("");
        line.split_once(". ").map_or(line, |(a, _)| a).trim_end_matches('.')
    }
    /// Parameter names in order, required ones first.
    pub fn params(&self) -> Vec<(&str, &Value, bool)> {
        let required = |n: &str| self.schema["required"].as_array().is_some_and(|r| r.iter().any(|x| x == n));
        let mut v: Vec<_> = self.schema["properties"].as_object().into_iter().flatten().map(|(k, v)| (&**k, v, required(k))).collect();
        v.sort_by_key(|p| !p.2);
        v
    }
    pub(crate) fn run(&self, s: &mut Session, p: Value) -> Result<Value> {
        (self.run)(s, p)
    }
}

#[derive(Default)]
pub struct Registry {
    ops: IndexMap<&'static str, OpDef>,
}
impl Registry {
    /// Register an operator. Help and schema come from the parameter struct `P`.
    pub fn op<P, R>(&mut self, name: &'static str, run: fn(&mut Session, P) -> Result<R>) -> &mut OpDef
    where
        P: DeserializeOwned + JsonSchema + 'static,
        R: Serialize + 'static,
    {
        let mut schema = SchemaSettings::draft2020_12().with(|s| s.inline_subschemas = true).into_generator().into_root_schema_for::<P>().to_value();
        let doc = schema["description"].as_str().unwrap_or("").to_string();
        if let Some(o) = schema.as_object_mut() {
            for k in ["$schema", "title", "description"] {
                o.remove(k);
            }
        }
        debug_assert!(!doc.is_empty(), "{name}: the parameter struct needs a doc comment, it is the help text");
        let run: Run = Box::new(move |s, v| {
            let known: Vec<String> = registry().get(name).map(|d| d.params().iter().map(|p| p.0.to_string()).collect()).unwrap_or_default();
            // unknown names first: serde would complain about something less helpful
            if let Some(o) = v.as_object() {
                // operators that take free names say so (recipe.run)
                let free = registry().get(name).is_ok_and(|d| d.schema["additionalProperties"] == true);
                if let Some(bad) = o.keys().find(|k| !free && !known.is_empty() && !known.contains(k)) {
                    return Err(Error::invalid(format!("{name}: {}", Error::not_found("parameter", bad, known.iter().map(|s| &**s)))));
                }
            }
            let v = if v.is_null() { json!({}) } else { v };
            let p = P::deserialize(&v).map_err(|e| Error::invalid(format!("{name}: {}", registry().get(name).ok().and_then(|d| blame(&d.schema, &v)).unwrap_or(e.to_string()))))?;
            Ok(serde_json::to_value(run(s, p)?)?)
        });
        let old = self.ops.insert(name, OpDef { name, doc, schema, read_only: false, run });
        assert!(old.is_none(), "operator {name} registered twice");
        &mut self.ops[name]
    }
    pub fn get(&self, name: &str) -> Result<&OpDef> {
        self.ops.get(name).ok_or_else(|| Error::not_found("operator", name, similar(name, self.ops.keys().copied())))
    }
    pub fn iter(&self) -> impl Iterator<Item = &OpDef> {
        self.ops.values()
    }
    /// Operators whose name or help mentions every word of the query, best first.
    pub fn search(&self, query: &str) -> Vec<&OpDef> {
        let words: Vec<String> = query.to_lowercase().split_whitespace().map(String::from).collect();
        let mut hits: Vec<(usize, &OpDef)> = self
            .iter()
            .filter_map(|d| {
                let (n, doc) = (d.name.to_lowercase(), d.doc.to_lowercase());
                let mut score = 0;
                for w in &words {
                    if n.contains(w.as_str()) {
                        score += 3;
                    } else if doc.contains(w.as_str()) || d.params().iter().any(|p| p.0.contains(w.as_str())) {
                        score += 1;
                    } else {
                        return None;
                    }
                }
                Some((score, d))
            })
            .collect();
        hits.sort_by_key(|(s, _)| std::cmp::Reverse(*s));
        hits.into_iter().map(|h| h.1).collect()
    }
}
/// For the "Available:" list of an unknown operator: its own domain first.
fn similar<'a>(name: &str, all: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let domain = name.split('.').next().unwrap_or("");
    let (mut a, b): (Vec<_>, Vec<_>) = all.partition(|n| n.split('.').next() == Some(domain));
    a.extend(b);
    a
}
/// Which parameter does not fit, in words: serde only says what type it wanted.
fn blame(schema: &Value, params: &Value) -> Option<String> {
    let Some(given) = params.as_object() else { return Some(format!("the parameters are an object like {{\"name\": \"Cube\"}}, not {params}")) };
    let (k, v, s) = given.iter().find_map(|(k, v)| Some((k, v, &schema["properties"][k])).filter(|(_, v, s)| !fits(s, v)))?;
    // into lists, to the item that is wrong
    let (mut v, mut s, mut path, about) = (v, s, format!("\"{k}\""), s["description"].as_str());
    while let (Some(a), true) = (v.as_array(), s["type"] == "array" || s["type"].as_array().is_some_and(|t| t.iter().any(|t| t == "array"))) {
        let Some(i) = a.iter().position(|v| !s["items"].is_null() && !fits(&s["items"], v)) else { break };
        // [1, "x", 3] is easier to understand as a whole
        if !a[i].is_array() {
            break;
        }
        (v, s) = (&a[i], &s["items"]);
        path.push_str(&format!(" item {}", i + 1));
    }
    let mut shown = genga_core::file::compact(v);
    if shown.len() > 80 {
        shown = format!("{}...", shown.chars().take(77).collect::<String>());
    }
    let about = about.map_or(String::new(), |d| format!(" ({})", d.split(". ").next().unwrap_or(d)));
    Some(format!("{path} must be {}{about}, not {shown}", expected(s)))
}
/// Does a value have the JSON type that the schema asks for? In doubt yes.
pub fn fits(s: &Value, v: &Value) -> bool {
    if let Some(any) = s["anyOf"].as_array().or(s["oneOf"].as_array()) {
        return any.iter().any(|s| fits(s, v));
    }
    if let Some(e) = s["enum"].as_array() {
        return e.contains(v);
    }
    let types: Vec<&str> = match &s["type"] {
        Value::String(t) => vec![t],
        Value::Array(t) => t.iter().filter_map(|t| t.as_str()).collect(),
        _ => return true,
    };
    let whole = |v: &Value| (v.is_i64() || v.is_u64()) && s["minimum"].as_f64().is_none_or(|m| v.as_f64() >= Some(m));
    match v {
        Value::Null => types.contains(&"null"),
        Value::Bool(_) => types.contains(&"boolean"),
        Value::String(_) => types.contains(&"string"),
        Value::Object(_) => types.contains(&"object"),
        Value::Number(_) => types.contains(&"number") || (types.contains(&"integer") && whole(v)),
        Value::Array(a) => {
            let n = a.len() as u64;
            types.contains(&"array") && s["minItems"].as_u64().is_none_or(|m| n >= m) && s["maxItems"].as_u64().is_none_or(|m| n <= m) && a.iter().all(|v| s["items"].is_null() || fits(&s["items"], v))
        }
    }
}
/// The type a schema asks for, for people: "text", "a number", "[x, y, z] or a number".
pub fn expected(s: &Value) -> String {
    let many = |v: &[Value]| {
        let mut w: Vec<String> = v.iter().filter(|s| s["type"] != "null").map(expected).collect();
        w.dedup();
        w.join(" or ")
    };
    if let Some(any) = s["anyOf"].as_array().or(s["oneOf"].as_array()) {
        // choices that are explained one by one
        let words: Vec<String> = any.iter().filter(|v| !v["const"].is_null()).map(|v| v["const"].to_string()).collect();
        if words.len() == any.len() {
            return format!("one of {}", words.join(", "));
        }
        return many(any);
    }
    if let Some(e) = s["enum"].as_array() {
        return format!("one of {}", e.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(", "));
    }
    let types: Vec<&str> = match &s["type"] {
        Value::String(t) => vec![t],
        Value::Array(t) => t.iter().filter_map(|t| t.as_str()).filter(|t| *t != "null").collect(),
        _ => return "a value".into(),
    };
    let one = |t: &str| match t {
        "string" => "text".to_string(),
        "integer" if s["minimum"] == 0 => "a whole number from 0".into(),
        "integer" => "a whole number".into(),
        "number" => "a number".into(),
        "boolean" => "true or false".into(),
        "object" => "an object {...}".into(),
        "array" => {
            let i = &s["items"];
            let is = |t: &str| i["type"] == t || i["type"].as_array().is_some_and(|a| a.iter().any(|x| x == t));
            match s["minItems"].as_u64().filter(|m| s["maxItems"].as_u64() == Some(*m)) {
                Some(n) if n <= 4 && is("number") => format!("[{}]", ["x", "y", "z", "w"][..n as usize].join(", ")),
                Some(n) => format!("a list of {n} {}", if is("string") { "texts" } else { "items" }),
                None if types.contains(&"string") && is("number") => "[r, g, b]".into(),
                None if is("number") => "[x, y, z]".into(),
                None if is("string") => "a list of texts".into(),
                None if is("integer") => "a list of whole numbers".into(),
                None => "a list".into(),
            }
        }
        t => t.into(),
    };
    types.iter().map(|t| one(t)).collect::<Vec<_>>().join(" or ")
}

/// All operators.
pub fn registry() -> &'static Registry {
    static R: OnceLock<Registry> = OnceLock::new();
    R.get_or_init(|| {
        let mut r = Registry::default();
        domains::register(&mut r);
        r
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn errors_name_the_parameter() {
        let mut s = Session::new();
        let mut fail = |op: &str, p: Value| s.call(op, p).unwrap_err().to_string();
        for (op, p, want) in [
            ("object.add", json!({ "type": "cube", "size": "big" }), "\"size\" must be [x, y, z] or a number (full size in metres"),
            ("object.add", json!({ "type": "cube", "location": [0, "a", 1] }), "\"location\" must be"),
            ("object.duplicate", json!({ "objects": "Cube", "count": -2 }), "\"count\" must be a whole number from 0"),
            ("camera.frame", json!({ "offset": [0.1] }), "\"offset\" must be [x, y]"),
            ("object.add", json!({}), "missing field `type`"),
            ("object.add", json!([1]), "the parameters are an object"),
        ] {
            let e = fail(op, p);
            assert!(e.contains(want), "{op}: {e}");
        }
    }
}
