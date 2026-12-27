//! Shader sockets to the end of a program: which closure, how much of it, how much light it gives off.
//! See the comment on `genga_kernel::shade::Closure` for what the numbers mean.

use super::{
    nodes::{At, Lower, Source, Typed},
    program::{Flow, Val},
};
use genga_core::*;
use genga_kernel::{
    shade::*,
    svm::{input as attr, maths, maths::vm, op},
};

/// A shader tree with its numbers already turned into values.
enum Shader {
    /// nothing plugged in: black
    None,
    Leaf(Box<Leaf>),
    Mix(Val, Box<Shader>, Box<Shader>),
    Add(Box<Shader>, Box<Shader>),
}
struct Leaf {
    kind: u32,
    alpha: Val,
    emission: Val,
    normal: Val,
    color: Val,
    /// operands of the `END_*` instruction from number 5 on
    rest: Vec<Val>,
}
/// Result of joining a tree: everything relative to the part of the surface that is there.
struct Part {
    /// how much of the surface is there
    cover: Val,
    emission: Val,
    /// how much of what is there scatters light (the rest only shines)
    scatter: Val,
    flow: Option<Flow>,
}
/// What the integrator wants to know without running the program.
#[derive(Default)]
pub struct Traits {
    pub is_toon: bool,
    pub has_subsurface: bool,
    /// some of it is clear besides what it scatters, not instead
    pub adds_clear: bool,
}

