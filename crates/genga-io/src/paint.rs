//! What a material looks like without light: a colour or a small picture. For quick drawings of a
//! scene that need no renderer.

use crate::{bake::*, *};

/// The colour of a surface under even light.
pub struct Paint {
    /// linear; alpha 0 = see through. Counts when there is no picture
    pub color: Vec4,
    /// sRGB, over the unit square of the active UV map, row 0 on top; repeats
    pub picture: Option<image::RgbaImage>,
    /// multiply by the vertex colours of the mesh
    pub vertex_colors: bool,
}
impl Default for Paint {
    fn default() -> Self {
        Paint { color: vec4(0.8, 0.8, 0.8, 1.0), picture: None, vertex_colors: false }
    }
}
/// `size`: at most so many pixels along a side of the picture.
pub fn paint(doc: &Doc, material: &str, size: u32) -> Paint {
    let Some(m) = doc.materials.get(material) else { return Paint::default() };
    let tree = pbr::flat(doc, &m.node_tree);
    let album = Album::default();
    let mut r = pbr::Reader::new(doc, &tree, &album);
    let mut s = r.surface();
    s.plain();
    let (color, alpha) = (s.get("Base Color"), s.get("Alpha"));
    let glow = s.props.get("Emission Color").zip(s.props.get("Emission Strength")).filter(|(_, k)| k.constant().is_none_or(|k| k.x > 0.0));
    let see_through = s.alpha != pbr::Alpha::Opaque;
    let at = |uv: Vec2| {
        let n = color.uv.len().max(alpha.uv.len()).max(1);
        let p = Place { uv: vec![uv; n], color: Vec4::ONE };
        let mut c = color.value.at(&p);
        if let Some((g, k)) = glow {
            let p = Place { uv: vec![uv; g.uv.len().max(k.uv.len()).max(1)], color: Vec4::ONE };
            // a face painted with light only is black otherwise
            c = c.max(g.value.at(&p) * k.value.at(&p).x.min(1.0));
        }
        c.truncate().extend(if see_through { alpha.value.at(&p).x } else { 1.0 })
    };
    let varies = color.constant().is_none() || see_through && alpha.constant().is_none() || glow.is_some_and(|(g, _)| g.constant().is_none());
    let vertex_colors = color.colors;
    let picture = varies.then(|| {
        let n = |k: usize| color.size[k].max(alpha.size[k]).max(glow.map_or(0, |g| g.0.size[k])).clamp(64, size.max(64));
        pbr::draw([n(0), n(1)], Vec2::ZERO, Vec2::ONE, true, true, at).to_rgba8()
    });
    Paint { color: at(Vec2::ZERO), picture, vertex_colors }
}

/// One number of a surface ("Metallic", "Roughness") over the unit square of the UV map: how it looks at a place.
pub struct Level {
    level: f32,
    picture: Option<image::GrayImage>,
}
impl Level {
    /// Is there a picture of it, or the same number everywhere?
    pub fn mapped(&self) -> bool {
        self.picture.is_some()
    }
    pub fn at(&self, uv: Vec2) -> f32 {
        let Some(p) = &self.picture else { return self.level };
        let f = vec2(uv.x.rem_euclid(1.0), 1.0 - uv.y.rem_euclid(1.0)) * vec2(p.width() as f32, p.height() as f32);
        p.get_pixel((f.x as u32).min(p.width() - 1), (f.y as u32).min(p.height() - 1)).0[0] as f32 / 255.0
    }
}
/// `input` of the material as one number for each place.
pub fn level(doc: &Doc, material: &str, input: &str, size: u32) -> Level {
    let Some(m) = doc.materials.get(material) else { return Level { level: 0.0, picture: None } };
    let tree = pbr::flat(doc, &m.node_tree);
    let album = Album::default();
    let mut r = pbr::Reader::new(doc, &tree, &album);
    let mut s = r.surface();
    s.plain();
    let Some(v) = s.props.get(input) else { return Level { level: 0.0, picture: None } };
    let at = |uv: Vec2| v.value.at(&Place { uv: vec![uv; v.uv.len().max(1)], color: Vec4::ONE });
    let picture = v.constant().is_none().then(|| pbr::draw([v.size[0].clamp(64, size.max(64)), v.size[1].clamp(64, size.max(64))], Vec2::ZERO, Vec2::ONE, false, false, at).to_luma8());
    Level { level: at(Vec2::ZERO).x, picture }
}
