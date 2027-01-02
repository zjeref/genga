//! What each command does.

use crate::{Call, Cli, Command, Film, From, Look, Quality, Render, bench, command_help, doctor, examples, place::{self, Place, warn}};
use genga_agent::{autosave, connect, guide, live, mcp, paths, tools};
use genga_core::{Doc, Error, Result, Value, file::{compact, pretty}, json};
use genga_ops::{Session, registry};
use std::{
    io::{BufRead, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
};

static JSON: AtomicBool = AtomicBool::new(false);
pub fn json_wanted() -> bool {
    JSON.load(Relaxed)
}
/// JSON for programs, text for people.
pub fn say(text: &str, v: impl FnOnce() -> Value) {
    if json_wanted() { println!("{}", compact(&v())) } else { println!("{}", text.trim_end()) }
}

pub fn run(cli: Cli) -> Result<()> {
    JSON.store(cli.json, Relaxed);
    match cli.command {
        None => window(cli.file, true),
        Some(Command::Gui { file }) => window(file, false),
        Some(Command::Pipe { file }) => {
            let mut s = file.map_or(Ok((Session::new(), vec![])), Session::open)?.0;
            genga_py::serve(&mut s, std::io::stdin().lock(), std::io::stdout().lock()).map_err(|e| Error::other(format!("the connection to Python ended: {e}")))
        }
        Some(Command::Mcp { file }) => mcp::serve(file.as_deref()),
        Some(Command::Call(c)) => call(c),
        Some(Command::Help { words, all }) => help(&words, all),
        Some(Command::Info { from, objects, detail }) => info(from, objects, detail),
        Some(Command::Look(l)) => look(l),
        Some(Command::Render(r)) => render(r),
        Some(Command::Film(f)) => film(f),
        Some(Command::Run { script, args, file, save, live }) => script_(script, args, &file, save, live),
        Some(Command::Convert { input, output, objects }) => convert(&input, &output, objects),
        Some(Command::New { output, example, list, force }) => new(output, example, list, force),
        Some(Command::Doctor { render }) => doctor::run(render),
        Some(Command::Bench { quick }) => bench::run(quick),
        Some(Command::Connect { program, write }) => connect_(program, write),
    }
}

#[cfg(feature = "gui")]
fn window(file: Option<PathBuf>, may_help: bool) -> Result<()> {
    let display = cfg!(not(target_os = "linux")) || ["WAYLAND_DISPLAY", "DISPLAY"].iter().any(|v| std::env::var_os(v).is_some_and(|v| !v.is_empty()));
    if !display {
        if may_help && file.is_none() {
            return help(&[], false);
        }
        return Err(Error::other("there is no display here; \"genga help\" lists what works without a window"));
    }
    let s = match &file {
        Some(p) if p.exists() => place::open(&p.to_string_lossy())?,
        Some(p) => return Err(no_file(p)),
        None => Session::new(),
    };
    genga_gui::run(genga_gui::App::new(s))
}
#[cfg(not(feature = "gui"))]
fn window(file: Option<PathBuf>, may_help: bool) -> Result<()> {
    if may_help && file.is_none() {
        return help(&[], false);
    }
    Err(Error::unsupported("this Genga was built without a window; \"genga help\" lists what it can do"))
}
/// `genga rendr`: perhaps a command was meant.
fn no_file(p: &Path) -> Error {
    let name = p.to_string_lossy();
    if name.contains(['.', '/', '\\']) {
        return Error::io(p, "there is no such file");
    }
    Error::not_found("command or file", &name, COMMANDS)
}
const COMMANDS: [&str; 15] = ["gui", "mcp", "call", "help", "info", "look", "render", "film", "run", "convert", "new", "doctor", "bench", "connect", "version"];

fn open(f: &From) -> Result<Place> {
    Place::open(if f.live { None } else { f.file.as_deref() })
}
/// Paths are ours, not those of the window's process.
fn full(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or(p.into())
}

// ---------------------------------------------------------------- call

fn steps(words: &[String]) -> Result<Vec<(String, Value)>> {
    let mut v: Vec<(String, Value)> = vec![];
    let parse = |t: &str, what: &str| serde_json::from_str::<Value>(t).map_err(|e| Error::invalid(format!("{what}: not valid JSON, {e}\n  {t}")));
    for w in words {
        let t = w.trim();
        if let Some(f) = t.strip_prefix('@') {
            let text = if f == "-" {
                let mut s = String::new();
                std::io::stdin().read_to_string(&mut s).map_err(|e| Error::io("stdin", e))?;
                s
            } else {
                std::fs::read_to_string(f).map_err(|e| Error::io(f, e))?
            };
            let list = parse(&text, f)?;
            for s in list.as_array().cloned().unwrap_or_else(|| vec![list]) {
                v.push(tools::step(&s)?);
            }
        } else if t.starts_with('[') && t.contains("\"op\"") {
            // the list itself instead of a file with it
            for s in parse(t, "the steps")?.as_array().into_iter().flatten() {
                v.push(tools::step(s)?);
            }
        } else if t.starts_with(['{', '[', '"']) || t == "null" || t.is_empty() {
            let last = v.last_mut().ok_or_else(|| Error::invalid(format!("an operator has to come before {t}")))?;
            last.1 = if t.is_empty() { Value::Null } else { parse(t, &format!("the parameters of {}", last.0))? };
        } else {
            v.push((t.into(), Value::Null));
        }
    }
    Ok(v)
}
fn call(c: Call) -> Result<()> {
    let is_op = |w: &str| w.starts_with('@') || registry().get(w).is_ok();
    let mut words = &c.words[..];
    let file = match words.first() {
        _ if c.live => None,
        None => Some("new"),
        // the document may be left out
        Some(w) if is_op(w) && !Path::new(w).exists() => Some("new"),
        Some(w) => {
            words = &words[1..];
            Some(&**w)
        }
    };
    let list = steps(words)?;
    if list.is_empty() && !c.stdio {
        return Err(Error::invalid("nothing to do; for example: genga call new object.add '{\"type\": \"sphere\"}' --save ball.genga"));
    }
    let mut p = Place::open(file)?;
    for (op, params) in list {
        let (r, warnings) = p.op(&op, params).map_err(|e| Error::other(format!("{op}: {}", e.to_string().trim_start_matches(&format!("{op}: ")))))?;
        warnings.iter().for_each(|w| warn(w));
        println!("{}", if json_wanted() { compact(&r) } else { pretty(&r) });
    }
    if c.stdio {
        lines(&mut p)?;
    }
    if let Some(to) = c.save {
        let r = p.op("file.save", to.map_or(json!({}), |t| json!({ "path": full(&t) })))?.0;
        if !c.stdio {
            eprintln!("saved {}", r["path"].as_str().unwrap_or(""));
        }
    }
    Ok(())
}
/// One call per line in, one answer per line out.
fn lines(p: &mut Place) -> Result<()> {
    let mut out = mcp::protect_stdout()?;
    for line in std::io::stdin().lock().lines() {
        let line = line.map_err(|e| Error::io("stdin", e))?;
        if line.trim().is_empty() {
            continue;
        }
        let v: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => json!({ "bad": e.to_string() }),
        };
        let r = match (v["op"].as_str(), v["bad"].as_str()) {
            (_, Some(e)) => Err(Error::invalid(format!("not valid JSON: {e}"))),
            (None, _) => Err(Error::invalid("a line looks like {\"id\": 1, \"op\": \"object.add\", \"params\": {\"type\": \"cube\"}}")),
            (Some(op), _) => p.op(op, v["params"].clone()),
        };
        let a = match r {
            Ok((r, w)) => json!({ "id": v["id"], "result": r, "warnings": w }),
            Err(e) => json!({ "id": v["id"], "error": e.to_string() }),
        };
        writeln!(out, "{a}").and_then(|_| out.flush()).map_err(|e| Error::io("stdout", e))?;
    }
    Ok(())
}