impl<'a> Lower<'a> {
    fn shader(&mut self, at: At<'a>, socket: &str) -> Shader {
        let (from, out) = match self.source(at, socket) {
            None => return Shader::None,
            Some(Source::Constant(..)) => return Shader::None,
            Some(Source::Output(n, o)) => (n, o),
        };
        self.shaders += 1;
        let key = (from, "a shader", 0);
        if self.shaders > 5000 || self.busy.len() > 400 || !self.busy.insert(key) {
            self.warn(format!("shaders around \"{}\" go in a circle or are nested too deeply", from.node));
            return Shader::None;
        }
        let s = self.shader_node(from, out);
        self.busy.remove(&key);
        s
    }
    fn leaf(&mut self, kind: u32) -> Leaf {
        let one = self.b.float(1.0);
        let black = self.b.vec3([0.0; 3]);
        Leaf { kind, alpha: one, emission: black, normal: Val::NONE, color: black, rest: vec![] }
    }
    fn glow(&mut self, color: Val, strength: Val) -> Shader {
        let emission = self.b.vmul(color, strength);
        Shader::Leaf(Box::new(Leaf { emission, ..self.leaf(CLOSURE_EMISSION) }))
    }
    fn shader_node(&mut self, at: At<'a>, out: &'a str) -> Shader {
        let n = self.node(at);
        let Ok(d) = node_def(&n.kind) else {
            self.output(at, out, 0);
            return Shader::None;
        };
        let v = |s: &mut Self, name: &str| s.value(at, name, 0);
        let simple = |s: &mut Self, kind: u32, names: [&str; 5], anisotropy: Option<&str>| {
            // roughness, ior, diffuse roughness, metallic (toon smooth), subsurface anisotropy
            let zero = s.b.float(0.0);
            let vec = s.b.vec3([0.0; 3]);
            let mut get = |name: &str, or: f32| if name.is_empty() { s.b.float(or) } else { s.value(at, name, 0) };
            let [rough, ior, diffuse, smooth, g] = [get(names[0], 0.0), get(names[1], 1.5), get(names[2], 0.0), get(names[3], 0.0), get(names[4], 0.0)];
            let aniso = anisotropy.map_or(zero, |a| s.value(at, a, 0));
            let mut l = s.leaf(kind);
            l.color = if d.input("Color").is_some() { s.value(at, "Color", 0) } else { vec };
            l.normal = if d.input("Normal").is_some() { s.normal(at, "Normal", 0) } else { Val::NONE };
            l.rest = vec![Val::NONE, rough, ior, aniso, diffuse, smooth, zero, zero, vec, g];
            l
        };
        let leaf = match d.kind.as_str() {
            "ShaderNodeMixShader" => {
                let t = v(self, "Fac");
                let t = match self.b.get1(t) {
                    Some(x) => self.b.float(x.clamp(0.0, 1.0)),
                    None => {
                        let (z, o) = (self.b.float(0.0), self.b.float(1.0));
                        self.b.op(op::CLAMP, 0, 1, &[t, z, o], &[])
                    }
                };
                return match self.b.get1(t) {
                    Some(0.0) => self.shader(at, "Shader"),
                    Some(1.0) => self.shader(at, "Shader_001"),
                    _ => Shader::Mix(t, Box::new(self.shader(at, "Shader")), Box::new(self.shader(at, "Shader_001"))),
                };
            }
            "ShaderNodeAddShader" => {
                return match (self.shader(at, "Shader"), self.shader(at, "Shader_001")) {
                    (Shader::None, s) | (s, Shader::None) => s,
                    (a, b) => Shader::Add(Box::new(a), Box::new(b)),
                };
            }
            "ShaderNodeEmission" | "ShaderNodeBackground" => {
                let (c, s) = (v(self, "Color"), v(self, "Strength"));
                return self.glow(c, s);
            }
            "ShaderNodeBsdfPrincipled" => self.principled(at),
            "GengaToon" => self.toon(at),
            "ShaderNodeBsdfDiffuse" => simple(self, CLOSURE_DIFFUSE, ["", "", "Roughness", "", ""], None),
            "ShaderNodeBsdfGlossy" => {
                let mut l = simple(self, CLOSURE_GLOSSY, ["Roughness", "", "", "", ""], Some("Anisotropy"));
                l.rest[0] = self.tangent_for(at, l.rest[3], "Rotation", l.normal);
                l
            }
            "ShaderNodeBsdfGlass" => simple(self, CLOSURE_GLASS, ["Roughness", "IOR", "", "", ""], None),
            "ShaderNodeBsdfRefraction" => simple(self, CLOSURE_REFRACTION, ["Roughness", "IOR", "", "", ""], None),
            "ShaderNodeBsdfTranslucent" => simple(self, CLOSURE_TRANSLUCENT, [""; 5], None),
            "ShaderNodeBsdfTransparent" => simple(self, CLOSURE_TRANSPARENT, [""; 5], None),
            "ShaderNodeBsdfSheen" => simple(self, CLOSURE_SHEEN, ["Roughness", "", "", "", ""], None),
            "ShaderNodeHoldout" => simple(self, CLOSURE_HOLDOUT, [""; 5], None),
            "ShaderNodeBsdfToon" => {
                let mut l = simple(self, CLOSURE_TOON_BSDF, ["Size", "", "", "Smooth", ""], None);
                l.rest[6] = self.b.float((n.prop_str("component") == "GLOSSY") as u32 as f32);
                l
            }
            "ShaderNodeSubsurfaceScattering" => {
                let mut l = simple(self, CLOSURE_SUBSURFACE, ["Roughness", "IOR", "", "", "Anisotropy"], None);
                let (r, k) = (v(self, "Radius"), v(self, "Scale"));
                l.rest[7] = self.b.float(1.0);
                l.rest[8] = self.b.vmul(r, k);
                l
            }
            "ShaderNodeVolumeAbsorption" | "ShaderNodeVolumeScatter" | "ShaderNodeVolumePrincipled" => {
                self.warn(format!("volume shader \"{}\" belongs into the Volume socket, not Surface", at.node));
                return Shader::None;
            }
            // a colour plugged into a shader socket shines with that colour
            _ => {
                let t = self.output(at, out, 0);
                let one = self.b.float(1.0);
                let c = self.convert(t, SocketKind::Color);
                return self.glow(c, one);
            }
        };
        Shader::Leaf(Box::new(leaf))
    }
    /// Tangent for a stretched highlight; costs nothing when there is no stretching.
    fn tangent_for(&mut self, at: At<'a>, anisotropy: Val, rotation: &str, normal: Val) -> Val {
        if self.b.is(anisotropy, 0.0) {
            return Val::NONE;
        }
        let t = match self.normal(at, "Tangent", 0) {
            Val::NONE => self.b.op(op::TANGENT, 2, 3, &[], &[]),
            t => t,
        };
        let r = self.value(at, rotation, 0);
        if self.b.is(r, 0.0) { t } else { self.b.op(op::TURN, 0, 3, &[t, normal, r], &[]) }
    }
    fn principled(&mut self, at: At<'a>) -> Leaf {
        let mut get = |name: &str| self.value(at, name, 0);
        let [metallic, roughness, ior, transmission, specular, specular_tint, anisotropic] =
            ["Metallic", "Roughness", "IOR", "Transmission Weight", "Specular IOR Level", "Specular Tint", "Anisotropic"].map(&mut get);
        let [diffuse_roughness, subsurface, radius, scale, sub_g] = ["Diffuse Roughness", "Subsurface Weight", "Subsurface Radius", "Subsurface Scale", "Subsurface Anisotropy"].map(&mut get);
        let [sheen, sheen_roughness, sheen_tint, coat, coat_roughness, coat_ior, coat_tint] = ["Sheen Weight", "Sheen Roughness", "Sheen Tint", "Coat Weight", "Coat Roughness", "Coat IOR", "Coat Tint"].map(&mut get);
        let [film, film_ior, color, alpha, glow, strength] = ["Thin Film Thickness", "Thin Film IOR", "Base Color", "Alpha", "Emission Color", "Emission Strength"].map(&mut get);
        let (normal, coat_normal) = (self.normal(at, "Normal", 0), self.normal(at, "Coat Normal", 0));
        let tangent = self.tangent_for(at, anisotropic, "Anisotropic Rotation", normal);
        let radius = if self.b.is(subsurface, 0.0) { self.b.vec3([0.0; 3]) } else { self.b.vmul(radius, scale) };
        let emission = self.b.vmul(glow, strength);
        let alpha = self.unit(alpha);
        Leaf {
            kind: CLOSURE_PRINCIPLED,
            alpha,
            emission,
            normal,
            color,
            rest: vec![
                tangent, metallic, roughness, ior, transmission, specular, specular_tint, anisotropic, diffuse_roughness, subsurface, radius, sub_g, sheen, sheen_roughness, sheen_tint, coat, coat_roughness, coat_ior,
                coat_tint, coat_normal, film, film_ior,
            ],
        }
    }
    fn toon(&mut self, at: At<'a>) -> Leaf {
        let mut get = |name: &str| self.value(at, name, 0);
        let rest = [
            "Shade Color", "Shade Shift", "Shade Softness", "Deep Shade Color", "Deep Shade Amount", "Shadow Strength", "Highlight Color", "Highlight Size", "Highlight Softness", "Rim Color", "Rim Width", "Rim Softness",
            "Matcap", "Ambient", "Outline Width", "Outline Color", "Highlight Stretch", "Rim Pixels", "Rim Direction", "See Through", "Auto Shade", "Simple Shadows",
        ]
        .map(&mut get)
        .to_vec();
        let [color, alpha, glow, strength] = ["Color", "Alpha", "Emission Color", "Emission Strength"].map(&mut get);
        let emission = self.b.vmul(glow, strength);
        let alpha = self.unit(alpha);
        Leaf { kind: CLOSURE_TOON, alpha, emission, normal: self.normal(at, "Normal", 0), color, rest }
    }
    fn unit(&mut self, a: Val) -> Val {
        match self.b.get1(a) {
            Some(x) => self.b.float(x.clamp(0.0, 1.0)),
            None => {
                let (z, o) = (self.b.float(0.0), self.b.float(1.0));
                self.b.op(op::CLAMP, 0, 1, &[a, z, o], &[])
            }
        }
    }
    fn is_clear(&self, l: &Leaf) -> bool {
        l.kind == CLOSURE_TRANSPARENT && self.b.is(l.color, 1.0)
    }
    /// Is there an Add Shader over something that lets light through?
    fn adds_clear(&self, s: &Shader, below_add: bool) -> bool {
        match s {
            Shader::None => false,
            Shader::Leaf(l) => below_add && (self.is_clear(l) || !self.b.is(l.alpha, 1.0)),
            Shader::Mix(_, a, b) => self.adds_clear(a, below_add) || self.adds_clear(b, below_add),
            Shader::Add(a, b) => self.adds_clear(a, true) || self.adds_clear(b, true),
        }
    }

