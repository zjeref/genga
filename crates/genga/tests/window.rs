//! The MCP server and an open window: this test plays the window, the real program serves the agent.

use genga_agent::{live::Server, tools::{self, Desk}};
use genga_core::{Value, json};
use genga_ops::Session;
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}, mpsc},
    time::Duration,
};

/// What the window does with calls, on a thread of its own.
struct Window {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    session: Arc<Mutex<Session>>,
}
impl Window {
    fn open() -> Window {
        let stop = Arc::new(AtomicBool::new(false));
        let session = Arc::new(Mutex::new(Session::new()));
        let (ready, is_ready) = mpsc::channel();
        let (st, se) = (stop.clone(), session.clone());
        let thread = std::thread::spawn(move || {
            let (tx, rx) = mpsc::channel();
            let mut server = Server::start(move || _ = tx.send(())).unwrap();
            let mut python = genga_py::Python::new();
            ready.send(()).unwrap();
            while !st.load(Ordering::Relaxed) {
                let _ = rx.recv_timeout(Duration::from_millis(10));
                while let Some((c, reply)) = server.next() {
                    let r = tools::call(Desk { session: &mut se.lock().unwrap(), python: &mut python }, &c.tool, c.params);
                    reply(r);
                }
            }
        });
        is_ready.recv().unwrap();
        Window { stop, thread: Some(thread), session }
    }
    fn has(&self, name: &str) -> bool {
        self.session.lock().unwrap().doc.objects.contains_key(name)
    }
    fn close(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.take().unwrap().join().unwrap();
    }
}
struct Agent {
    child: Child,
    to: Option<ChildStdin>,
    from: BufReader<ChildStdout>,
    id: u64,
}
impl Agent {
    fn start(dir: &Path) -> Agent {
        let mut child = Command::new(env!("CARGO_BIN_EXE_genga")).arg("mcp").current_dir(dir).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut a = Agent { to: child.stdin.take(), from: BufReader::new(child.stdout.take().unwrap()), child, id: 0 };
        a.ask("initialize", json!({ "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "claude-code", "version": "2" } }));
        a
    }
    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        writeln!(self.to.as_mut().unwrap(), "{}", json!({ "jsonrpc": "2.0", "id": self.id, "method": method, "params": params })).unwrap();
        loop {
            let mut l = String::new();
            self.from.read_line(&mut l).unwrap();
            let v: Value = serde_json::from_str(&l).unwrap();
            if v["id"] == self.id {
                return v;
            }
        }
    }
    fn tool(&mut self, name: &str, args: Value) -> (String, bool) {
        let r = self.ask("tools/call", json!({ "name": name, "arguments": args }));
        (r["result"]["content"][0]["text"].as_str().unwrap().into(), r["result"]["isError"] == true)
    }
    fn end(mut self) {
        drop(self.to.take());
        assert!(self.child.wait().unwrap().success());
    }
}

#[test]
fn a_window_opens_and_closes_while_an_agent_works() {
    let dir = std::env::temp_dir().join(format!("genga-window-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // SAFETY: the only test of this program, no other thread yet; the program inherits it
    unsafe {
        std::env::set_var("XDG_DATA_HOME", &dir);
        std::env::set_var("XDG_CACHE_HOME", &dir);
    }
    let add = |n: &str| json!({ "ops": [{ "op": "object.add", "type": "cube", "name": n }] });
    let mut a = Agent::start(&dir);
    let (t, _) = a.tool("genga_run", add("Tower"));
    assert!(t.contains("No Genga window is open") && t.contains("Tower"), "{t}");

    let mut w = Window::open();
    let (t, _) = a.tool("genga_scene", json!({}));
    assert!(t.contains("window has opened") && t.contains("Tower"), "{t}");
    assert!(!a.tool("genga_scene", json!({})).0.contains("window has opened"), "said twice");
    let (t, bad) = a.tool("genga_scene", json!({ "use": "window" }));
    assert!(!bad && t.contains("shows the document") && t.contains("Tower") && w.has("Tower"), "{t}");
    a.tool("genga_run", add("Ball"));
    assert!(w.has("Ball"));
    assert!(w.session.lock().unwrap().history().0.last().unwrap().contains("Claude Code"));
    // the window's document has no file of its own yet
    assert!(w.session.lock().unwrap().doc.path.is_none());
    // a render in the window's process, into the agent's folder
    let (t, bad) = a.tool("genga_render", json!({ "path": "out.png", "width": 64, "height": 36 }));
    assert!(!bad && dir.join("out.png").exists(), "{t}");
    let (t, bad) = a.tool("genga_run", json!({ "ops": [{ "op": "object.delete", "objects": "Bell" }] }));
    assert!(bad && t.contains("Ball"), "{t}");
    // another agent comes straight into the window
    let mut b = Agent::start(&dir);
    let (t, _) = b.tool("genga_scene", json!({}));
    assert!(t.contains("open Genga window") && t.contains("Tower"), "{t}");
    b.end();

    w.close();
    let (t, bad) = a.tool("genga_scene", json!({}));
    assert!(bad && t.contains("closed"), "{t}");
    let (t, bad) = a.tool("genga_run", add("Door"));
    assert!(!bad, "{t}");
    let (t, _) = a.tool("genga_scene", json!({}));
    assert!(["Tower", "Ball", "Door"].iter().all(|n| t.contains(n)), "{t}");
    // a new window has the user's own work: it is left alone
    let mut w = Window::open();
    w.session.lock().unwrap().call("object.add", json!({ "type": "cone", "name": "Users" })).unwrap();
    let (t, _) = a.tool("genga_scene", json!({ "use": "window" }));
    assert!(t.contains("left as it is") && t.contains("Users") && !t.contains("Door"), "{t}");
    let clear = json!({ "ops": [{ "op": "scene.clear" }, { "op": "object.add", "type": "cube", "name": "Mine" }] });
    let (t, bad) = a.tool("genga_run", clear.clone());
    assert!(bad && t.contains("unsaved work") && w.has("Users") && !w.has("Mine"), "{t}");
    let (t, _) = a.tool("genga_scene", json!({ "use": "own" }));
    assert!(t.contains("Door") && !t.contains("Users"), "{t}");
    a.end();
    // one that comes straight in is told, may add to it, and may clear it only after it has been saved
    let mut b = Agent::start(&dir);
    let (t, bad) = b.tool("genga_run", add("Extra"));
    assert!(!bad && t.contains("unsaved work of the user") && w.has("Extra"), "{t}");
    assert!(b.tool("genga_run", clear.clone()).1 && w.has("Users"));
    b.tool("genga_run", json!({ "ops": [{ "op": "file.save", "path": "users.genga" }] }));
    let (t, bad) = b.tool("genga_run", clear);
    assert!(!bad && !w.has("Users") && w.has("Mine") && dir.join("users.genga").exists(), "{t}");
    b.end();
    w.close();
    std::fs::remove_dir_all(&dir).unwrap();
}
