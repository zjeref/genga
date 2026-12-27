//! Starts the real program and talks MCP to it over stdin and stdout, as Claude Code does.

use genga_core::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    time::Instant,
};

struct Agent {
    child: Child,
    to: Option<ChildStdin>,
    from: BufReader<ChildStdout>,
    id: u64,
    dir: PathBuf,
    /// notifications that came between
    notes: Vec<Value>,
    modern: bool,
}
fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("genga-mcp-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}
fn genga(dir: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_genga"));
    c.current_dir(dir).env("XDG_CACHE_HOME", dir.join("cache")).env("XDG_DATA_HOME", dir.join("data")).env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY");
    c
}
impl Agent {
    fn start(name: &str, args: &[&str], modern: bool) -> Agent {
        let dir = folder(name);
        let mut child = genga(&dir).arg("mcp").args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn().unwrap();
        let (to, from) = (child.stdin.take(), BufReader::new(child.stdout.take().unwrap()));
        Agent { child, to, from, id: 0, dir, notes: vec![], modern }
    }
    fn send(&mut self, text: &str) {
        let to = self.to.as_mut().unwrap();
        to.write_all(text.as_bytes()).unwrap();
        to.write_all(b"\n").unwrap();
        to.flush().unwrap();
    }
    fn read(&mut self) -> Value {
        let mut l = String::new();
        self.from.read_line(&mut l).unwrap();
        // nothing but protocol may come out
        serde_json::from_str(&l).unwrap_or_else(|e| panic!("{e}: {l:?}"))
    }
    fn post(&mut self, method: &str, mut params: Value, token: Option<&str>) -> u64 {
        self.id += 1;
        if self.modern {
            params["_meta"] = json!({ "io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientInfo": { "name": "test", "version": "1" }, "io.modelcontextprotocol/clientCapabilities": {} });
        }
        if let Some(t) = token {
            params["_meta"]["progressToken"] = json!(t);
        }
        self.send(&json!({ "jsonrpc": "2.0", "id": self.id, "method": method, "params": params }).to_string());
        self.id
    }
    fn wait(&mut self, id: u64) -> Value {
        loop {
            let v = self.read();
            assert_eq!(v["jsonrpc"], "2.0");
            if v["id"] == id {
                return v;
            }
            self.notes.push(v);
        }
    }
    fn ask(&mut self, method: &str, params: Value) -> Value {
        let id = self.post(method, params, None);
        self.wait(id)
    }
    /// text, pictures, failed
    fn tool(&mut self, name: &str, args: Value) -> (String, Vec<image::DynamicImage>, bool) {
        let r = self.ask("tools/call", json!({ "name": name, "arguments": args }));
        let r = &r["result"];
        assert!(r.is_object(), "{name}");
        let mut text = String::new();
        let mut images = vec![];
        for c in r["content"].as_array().unwrap() {
            match c["type"].as_str().unwrap() {
                "text" => text.push_str(c["text"].as_str().unwrap()),
                _ => {
                    use base64::Engine;
                    let b = base64::engine::general_purpose::STANDARD.decode(c["data"].as_str().unwrap()).unwrap();
                    let i = image::load_from_memory(&b).unwrap();
                    assert!(i.width() * i.height() <= 1_260_000 && b.len() < 1_500_000);
                    images.push(i);
                }
            }
        }
        (text, images, r["isError"] == true)
    }
    fn good(&mut self, name: &str, args: Value) -> (String, Vec<image::DynamicImage>) {
        let (t, i, failed) = self.tool(name, args);
        assert!(!failed, "{t}");
        (t, i)
    }
    /// The error, which has to contain these words.
    fn bad(&mut self, name: &str, args: Value, words: &[&str]) -> String {
        let (t, _, failed) = self.tool(name, args.clone());
        assert!(failed, "{name} {args} was accepted: {t}");
        for w in words {
            assert!(t.contains(w), "{name} {args}\n{t}\ndoes not say \"{w}\"");
        }
        assert!(t.len() < 1500, "too long: {t}");
        t
    }
    fn end(mut self) {
        drop(self.to.take());
        assert!(self.child.wait().unwrap().success());
        std::fs::remove_dir_all(&self.dir).unwrap();
    }
}
/// Different enough from one plain colour to show something.
fn shows_something(i: &image::DynamicImage) -> bool {
    let g = i.to_luma8();
    let (lo, hi) = g.pixels().fold((255, 0), |(a, b), p| (p[0].min(a), p[0].max(b)));
    hi - lo > 60
}

#[test]
fn a_session_with_the_handshake() {
    let t = Instant::now();
    let mut a = Agent::start("old", &[], false);
    let r = a.ask("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "claude-code", "version": "2" } }));
    println!("first answer after {:?}", t.elapsed());
    assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
    assert!(r["result"]["instructions"].as_str().unwrap().contains("genga_run"));
    a.send(r#"{"jsonrpc": "2.0", "method": "notifications/initialized"}"#);
    assert_eq!(a.ask("ping", json!({}))["result"], json!({}));
    let tools = a.ask("tools/list", json!({}))["result"]["tools"].as_array().unwrap().clone();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["genga_help", "genga_run", "genga_scene", "genga_look", "genga_render", "genga_film", "genga_job", "genga_python"]);
    for t in &tools {
        assert!(t["inputSchema"]["type"] == "object" && t["annotations"]["readOnlyHint"].is_boolean() && t["description"].as_str().unwrap().len() > 40);
    }

    let (t, _) = a.good("genga_scene", json!({}));
    assert!(t.contains("No Genga window is open") && t.contains("Cube"), "{t}");
    // ten steps, one undo step
    let ops = json!([
        { "op": "scene.clear" },
        { "op": "object.add", "type": "plane", "name": "Floor", "size": 8, "color": "#b8b2a6" },
        { "op": "object.add", "type": "rounded_box", "name": "Table", "size": [1.4, 0.8, 0.74], "location": [0, 0, 0.37] },
        { "op": "material.add", "preset": "wood", "objects": "Table" },
        { "op": "object.add", "type": "sphere", "name": "Ball", "size": 0.3, "color": "#d33" },
        { "op": "place.on", "objects": "Ball", "target": "Table" },
        { "op": "object.add", "type": "cylinder", "name": "Lamp", "size": [0.1, 0.1, 0.5], "color": "gold" },
        { "op": "place.on", "objects": "Lamp", "target": "Table", "at": [0.5, 0.2] },
        { "op": "light.rig", "preset": "studio" },
        { "op": "camera.frame", "objects": ["Table", "Ball", "Lamp"], "direction": "three_quarter" }
    ]);
    let (t, i) = a.good("genga_run", json!({ "ops": ops, "look": { "engine": "solid" } }));
    assert!(i.len() == 1 && shows_something(&i[0]), "{t}");
    let (t, _) = a.good("genga_run", json!({ "ops": [{ "op": "edit.history" }] }));
    assert_eq!(t.matches("Claude Code").count(), 1, "{t}");
    for v in [json!({ "view": "sheet" }), json!({ "view": "front", "objects": "Ball" }), json!({ "view": [1, -1, 0.3], "engine": "solid", "wire": true, "labels": true }), json!({ "frames": 4, "engine": "solid" }), json!({ "view": "turntable" })] {
        let (t, i) = a.good("genga_look", v.clone());
        assert!(i.len() == 1 && shows_something(&i[0]) && !t.is_empty(), "{v}: {t}");
    }

    // mistakes
    a.bad("genga_run", json!({ "ops": [{ "op": "object.ad", "type": "cube" }] }), &["object.add"]);
    a.bad("genga_run", json!({ "ops": [{ "op": "object.add", "type": "cube", "name": "New" }, { "op": "object.transform", "objects": "Tabel", "move": [1, 0, 0] }] }), &["tep 2", "Table"]);
    assert!(!a.good("genga_scene", json!({})).0.contains("New"));
    a.bad("genga_run", json!({ "ops": [{ "op": "object.add", "type": "cube", "colour_of_it": "red" }] }), &["colour_of_it", "color"]);
    a.bad("genga_run", json!({ "ops": [{ "op": "object.transform", "objects": "Ball", "location": "high" }] }), &["location", "[x, y, z]"]);
    a.bad("genga_run", json!({ "ops": [{ "op": "file.open", "path": "nothing.genga" }] }), &["nothing.genga"]);
    a.bad("genga_run", json!({ "ops": [{ "op": "material.add", "preset": "woood" }] }), &["wood"]);
    a.bad("genga_run", json!({ "ops": [] }), &["ops"]);
    a.bad("genga_run", json!({ "ops": "make a chair" }), &["op"]);
    a.bad("genga_run", json!({}), &["ops"]);
    a.bad("genga_look", json!({ "view": "from the moon" }), &["sheet"]);
    a.bad("genga_look", json!({ "objects": "Moon" }), &["Moon"]);
    a.bad("genga_look", json!({ "veiw": "top" }), &["view"]);
    a.bad("genga_render", json!({ "path": "a.mp4" }), &["genga_film"]);
    a.bad("genga_film", json!({}), &["path"]);
    a.bad("genga_job", json!({ "id": 99 }), &["99"]);
    a.bad("genga_help", json!({ "operator": "object.explode" }), &["object.explode"]);
    a.bad("genga_python", json!({ "file": "none.py" }), &["none.py"]);
    // sizes nobody can want
    for (v, w) in [(json!({ "op": "object.add", "type": "sphere", "params": { "segments": 4_000_000_000u64, "rings": 1_000_000 } }), ""), (json!({ "op": "place.grid", "objects": "Ball", "count": [100000, 100000] }), ""), (json!({ "op": "scene.set", "width": 4_000_000_000u64 }), "")] {
        a.bad("genga_run", json!({ "ops": [v] }), &[w]);
    }
    a.good("genga_run", json!({ "ops": [{ "op": "object.transform", "objects": "Ball", "location": [1e30, 0, 0] }] }));
    a.good("genga_look", json!({ "engine": "solid" }));
    a.good("genga_look", json!({ "view": "sheet" }));
    a.good("genga_run", json!({ "ops": [{ "op": "edit.undo" }] }));

    // a render is a job that is waited for, with progress
    let id = a.post("tools/call", json!({ "name": "genga_render", "arguments": { "path": "sub/out.png", "width": 160, "height": 90 } }), Some("tok"));
    let r = a.wait(id);
    assert!(r["result"]["isError"] == false, "{r}");
    assert_eq!(image::open(a.dir.join("sub/out.png")).unwrap().width(), 160);
    // one side is enough
    a.good("genga_render", json!({ "path": "tall.jpg", "height": 90, "samples": 2 }));
    let size = image::open(a.dir.join("tall.jpg")).unwrap();
    assert_eq!((size.width(), size.height()), (160, 90));
    a.bad("genga_render", json!({ "engine": "octane" }), &["PATH, FAST, TOON, SOLID"]);
    assert!(a.notes.iter().all(|n| n["method"] == "notifications/progress" && n["params"]["progressToken"] == "tok"));

    // resources and prompts
    let r = a.ask("resources/list", json!({}));
    for uri in r["result"]["resources"].as_array().unwrap().iter().map(|r| r["uri"].as_str().unwrap().to_string()).collect::<Vec<_>>() {
        let r = a.ask("resources/read", json!({ "uri": uri }));
        let c = &r["result"]["contents"][0];
        assert!(c["text"].as_str().or(c["blob"].as_str()).is_some_and(|t| t.len() > 100), "{uri}: {r}");
    }
    assert_eq!(a.ask("resources/read", json!({ "uri": "genga://nothing" }))["error"]["code"], -32002);
    for p in a.ask("prompts/list", json!({}))["result"]["prompts"].as_array().unwrap().clone() {
        let r = a.ask("prompts/get", json!({ "name": p["name"], "arguments": { "description": "a lighthouse", "object": "Ball", "story": "a cat jumps", "wish": "warmer" } }));
        let t = r["result"]["messages"][0]["content"]["text"].as_str().unwrap();
        assert!(!t.contains('{') || !t.contains("{description}") && !t.contains("{path}"), "{t}");
    }

    // nonsense does not stop the server
    a.send("this is not JSON");
    assert_eq!(a.read()["error"]["code"], -32700);
    assert_eq!(a.ask("tools/call", json!({ "name": "genga_rnu", "arguments": {} }))["error"]["code"], -32602);
    assert_eq!(a.ask("wish/list", json!({}))["error"]["code"], -32601);
    a.send(r#"[{"jsonrpc": "2.0", "id": "x", "method": "ping"}, {"jsonrpc": "2.0", "method": "notifications/whatever"}]"#);
    assert_eq!(a.read()["id"], "x");
    // the work is in a copy although nothing was saved
    a.good("genga_run", json!({ "ops": [{ "op": "object.rename", "object": "Ball", "name": "Kept" }] }));
    let dir = a.dir.clone();
    drop(a.to.take());
    assert!(a.child.wait().unwrap().success());
    let copy = std::fs::read_dir(dir.join("cache/genga/agent")).unwrap().map(|f| f.unwrap().path()).max().unwrap();
    let out = genga(&dir).args(["info", "--json"]).arg(&copy).output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("Kept"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_session_without_handshake() {
    let mut a = Agent::start("new", &[], true);
    let r = a.ask("server/discover", json!({}));
    let r = &r["result"];
    assert_eq!((&r["supportedVersions"][0], &r["resultType"]), (&json!("2026-07-28"), &json!("complete")));
    assert!(r["ttlMs"].is_number() && r["cacheScope"].is_string());
    let r = a.ask("tools/list", json!({}));
    assert!(r["result"]["ttlMs"].is_number() && r["result"]["_meta"]["io.modelcontextprotocol/serverInfo"]["name"] == "genga");
    let r = a.ask("tools/call", json!({ "name": "genga_scene", "arguments": {} }));
    assert_eq!(r["result"]["resultType"], "complete");
    a.send(r#"{"jsonrpc": "2.0", "id": 77, "method": "tools/list", "params": {"_meta": {"io.modelcontextprotocol/protocolVersion": "2099-01-01"}}}"#);
    let r = a.read();
    assert_eq!((&r["id"], &r["error"]["code"], &r["error"]["data"]["requested"]), (&json!(77), &json!(-32022), &json!("2099-01-01")));
    a.end();
}

#[test]
fn cancelled_work_gets_no_answer() {
    let mut a = Agent::start("cancel", &[], true);
    a.good("genga_run", json!({ "ops": [{ "op": "scene.set", "width": 1600, "height": 1000 }] }));
    let id = a.post("tools/call", json!({ "name": "genga_render", "arguments": { "path": "big.png" } }), Some("t"));
    // the next one waits behind it
    let queued = a.post("tools/call", json!({ "name": "genga_run", "arguments": { "ops": [{ "op": "scene.clear" }] } }), None);
    for i in [queued, id] {
        a.send(&json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": i } }).to_string());
    }
    let (t, _) = a.good("genga_scene", json!({}));
    assert!(t.contains("Cube"), "the queued call was carried out: {t}");
    assert!(a.notes.iter().all(|n| n["method"] == "notifications/progress"), "{:?}", a.notes);
    a.end();
}

#[test]
fn the_command_line() {
    let dir = folder("cli");
    let run = |args: &[&str]| {
        let o = genga(&dir).args(args).output().unwrap();
        (o.status.code().unwrap(), String::from_utf8_lossy(&o.stdout).to_string(), String::from_utf8_lossy(&o.stderr).to_string())
    };
    // no display: help instead of a window
    let (c, out, _) = run(&[]);
    assert!(c == 0 && out.contains("connect") && out.contains("Guides"), "{out}");
    assert_eq!(run(&["nonsense"]).0, 1);
    assert_eq!(run(&["render"]).0, 2);
    let (c, _, err) = run(&["call", "new", "object.add", r#"{"type": "torus", "name": "Ring"}"#, "object.add", r#"{"type": "cube", "name": "Box", "location": [3, 0, 0]}"#, "--save", "a.genga"]);
    assert!(c == 0 && err.contains("a.genga"), "{err}");
    let (_, out, _) = run(&["info", "a.genga"]);
    assert!(out.contains("Ring") && out.contains("Box"), "{out}");
    let v: Value = serde_json::from_str(&run(&["info", "a.genga", "--json"]).1).unwrap();
    assert!(v["objects"].to_string().contains("Ring"));
    let (c, out, err) = run(&["look", "a.genga", "--engine", "solid", "--view", "sheet", "-o", "look.png"]);
    assert!(c == 0 && shows_something(&image::open(dir.join("look.png")).unwrap()), "{out}{err}");
    let (c, _, err) = run(&["call", "a.genga", "object.info", r#"{"objects": "Rnig"}"#]);
    assert!(c == 1 && err.contains("Ring"), "{err}");
    let (c, out, _) = run(&["call", "a.genga", "object.info", r#"{"objects": "Rnig"}"#, "--json"]);
    assert!(c == 1 && serde_json::from_str::<Value>(&out).unwrap()["error"].as_str().unwrap().contains("Ring"));
    std::fs::write(dir.join("steps.json"), r#"[{"op": "object.delete", "objects": "Box"}, {"op": "object.rename", "object": "Ring", "name": "Torus"}]"#).unwrap();
    assert_eq!(run(&["call", "a.genga", "@steps.json", "--save"]).0, 0);
    let (_, out, _) = run(&["info", "a.genga"]);
    assert!(out.contains("Torus") && !out.contains("Box"), "{out}");
    // stays what it is
    assert_eq!(run(&["new", "a.genga"]).0, 1);
    assert_eq!(run(&["new", "b"]).0, 0);
    assert!(dir.join("b.genga").exists());
    assert!(run(&["help", "object.add"]).1.contains("rounded_box"));
    assert!(run(&["help", "round", "the", "edges"]).1.contains("bevel") || run(&["help", "chairs", "around", "a", "table"]).1.contains("place.ring"));
    assert!(run(&["help", "materials"]).1.contains("# Materials"));
    assert!(run(&["help", "--all"]).1.matches("\n### ").count() > 60);
    let v: Value = serde_json::from_str(&run(&["help", "--json"]).1).unwrap();
    assert!(v.as_array().unwrap().iter().all(|o| o["parameters"].is_object()));
    assert!(run(&["connect"]).1.contains("claude mcp add"));
    assert_eq!(run(&["connect", "--write", "."]).0, 0);
    assert!(dir.join(".mcp.json").exists() && dir.join(".claude/skills/genga/SKILL.md").exists());
    let (c, out, err) = run(&["doctor"]);
    assert!(c == 0 && out.contains("renders on"), "{out}{err}");

    // line by line
    let mut p = genga(&dir).args(["call", "new", "--stdio"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    p.stdin.take().unwrap().write_all(b"{\"id\": 1, \"op\": \"object.add\", \"params\": {\"type\": \"cone\"}}\nrubbish\n{\"id\": 2, \"op\": \"object.info\", \"params\": {\"objects\": \"Cnoe\"}}\n").unwrap();
    let out = String::from_utf8(p.wait_with_output().unwrap().stdout).unwrap();
    let l: Vec<Value> = out.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert!(l.len() == 3 && l[0]["result"].is_object() && l[1]["error"].is_string() && l[2]["error"].as_str().unwrap().contains("Cone"), "{out}");
    std::fs::remove_dir_all(&dir).unwrap();
}