    /// `explicit`: transparency is a shader of its own instead of alpha.
    fn join(&mut self, s: &Shader, explicit: bool, default_normal: Val, traits: &mut Traits) -> Part {
        let (zero, one) = (self.b.float(0.0), self.b.float(1.0));
        match s {
            Shader::None => Part { cover: one, emission: self.b.vec3([0.0; 3]), scatter: zero, flow: None },
            Shader::Leaf(l) if self.is_clear(l) && !explicit => Part { cover: zero, emission: self.b.vec3([0.0; 3]), scatter: zero, flow: None },
            Shader::Leaf(l) => {
                traits.is_toon |= l.kind == CLOSURE_TOON;
                traits.has_subsurface |= l.kind == CLOSURE_SUBSURFACE || l.kind == CLOSURE_PRINCIPLED && !self.b.is(l.rest[9], 0.0);
                let shines = l.kind == CLOSURE_EMISSION;
                let normal = if l.normal == Val::NONE { default_normal } else { l.normal };
                let mut args = vec![normal, one, one, l.emission, l.color];
                args.extend(&l.rest);
                let o = match l.kind {
                    CLOSURE_PRINCIPLED => op::END_PRINCIPLED,
                    CLOSURE_TOON => op::END_TOON,
                    _ => op::END_SIMPLE,
                };
                let flow = (!shines).then_some(Flow::End { op: o, p: l.kind, args });
                let p = Part { cover: l.alpha, emission: l.emission, scatter: if shines { zero } else { one }, flow };
                if !explicit || self.b.is(l.alpha, 1.0) {
                    return p;
                }
                let clear = self.clear_leaf();
                let clear = self.join(&clear, true, default_normal, traits);
                self.blend_parts(l.alpha, clear, Part { cover: one, ..p })
            }
            Shader::Mix(t, a, b) => {
                let a = self.join(a, explicit, default_normal, traits);
                let b = self.join(b, explicit, default_normal, traits);
                self.blend_parts(*t, a, b)
            }
            Shader::Add(a, b) => {
                let a = self.join(a, explicit, default_normal, traits);
                let b = self.join(b, explicit, default_normal, traits);
                let scatter = self.b.add(a.scatter, b.scatter);
                let share = self.share(b.scatter, scatter);
                Part { cover: one, emission: self.b.vadd(a.emission, b.emission), scatter, flow: pick(share, a.flow, b.flow) }
            }
        }
    }
    fn clear_leaf(&mut self) -> Shader {
        let zero = self.b.float(0.0);
        let vec = self.b.vec3([0.0; 3]);
        let color = self.b.vec3([1.0; 3]);
        Shader::Leaf(Box::new(Leaf { color, rest: vec![Val::NONE, zero, zero, zero, zero, zero, zero, zero, vec, zero], ..self.leaf(CLOSURE_TRANSPARENT) }))
    }
    fn share(&mut self, part: Val, whole: Val) -> Val {
        if self.b.is(whole, 1.0) || self.b.is(part, 0.0) { part } else { self.b.math(maths::m::DIVIDE, part, whole, whole) }
    }
    fn blend_parts(&mut self, t: Val, a: Part, b: Part) -> Part {
        let r = self.b.rest(t);
        let (ca, cb) = (self.b.mul(r, a.cover), self.b.mul(t, b.cover));
        if self.b.is(a.cover, 0.0) {
            return Part { cover: cb, ..b };
        }
        if self.b.is(b.cover, 0.0) {
            return Part { cover: ca, ..a };
        }
        let solid = self.b.is(a.cover, 1.0) && self.b.is(b.cover, 1.0);
        let cover = if solid { self.b.float(1.0) } else { self.b.add(ca, cb) };
        // share of the second shader in what is there
        let t = if solid { t } else { self.share(cb, cover) };
        let emission = self.mix(t, a.emission, b.emission);
        let scatter = self.scalar_mix(t, a.scatter, b.scatter);
        let sb = self.b.mul(t, b.scatter);
        let share = self.share(sb, scatter);
        Part { cover, emission, scatter, flow: pick(share, a.flow, b.flow) }
    }
    fn scalar_mix(&mut self, t: Val, a: Val, b: Val) -> Val {
        if a == b { a } else { self.b.op(op::MATH, maths::m::MIX, 1, &[a, b, t], &[]) }
    }

