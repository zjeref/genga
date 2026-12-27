//! Where a command works: on a file, on nothing yet, or in the open window.

use genga_agent::{jobs, live, tools::{self, Answer, Desk}};
use genga_core::{Doc, Error, Result, Value, json};
use genga_ops::Session;
use std::io::{IsTerminal, Write};

pub enum Place {
    Own(Box<Session>, Box<genga_py::Python>),
    Window(live::Client),
}
impl Place {
    /// `None`: the window.
    pub fn open(file: Option<&str>) -> Result<Place> {
        let Some(file) = file else {
            return live::Client::connect("the command line").map(Place::Window).ok_or_else(|| Error::invalid("no Genga window is open; start one with \"genga\", or name a file instead of --live"));
        };
        let mut s = open(file)?;
        s.on_progress = Some(Box::new(|done, what| {
            bar(done, what);
            true
        }));
        Ok(Place::Own(Box::new(s), Box::new(genga_py::Python::new())))
    }
    /// One operator: result and warnings.
    pub fn op(&mut self, op: &str, params: Value) -> Result<(Value, Vec<String>)> {
        let r = match self {
            Place::Own(s, _) => s.call(op, params).map(|r| (r.result, r.warnings)),
            Place::Window(c) => {
                let a = c.call_with("operator", json!({ "op": op, "params": params }), &mut tick)?;
                let mut v: Value = serde_json::from_str(&a.text)?;
                Ok((v["result"].take(), serde_json::from_value(v["warnings"].take()).unwrap_or_default()))
            }
        };
        clear();
        r
    }
    /// One of the tools that agents use, waiting for its job if it starts one.
    pub fn tool(&mut self, name: &str, params: Value) -> Result<Answer> {
        let r = self.once(name, params).and_then(|a| match jobs::started(&a) {
            Some(id) => self.wait(id),
            None => Ok(a),
        });
        clear();
        r
    }
    fn once(&mut self, name: &str, params: Value) -> Result<Answer> {
        match self {
            Place::Own(s, python) => tools::call(Desk { session: s, python }, name, params),
            Place::Window(c) => c.call_with(name, params, &mut tick),
        }
    }
    fn wait(&mut self, id: u64) -> Result<Answer> {
        loop {
            let s: jobs::State = match self {
                Place::Own(..) => jobs::state(id)?,
                Place::Window(c) => serde_json::from_str(&c.call("job_state", json!({ "id": id }))?.text)?,
            };
            if s.finished {
                return self.once("genga_job", json!({ "id": id }));
            }
            bar(s.done, &s.now);
            std::thread::sleep(std::time::Duration::from_millis(80));
        }
    }
}
fn tick(news: Option<(f32, &str)>) -> bool {
    if let Some((done, what)) = news {
        bar(done, what);
    }
    true
}

/// A document from a file of any kind we can read.
pub fn open(file: &str) -> Result<Session> {
    let (s, warnings) = match file {
        "new" => (Session::new(), vec![]),
        "empty" => (Session::with(Doc::empty()), vec![]),
        p if p.to_lowercase().ends_with(".genga") => Session::open(p)?,
        p => {
            if !std::path::Path::new(p).exists() {
                return Err(Error::io(p, "there is no such file (\"new\" and \"empty\" start a document without one)"));
            }
            let mut s = Session::with(Doc::empty());
            let r = s.call("file.open", json!({ "path": p }))?;
            // the file it came from is not one to save to
            s.doc.path = None;
            (s, r.warnings)
        }
    };
    warnings.iter().for_each(|w| warn(w));
    Ok(s)
}
pub fn warn(w: &str) {
    clear();
    eprintln!("warning: {w}");
}

/// Progress in one line, only where a person watches.
pub fn bar(done: f32, what: &str) {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    static LAST: AtomicU32 = AtomicU32::new(u32::MAX);
    if !std::io::stderr().is_terminal() {
        return;
    }
    let p = (done.clamp(0.0, 1.0) * 1000.0) as u32;
    if LAST.swap(p, Relaxed) == p {
        return;
    }
    let full = (done.clamp(0.0, 1.0) * 30.0) as usize;
    let what: String = what.chars().take(40).collect();
    eprint!("\r\x1b[K[{}{}] {:3.0} % {what}", "=".repeat(full), " ".repeat(30 - full), done * 100.0);
    let _ = std::io::stderr().flush();
}
pub fn clear() {
    if std::io::stderr().is_terminal() {
        eprint!("\r\x1b[K");
    }
}
