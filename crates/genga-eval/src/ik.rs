//! Inverse kinematics for one chain of bones. No memory between frames: the same pose and goal
//! always give the same result, and small changes of either give small changes of it.

use genga_core::*;

pub(crate) struct Chain<'a> {
    /// heads of the bones, root first, then the tail of the last one
    pub joints: &'a [Vec3],
    /// how much each bone may grow, 0 = not at all, 1 = to double length
    pub stretch: &'a [f32],
    /// where the middle joint should go when the chain is straight now
    pub bend: Vec3,
    pub goal: Vec3,
    pub pole: Option<Pole>,
}
#[derive(Clone, Copy)]
pub(crate) struct Pole {
    pub at: Vec3,
    /// the side of the root bone that has to face the pole
    pub front: Vec3,
    /// 0..1
    pub influence: f32,
}
/// What to do with each bone: turn it, move its head there, make it longer.
pub(crate) struct Solved {
    pub turn: Vec<Quat>,
    pub joints: Vec<Vec3>,
    pub longer: Vec<f32>,
}

const STRAIGHT: f32 = 0.035; // 2 degrees
const BENT: f32 = 0.14; // 8 degrees

pub(crate) fn solve(c: &Chain) -> Solved {
    let n = c.joints.len() - 1;
    let root = c.joints[0];
    let seg: Vec<Vec3> = c.joints.windows(2).map(|w| w[1] - w[0]).collect();
    let mut len: Vec<f32> = seg.iter().map(|s| s.length()).collect();
    let total: f32 = len.iter().sum();
    let same = || Solved { turn: vec![Quat::IDENTITY; n], joints: c.joints.to_vec(), longer: vec![1.0; n] };
    let to = c.goal - root;
    let dist = to.length();
    if total < 1e-9 || !dist.is_finite() {
        return same();
    }
    // a goal exactly on the root: fold up without turning
    let aim = if dist > total * 1e-5 { to / dist } else { (c.joints[n] - root).normalize_or(seg[0].normalize_or(Vec3::Y)) };

    let mut longer = vec![1.0; n];
    let room: f32 = len.iter().zip(c.stretch).map(|(l, s)| l * s).sum();
    if dist > total && room > 0.0 {
        let f = ((dist - total) / room).min(1.0);
        for i in 0..n {
            longer[i] = 1.0 + c.stretch[i] * f;
            len[i] *= longer[i];
        }
    }

    // 1. turn the whole chain as one stiff piece towards the goal
    let now = c.joints[n] - root;
    let now = if now.length() > total * 1e-3 { now } else { seg[0] };
    let mut stiff = around(now, aim, Vec3::X.cross(aim).normalize_or(Vec3::Z));
    if let Some(p) = &c.pole {
        let flat = |v: Vec3| (v - aim * v.dot(aim)).try_normalize();
        if let (Some(a), Some(b)) = (flat(stiff * p.front), flat(p.at - root)) {
            stiff = Quat::from_axis_angle(aim, aim.dot(a.cross(b)).atan2(a.dot(b)) * p.influence) * stiff;
        }
    }
    let dirs: Vec<Vec3> = seg.iter().map(|s| stiff * s.normalize_or_zero()).collect();

    // 2. bend it so that its ends are as far apart as root and goal
    let side = |v: Vec3| v - aim * v.dot(aim);
    let hint = match &c.pole {
        Some(p) if side(p.at - root).length() > 1e-6 => side(p.at - root),
        _ => side(stiff * c.bend),
    };
    let hint = hint.try_normalize().unwrap_or_else(|| aim.any_orthonormal_vector());
    let axis = hint.cross(aim); // turning about this moves the middle to `hint`
    // the bends the chain has; a straight one gets some to start with
    let mut bends: Vec<Vec3> = (1..n).map(|i| turn_vector(dirs[i - 1], dirs[i])).collect();
    let most = bends.iter().map(|b| b.length()).fold(0.0, f32::max);
    let own = smoothstep(STRAIGHT, BENT, most);
    if own < 1.0 {
        for b in &mut bends {
            *b = *b * own + axis * (BENT * (1.0 - own));
        }
        if n == 2 {
            // square to the bone, so that turning about it changes the angle by just as much
            let b = bends[0];
            bends[0] = b - dirs[0] * b.dot(dirs[0]);
        }
    }
    // the directions that go with those bends
    let mut start = vec![dirs[0]];
    for (i, b) in bends.iter().enumerate() {
        start.push(Quat::from_scaled_axis(*b) * start[i]);
    }
    // all directions when every bend is `k` times as strong
    let shape = |k: f32| {
        let mut q = Quat::IDENTITY;
        let mut out = vec![start[0]];
        for (b, d) in bends.iter().zip(&start[1..]) {
            q *= Quat::from_scaled_axis(*b * (k - 1.0));
            out.push(q * *d);
        }
        out
    };
    let end = |d: &[Vec3]| d.iter().zip(&len).map(|(d, l)| *d * *l).sum::<Vec3>();
    let k = if n == 2 {
        let (a, b) = (len[0], len[1]);
        let cos = (dist * dist - a * a - b * b) / (2.0 * a * b);
        if a * b > 1e-12 { cos.clamp(-1.0, 1.0).acos() / bends[0].length().max(1e-6) } else { 0.0 }
    } else if n > 2 && dist < total {
        fold(dist.max(total * 1e-5), std::f32::consts::PI / bends.iter().map(|b| b.length()).fold(1e-6, f32::max), |k| end(&shape(k)).length())
    } else {
        0.0
    };
    let best = shape(k);

    // 3. the ends now have the right distance: turn once more so that they point at the goal
    let e = end(&best);
    let last = if e.length() > total * 1e-6 { around(e.normalize(), aim, axis) } else { Quat::IDENTITY };
    let mut dirs2: Vec<Vec3> = best.iter().map(|d| last * *d).collect();
    let mut joints = vec![root];
    for i in 0..n {
        joints.push(joints[i] + dirs2[i] * len[i]);
    }
    if n > 2 && dist < total && pull(&mut joints, &len, root + to) {
        dirs2 = joints.windows(2).zip(&dirs2).map(|(w, d)| (w[1] - w[0]).try_normalize().unwrap_or(*d)).collect();
    }
    let mut turn: Vec<Quat> = vec![];
    for i in 0..n {
        turn.push(if len[i] > 1e-9 { around(dirs[i], dirs2[i], axis) * stiff } else { turn.last().copied().unwrap_or(stiff) });
    }
    Solved { turn, joints, longer }
}