    /// Light that goes straight through, per channel.
    fn passing(&mut self, s: &Shader) -> Val {
        match s {
            Shader::None => self.b.float(0.0),
            Shader::Leaf(l) if l.kind == CLOSURE_TRANSPARENT => l.color,
            Shader::Leaf(l) => self.b.rest(l.alpha),
            Shader::Mix(t, a, b) => {
                let (a, b) = (self.passing(a), self.passing(b));
                if a.width == 1 && b.width == 1 { self.scalar_mix(*t, a, b) } else { self.mix(*t, a, b) }
            }
            Shader::Add(a, b) => {
                let (a, b) = (self.passing(a), self.passing(b));
                self.b.vadd(a, b)
            }
        }
    }

    /// Everything the Material Output needs: the surface, what shines (alpha included), what passes
    /// straight through (`None` = nothing).
    pub fn surface(&mut self, out: At<'a>) -> (Flow, Val, Option<Val>, Traits) {
        let tree = self.shader(out, "Surface");
        let default_normal = self.displaced(out);
        let explicit = self.adds_clear(&tree, false);
        let mut traits = Traits { adds_clear: explicit, ..Traits::default() };
        let p = self.join(&tree, explicit, default_normal, &mut traits);
        let passing = self.passing(&tree);
        let shine = self.b.vmul(p.emission, p.cover);
        let passing = (!self.b.is(passing, 0.0)).then_some(passing);
        let mut flow = p.flow.unwrap_or_else(|| {
            let zero = self.b.float(0.0);
            Flow::End { op: op::END_SIMPLE, p: CLOSURE_EMISSION, args: vec![Val::NONE, zero, zero, zero, zero, Val::NONE, zero, zero, zero, zero, zero, zero, zero, zero, zero] }
        });
        patch(&mut flow, [p.scatter, p.cover, p.emission]);
        (flow, shine, passing, traits)
    }
    /// The Displacement socket acts as bump: its length along the normal is the height.
    fn displaced(&mut self, out: At<'a>) -> Val {
        let height = |s: &mut Self, shift: u32| -> Option<Val> {
            match s.source(out, "Displacement")? {
                Source::Output(n, _) if s.node(n).kind == "ShaderNodeDisplacement" => Some(s.displacement_height(n, shift)),
                Source::Output(n, o) => {
                    let t: Typed = s.output(n, o, shift);
                    let v = s.convert(t, SocketKind::Vector);
                    if v.width == 1 {
                        return Some(v);
                    }
                    let normal = s.ask(attr::NORMAL, 0);
                    Some(s.b.op(op::VTOF, maths::DOT, 1, &[v, normal], &[]))
                }
                Source::Constant(..) => None,
            }
        };
        let Some(h0) = height(self, 0) else { return Val::NONE };
        let (Some(h1), Some(h2)) = (height(self, 1), height(self, 2)) else { return Val::NONE };
        if h0 == h1 && h1 == h2 {
            return Val::NONE;
        }
        let one = self.b.float(1.0);
        self.bump(Val::NONE, one, one, [h0, h1, h2], false)
    }