// ---------------------------------------------------------------- help

fn help(words: &[String], all: bool) -> Result<()> {
    let one = |d: &genga_ops::OpDef| json!({ "name": d.name, "summary": d.summary(), "doc": d.doc, "parameters": d.schema, "read_only": d.read_only, "example": guide::example(d.name) });
    let q = words.join(" ");
    if all || (q.is_empty() && json_wanted()) {
        say(&guide::reference(), || json!(registry().iter().map(one).collect::<Vec<_>>()));
        return Ok(());
    }
    if let Some(t) = words.first().filter(|_| words.len() == 1).and_then(|w| command_help(w)) {
        println!("{t}");
        // "render", "film": there may be operators and guides as well
        if guide::GUIDES.iter().any(|g| g.0 == q) {
            println!("There is also a guide: genga help guide {q}");
        }
        return Ok(());
    }
    if q.is_empty() {
        use clap::CommandFactory;
        println!("{}", Cli::command().render_long_help());
        println!("{}", guide::overview());
        return Ok(());
    }
    if let Ok(d) = registry().get(&q) {
        say(&guide::operator(d), || one(d));
        return Ok(());
    }
    let name = q.strip_prefix("guide ").unwrap_or(&q);
    if let Ok(t) = guide::topic(name) {
        println!("{t}");
        return Ok(());
    }
    say(&guide::search(&q), || json!(registry().search(&q).iter().map(|d| one(d)).collect::<Vec<_>>()));
    Ok(())
}

