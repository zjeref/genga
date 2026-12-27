//! Materials of a character: cel shading with coloured shadows.

use super::{paint, spec::*};
use genga_core::*;

/// Where a material takes its colour from.
pub enum Paint {
    Flat(Rgb),
    /// picture name, tint
    Picture(String, Rgb),
}
pub struct Finish {
    pub paint: Paint,
    /// colour in the shadow, as a factor on the light colour
    pub shade: Rgb,
    /// + = more light
    pub shift: f32,
    pub soft: f32,
    /// 0 = shadows of other things do not fall on it
    pub shadow: f32,
    /// line width; the vertices' `Look.r` scales it
    pub line: f32,
    pub line_color: Rgb,
    pub rim: Option<(Rgb, f32)>,
    /// colour, size
    pub shine: Option<(Rgb, f32)>,
    /// uses the picture's alpha
    pub clear: bool,
    pub alpha: f32,
    /// shows its colour in any light
    pub glow: bool,
    /// brows and lashes show through it by this share
    pub sheer: f32,
    /// one picture for many things: a second one has the shadow colours, `Look.b` says where shadows fall
    pub atlas: Option<String>,
}
impl Finish {
    pub fn flat(c: Rgb, shade: Rgb) -> Finish {
        Finish { paint: Paint::Flat(c), shade, shift: 0.05, soft: 0.02, shadow: 1.0, line: 1.0, line_color: ink(c), rim: None, shine: None, clear: false, alpha: 1.0, glow: false, sheer: 0.0, atlas: None }
    }
    pub fn picture(name: &str, tint: Rgb, shade: Rgb) -> Finish {
        Finish { paint: Paint::Picture(name.into(), tint), line_color: ink(tint), ..Finish::flat(tint, shade) }
    }
    pub fn always(self) -> Finish {
        Finish { glow: true, shadow: 0.0, line: 0.0, ..self }
    }
    pub fn material(&self) -> Material {
        let color = |c: Rgb| json!([c[0], c[1], c[2], 1.0]);
        let mut t = NodeTree::default();
        let mut k = Node::new("GengaToon").expect("in the catalogue");
        let mut set = |n: &str, v: Value| k.set_input(n, &v).expect("in the catalogue");
        set("Shade Shift", json!(self.shift));
        set("Shade Softness", json!(self.soft));
        set("Shadow Strength", json!(self.shadow));
        set("Outline Width", json!(self.line));
        set("Outline Color", color(self.line_color));
        set("Ambient", json!(0.06));
        set("Alpha", json!(self.alpha));
        if let Some((c, w)) = self.rim {
            set("Rim Color", color(c));
            set("Rim Width", json!(w));
        }
        if let Some((c, s)) = self.shine {
            set("Highlight Color", color(c));
            set("Highlight Size", json!(s));
        }
        let plain = match &self.paint { Paint::Flat(c) | Paint::Picture(_, c) => *c };
        let dark: Rgb = std::array::from_fn(|i| plain[i] * self.shade[i]);
        set("Color", color(plain));
        set("Shade Color", color(if self.glow { plain } else { dark }));
        if self.sheer > 0.0 {
            // only newer toon materials have it
            let _ = k.set_input("See Through", &json!(self.sheer));
        }
        let k = t.add(k);
        let out = t.add(Node::new("ShaderNodeOutputMaterial").expect("in the catalogue"));
        t.link(&k, "BSDF", &out, "Surface").expect("sockets exist");
        if let Paint::Picture(name, tint) = &self.paint {
            let mut p = Node::new("ShaderNodeTexImage").expect("in the catalogue");
            p.set_prop("image", &json!(name)).expect("in the catalogue");
            let p = t.add(p);
            let mut times = |c: Rgb, to: &str| {
                if c.iter().all(|v| (v - 1.0).abs() < 1e-4) {
                    return t.link(&p, "Color", &k, to).expect("sockets exist");
                }
                let mut m = Node::new("ShaderNodeMix").expect("in the catalogue");
                m.set_prop("blend_type", &json!("MULTIPLY")).expect("in the catalogue");
                m.set_input("Factor", &json!(1.0)).expect("in the catalogue");
                m.set_input("B", &json!([c[0], c[1], c[2], 1.0])).expect("in the catalogue");
                let m = t.add(m);
                t.link(&p, "Color", &m, "A").expect("sockets exist");
                t.link(&m, "Result", &k, to).expect("sockets exist");
            };
            times(*tint, "Color");
            if self.atlas.is_none() {
                times(if self.glow { *tint } else { dark }, "Shade Color");
            }
            if self.clear {
                t.link(&p, "Alpha", &k, "Alpha").expect("sockets exist");
            }
        }
        if self.line > 0.0 {
            // the vertices say how strong the line is
            let mut a = Node::new("ShaderNodeVertexColor").expect("in the catalogue");
            a.set_prop("layer_name", &json!("Look")).expect("in the catalogue");
            let a = t.add(a);
            let s = t.add(Node::new("ShaderNodeSeparateColor").expect("in the catalogue"));
            t.link(&a, "Color", &s, "Color").expect("sockets exist");
            if let Some(shade) = &self.atlas {
                t.link(&s, "Blue", &k, "Shadow Strength").expect("sockets exist");
                let mut p = Node::new("ShaderNodeTexImage").expect("in the catalogue");
                p.set_prop("image", &json!(shade)).expect("in the catalogue");
                let p = t.add(p);
                t.link(&p, "Color", &k, "Shade Color").expect("sockets exist");
            }
            let mut m = Node::new("ShaderNodeMath").expect("in the catalogue");
            m.set_prop("operation", &json!("MULTIPLY")).expect("in the catalogue");
            m.set_input("Value_001", &json!(self.line)).expect("in the catalogue");
            let m = t.add(m);
            t.link(&s, "Red", &m, "Value").expect("sockets exist");
            t.link(&m, "Value", &k, "Outline Width").expect("sockets exist");
        }
        t.arrange();
        Material { node_tree: t, diffuse_color: Some([plain[0], plain[1], plain[2], self.alpha]), ..Default::default() }
    }
}
/// Dark line colour of the same hue.
pub fn ink(c: Rgb) -> Rgb {
    let s = paint::screen(c);
    let [h, sat, v] = color::rgb_to_hsv(s.to_array());
    paint::linear(Vec3::from(color::hsv_to_rgb([h, (sat * 1.1 + 0.18).min(0.72), 0.10 + 0.16 * v])))
}
/// Shadow factor of cloth and hair: darker, cooler, more colourful.
pub fn cool(strength: f32) -> Rgb {
    [lerp(1.0, 0.42, strength), lerp(1.0, 0.40, strength), lerp(1.0, 0.58, strength)]
}
/// Shadow factor of skin: warm.
pub fn warm(skin: Rgb) -> Rgb {
    let light = paint::screen(skin).dot(vec3(0.3, 0.6, 0.1));
    [lerp(0.62, 0.90, light), lerp(0.42, 0.56, light), lerp(0.40, 0.47, light)]
}