    /// Radiance of the World Output. Mixing by a yes-or-no question about the ray only computes the
    /// side that is needed.
    pub fn background(&mut self, out: At<'a>) -> Flow {
        let tree = self.shader(out, "Surface");
        self.background_flow(&tree)
    }
    fn background_flow(&mut self, s: &Shader) -> Flow {
        if let Shader::Mix(t, a, b) = s {
            if self.b.is_ray_bit(*t) {
                return Flow::Pick { second_share: *t, first: Box::new(self.background_flow(a)), second: Box::new(self.background_flow(b)) };
            }
        }
        let c = self.radiance(s);
        Flow::End { op: op::END_VALUE, p: 0, args: vec![c] }
    }
    fn radiance(&mut self, s: &Shader) -> Val {
        match s {
            Shader::Leaf(l) => self.b.vmul(l.emission, l.alpha),
            Shader::None => self.b.vec3([0.0; 3]),
            Shader::Mix(t, a, b) => {
                let (a, b) = (self.radiance(a), self.radiance(b));
                self.mix(*t, a, b)
            }
            Shader::Add(a, b) => {
                let (a, b) = (self.radiance(a), self.radiance(b));
                self.b.vadd(a, b)
            }
        }
    }

    /// The medium behind a Volume socket: absorption, scattering, anisotropy, emission. `None` when
    /// nothing is plugged in or it is empty.
    pub fn volume(&mut self, out: At<'a>) -> Option<Flow> {
        let v = self.medium(out, "Volume")?;
        if [v[0], v[1], v[3]].iter().all(|x| self.b.is(*x, 0.0)) {
            return None;
        }
        Some(Flow::End { op: op::END_MEDIUM, p: 0, args: v.to_vec() })
    }
    fn medium(&mut self, at: At<'a>, socket: &str) -> Option<[Val; 4]> {
        let Source::Output(n, _) = self.source(at, socket)? else { return None };
        self.shaders += 1;
        let key = (n, "a volume", 0);
        if self.shaders > 5000 || self.busy.len() > 400 || !self.busy.insert(key) {
            self.warn(format!("volumes around \"{}\" go in a circle or are nested too deeply", n.node));
            return None;
        }
        let m = self.medium_node(n);
        self.busy.remove(&key);
        m
    }
    fn medium_node(&mut self, n: At<'a>) -> Option<[Val; 4]> {
        let zero = self.b.vec3([0.0; 3]);
        let none = self.b.float(0.0);
        let get = |s: &mut Self, name: &str| s.value(n, name, 0);
        match self.node(n).kind.as_str() {
            "ShaderNodeMixShader" => {
                let t = get(self, "Fac");
                let t = self.unit(t);
                let empty = [zero, zero, none, zero];
                let (a, b) = (self.medium(n, "Shader").unwrap_or(empty), self.medium(n, "Shader_001").unwrap_or(empty));
                let r = self.b.rest(t);
                let [a, b] = [(r, a), (t, b)].map(|(t, m)| [self.b.vmul(m[0], t), self.b.vmul(m[1], t), m[2], self.b.vmul(m[3], t)]);
                Some(self.add_media(a, b))
            }
            "ShaderNodeAddShader" => match (self.medium(n, "Shader"), self.medium(n, "Shader_001")) {
                (Some(a), Some(b)) => Some(self.add_media(a, b)),
                (a, b) => a.or(b),
            },
            "ShaderNodeVolumeAbsorption" | "ShaderNodeVolumeScatter" | "ShaderNodeVolumePrincipled" => {
                let kind = self.node(n).kind.as_str();
                let (color, density) = (get(self, "Color"), get(self, "Density"));
                let density = self.b.math(maths::m::MAXIMUM, density, none, none);
                if kind == "ShaderNodeVolumeAbsorption" {
                    let one = self.b.float(1.0);
                    let c = self.b.vmath(vm::SUBTRACT, one, color, one);
                    return Some([self.b.vmul(c, density), zero, none, zero]);
                }
                let g = get(self, "Anisotropy");
                let scattering = self.b.vmul(color, density);
                if kind == "ShaderNodeVolumeScatter" {
                    return Some([zero, scattering, g, zero]);
                }
                Some(self.principled_medium(n, color, density, scattering, g))
            }
            "ShaderNodeEmission" => {
                let (c, s) = (get(self, "Color"), get(self, "Strength"));
                Some([zero, zero, none, self.b.vmul(c, s)])
            }
            _ => {
                self.warn(format!("node \"{}\" is no volume shader", n.node));
                None
            }
        }
    }
    fn principled_medium(&mut self, n: At<'a>, color: Val, density: Val, scattering: Val, g: Val) -> [Val; 4] {
        let one = self.b.float(1.0);
        let zero = self.b.float(0.0);
        // what is not scattered is absorbed, tinted by the absorption colour
        let [tint, glow, strength, body, kelvin] = ["Absorption Color", "Emission Color", "Emission Strength", "Blackbody Intensity", "Temperature"].map(|s| self.value(n, s, 0));
        let root = self.b.vmath(vm::MAXIMUM, tint, zero, zero);
        let half = self.b.float(0.5);
        let root = self.b.vmath(vm::POWER, root, half, half);
        let (a, b) = (self.b.vmath(vm::SUBTRACT, one, color, one), self.b.vmath(vm::SUBTRACT, one, root, one));
        let [a, b] = [a, b].map(|x| self.b.vmath(vm::MAXIMUM, x, zero, zero));
        let absorption = self.b.vmul(a, b);
        let absorption = self.b.vmul(absorption, density);
        let mut emission = self.b.vmul(glow, strength);
        if !self.b.is(body, 0.0) {
            // Stefan-Boltzmann: brightness grows with the fourth power of the temperature
            let sigma = self.b.float(5.670373e-8 * 1e-6 / std::f32::consts::PI);
            let two = self.b.mul(kelvin, kelvin);
            let four = self.b.mul(two, two);
            let k = self.b.mul(four, sigma);
            let k = self.scalar_mix(body, one, k);
            let k = self.b.mul(k, body);
            let c = self.blackbody(kelvin);
            let c = self.b.vmul(c, k);
            emission = self.b.vadd(emission, c);
        }
        [absorption, scattering, g, emission]
    }
    /// Two media in one place; the direction of scattering is the average by strength.
    fn add_media(&mut self, a: [Val; 4], b: [Val; 4]) -> [Val; 4] {
        let g = if a[2] == b[2] || self.b.is(b[1], 0.0) {
            a[2]
        } else if self.b.is(a[1], 0.0) {
            b[2]
        } else {
            let [x, y] = [a[1], b[1]].map(|v| self.b.op(op::VTOF, maths::AVERAGE, 1, &[v, v], &[]));
            let sum = self.b.add(x, y);
            let t = self.share(y, sum);
            self.scalar_mix(t, a[2], b[2])
        };
        [self.b.vadd(a[0], b[0]), self.b.vadd(a[1], b[1]), g, self.b.vadd(a[3], b[3])]
    }

