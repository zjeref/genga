//! What a drawing cheats so that a shot reads well: wider shoulders, a large hand near the lens. Each
//! is an expression of the character that moves bones, so it is keyed like a face; 0 = as built.

use super::body::Body;
use genga_core::*;

pub struct Cheat {
    pub name: &'static str,
    pub about: &'static str,
}
pub const CHEATS: [Cheat; 5] = [
    Cheat { name: "wideShoulders", about: "both shoulder joints further out, half as wide again at 1; the arms and clothes go along" },
    Cheat { name: "longNeck", about: "head higher above the shoulders" },
    Cheat { name: "bigHead", about: "head with face and hair a third larger" },
    Cheat { name: "bigLeftHand", about: "left hand larger, for a hand near the lens" },
    Cheat { name: "bigRightHand", about: "right hand larger" },
];

pub(super) fn all(b: &Body) -> impl Iterator<Item = (String, Expression)> {
    let bind = |bone: &str, location: Vec3, scale: f32| BoneBind { bone: bone.into(), location, scale };
    let out = b.shoulder.x * 0.5;
    let up = (b.spine[5] - b.spine[4]) * 0.75;
    CHEATS.iter().map(move |c| {
        let bones = match c.name {
            "wideShoulders" => vec![bind("LeftShoulder", Vec3::X * out, 1.0), bind("RightShoulder", Vec3::NEG_X * out, 1.0)],
            "longNeck" => vec![bind("Neck", up * 0.25, 1.0), bind("Head", up * 0.75, 1.0)],
            "bigHead" => vec![bind("Head", Vec3::ZERO, 1.35)],
            "bigLeftHand" => vec![bind("LeftHand", Vec3::ZERO, 1.7)],
            _ => vec![bind("RightHand", Vec3::ZERO, 1.7)],
        };
        (c.name.to_string(), Expression { bones, ..Default::default() })
    })
}