// ---------------------------------------------------------------- pictures

fn info(from: From, objects: Option<String>, detail: bool) -> Result<()> {
    let mut p = open(&from)?;
    if json_wanted() {
        let mut q = json!({ "detail": detail });
        if let Some(o) = objects {
            q["objects"] = names(&o);
        }
        println!("{}", compact(&p.op("scene.info", q)?.0));
        return Ok(());
    }
    let mut q = json!({});
    if let Some(o) = objects {
        q["objects"] = names(&o);
    }
    if detail {
        q["detail"] = json!(true);
    }
    println!("{}", p.tool("genga_scene", q)?.text.trim_end());
    Ok(())
}
/// "Chair*,Table"
fn names(s: &str) -> Value {
    if s.contains(',') { json!(s.split(',').map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>()) } else { json!(s) }
}
fn numbers(s: &str) -> Option<Value> {
    let v: Vec<f64> = s.split([',', ' ']).filter(|t| !t.is_empty()).map(|t| t.parse().ok()).collect::<Option<_>>()?;
    let v: Vec<Value> = v.iter().map(|v| if v.fract() == 0.0 { json!(*v as i64) } else { json!(v) }).collect();
    if v.len() == 1 { Some(v[0].clone()) } else { Some(json!(v)) }
}
fn look(l: Look) -> Result<()> {
    let mut p = open(&l.from)?;
    let solid = l.engine.as_deref() == Some("solid");
    if let (Place::Own(s, _), false) = (&mut p, solid) {
        prepare(s);
    }
    let mut q = json!({});
    if let Some(v) = &l.view {
        // a direction may be negative
        let v3: Option<Vec<f64>> = v.split(',').map(|t| t.trim().parse().ok()).collect();
        q["view"] = v3.map_or(json!(v), |v| json!(v));
    }
    for (k, v) in [("objects", l.objects.as_deref().map(names)), ("frame", l.frame.map(|v| json!(v))), ("engine", l.engine.map(|v| json!(v)))] {
        if let Some(v) = v {
            q[k] = v;
        }
    }
    if let Some(t) = &l.frames {
        q["frames"] = numbers(t).ok_or_else(|| Error::invalid(format!("--frames {t}: a number of pictures, or frames like 1,12,24")))?;
    }
    if let Some(t) = &l.size {
        q["size"] = t.parse::<u32>().map_or(json!(t), |n| json!(n));
    }
    for (k, v) in [("alone", l.alone), ("labels", l.labels), ("wire", l.wire)] {
        if v {
            q[k] = json!(true);
        }
    }
    let a = p.tool("genga_look", q)?;
    let image = a.images.first().ok_or_else(|| Error::other(a.text.clone()))?;
    let ext = if image.starts_with(b"\x89PNG") { "png" } else { "jpg" };
    let out = l.output.unwrap_or_else(|| {
        let stem = l.from.file.as_deref().map(Path::new).and_then(|p| p.file_stem()).map_or("window".into(), |s| s.to_string_lossy().into_owned());
        paths::free(Path::new(""), &format!("{stem}_look"), ext)
    });
    write_picture(&out, image, ext)?;
    say(&format!("{}\n{}", out.display(), a.text), || json!({ "path": out, "text": a.text }));
    Ok(())
}
/// In the format that the name asks for.
fn write_picture(out: &Path, data: &[u8], ext: &str) -> Result<()> {
    let wanted = out.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if let Some(d) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        paths::make(d)?;
    }
    if wanted == ext || (wanted == "jpeg" && ext == "jpg") {
        return std::fs::write(out, data).map_err(|e| Error::io(out, e));
    }
    image::load_from_memory(data).map_err(|e| Error::other(e.to_string()))?.to_rgb8().save(out).map_err(|e| Error::io(out, e))
}
/// The first use of the graphics card on a computer can take minutes; say so.
fn prepare(s: &mut Session) {
    let done = std::sync::Arc::new(AtomicBool::new(false));
    let d = done.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(4));
        if !d.load(Relaxed) {
            eprintln!("preparing the graphics card; the first time on a computer this can take some minutes");
        }
    });
    if let Err(e) = s.renderer() {
        warn(&format!("the renderer does not start: {e}"));
    }
    done.store(true, Relaxed);
}
fn quality(q: &Quality, v: &mut Value) {
    for (k, x) in [("engine", q.engine.as_ref().map(|v| json!(v))), ("samples", q.samples.map(|v| json!(v))), ("width", q.width.map(|v| json!(v))), ("height", q.height.map(|v| json!(v))), ("device", q.device.as_ref().map(|v| json!(v))), ("upscale", q.upscale.map(|v| json!(v)))] {
        if let Some(x) = x {
            v[k] = x;
        }
    }
}
/// Without the number of the job, which nobody can ask for afterwards.
fn brief(text: &str) -> &str {
    text.find("Saved ").map_or(text, |i| &text[i..])
}
fn render(r: Render) -> Result<()> {
    let mut p = open(&r.from)?;
    let mut q = json!({ "path": full(&r.output) });
    quality(&r.quality, &mut q);
    for (k, v) in [("frame", r.frame.map(|v| json!(v))), ("camera", r.camera.map(|v| json!(v))), ("transparent", r.transparent.then_some(json!(true)))] {
        if let Some(v) = v {
            q[k] = v;
        }
    }
    if let Place::Own(s, _) = &mut p {
        prepare(s);
    }
    let a = p.tool("genga_render", q)?;
    say(brief(&a.text), || json!({ "path": r.output, "text": brief(&a.text) }));
    Ok(())
}
fn film(f: Film) -> Result<()> {
    let mut p = open(&f.from)?;
    let mut q = json!({ "path": full(&f.output) });
    quality(&f.quality, &mut q);
    for (k, v) in [("frame_start", f.start.map(|v| json!(v))), ("frame_end", f.end.map(|v| json!(v))), ("sound", f.no_sound.then_some(json!(false)))] {
        if let Some(v) = v {
            q[k] = v;
        }
    }
    let a = p.tool("genga_film", q)?;
    say(brief(&a.text), || json!({ "path": f.output, "text": brief(&a.text) }));
    Ok(())
}

