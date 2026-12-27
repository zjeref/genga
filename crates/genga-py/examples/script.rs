//! Run a script in Genga: `script [--new|--open file.genga] [--save file.genga] [--limit seconds] script.py [args]`
use genga_ops::Session;
use std::time::{Duration, Instant};

fn main() {
    let mut a = std::env::args().skip(1).peekable();
    let (mut s, mut save, mut py) = (Session::new(), None, genga_py::Python::new());
    while let Some(o) = a.next_if(|x| x.starts_with("--")) {
        match &*o {
            "--open" => s = Session::open(a.next().unwrap()).unwrap().0,
            "--save" => save = a.next(),
            "--limit" => py.time_limit = a.next().and_then(|t| t.parse().ok()).map(Duration::from_secs_f32),
            _ => {}
        }
    }
    let file = a.next().expect("a script");
    let args: Vec<String> = a.collect();
    let code = std::fs::read_to_string(&file).unwrap();
    let t = Instant::now();
    if std::env::var("GENGA_TIME").is_ok() {
        let o = py.run(&mut s, "1", None, &[]);
        eprintln!("start-up {:?} {:?}", t.elapsed(), o.error);
    }
    let t = Instant::now();
    let o = py.run(&mut s, &code, Some(&file), &args);
    print!("{}", o.stdout);
    if let Some(v) = o.value { println!("=> {v}"); }
    if std::env::var("GENGA_TIME").is_ok() { eprintln!("script {:?}", t.elapsed()); }
    if let Some(e) = &o.error { eprintln!("{e}"); }
    if let Some(p) = save { s.save(Some(p.as_ref())).unwrap(); }
    std::process::exit(o.error.is_some() as i32);
}