/// Drag the chain by its end until it reaches `goal`, for bends that no common factor can fold far
/// enough. Returns whether anything had to move.
fn pull(joints: &mut [Vec3], len: &[f32], goal: Vec3) -> bool {
    let n = len.len();
    let (root, near) = (joints[0], len.iter().sum::<f32>() * 1e-5);
    if joints[n].distance(goal) <= near {
        return false;
    }
    let step = |from: Vec3, to: Vec3, len: f32| from + (to - from).normalize_or(Vec3::Y) * len;
    for _ in 0..200 {
        joints[n] = goal;
        for i in (0..n).rev() {
            joints[i] = step(joints[i + 1], joints[i], len[i]);
        }
        joints[0] = root;
        for i in 0..n {
            joints[i + 1] = step(joints[i], joints[i + 1], len[i]);
        }
        if joints[n].distance(goal) <= near {
            break;
        }
    }
    true
}
/// How strongly to bend so that the ends are `want` apart: the first solution coming from straight.
fn fold(want: f32, limit: f32, far: impl Fn(f32) -> f32) -> f32 {
    const STEPS: usize = 24;
    let (mut a, mut nearest) = (0.0, (f32::MAX, 0.0));
    for i in 1..=STEPS {
        let mut b = limit * i as f32 / STEPS as f32;
        let f = far(b) - want;
        if f.abs() < nearest.0 {
            nearest = (f.abs(), b);
        }
        if f <= 0.0 {
            for _ in 0..30 {
                let m = (a + b) * 0.5;
                if far(m) > want { a = m } else { b = m }
            }
            return (a + b) * 0.5;
        }
        a = b;
    }
    nearest.1
}
/// Axis times angle of the shortest turn from `a` to `b`.
fn turn_vector(a: Vec3, b: Vec3) -> Vec3 {
    if a == Vec3::ZERO || b == Vec3::ZERO {
        return Vec3::ZERO;
    }
    let x = a.cross(b);
    x.normalize_or_zero() * x.length().atan2(a.dot(b))
}
/// Shortest turn from `a` to `b`; when they are opposite, about `axis`. (`from_rotation_arc` ignores
/// turns below 0.0007 rad: a millimetre at the end of a leg.)
fn around(a: Vec3, b: Vec3, axis: Vec3) -> Quat {
    let (a, b) = (a.normalize_or(Vec3::Y), b.normalize_or(Vec3::Y));
    let (c, d) = (a.cross(b), a.dot(b));
    if d < -0.99999 { Quat::from_axis_angle(axis.normalize_or(Vec3::X), std::f32::consts::PI) } else { Quat::from_xyzw(c.x, c.y, c.z, 1.0 + d).normalize() }
}
