//! Lists the Python files, so that they can be handed to a CPython outside; the interpreter gets
//! them compiled, through a macro that cargo does not see as input.
use std::{fs, path::Path};

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let mut all: Vec<_> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    all.sort();
    for p in all {
        if p.is_dir() {
            if p.file_name().unwrap() != "__pycache__" {
                walk(root, &p, out);
            }
        } else if p.extension().is_some_and(|e| e == "py") {
            let name = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            out.push(format!("({name:?}, include_str!({:?})),", p.to_string_lossy()));
        }
    }
}
fn main() {
    println!("cargo:rerun-if-changed=python");
    println!("cargo:rerun-if-changed=build.rs");
    let root = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("python");
    let mut out = vec![];
    walk(&root, &root, &mut out);
    fs::write(Path::new(&std::env::var("OUT_DIR").unwrap()).join("sources.rs"), format!("[{}]", out.join("\n"))).unwrap();
}