// ---------------------------------------------------------------- files

fn script_(script: PathBuf, args: Vec<String>, file: &str, save: Option<Option<PathBuf>>, live: bool) -> Result<()> {
    if script.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) {
        return Err(Error::invalid(format!("run takes a Python script; a list of operators runs with: genga call {} @{} --save", if file == "new" { "FILE.genga" } else { file }, script.display())));
    }
    let code = std::fs::read_to_string(&script).map_err(|e| Error::io(&script, e))?;
    let name = full(&script);
    let mut p = Place::open(if live { None } else { Some(file) })?;
    match &mut p {
        Place::Own(s, python) => {
            let o = python.run(s, &code, name.to_str(), &args);
            place::clear();
            print!("{}", o.stdout);
            if let Some(e) = o.error {
                return Err(Error::other(format!("{} failed\n{}", script.display(), e.trim_end())));
            }
        }
        Place::Window(_) => println!("{}", p.tool("genga_python", json!({ "file": name, "args": args }))?.text.trim_end()),
    }
    if let Some(to) = save {
        let r = p.op("file.save", to.map_or(json!({}), |t| json!({ "path": full(&t) })))?.0;
        eprintln!("saved {}", r["path"].as_str().unwrap_or(""));
    }
    Ok(())
}
fn convert(input: &str, output: &Path, objects: Option<String>) -> Result<()> {
    let mut s = place::open(input)?;
    if output.extension().is_some_and(|e| e.eq_ignore_ascii_case("genga")) {
        if objects.is_some() {
            return Err(Error::invalid("--objects works when a model format is written, not a .genga document"));
        }
        s.save(Some(output))?;
    } else {
        let mut q = json!({ "path": full(output) });
        if let Some(o) = objects {
            q["objects"] = names(&o);
        }
        s.call("file.export", q)?.warnings.iter().for_each(|w| warn(w));
    }
    let bytes = std::fs::metadata(output).map_or(0, |m| m.len());
    let n = s.doc.objects.len();
    say(&format!("{} -> {}: {n} objects, {:.1} MB", input, output.display(), bytes as f64 / 1e6), || json!({ "path": output, "objects": n, "bytes": bytes }));
    Ok(())
}
fn new(output: Option<PathBuf>, example: Option<String>, list: bool, force: bool) -> Result<()> {
    if list {
        let t: Vec<String> = examples::ALL.iter().map(|e| format!("{:14} {}", e.0, e.1)).collect();
        say(&t.join("\n"), || json!(examples::ALL.iter().map(|e| json!({ "name": e.0, "about": e.1 })).collect::<Vec<_>>()));
        return Ok(());
    }
    let out = output.ok_or_else(|| Error::invalid("name the file to write, for example: genga new room.genga --example room"))?;
    let out = if out.extension().is_none() { out.with_extension("genga") } else { out };
    if !out.extension().is_some_and(|e| e == "genga") {
        return Err(Error::invalid(format!("{}: a new document ends in .genga", out.display())));
    }
    if out.exists() && !force {
        return Err(Error::io(&out, "exists already; --force replaces it"));
    }
    let mut s = match &example {
        Some(e) => examples::build(e)?,
        None => Session::new(),
    };
    s.save(Some(&out))?;
    say(&format!("{} ({} objects)", out.display(), s.doc.objects.len()), || json!({ "path": out, "objects": s.doc.objects.len() }));
    Ok(())
}
fn connect_(program: Option<String>, write: Option<PathBuf>) -> Result<()> {
    if let Some(folder) = write {
        let files = connect::write(&folder)?;
        say(&format!("{}\nStart Claude Code in {} and allow the server \"genga\".", files.iter().map(|f| format!("wrote {}", f.display())).collect::<Vec<_>>().join("\n"), folder.display()), || json!({ "written": files }));
        return Ok(());
    }
    let mut ways = connect::ways();
    if let Some(p) = &program {
        let plain = |s: &str| s.to_lowercase().replace([' ', '-', '_'], "");
        ways.retain(|w| plain(w.program).contains(&plain(p)));
        if ways.is_empty() {
            return Err(Error::not_found("program", p, connect::ways().iter().map(|w| w.program)));
        }
    }
    let t: Vec<String> = ways.iter().map(|w| format!("{}: {}\n\n{}\n", w.program, w.how, w.text.lines().map(|l| format!("    {l}")).collect::<Vec<_>>().join("\n"))).collect();
    say(&t.join("\n"), || json!(ways.iter().map(|w| json!({ "program": w.program, "how": w.how, "text": w.text })).collect::<Vec<_>>()));
    Ok(())
}
/// For `doctor`: is a window open, and is there unsaved work of agents?
pub fn window_state() -> (Option<String>, usize) {
    let n = std::fs::read_dir(autosave::folder()).map_or(0, |d| d.count());
    (live::Client::connect("genga doctor").map(|c| c.version.clone()), n)
}
/// An empty document, for measuring.
pub fn empty() -> Session {
    Session::with(Doc::empty())
}
