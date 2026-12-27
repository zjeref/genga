//! `genga doctor`: what works on this computer, and what to do about the rest.

use crate::commands::{json_wanted, window_state};
use genga_agent::paths;
use genga_core::{Device, Error, Result, json};
use genga_ops::{Session, registry};
use std::time::Instant;

/// Good, not needed but missing, bad.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
    Good,
    Note,
    Bad,
}

pub fn run(render: bool) -> Result<()> {
    let mut lines: Vec<(Mark, &str, String)> = vec![];
    let mut add = |m: Mark, what: &'static str, text: String| lines.push((m, what, text));
    add(Mark::Good, "genga", format!("version {}, {} operators, {}", env!("CARGO_PKG_VERSION"), registry().iter().count(), genga_agent::connect::program()));
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    add(Mark::Good, "processor", format!("{cores} threads"));
    let devices = genga_render::devices();
    for d in &devices {
        let memory = if d.memory > 0 { format!(", {:.1} GB", d.memory as f64 / 1e9) } else { String::new() };
        match &d.reason {
            None => add(Mark::Good, "renders on", format!("{:?}: {}{memory}", d.device, d.name)),
            Some(r) => add(Mark::Note, "no", format!("{:?}: {r}", d.device)),
        }
    }
    if render {
        for d in devices.iter().filter(|d| d.available) {
            match time(d.device) {
                Ok((start, picture)) => add(Mark::Good, "test picture", format!("{:?}: {picture:.2} s, ready after {start:.1} s", d.device)),
                Err(e) => add(Mark::Bad, "test picture", format!("{:?}: {e}", d.device)),
            }
        }
    }
    if cfg!(target_os = "linux") {
        let d = ["WAYLAND_DISPLAY", "DISPLAY"].iter().find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty()).map(|s| format!("{v}={s}")));
        match d {
            Some(d) if cfg!(feature = "gui") => add(Mark::Good, "display", d),
            Some(_) => add(Mark::Note, "display", "found, but this Genga was built without a window".into()),
            None => add(Mark::Note, "display", "none: the window cannot open here, everything else works".into()),
        }
    }
    let ffmpeg = std::process::Command::new("ffmpeg").arg("-version").output().ok().and_then(|o| String::from_utf8_lossy(&o.stdout).lines().next().map(|l| l.split(" Copyright").next().unwrap_or(l).to_string()));
    match ffmpeg {
        Some(v) => add(Mark::Good, "ffmpeg", v),
        None => add(Mark::Note, "ffmpeg", "not installed: only needed to read or write unusual film formats".into()),
    }
    for (what, dir) in [("cache", paths::cache()), ("data", paths::data())] {
        let probe = dir.join(format!(".probe-{}", std::process::id()));
        match paths::make(&dir).and_then(|_| std::fs::write(&probe, b"x").map_err(|e| Error::io(&dir, e))) {
            Ok(()) => add(Mark::Good, what, paths::short(&dir)),
            Err(e) => add(Mark::Bad, what, format!("cannot be written: {e}")),
        }
        let _ = std::fs::remove_file(probe);
    }
    let (window, copies) = window_state();
    add(Mark::Good, "window", window.map_or("none open; agents work on their own document".into(), |v| format!("open (version {v}); agents work in it")));
    if copies > 0 {
        add(Mark::Good, "agent copies", format!("{copies} documents in {}", paths::short(&genga_agent::autosave::folder())));
    }
    if json_wanted() {
        let name = |m: Mark| match m {
            Mark::Good => "good",
            Mark::Note => "note",
            Mark::Bad => "bad",
        };
        println!("{}", json!(lines.iter().map(|(m, w, t)| json!({ "state": name(*m), "what": w, "text": t })).collect::<Vec<_>>()));
    } else {
        for (m, w, t) in &lines {
            println!("{} {w:14} {t}", ["ok  ", "note", "BAD "][*m as usize]);
        }
    }
    let bad = lines.iter().filter(|l| l.0 == Mark::Bad).count();
    if bad > 0 { Err(Error::other(format!("{bad} problem{}", if bad == 1 { "" } else { "s" }))) } else { Ok(()) }
}
/// Seconds until the renderer is there, and for a picture of the start-up scene.
fn time(d: Device) -> Result<(f32, f32)> {
    let mut s = Session::new();
    let r = &mut s.doc.scene_mut().render;
    (r.resolution_x, r.resolution_y, r.samples) = (480, 270, 32);
    let e = s.eval();
    let t = Instant::now();
    let mut r = genga_render::Renderer::new(d)?;
    let start = t.elapsed().as_secs_f32();
    let t = Instant::now();
    r.picture(&e)?;
    Ok((start, t.elapsed().as_secs_f32()))
}
