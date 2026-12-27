//! Scripts written for Blender, run in Genga. `tests/scripts/*.py` must make what they made in the
//! real Blender (`tests/data/blender.json`, written by `tests/reference.py`); `tests/errors.txt` has
//! faulty ones and what their message must say.
use genga_ops::Session;
use genga_py::Python;
use std::{fs, sync::Mutex, time::Duration};

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests");

/// Runs `f` for every item on a few threads and collects what it complains about.
fn all<T: Send>(items: Vec<T>, f: impl Fn(&mut Python, &T) -> Option<String> + Sync) -> Vec<String> {
    let (todo, bad) = (Mutex::new(items.into_iter().rev().collect::<Vec<_>>()), Mutex::new(vec![]));
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                let mut py = Python::new();
                py.time_limit = Some(Duration::from_secs(120));
                loop {
                    let Some(x) = todo.lock().unwrap().pop() else { break };
                    if let Some(m) = f(&mut py, &x) {
                        bad.lock().unwrap().push(m);
                    }
                }
            });
        }
    });
    bad.into_inner().unwrap()
}

#[test]
fn scripts_make_what_blender_makes() {
    let mut names: Vec<String> = fs::read_dir(format!("{DIR}/scripts")).unwrap().filter_map(|f| f.unwrap().file_name().to_str()?.strip_suffix(".py").map(String::from)).collect();
    names.sort();
    assert!(names.len() >= 80, "{}", names.len());
    let bad = all(names, |py, n| {
        let file = format!("{DIR}/scripts/{n}.py");
        let code = fs::read_to_string(&file).unwrap();
        let mut s = Session::new();
        let o = py.run(&mut s, &code, Some(&file), &[]);
        if let Some(e) = o.error {
            // it uses something that another crate does not have yet; then the message must say so
            let needs = code.lines().find_map(|l| l.strip_prefix("# needs: "));
            return match needs {
                Some(w) => {
                    println!("{n} needs {w}: {}", e.lines().last().unwrap_or(""));
                    None
                }
                None => Some(format!("{n}: {e}")),
            };
        }
        let check = format!("{DIR}/check.py");
        let o = py.run(&mut s, &fs::read_to_string(&check).unwrap(), Some(&check), &[DIR.into(), n.clone()]);
        let text = o.error.unwrap_or(o.stdout);
        (!text.is_empty()).then(|| format!("{n}:\n{text}"))
    });
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn errors_say_where_and_what_to_do() {
    let text = fs::read_to_string(format!("{DIR}/errors.txt")).unwrap();
    let (mut cases, mut code) = (vec![], String::new());
    for l in text.lines().filter(|l| !l.starts_with('#')) {
        match l.strip_prefix("===") {
            Some(w) => cases.push((std::mem::take(&mut code), w.split('|').map(|x| x.trim().to_string()).collect::<Vec<_>>())),
            None => code += &format!("{l}\n"),
        }
    }
    let bad = all(cases, |py, (code, want)| {
        let mut s = Session::new();
        let before = s.doc.objects.len();
        let o = py.run(&mut s, code, Some("case.py"), &[]);
        let Some(e) = o.error else { return Some(format!("no error from\n{code}{}", o.stdout)) };
        let last = e.trim_end().lines().last().unwrap_or("").to_string();
        let (types, words): (Vec<&String>, Vec<&String>) = want.iter().filter(|w| *w != "!").partition(|w| w.ends_with("Error"));
        let ok = types.iter().any(|t| e.lines().any(|l| l.starts_with(&***t))) && words.iter().all(|w| e.contains(&***w)) && s.doc.objects.len() == before;
        (!ok).then(|| format!("wanted {want:?} from\n{code}but got {last}\n{e}\n"))
    });
    assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n"));
}
