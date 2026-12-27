//! # genga-ops
//!
//! Everything Genga can do is an *operator*: a name (`"object.add"`) and a JSON object of parameters.
//! The GUI menus, the Python API, the command line and the MCP server all call the same operators, so
//! a feature written once works everywhere, with undo, help text and error messages.
//!
//! ```
//! use genga_ops::{Session, json};
//! let mut s = Session::new();
//! s.call("object.add", json!({"type": "sphere", "name": "Ball", "location": [0, 0, 3]}))?;
//! s.call("object.transform", json!({"objects": "Ball", "scale": 2}))?;
//! s.undo();
//! # Ok::<(), genga_ops::Error>(())
//! ```
//!
//! ## Adding an operator
//! In the right file under `domains/`: a parameter struct whose doc comment is the help text, a
//! function, and one line in `register`.
//! ```ignore
//! /// Rename an object. References to it (parents, constraints, cameras) follow.
//! #[derive(Deserialize, JsonSchema)]
//! #[serde(deny_unknown_fields)]
//! struct Rename {
//!     object: String,
//!     /// new name; gets a number if it is taken
//!     name: String,
//! }
//! fn rename(s: &mut Session, p: Rename) -> Result<Value> {
//!     let name = s.doc.rename(Kind::Object, &p.object, &p.name)?;
//!     Ok(json!({ "name": name }))
//! }
//! // in register():  r.op("object.rename", rename);
//! ```
//! Rules: angles in **degrees**; colours through [`Color`]; objects through [`Names`]; return what the
//! caller will want next (names made, new values); fail with a message that says how to fix the call.
//! An operator that fails leaves the document untouched, so don't clean up by hand.

pub mod domains;
pub mod expr;
pub mod journal;
mod params;
pub mod patch;
pub mod pictures;
pub mod versions;
mod registry;
mod session;

pub use genga_core::{Error, Result, Value, json};
pub use params::*;
pub use registry::*;
pub use session::*;
