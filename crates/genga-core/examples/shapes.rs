//! Contact sheet of every primitive: cargo run -p genga-core --example shapes -- out.png
use genga_core::*;
fn main() {
    let shapes: Vec<Mesh> = Primitive::NAMES.iter().map(|n| Primitive::from_name(n).unwrap().build()).collect();
    let items: Vec<preview::Item> = shapes
        .iter()
        .enumerate()
        .map(|(i, mesh)| preview::Item { mesh, transform: Affine3A::from_translation(vec3((i % 4) as f32 * 2.8, 0.0, (i / 4) as f32 * -2.8)), color: [0.5, 0.55, 0.62], edges: true })
        .collect();
    preview::view(&items, vec3(0.25, 1.0, -0.3), 1200, 900).save(std::env::args().nth(1).unwrap_or("shapes.png".into())).unwrap();
}
