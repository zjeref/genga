//! Operators, one file per subject.

use crate::*;
use genga_core::*;

mod act;
mod anim;
mod asset;
pub use scene::unlit;
pub use asset::{guess as asset_guess, parts_with as asset_parts, moves_in as asset_moves, playing as asset_playing, usual_height as asset_height};
mod asset_export;
mod asset_finish;
mod asset_move;
mod asset_detail;
mod asset_drape;
mod asset_parts;
mod character;
pub(crate) mod clay;
mod collection;
mod curve;
mod comp;
mod file;
pub mod film;
mod grade;
mod guides;
pub(crate) mod r#gen;
pub mod keys;
mod light_camera;
mod kit;
mod layers;
mod loft;
mod look;
mod matching;
mod material;
mod mechanism;
mod mesh;
pub use mesh::brush_pattern;
mod modifier;
mod nature;
mod object;
mod place;
mod plan;
pub mod recipe;
mod version;
pub mod view;
mod check;
mod check_parts;
mod render;
mod rigging;
mod scene;
mod shatter;
mod shot;
mod sim;
mod story;
mod strip;
mod text;
mod vision;
mod wear;
mod web;

pub(crate) use light_camera::stage;

pub(crate) fn register(r: &mut Registry) {
    file::register(r);
    asset_finish::register(r);
    scene::register(r);
    object::register(r);
    place::register(r);
    collection::register(r);
    material::register(r);
    wear::register(r);
    web::register(r);
    layers::register(r);
    light_camera::register(r);
    look::register(r);
    mesh::register(r);
    loft::register(r);
    kit::register(r);
    nature::register(r);
    r#gen::register(r);
    asset::register(r);
    asset_export::register(r);
    clay::register(r);
    character::register(r);
    act::register(r);
    asset_move::register(r);
    asset_parts::register(r);
    asset_drape::register(r);
    asset_detail::register(r);
    shot::register(r);
    plan::register(r);
    guides::register(r);
    matching::register(r);
    recipe::register(r);
    version::register(r);
    check::register(r);
    check_parts::register(r);
    modifier::register(r);
    curve::register(r);
    text::register(r);
    anim::register(r);
    keys::register(r);
    sim::register(r);
    shatter::register(r);
    story::register(r);
    strip::register(r);
    grade::register(r);
    comp::register(r);
    render::register(r);
    view::register(r);
    vision::register(r);
    rigging::register(r);
    mechanism::register(r);
}

// ---------------------------------------------------------------- shared by the files here

/// A number for people: 4 decimals.
pub(crate) fn num(v: f32) -> Value {
    let r = (v as f64 * 1e4).round() / 1e4;
    json!(if r == 0.0 { 0.0 } else { r })
}
pub(crate) fn xyz(v: impl Into<Vec3>) -> Value {
    Value::Array(v.into().to_array().map(num).to_vec())
}
/// Radians to degrees, 2 decimals.
pub(crate) fn degrees(v: Vec3) -> Value {
    Value::Array(v.to_array().map(|a| json!((a.to_degrees() as f64 * 100.0).round() / 100.0 + 0.0)).to_vec())
}
pub(crate) fn hex(c: [f32; 3]) -> String {
    let [r, g, b] = color::linear_to_srgb8(c);
    format!("#{r:02x}{g:02x}{b:02x}")
}
/// What a caller wants to know about objects it just made or moved.
pub(crate) fn places(s: &mut Session, names: &[String]) -> Value {
    let mut out: Vec<Value> = vec![];
    for n in names.iter().take(20) {
        let (Ok(m), Ok(b)) = (s.matrix_world(n), s.bounds(n)) else { continue };
        let mut v = json!({ "name": n, "location": xyz(m.translation) });
        let r = quat_to_euler(m.to_scale_rotation_translation().1, RotationMode::Xyz);
        if r.abs().max_element() > 1e-5 {
            v["rotation"] = degrees(r);
        }
        // a turned thing as object.add and object.transform measure it; a whole group by the room it takes
        let e = s.eval();
        let own = e.objects.get(&**n).and_then(|o| o.render_mesh.as_ref()).filter(|_| r.abs().max_element() > 1e-5 && s.doc.with_descendants(n).len() == 1);
        let size = own.map_or(b.size(), |r| session::own_size(r, &m));
        if size.max_element() > 0.0 {
            v["size"] = xyz(size);
        }
        out.push(v);
    }
    if names.len() > 20 {
        json!({ "objects": out, "and_more": names.len() - 20 })
    } else {
        json!({ "objects": out })
    }
}
