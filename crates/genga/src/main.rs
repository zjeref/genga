//! The program `genga`: the window, the server for agents and the command line.

mod bench;
mod commands;
mod doctor;
mod examples;
mod place;

use clap::{Args, CommandFactory, Parser, Subcommand};
use std::path::PathBuf;

/// Genga: model, animate, render and cut in 3D. For people, scripts and AI agents.
#[derive(Parser)]
#[command(name = "genga", version, disable_help_subcommand = true, arg_required_else_help = false, after_help = MORE)]
struct Cli {
    /// Answers as JSON, for programs
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Option<Command>,
    /// Document to open in the window
    file: Option<PathBuf>,
}
const MORE: &str = "Without a command the window opens.
A <FILE> can be a .genga document, a Blender file (.blend), a model (glb, gltf, vrm, fbx, bvh, obj, stl, ply, svg), \"new\" (start-up scene) or \"empty\".

  genga new room.genga --example room      a finished scene to play with
  genga look room.genga --view sheet       a quick picture from four sides
  genga render room.genga -o room.png
  genga help chair                        operators and guides about something
  genga connect                           how to give Genga to Claude Code and other agents

Exit codes: 0 done, 1 failed, 2 wrong call.";

#[derive(Subcommand)]
enum Command {
    /// Open the window
    Gui { file: Option<PathBuf> },
    /// Serve AI agents over stdin and stdout (Model Context Protocol)
    ///
    /// Works in the open Genga window if there is one, else on a document of its own. `genga connect` shows how to register it.
    Mcp {
        /// Work on this document instead
        file: Option<String>,
    },
    /// Serve the Python package `genga`
    #[command(hide = true)]
    Pipe { file: Option<String> },
    /// Run operators: genga call room.genga object.add '{"type": "cube"}' --save
    Call(Call),
    /// Look up commands, operators and guides
    Help {
        /// A command, operator, guide or words to search
        words: Vec<String>,
        /// The complete operator reference
        #[arg(long)]
        all: bool,
    },
    /// What is in a document or model file
    Info {
        #[command(flatten)]
        from: From,
        /// Only these objects (name or pattern)
        #[arg(long)]
        objects: Option<String>,
        /// Everything about each object
        #[arg(long)]
        detail: bool,
    },
    /// A quick picture, to check a scene
    Look(Look),
    /// Render one picture
    Render(Render),
    /// Render a film with sound, or a picture sequence (#### in the path)
    Film(Film),
    /// Run a Python script (bpy is there)
    Run {
        script: PathBuf,
        /// The script gets these as sys.argv[1:]
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
        /// Document to work on (put this before the script)
        #[arg(long, default_value = "new")]
        file: String,
        /// Save the document afterwards, to its own file or this one
        #[arg(long, num_args = 0..=1, require_equals = true)]
        save: Option<Option<PathBuf>>,
        /// Work on the document in the open window
        #[arg(long, conflicts_with = "file")]
        live: bool,
    },
    /// Turn one model or document format into another
    Convert {
        input: String,
        output: PathBuf,
        /// Only these objects (name or pattern)
        #[arg(long)]
        objects: Option<String>,
    },
    /// Write a new document, empty or from an example
    New {
        output: Option<PathBuf>,
        /// Start from an example; see --list
        #[arg(long)]
        example: Option<String>,
        /// Names of the examples
        #[arg(long)]
        list: bool,
        /// Replace an existing file
        #[arg(long)]
        force: bool,
    },
    /// Check this computer: graphics card, display, folders
    Doctor {
        /// Also render a small picture on every device
        #[arg(long)]
        render: bool,
    },
    /// Measure how fast this computer is
    Bench {
        /// Smaller scene, fewer rounds
        #[arg(long)]
        quick: bool,
    },
    /// Show how to connect Claude Code, Claude Desktop, Cursor, Codex and others
    Connect {
        /// Only this program, for instance "cursor"
        program: Option<String>,
        /// Set up a project folder: .mcp.json and the skill for Claude Code
        #[arg(long, value_name = "FOLDER")]
        write: Option<PathBuf>,
    },
}

