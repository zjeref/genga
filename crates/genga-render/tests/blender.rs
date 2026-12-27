//! Nodes against numbers recorded from Blender 5.3: a cut-down copy (`tools/compare/table.py`) of what
//! `tools/compare/nodes.py` and `surface.py` write.

#[allow(dead_code)]
#[path = "../examples/compare_nodes.rs"]
mod compare_nodes;

fn check(folder: &str, limit: f64, at_least: usize, known: usize) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/blender").join(folder);
    let (bad, run) = compare_nodes::compare(&dir, limit, None, true);
    assert!(bad <= known && run >= at_least, "{bad} of {run} cases are off");
}
#[test]
fn nodes_return_blenders_numbers() {
    // known: RGB Curves far outside 0..1, along the slope of a very steep end; and a very small, very
    // bright panorama, 0.002 off because of the quick arc tangent
    check("nodes", 1e-3, 690, 3);
}
#[test]
fn surface_nodes_return_blenders_numbers() {
    // the limit leaves room for how smooth normals are blended, in object or world space
    check("surface", 5e-3, 500, 0);
}
