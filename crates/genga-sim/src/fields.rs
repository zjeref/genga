//! Force fields: what the air and invisible forces do at a point.
//!
//! * Force: pushes away from the object (negative: pulls) with `strength` m/s^2; `flow` adds moving air
//! * Wind: air moving along local +Z at `strength` m/s; `noise` makes it gusty
//! * Vortex: air turning around local Z at `strength` m/s
//! * Turbulence: swirling air of about `strength` m/s; the object's scale is the size of the swirls
//! * Drag: slows things down, `strength` per second
//!
//! All fade with `1 / (1 + distance)^falloff_power` (what Blender does, measured) and end at
//! `distance_max`.

use crate::{noise, FieldInput};
use genga_core::*;

pub(crate) struct Field {
    f: ForceField,
    origin: Vec3,
    axis: Vec3,
    size: f32,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Push {
    pub accel: Vec3,
    /// velocity of the air
    pub air: Vec3,
    /// per second
    pub drag: f32,
}
pub(crate) struct Fields(Vec<Field>);

impl Fields {
    pub fn new(list: &[FieldInput]) -> Fields {
        Fields(
            list.iter()
                .filter(|f| f.transform.is_finite() && f.field.strength.is_finite() && f.field.strength != 0.0)
                .map(|f| {
                    let m = f.transform.matrix3;
                    let size = m.x_axis.length().max(m.y_axis.length()).max(m.z_axis.length());
                    Field { f: f.field.clone(), origin: f.transform.translation.into(), axis: Vec3::from(m.z_axis).normalize_or(Vec3::Z), size: size.max(1e-3) }
                })
                .collect(),
        )
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// Effect on something at `x` with velocity `v`, `time` in seconds.
    pub fn at(&self, x: Vec3, v: Vec3, time: f32) -> Push {
        let mut out = Push::default();
        for f in &self.0 {
            let s = &f.f;
            let mut d = x - f.origin;
            if s.kind == ForceKind::Vortex {
                d -= f.axis * d.dot(f.axis);
            }
            let r = d.length();
            if s.distance_max > 0.0 && r > s.distance_max {
                continue;
            }
            let fade = if s.falloff_power == 0.0 { 1.0 } else { libm::powf(1.0 + r, -s.falloff_power) };
            let mut k = s.strength * fade;
            if s.noise != 0.0 && s.kind != ForceKind::Turbulence {
                k *= 1.0 + s.noise * noise::value(x * 0.35 + vec3(0.9, 1.7, 0.6) * time, s.seed);
            }
            let away = d.normalize_or(Vec3::ZERO);
            match s.kind {
                ForceKind::Force => {
                    out.accel += away * k;
                    out.air += away * k * s.flow;
                }
                ForceKind::Wind => out.air += f.axis * k,
                ForceKind::Vortex => {
                    let along = f.axis.cross(away);
                    // the core turns as one piece, at 10 radians per second at most
                    let k = k.clamp(-10.0 * r, 10.0 * r);
                    out.air += along * k + f.axis * s.flow * fade;
                    // keeps what turns on its circle instead of throwing it out
                    let t = v.dot(along);
                    if r > 1e-4 {
                        out.accel -= away * (t * t / r.max(0.02)).min(500.0) * fade.min(1.0);
                    }
                }
                ForceKind::Turbulence => out.air += noise::swirl(x / f.size, time * (0.5 + s.flow), s.seed) * k,
                ForceKind::Drag => out.drag += k.max(0.0),
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn one(kind: ForceKind, f: impl Fn(&mut ForceField)) -> Fields {
        let mut field = ForceField { kind, strength: 10.0, ..Default::default() };
        f(&mut field);
        Fields::new(&[FieldInput { field, transform: Affine3A::IDENTITY }])
    }
    #[test]
    fn falloff_matches_blender_and_ends_at_the_maximum() {
        let x = vec3(2.0, 0.0, 0.0);
        assert_eq!(one(ForceKind::Force, |_| {}).at(x, Vec3::ZERO, 0.0).accel, vec3(10.0, 0.0, 0.0));
        // measured in Blender 5.3.1: power 2 at distance 2 leaves 1/9
        let a = one(ForceKind::Force, |f| f.falloff_power = 2.0).at(x, Vec3::ZERO, 0.0).accel;
        assert!((a.x - 10.0 / 9.0).abs() < 1e-4);
        assert_eq!(one(ForceKind::Force, |f| f.distance_max = 1.9).at(x, Vec3::ZERO, 0.0), Push::default());
        assert_eq!(one(ForceKind::Wind, |_| {}).at(x, Vec3::ZERO, 0.0).air, vec3(0.0, 0.0, 10.0));
        assert_eq!(one(ForceKind::Vortex, |_| {}).at(x, Vec3::ZERO, 0.0).air, vec3(0.0, 10.0, 0.0));
        assert_eq!(one(ForceKind::Drag, |_| {}).at(x, Vec3::ZERO, 0.0).drag, 10.0);
        // exactly at the centre there is no direction, and no NaN either
        assert_eq!(one(ForceKind::Force, |_| {}).at(Vec3::ZERO, Vec3::ZERO, 0.0).accel, Vec3::ZERO);
    }
}