    /// Shader to RGB: the light that reaches the surface, answered by the integrator, times the colours
    /// of the shaders behind it.
    pub fn shader_to_rgb(&mut self, at: At<'a>, out: &str, shift: u32) -> Val {
        let _ = shift;
        let s = self.shader(at, "Shader");
        if out == "Alpha" {
            let p = self.passing(&s);
            let p = self.convert(Typed { val: p, kind: SocketKind::Color }, SocketKind::Float);
            return self.b.rest(p);
        }
        self.lit(&s)
    }
    fn lit(&mut self, s: &Shader) -> Val {
        match s {
            Shader::None => self.b.vec3([0.0; 3]),
            Shader::Mix(t, a, b) => {
                let (a, b) = (self.lit(a), self.lit(b));
                self.mix(*t, a, b)
            }
            Shader::Add(a, b) => {
                let (a, b) = (self.lit(a), self.lit(b));
                self.b.vadd(a, b)
            }
            Shader::Leaf(l) => {
                let half = self.b.float(0.5);
                let zero = self.b.float(0.0);
                let light = |s: &mut Self, rough: Val| s.b.op(op::LIGHT, 0, 6, &[l.normal, rough], &[]);
                let c = match l.kind {
                    CLOSURE_EMISSION | CLOSURE_TRANSPARENT | CLOSURE_HOLDOUT => zero,
                    CLOSURE_GLOSSY | CLOSURE_GLASS | CLOSURE_REFRACTION => {
                        let r = light(self, l.rest[1]);
                        self.b.vmul(l.color, r.part(3, 3))
                    }
                    CLOSURE_PRINCIPLED => {
                        // diffuse under a 4 % reflection, metals reflect their colour
                        let (metal, rough) = (l.rest[1], l.rest[2]);
                        let r = light(self, rough);
                        let body = self.b.rest(metal);
                        let diffuse = self.b.vmul(l.color, r.part(0, 3));
                        let diffuse = self.b.vmul(diffuse, body);
                        let plain = self.b.float(0.08);
                        let plain = self.b.mul(plain, l.rest[5]);
                        let f0 = self.mix(metal, plain, l.color);
                        let shine = self.b.vmul(f0, r.part(3, 3));
                        self.b.vadd(diffuse, shine)
                    }
                    _ => {
                        let r = light(self, half);
                        self.b.vmul(l.color, r.part(0, 3))
                    }
                };
                let c = self.b.vadd(c, l.emission);
                self.b.vmul(c, l.alpha)
            }
        }
    }
}

fn pick(share: Val, a: Option<Flow>, b: Option<Flow>) -> Option<Flow> {
    match (a, b) {
        (Some(a), Some(b)) => Some(Flow::Pick { second_share: share, first: Box::new(a), second: Box::new(b) }),
        (a, b) => a.or(b),
    }
}
/// Weight, alpha and emission are the same for every shader the program may pick.
fn patch(f: &mut Flow, v: [Val; 3]) {
    match f {
        Flow::End { args, .. } => args[1..4].copy_from_slice(&v),
        Flow::Pick { first, second, .. } => {
            patch(first, v);
            patch(second, v);
        }
    }
}
