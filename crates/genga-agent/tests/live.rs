//! The link to the window: a thread plays the window, clients come and go.

use genga_agent::{live::{Client, Server}, tools::{self, Desk}};
use genga_core::{Value, json};
use genga_ops::Session;
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpStream,
    sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc},
    time::{Duration, Instant},
};

/// Answers calls like the window does, until told to stop; gives the document back.
fn window(stop: Arc<AtomicBool>) -> std::thread::JoinHandle<Session> {
    let (ready, is_ready) = mpsc::channel();
    let t = std::thread::spawn(move || {
        let (tx, rx) = mpsc::channel();
        let mut server = Server::start(move || { let _ = tx.send(()); }).unwrap();
        ready.send(()).unwrap();
        let mut s = Session::new();
        let mut python = genga_py::Python::new();
        while !stop.load(Ordering::Relaxed) {
            let _ = rx.recv_timeout(Duration::from_millis(20));
            while let Some((c, reply)) = server.next() {
                if c.tool == "slow" {
                    // answered from another thread, much later
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(300));
                        reply(Ok(format!("slow for {}", c.client).into()));
                    });
                    continue;
                }
                reply(tools::call(Desk { session: &mut s, python: &mut python }, &c.tool, c.params));
            }
        }
        s
    });
    is_ready.recv().unwrap();
    t
}

#[test]
fn agents_work_in_the_window() {
    let dir = std::env::temp_dir().join(format!("genga-live-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // SAFETY: the only test of this program, no other thread yet
    unsafe {
        std::env::set_var("XDG_DATA_HOME", &dir);
        std::env::set_var("XDG_CACHE_HOME", &dir);
    }
    assert!(Client::connect("early").is_none());
    let stop = Arc::new(AtomicBool::new(false));
    let w = window(stop.clone());
    let file = dir.join("genga/live.json");
    let info: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    #[cfg(unix)]
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&file).unwrap().permissions()) & 0o777, 0o600);

    let mut a = Client::connect("Claude Code").unwrap();
    let mut b = Client::connect("command line").unwrap();
    let r = a.call("genga_run", json!({ "ops": [{ "op": "object.add", "type": "sphere", "name": "Ball" }] })).unwrap();
    assert!(r.text.contains("Ball"), "{}", r.text);
    // both see one document
    let r: Value = serde_json::from_str(&b.call("operator", json!({ "op": "object.info", "params": { "objects": "Ball" } })).unwrap().text).unwrap();
    assert!(r["result"].to_string().contains("Ball") && r["warnings"].is_array(), "{r}");
    let e = b.call("operator", json!({ "op": "object.add", "params": { "type": "cubus" } })).unwrap_err().to_string();
    assert!(e.contains("cube"), "{e}");
    // file names are the caller's
    b.call("operator", json!({ "op": "file.save", "params": { "path": "from_client.genga" } })).unwrap();
    assert!(std::path::Path::new("from_client.genga").exists());
    std::fs::remove_file("from_client.genga").unwrap();
    // a slow answer to one does not hold the other up
    let t = Instant::now();
    let slow = std::thread::spawn(move || (a.call("slow", json!({})).unwrap().text, a));
    std::thread::sleep(Duration::from_millis(50));
    b.call("genga_scene", json!({})).unwrap();
    assert!(t.elapsed() < Duration::from_millis(280), "{:?}", t.elapsed());
    let (text, mut a) = slow.join().unwrap();
    assert_eq!(text, "slow for Claude Code");
    // latency of a small call
    let t = Instant::now();
    for _ in 0..50 {
        b.call("operator", json!({ "op": "prop.get", "params": { "kind": "object", "name": "Ball", "path": "location" } })).unwrap();
    }
    println!("one call over the link: {:.2} ms", t.elapsed().as_secs_f32() * 20.0);

    // strangers get nothing
    let port = info["port"].as_u64().unwrap() as u16;
    for hello in ["{\"genga\": 1, \"secret\": \"0000\"}\n", "GET / HTTP/1.1\r\n\r\n", "\n"] {
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.write_all(hello.as_bytes()).unwrap();
        let _ = c.write_all(b"{\"id\": 1, \"tool\": \"operator\", \"params\": {\"op\": \"scene.clear\"}}\n");
        let mut l = String::new();
        let _ = BufReader::new(c).read_line(&mut l);
        assert_eq!(l, "");
    }
    // a newer window took the first place and has closed, another one has crashed: this one is still found
    std::fs::remove_file(&file).unwrap();
    let crashed = dir.join("genga/live-1.json");
    std::fs::write(&crashed, json!({ "port": 1, "secret": "0000", "pid": 1 }).to_string()).unwrap();
    assert!(Client::connect("again").is_some() && !crashed.exists());
    std::fs::write(&file, info.to_string()).unwrap();
    // the window closes: the next call says so, the file is gone, nobody can connect
    a.call("status", json!({})).unwrap();
    stop.store(true, Ordering::Relaxed);
    let s = w.join().unwrap();
    assert!(s.doc.object("Ball").is_ok());
    assert!(s.history().0.iter().any(|h| h.contains("Claude Code")), "{:?}", s.history());
    assert!(a.call("genga_scene", json!({})).unwrap_err().to_string().contains("closed"));
    assert!(a.is_lost() && !file.exists() && Client::connect("late").is_none());
    // a file left by a crash does not disturb
    std::fs::write(&file, info.to_string()).unwrap();
    assert!(Client::connect("late").is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}
