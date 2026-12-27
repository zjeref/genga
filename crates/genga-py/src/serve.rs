//! The same functions for an ordinary Python in another process: one JSON object per line, in and out.

use crate::host::{Host, Val};
use genga_core::{Value, json};
use genga_ops::Session;
use std::io::{BufRead, Write};

/// The Python files of the shim, so that the `genga` package for CPython always runs the version that
/// belongs to this program.
const SOURCES: &[(&str, &str)] = &include!(concat!(env!("OUT_DIR"), "/sources.rs"));

/// Answer one request on a session. `{"fn": "get", "args": ["objects", "Cube", "location"]}` gives
/// `{"ok": [0, 0, 0]}` or `{"error": "..."}`.
///
/// * `{"call": "object.add", "params": {...}}` runs an operator.
/// * `{"sources": true}` gives the Python files: `{"bpy/__init__.py": "..."}`.
///
/// `host` keeps caches between requests; make it with [`Remote::default`].
pub fn answer(session: &mut Session, host: &mut Remote, request: &Value) -> Value {
    if request["sources"] == true {
        return json!({"ok": SOURCES.iter().map(|(k, v)| (k.to_string(), json!(v))).collect::<serde_json::Map<_, _>>()});
    }
    let h = &mut host.0;
    if let Some(op) = request["call"].as_str() {
        h.leave();
        let p = &request["params"];
        return match session.call(op, if p.is_null() { json!({}) } else { p.clone() }) {
            Ok(r) => json!({"ok": r}),
            Err(e) => json!({"error": e.to_string()}),
        };
    }
    let Some(name) = request["fn"].as_str() else { return json!({"error": "a request needs \"fn\" or \"call\""}) };
    let args: Vec<Val> = request["args"].as_array().into_iter().flatten().map(|v| Val::J(v.clone())).collect();
    h.attach(session.into());
    let r = h.call(name, &args);
    h.detach();
    let mut out = match r {
        Ok(v) => json!({"ok": v.json()}),
        Err(e) => json!({"error": e.to_string()}),
    };
    if !h.out.is_empty() {
        out["out"] = std::mem::take(&mut h.out).into();
    }
    out
}
/// State of one remote Python between requests.
#[derive(Default)]
pub struct Remote(pub(crate) Host);

/// Answer line after line until the input ends. The whole visit is one undo step.
pub fn serve(session: &mut Session, input: impl BufRead, mut output: impl Write) -> std::io::Result<()> {
    let mut host = Remote::default();
    session.step("Python", |s| {
        for line in input.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let r = match serde_json::from_str(&line) {
                Ok(v) => answer(s, &mut host, &v),
                Err(e) => json!({"error": format!("not a JSON line: {e}")}),
            };
            writeln!(output, "{r}")?;
            output.flush()?;
        }
        Ok(())
    })
}
