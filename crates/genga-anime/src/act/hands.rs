//! Shapes of a hand.

use crate::motion::{Figure, Stance};
use genga_core::*;

/// Curl of each joint for thumb, index, middle, ring, little; then how far the thumb and the fingers are spread.
struct Shape {
    name: &'static str,
    curl: [[f32; 3]; 5],
    spread: [f32; 2],
}
const fn all(t: [f32; 3], i: [f32; 3], m: [f32; 3], r: [f32; 3], l: [f32; 3]) -> [[f32; 3]; 5] {
    [t, i, m, r, l]
}
/// folded into the palm, and the thumb across
const F: [f32; 3] = [90.0, 104.0, 74.0];
const T: [f32; 3] = [34.0, 36.0, 60.0];
const O: [f32; 3] = [2.0, 3.0, 2.0];
const SHAPES: &[Shape] = &[
    Shape { name: "relaxed", curl: all([0.0, 10.0, 12.0], [12.0, 16.0, 10.0], [17.0, 21.0, 13.0], [21.0, 25.0, 15.0], [25.0, 28.0, 17.0]), spread: [8.0, 2.0] },
    Shape { name: "open", curl: all([-16.0, -8.0, -6.0], [-3.0, 2.0, 2.0], [-2.0, 3.0, 2.0], [-1.0, 4.0, 3.0], [3.0, 6.0, 4.0]), spread: [16.0, 12.0] },
    // stretched out for something: the thumb stands off at a right angle
    Shape { name: "reach", curl: all([-22.0, -10.0, -14.0], [-4.0, 8.0, 6.0], [-2.0, 12.0, 8.0], [2.0, 14.0, 10.0], [6.0, 14.0, 10.0]), spread: [22.0, 18.0] },
    Shape { name: "flat", curl: all([8.0, 6.0, 4.0], O, O, O, O), spread: [0.0, 0.0] },
    Shape { name: "fist", curl: all(T, F, F, F, F), spread: [-8.0, 0.0] },
    Shape { name: "point", curl: all(T, [0.0, 2.0, 2.0], F, F, F), spread: [-8.0, 0.0] },
    Shape { name: "peace", curl: all([40.0, 38.0, 56.0], O, O, F, F), spread: [-8.0, 16.0] },
    Shape { name: "thumb", curl: all([-20.0, -10.0, -12.0], F, F, F, F), spread: [0.0, 0.0] },
    Shape { name: "ok", curl: all([22.0, 28.0, 24.0], [46.0, 50.0, 26.0], [14.0, 10.0, 6.0], [8.0, 8.0, 5.0], O), spread: [6.4, 8.0] },
    Shape { name: "pinch", curl: all([20.0, 26.0, 22.0], [44.0, 46.0, 24.0], [48.0, 50.0, 26.0], [54.0, 56.0, 30.0], [58.0, 60.0, 32.0]), spread: [0.0, 0.0] },
    Shape { name: "hold", curl: all([14.0, 24.0, 26.0], [40.0, 46.0, 28.0], [44.0, 48.0, 30.0], [47.0, 50.0, 31.0], [50.0, 52.0, 32.0]), spread: [0.0, 0.0] },
    // how a runner carries them
    Shape { name: "half", curl: all([16.0, 22.0, 30.0], [38.0, 52.0, 34.0], [44.0, 58.0, 38.0], [49.0, 62.0, 40.0], [54.0, 64.0, 42.0]), spread: [2.0, 1.0] },
    Shape { name: "claw", curl: all([-14.0, 20.0, 26.0], [0.0, 42.0, 36.0], [2.0, 46.0, 38.0], [4.0, 46.0, 38.0], [6.0, 44.0, 36.0]), spread: [30.0, 16.0] },
    Shape { name: "horns", curl: all([38.0, 36.0, 56.0], O, F, F, O), spread: [-8.0, 8.0] },
    Shape { name: "phone", curl: all([10.0, 18.0, 20.0], [30.0, 36.0, 20.0], [34.0, 40.0, 24.0], [36.0, 42.0, 24.0], [38.0, 44.0, 24.0]), spread: [1.6, 2.0] },
];
pub fn hand_shapes() -> impl Iterator<Item = &'static str> {
    SHAPES.iter().map(|s| s.name)
}
/// Curl of the five fingers from 0 (straight) to 100 (fist), and the spread in degrees.
pub fn shape_numbers(name: &str) -> Option<[f32; 6]> {
    let h = SHAPES.iter().find(|s| s.name == name)?;
    let c = |i: usize| curl_of(i, &h.curl[i]);
    Some([c(0), c(1), c(2), c(3), c(4), h.spread[1]])
}
/// The angles of a finger's joints as one number.
pub(super) fn curl_of(finger: usize, joints: &[f32]) -> f32 {
    let most = if finger == 0 { T } else { F };
    (joints.iter().sum::<f32>() / most[..joints.len().min(3)].iter().sum::<f32>().max(1.0) * 100.0).round()
}
/// Give a hand one of the shapes, or "60,0,90,90,90,5": how far thumb to little finger are curled in %, and the spread.
pub fn shape_hand(f: &Figure, s: &mut Stance, side: usize, name: &str) -> Result<()> {
    if name.contains(',') {
        let v: Vec<f32> = name.split(',').map_while(|x| x.trim().parse().ok().filter(|x: &f32| x.is_finite())).collect();
        if v.len() < 5 || v.len() != name.split(',').count() || v.len() > 6 { return Err(Error::invalid(format!("hand \"{name}\": five numbers from 0 (straight) to 100 (fist) for thumb to little finger, and a sixth for the spread in degrees; or a name: {}", hand_shapes().collect::<Vec<_>>().join(", ")))) }
        for &(b, finger, joint) in &f.bones.fingers[side] {
            // a thumb that is stretched stands off, one that is bent lies across the palm
            let spread = match (joint, finger) { (0, 0) => 12.0 - 0.2 * v[0], (0, _) => v.get(5).unwrap_or(&2.0) * SPREAD[finger - 1], _ => 0.0 };
            f.set(s, b, [v[finger] / 100.0 * if finger == 0 { T } else { F }[joint], spread, 0.0]);
        }
        return Ok(());
    }
    let h = SHAPES.iter().find(|s| s.name == name).ok_or_else(|| Error::not_found("hand shape", name, hand_shapes()))?;
    for &(b, finger, joint) in &f.bones.fingers[side] {
        let spread = match (joint, finger) { (0, 0) => h.spread[0], (0, _) => h.spread[1] * SPREAD[finger - 1], _ => 0.0 };
        f.set(s, b, [h.curl[finger][joint], spread, 0.0]);
    }
    Ok(())
}
/// How much of a hand's spread index, middle, ring and little finger have.
const SPREAD: [f32; 4] = [0.8, 0.1, 0.5, 1.0];
