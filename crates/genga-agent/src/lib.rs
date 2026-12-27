//! Lets AI agents work with Genga.
//!
//! [`tools`] is the list of tools an agent sees. They run on a `Session`: the window's own one when
//! Genga is open ([`live`]), else one inside the MCP server ([`mcp`]).

pub mod autosave;
mod canvas;
mod forgive;
mod gpu;
mod raster;

pub mod connect;
pub mod guide;
pub mod jobs;
pub mod live;
pub mod look;
pub mod mcp;
pub mod paths;
pub mod progress;
pub mod tools;
