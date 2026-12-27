//! What a toon shader of another program needs, out of the materials of a finished file.

use super::{export::Made, *};

/// A material with two steps of light and a line around it. Colours as the format has them, linear.
pub struct Toon {
    /// its number in the file, and its name
    pub material: usize,
    pub name: String,
    pub color: [f32; 4],
    pub shade: [f32; 3],
    /// where the shadow begins: added to the cosine of the angle to the lamp
    pub shift: f32,
    /// half of the way from light to shadow, in the same measure
    pub soft: f32,
    pub line: [f32; 3],
    /// metres, 0 = no line
    pub width: f32,
    /// pictures of the file: colour, shadow colour, width of the line (in green)
    pub pictures: [Option<usize>; 3],
    /// drawn where alpha is above this
    pub cut: Option<f32>,
    pub see_through: bool,
    pub both_sides: bool,
}

pub fn toons(m: &Made) -> Vec<Toon> {
    list(&m.json["materials"]).iter().enumerate().filter_map(|(i, x)| {
        let t = &x["extensions"]["VRMC_materials_mtoon"];
        t.as_object()?;
        let picture = |t: &Value| index(&t["index"]).and_then(|t| index(&m.json["textures"][t]["source"]));
        let pbr = &x["pbrMetallicRoughness"];
        let color = picture(&pbr["baseColorTexture"]);
        Some(Toon {
            material: i,
            name: str_of(&x["name"]).into(),
            color: nums(&pbr["baseColorFactor"]).unwrap_or([1.0; 4]),
            shade: nums(&t["shadeColorFactor"]).unwrap_or([0.0; 3]),
            shift: num(&t["shadingShiftFactor"], 0.0),
            soft: (1.0 - num(&t["shadingToonyFactor"], 0.9)).clamp(0.005, 1.0),
            line: nums(&t["outlineColorFactor"]).unwrap_or([0.0; 3]),
            width: match str_of(&t["outlineWidthMode"]) { "worldCoordinates" => num(&t["outlineWidthFactor"], 0.0), "screenCoordinates" => 0.001, _ => 0.0 },
            pictures: [color, picture(&t["shadeMultiplyTexture"]), picture(&t["outlineWidthMultiplyTexture"])],
            cut: (x["alphaMode"] == "MASK").then(|| num(&x["alphaCutoff"], 0.5)),
            see_through: x["alphaMode"] == "BLEND",
            both_sides: x["doubleSided"] == true,
        })
    }).collect()
}
/// The file of a picture, and its ending.
pub fn picture(m: &Made, image: usize) -> Option<(&[u8], &'static str)> {
    let i = &m.json["images"][image];
    let v = &m.json["bufferViews"][index(&i["bufferView"])?];
    let at = index(&v["byteOffset"]).unwrap_or(0);
    Some((m.bin.get(at..at + index(&v["byteLength"])?)?, if str_of(&i["mimeType"]) == "image/jpeg" { "jpg" } else { "png" }))
}
/// Where each material is drawn: (nodes from the top to the model, number of the part, material). A model that is bent
/// stands where `Err(name)` says: right below the skeleton.
pub fn drawn(m: &Made) -> Vec<(std::result::Result<Vec<String>, String>, usize, usize)> {
    let nodes = list(&m.json["nodes"]);
    let up = |i: usize| nodes.iter().position(|n| list(&n["children"]).iter().filter_map(index).any(|c| c == i));
    let name = |i: usize| str_of(&nodes[i]["name"]).to_string();
    let mut out = vec![];
    for (i, n) in nodes.iter().enumerate() {
        let Some(mesh) = index(&n["mesh"]) else { continue };
        let place = if n["skin"].is_null() {
            let mut way = vec![name(i)];
            let mut at = i;
            while let Some(p) = up(at) { way.insert(0, name(p)); at = p }
            Ok(way)
        } else { Err(name(i)) };
        for (k, p) in list(&m.json["meshes"][mesh]["primitives"]).iter().enumerate() {
            if let Some(x) = index(&p["material"]) { out.push((place.clone(), k, x)) }
        }
    }
    out
}
