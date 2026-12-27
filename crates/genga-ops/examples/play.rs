//! Run operators from a file and draw the result: `play script.json out.png [size]`.
//!
//! The script is a list of pictures; each is a list of calls `["mesh.extrude", {...}]` that starts with
//! the start-up scene (`["empty"]` as the first entry starts with nothing). Every picture shows all mesh
//! objects, looking along `["view", [x, y, z]]`.

use genga_core::{preview::*, *};
use genga_ops::Session;

fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let text = std::fs::read_to_string(&a[0]).map_err(|e| Error::io(&a[0], e))?;
    let list: Vec<Vec<Vec<Value>>> = serde_json::from_str(&text)?;
    let size: usize = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(320);
    let columns = (list.len() as f32).sqrt().ceil() as usize;
    let mut out = Picture::new(columns * size, list.len().div_ceil(columns) * size);
    for (i, calls) in list.iter().enumerate() {
        let mut s = Session::new();
        let mut view_dir = vec3(-1.0, 1.6, -0.9);
        for c in calls {
            let name = c[0].as_str().unwrap_or("");
            match name {
                "empty" => s = Session::with(Doc::empty()),
                "view" => view_dir = serde_json::from_value(c[1].clone())?,
                _ => match s.call(name, c.get(1).cloned().unwrap_or(json!({}))) {
                    Ok(r) => println!("{i} {name}: {}{}", r.result, r.warnings.iter().map(|w| format!("\n    note: {w}")).collect::<String>()),
                    Err(e) => println!("{i} {name} FAILED: {e}"),
                },
            }
        }
        let e = s.eval();
        let items: Vec<Item> = s.doc.objects.iter().filter_map(|(n, _)| s.doc.mesh_of(n).ok().map(|m| Item { mesh: m, transform: e.objects[n].matrix_world, color: [0.72, 0.74, 0.78], edges: true })).collect();
        let p = view(&items, view_dir, size, size);
        for y in 0..size {
            let to = ((i / columns) * size + y) * out.width + (i % columns) * size;
            out.rgb[to..to + size].copy_from_slice(&p.rgb[y * size..(y + 1) * size]);
        }
    }
    out.save(&a[1])
}