/// Where the document comes from.
#[derive(Args)]
struct From {
    /// Document or model file, "new" or "empty"
    #[arg(required_unless_present = "live")]
    file: Option<String>,
    /// Work on the document in the open window
    #[arg(long, conflicts_with = "file")]
    live: bool,
}
#[derive(Args)]
struct Call {
    /// [FILE] then operators, each with its parameters as JSON if it needs any; @steps.json runs a list
    #[arg(value_name = "FILE | OPERATOR | JSON", allow_hyphen_values = false)]
    words: Vec<String>,
    /// Work on the document in the open window (no FILE then)
    #[arg(long)]
    live: bool,
    /// Save afterwards, to the document's own file or this one
    #[arg(long, num_args = 0..=1)]
    save: Option<Option<PathBuf>>,
    /// Read calls from stdin, one JSON object per line: {"id": 1, "op": "object.add", "params": {}}
    #[arg(long)]
    stdio: bool,
}
#[derive(Args)]
struct Look {
    #[command(flatten)]
    from: From,
    /// Picture to write; default: next to the file
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// camera, sheet, turntable, front, back, left, right, top, bottom, three_quarter or x,y,z
    #[arg(long, allow_hyphen_values = true)]
    view: Option<String>,
    /// Look at these objects (name or pattern)
    #[arg(long)]
    objects: Option<String>,
    /// Hide everything but the objects
    #[arg(long, requires = "objects")]
    alone: bool,
    #[arg(long, allow_hyphen_values = true)]
    frame: Option<f32>,
    /// Strip over time: how many pictures (2 to 16), or a list of frames like 1,12,24
    #[arg(long, allow_hyphen_values = true)]
    frames: Option<String>,
    /// small, medium, large or pixels on the longer side
    #[arg(long)]
    size: Option<String>,
    /// render (light and materials) or solid (quick, needs no graphics card)
    #[arg(long)]
    engine: Option<String>,
    /// Write names on the objects
    #[arg(long)]
    labels: bool,
    /// Draw the mesh edges
    #[arg(long)]
    wire: bool,
}
#[derive(Args)]
struct Quality {
    /// path (best), fast, toon or solid; default: what the document says
    #[arg(long)]
    engine: Option<String>,
    /// Rays per pixel
    #[arg(long)]
    samples: Option<u32>,
    /// Pixels; the height follows if only this is given
    #[arg(long)]
    width: Option<u32>,
    #[arg(long)]
    height: Option<u32>,
    /// auto, gpu (OptiX), cuda or cpu
    #[arg(long)]
    device: Option<String>,
    /// true: trace a quarter of the pixels and let the AI draw the full size, PATH is 10 to 20 times faster
    /// (NVIDIA RTX). Default: true for films, false for pictures
    #[arg(long)]
    upscale: Option<bool>,
}
#[derive(Args)]
struct Render {
    #[command(flatten)]
    from: From,
    /// Picture to write: png, jpg, webp, exr or hdr
    #[arg(short, long)]
    output: PathBuf,
    #[command(flatten)]
    quality: Quality,
    #[arg(long, allow_hyphen_values = true)]
    frame: Option<f32>,
    /// Name of the camera; default: the active one
    #[arg(long)]
    camera: Option<String>,
    /// No background: see-through where nothing is
    #[arg(long)]
    transparent: bool,
}
#[derive(Args)]
struct Film {
    #[command(flatten)]
    from: From,
    /// mp4, mov, webm, gif, or a sequence like frames/####.png
    #[arg(short, long)]
    output: PathBuf,
    #[command(flatten)]
    quality: Quality,
    /// First frame; default: from the document
    #[arg(long, allow_hyphen_values = true)]
    start: Option<i32>,
    /// Last frame
    #[arg(long, allow_hyphen_values = true)]
    end: Option<i32>,
    /// Leave the sound out
    #[arg(long)]
    no_sound: bool,
}

struct Log(log::LevelFilter);
static LOG: std::sync::OnceLock<Log> = std::sync::OnceLock::new();
impl log::Log for Log {
    fn enabled(&self, m: &log::Metadata) -> bool {
        // others are talkative
        m.level() <= if m.target().starts_with("genga") { self.0 } else { self.0.min(log::LevelFilter::Error) }
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            eprintln!("{}: {}", r.level().as_str().to_lowercase(), r.args());
        }
    }
    fn flush(&self) {}
}

fn main() {
    #[cfg(feature = "gui")]
    genga_gui::prepare_display();
    let level = std::env::var("GENGA_LOG").ok().and_then(|v| v.parse().ok()).unwrap_or(log::LevelFilter::Warn);
    if log::set_logger(LOG.get_or_init(|| Log(level))).is_ok() {
        log::set_max_level(level);
    }
    let cli = Cli::parse();
    let server = matches!(cli.command, None | Some(Command::Gui { .. } | Command::Mcp { .. }));
    #[cfg(unix)]
    if !server {
        // `genga help --all | head` ends quietly
        // SAFETY: before any other thread exists
        unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    }
    let _ = server;
    let code = match commands::run(cli) {
        Ok(()) => 0,
        Err(e) => {
            if commands::json_wanted() {
                println!("{}", genga_core::json!({ "error": e.to_string() }));
            } else {
                eprintln!("genga: {e}");
            }
            1
        }
    };
    genga_agent::jobs::leave(code)
}
/// clap's own help text of a command.
fn command_help(name: &str) -> Option<String> {
    let mut c = Cli::command();
    c.build();
    Some(c.find_subcommand_mut(name)?.render_long_help().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arguments_are_consistent() {
        Cli::command().debug_assert();
        let c = Cli::try_parse_from(["genga", "call", "new", "scene.info", "{}", "--save", "a.genga"]).unwrap();
        assert!(matches!(c.command, Some(Command::Call(Call { save: Some(Some(_)), .. }))));
        let c = Cli::try_parse_from(["genga", "run", "a.py", "--name", "x", "-v"]).unwrap();
        assert!(matches!(c.command, Some(Command::Run { args, .. }) if args == ["--name", "x", "-v"]));
        assert!(matches!(Cli::try_parse_from(["genga", "a.genga"]).unwrap(), Cli { command: None, file: Some(_), .. }));
        assert!(Cli::try_parse_from(["genga", "look"]).is_err());
        assert!(Cli::try_parse_from(["genga", "look", "--live", "-o", "a.png"]).is_ok());
        assert!(command_help("render").unwrap().contains("--samples"));
    }
}
