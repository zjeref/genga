//! Animation: keys, markers, clips on layers, drivers, constraints, armatures and poses.

use crate::Registry;

mod armature;
pub(crate) mod body;
mod channel;
mod constraint;
mod driver;
mod keys;
pub(crate) mod moves;
mod nla;
mod pose;
pub(crate) mod presets;
mod sides;
mod weights;
pub(crate) use armature::{skin, write_groups};
pub(crate) use weights::{FREE, Weights, finish, pieces};

pub(crate) fn register(r: &mut Registry) {
    r.op("anim.key", keys::key);
    r.op("anim.keys", keys::keys);
    r.op("anim.unkey", keys::unkey);
    r.op("anim.clear", keys::clear);
    r.op("anim.info", keys::info).read_only();
    r.op("anim.interpolation", keys::interpolation);
    r.op("anim.retime", keys::retime);
    r.op("anim.cycle", keys::cycle);
    r.op("anim.hold", keys::hold);
    r.op("anim.noise", moves::noise);
    r.op("anim.turntable", moves::turntable);
    r.op("anim.path", moves::along_path);
    r.op("anim.copy", moves::copy);
    r.op("anim.mirror", moves::mirror);
    r.op("anim.bake", moves::bake);
    nla::register(r);
    driver::register(r);
    constraint::register(r);
    armature::register(r);
    pose::register(r);
}

#[cfg(test)]
mod figure;
mod held;
#[cfg(test)]
mod tests;
