//! Write primitives as JSON (vertices, faces) for comparisons with other programs:
//! cargo run -p genga-geo --example dump -- out.json
use genga_core::*;
fn main() {
    let mut out = serde_json::Map::new();
    let shapes = [
        ("cube", json!({"shape": "cube"})),
        ("plane", json!({"shape": "plane"})),
        ("grid4", json!({"shape": "grid", "x_subdivisions": 4, "y_subdivisions": 4})),
        ("cylinder", json!({"shape": "cylinder", "vertices": 8})),
        ("sphere", json!({"shape": "uv_sphere", "segments": 16, "rings": 8})),
        ("ico", json!({"shape": "ico_sphere"})),
        ("torus", json!({"shape": "torus", "major_segments": 12, "minor_segments": 8})),
        ("monkey", json!({"shape": "monkey"})),
    ];
    for (n, p) in shapes {
        let m = serde_json::from_value::<Primitive>(p).unwrap().build();
        out.insert(n.into(), json!({"verts": m.positions.iter().map(|p| p.to_array()).collect::<Vec<_>>(), "edges": m.edges.to_vec(), "faces": m.faces().collect::<Vec<_>>()}));
    }
    std::fs::write(std::env::args().nth(1).expect("output path"), Value::from(out).to_string()).unwrap();
}
