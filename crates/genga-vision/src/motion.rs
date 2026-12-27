//! From points in the pictures of a film to a body that moves in space.
//!
//! All pictures are solved together: every joint has to lie where it was seen, bones keep their
//! length, nothing jerks, and a foot that stands stays where it is.

use crate::{Clip, Marks, at, solve};
use genga_core::*;
use std::f32::consts::PI;
type D3 = glam::DVec3;

/// The first 23 of the 133 points: head, arms, legs and feet.
pub const BODY: usize = 23;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CameraMove {
    /// find out
    #[default]
    Auto,
    /// stands still
    Fixed,
    /// turns on its stand
    Pan,
    /// is carried along
    Travel,
}
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// focal length in pixels
    pub focal: Option<f32>,
    /// how far the camera looks down, radians
    pub tilt: Option<f32>,
    /// of the person, metres
    pub height: f32,
    pub camera: CameraMove,
}

/// A hand: which way it points and how the fingers bend.
#[derive(Clone, Copy, Debug)]
pub struct Hand {
    /// from the wrist to the middle knuckle
    pub along: Vec3,
    /// out of the palm
    pub palm: Vec3,
    /// thumb to little finger: at the knuckle and at the next joint, radians
    pub curl: [[f32; 2]; 5],
    pub sure: f32,
}
/// What a face does; 0 = as usual.
#[derive(Clone, Copy, Debug, Default)]
pub struct Face {
    /// left, right: 1 = shut
    pub blink: [f32; 2],
    /// 0 closed .. 1 wide open
    pub open: f32,
    /// -1 pointed .. 1 broad
    pub wide: f32,
    /// -1 frown .. 1 raised
    pub brow: f32,
}
#[derive(Clone, Debug)]
pub struct Figure {
    /// metres; Z up, the ground at 0, the camera of the first picture looks along +Y
    pub at: [Vec3; BODY],
    /// how well each point was seen
    pub sure: [f32; BODY],
    pub hands: [Option<Hand>; 2],
    pub face: Option<Face>,
    /// left and right: heel and toes stand on the ground
    pub down: [[bool; 2]; 2],
    /// false = nobody was seen in this picture; filled in from the ones around it
    pub seen: bool,
}
#[derive(Clone, Debug)]
pub struct Motion {
    pub fps: f32,
    pub figures: Vec<Figure>,
    /// pixels
    pub focal: f32,
    /// looks down by, radians
    pub tilt: f32,
    pub camera: CameraMove,
    /// where the camera stands; its -Z looks at the scene, Y is up in the picture
    pub eyes: Vec<Affine3A>,
    /// average distance between the points as seen and as solved, share of the body height
    pub miss: f32,
    pub warnings: Vec<String>,
}

/// Bones and other distances that stay the same: ends, metres in a person of 1.7 m, give (metres).
const LENGTHS: &[(usize, usize, f32, f32)] = &[
    (5, 6, 0.345, 0.012), (11, 12, 0.215, 0.006), (5, 11, 0.50, 0.02), (6, 12, 0.50, 0.02), (5, 12, 0.57, 0.035), (6, 11, 0.57, 0.035),
    (5, 7, 0.285, 0.005), (6, 8, 0.285, 0.005), (7, 9, 0.255, 0.005), (8, 10, 0.255, 0.005),
    (11, 13, 0.415, 0.005), (12, 14, 0.415, 0.005), (13, 15, 0.41, 0.005), (14, 16, 0.41, 0.005),
    (15, 19, 0.085, 0.006), (16, 22, 0.085, 0.006), (15, 17, 0.17, 0.012), (16, 20, 0.17, 0.012), (15, 18, 0.155, 0.012), (16, 21, 0.155, 0.012),
    (19, 17, 0.215, 0.012), (22, 20, 0.215, 0.012), (19, 18, 0.19, 0.012), (22, 21, 0.19, 0.012), (17, 18, 0.075, 0.006), (20, 21, 0.075, 0.006),
    (1, 2, 0.065, 0.004), (3, 4, 0.15, 0.004), (0, 1, 0.05, 0.004), (0, 2, 0.05, 0.004), (0, 3, 0.125, 0.004), (0, 4, 0.125, 0.004), (1, 3, 0.105, 0.004), (2, 4, 0.105, 0.004),
    (3, 5, 0.20, 0.03), (4, 6, 0.20, 0.03), (3, 6, 0.28, 0.04), (4, 5, 0.28, 0.04),
];
/// The ones that say how far away a body is.
const LONG: [usize; 14] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13];

fn weight(score: f32) -> f32 {
    ((score - 0.2) / 0.4).clamp(0.0, 1.0)
}
/// The value below which `share` of the weight lies.
fn middle(v: &mut Vec<(f32, f32)>, share: f32) -> Option<f32> {
    v.retain(|x| x.0.is_finite() && x.1 > 0.0);
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    let half = v.iter().map(|x| x.1).sum::<f32>() * share;
    let mut sum = 0.0;
    v.iter().find(|x| { sum += x.1; sum >= half }).map(|x| x.0)
}
/// Average with the neighbours in time; `w` says how much each counts.
pub fn smooth(v: &mut [f32], w: &[f32], radius: f32) {
    let old = v.to_vec();
    let r = (radius * 3.0).ceil() as usize;
    for i in 0..v.len() {
        let (mut a, mut b) = (0.0, 1e-9);
        for j in i.saturating_sub(r)..(i + r + 1).min(old.len()) {
            let k = (-0.5 * ((i as f32 - j as f32) / radius.max(1e-3)).powi(2)).exp() * (w[j] + 1e-6);
            a += old[j] * k;
            b += k;
        }
        v[i] = a / b;
    }
}

struct Problem {
    /// as seen, divided by the focal length; and its weight
    points: Vec<[(glam::DVec2, f64); BODY]>,
    depth: Vec<[(f64, f64); BODY]>,
    /// from the first camera to the one of a picture
    turn: Vec<glam::DMat3>,
    /// distance of the person, for turning angles into metres
    far: Vec<f64>,
    lengths: Vec<f64>,
    ahead: Vec<D3>,
    fps: f64,
    size: f64,
    travel: bool,
    /// up, height of the ground
    ground: Option<(D3, f64)>,
    down: Vec<[[bool; 2]; 2]>,
}
/// Points of heel and toes, left and right.
const SOLES: [[&[usize]; 2]; 2] = [[&[19], &[17, 18]], [&[22], &[20, 21]]];

impl Problem {
    fn cost(&self, x: &[f64], g: &mut [f64]) -> f64 {
        let n = self.points.len();
        g.fill(0.0);
        let p = |t: usize, j: usize| { let i = (t * BODY + j) * 3; D3::new(x[i], x[i + 1], x[i + 2]) };
        let eye = |t: usize| if self.travel { let i = (n * BODY + t) * 3; D3::new(x[i], x[i + 1], x[i + 2]) } else { D3::ZERO };
        let mut e = 0.0;
        let mut pull = |t: usize, j: usize, d: D3| { let i = (t * BODY + j) * 3; g[i] += d.x; g[i + 1] += d.y; g[i + 2] += d.z };
        let mut eyes = vec![D3::ZERO; if self.travel { n } else { 0 }];
        // a residual that grows ever more slowly: value and slope for its square
        let soft = |s: f64, d: f64| { let k = (1.0 + s / (d * d)).sqrt(); (2.0 * d * d * (k - 1.0), 1.0 / k) };
        for t in 0..n {
            let back = self.turn[t].transpose();
            let c = eye(t);
            let see = |j: usize| back * (p(t, j) - c);
            let hips = (see(11).z + see(12).z) / 2.0;
            for j in 0..BODY {
                let q = see(j);
                let (uv, w) = self.points[t][j];
                if w > 0.0 {
                    let z = q.z.max(0.1);
                    let k = self.far[t] / 0.012 / self.size;
                    let r = (q.truncate() / z - uv) * k;
                    let (v, s) = soft(r.length_squared(), 3.0);
                    e += w * v;
                    let d = r * (2.0 * w * s * k / z);
                    let d = self.turn[t] * D3::new(d.x, d.y, -(d.x * q.x + d.y * q.y) / z);
                    pull(t, j, d);
                    if self.travel { eyes[t] -= d }
                }
                let (z, w) = self.depth[t][j];
                if w > 0.0 {
                    let k = 1.0 / 0.1 / self.size;
                    let r = (q.z - hips - z) * k;
                    let (v, s) = soft(r * r, 1.5);
                    e += w * v;
                    let d = self.turn[t] * D3::new(0.0, 0.0, r * 2.0 * w * s * k);
                    pull(t, j, d);
                    pull(t, 11, -d / 2.0);
                    pull(t, 12, -d / 2.0);
                }
            }
            for (l, (a, b, _, give)) in self.lengths.iter().zip(LENGTHS) {
                let d = p(t, *a) - p(t, *b);
                let len = d.length().max(1e-6);
                let k = 1.0 / (*give as f64 * self.size);
                let r = (len - l) * k;
                e += r * r;
                let d = d * (2.0 * r * k / len);
                pull(t, *a, d);
                pull(t, *b, -d);
            }
            // knees bend forward, elbows do not bend back
            for s in 0..2 {
                let (h, k, a) = (at::HIP[s], at::KNEE[s], at::ANKLE[s]);
                let f = self.ahead[t];
                let r = ((p(t, k) - (p(t, h) + p(t, a)) / 2.0).dot(f) - 0.01) / 0.02;
                if r < 0.0 {
                    e += r * r;
                    let d = f * (2.0 * r / 0.02);
                    pull(t, k, d);
                    pull(t, h, -d / 2.0);
                    pull(t, a, -d / 2.0);
                }
            }
            if t > 0 && t + 1 < n {
                for j in 0..BODY {
                    let k = self.fps * self.fps / if j >= 15 { 45.0 } else if j < 5 { 20.0 } else if j < 11 && j > 6 { 45.0 } else { 25.0 } / self.size;
                    let r = (p(t + 1, j) - p(t, j) * 2.0 + p(t - 1, j)) * k;
                    let (v, s) = soft(r.length_squared(), 3.0);
                    e += v;
                    let d = r * (2.0 * k * s);
                    pull(t + 1, j, d);
                    pull(t, j, d * -2.0);
                    pull(t - 1, j, d);
                }
            }
            if self.travel && t + 1 < n {
                let k = self.fps / 1.5;
                let r = (eye(t + 1) - c) * k * 0.3;
                e += r.length_squared();
                eyes[t + 1] += r * (2.0 * k * 0.3);
                eyes[t] -= r * (2.0 * k * 0.3);
                if t > 0 {
                    let k = self.fps * self.fps / 4.0;
                    let r = (eye(t + 1) - c * 2.0 + eye(t - 1)) * k;
                    e += r.length_squared();
                    let d = r * (2.0 * k);
                    eyes[t + 1] += d;
                    eyes[t] -= d * 2.0;
                    eyes[t - 1] += d;
                }
            }
            if let Some((up, h)) = self.ground {
                for (s, side) in SOLES.iter().enumerate() {
                    for (k, points) in side.iter().enumerate() {
                        let down = self.down[t][s][k];
                        for &j in *points {
                            let over = p(t, j).dot(up) - h - 0.02 * self.size;
                            if down || over < 0.0 {
                                let r = over / 0.01;
                                let (v, s) = soft(r * r, 3.0);
                                e += v;
                                pull(t, j, up * (2.0 * r * s / 0.01));
                            }
                            if down && t + 1 < n && self.down[t + 1][s][k] {
                                let r = (p(t + 1, j) - p(t, j)) / 0.002;
                                let (v, s) = soft(r.length_squared(), 4.0);
                                e += v;
                                let d = r * (2.0 * s / 0.002);
                                pull(t + 1, j, d);
                                pull(t, j, -d);
                            }
                        }
                    }
                }
            }
        }
        if self.travel {
            // the first camera stays where it is
            eyes[0] = D3::ZERO;
            for (t, d) in eyes.iter().enumerate() {
                let i = (n * BODY + t) * 3;
                (g[i], g[i + 1], g[i + 2]) = (d.x, d.y, d.z);
            }
        }
        e
    }
}

/// Solve the whole film.
pub fn solve(clip: &Clip, s: &Settings) -> Result<Motion> {
    let n = clip.frames.len();
    let seen: Vec<bool> = clip.frames.iter().map(|f| !f.marks.at.is_empty()).collect();
    let count = seen.iter().filter(|s| **s).count();
    if count < 3 {
        return Err(Error::invalid(if count == 0 { "nobody was found in this film. The person should be at least a quarter of the picture high and mostly visible; `person` can point at a place" } else { "the person is visible in fewer than three pictures; choose another part of the film with `start` and `end`" }));
    }
    let mut warnings = vec![];
    let size = s.height / 1.7;
    let picture = vec2(clip.size[0] as f32, clip.size[1] as f32);
    let focal = s.focal.unwrap_or(picture.max_element());
    let (turns, moves) = match s.camera {
        CameraMove::Fixed => (vec![Quat::IDENTITY; n], false),
        _ => clip.turns(focal),
    };
    let ray = |p: Vec2| (p - picture / 2.0) / focal;
    let empty = Marks { at: vec![Vec2::ZERO; crate::POINTS], score: vec![0.0; crate::POINTS] };
    let marks: Vec<&Marks> = clip.frames.iter().zip(&seen).map(|(f, s)| if *s { &f.marks } else { &empty }).collect();
    let deep = |t: usize, j: usize| clip.frames[t].depth.get(j).copied().unwrap_or(0.0) * size;
    // points outside of the picture are guesses
    let sure = |t: usize, j: usize| { let p = marks[t].at[j]; let edge = 0.01 * picture; if p.cmplt(edge).any() || p.cmpgt(picture - edge).any() { 0.0 } else { weight(marks[t].score[j]) } };

    // how far away, and how long the bones: each follows from the other
    let prior: Vec<f32> = LENGTHS.iter().map(|l| l.2 * size).collect();
    let mut lengths = prior.clone();
    let mut far = vec![0f32; n];
    for _ in 0..5 {
        let mut found = vec![0f32; n];
        for t in (0..n).filter(|t| seen[*t]) {
            let mut v: Vec<(f32, f32)> = LONG.iter().filter_map(|&l| {
                let (a, b, ..) = LENGTHS[l];
                let w = sure(t, a) * sure(t, b);
                let flat = (ray(marks[t].at[a]) - ray(marks[t].at[b])).length();
                let d = (deep(t, a) - deep(t, b)).abs().min(0.9 * lengths[l]);
                (w > 0.0 && flat > 1e-4).then(|| ((lengths[l] * lengths[l] - d * d).sqrt() / flat, w * flat * (1.0 - (d / lengths[l]).powi(2))))
            }).collect();
            found[t] = middle(&mut v, 0.5).unwrap_or(0.0);
        }
        let ok: Vec<f32> = found.iter().map(|f| if *f > 0.0 { 1.0 } else { 0.0 }).collect();
        // one wild picture must not pull the others along
        let calm: Vec<f32> = (0..n).map(|t| { let mut v: Vec<(f32, f32)> = (t.saturating_sub(3)..(t + 4).min(n)).map(|k| (found[k], ok[k])).collect(); middle(&mut v, 0.5).unwrap_or(0.0) }).collect();
        far = calm;
        let ok: Vec<f32> = far.iter().map(|f| if *f > 0.0 { 1.0 } else { 0.0 }).collect();
        smooth(&mut far, &ok, clip.fps * 0.08);
        if far.iter().all(|f| *f <= 0.0) {
            return Err(Error::invalid("too little of the body is visible in this film: at least the shoulders and hips must be in the picture"));
        }
        let mut new = prior.clone();
        for (l, (a, b, ..)) in LENGTHS.iter().enumerate() {
            // the same bone on the other side counts too
            let twin = |j: usize| crate::joints::mirrored(j);
            let mut v = vec![];
            for t in (0..n).filter(|t| seen[*t]) {
                for (a, b) in [(*a, *b), (twin(*a), twin(*b))] {
                    let w = sure(t, a) * sure(t, b);
                    let flat = (ray(marks[t].at[a]) - ray(marks[t].at[b])).length() * far[t];
                    // seen from the side is more certain than guessed depth
                    v.push((flat.hypot(deep(t, a) - deep(t, b)), w * (0.05 + flat / prior[l]).min(1.0)));
                }
            }
            let total: f32 = v.iter().map(|x| x.1).sum();
            if let Some(m) = middle(&mut v, 0.6) {
                let k = total / (total + 6.0) * 0.85;
                new[l] = (m.clamp(0.4 * prior[l], 2.0 * prior[l]).ln() * k + prior[l].ln() * (1.0 - k)).exp();
            }
        }
        // the person keeps the size
        let tall = |v: &[f32]| v[2] + v[10] + v[12];
        let k = tall(&prior) / tall(&new);
        lengths = new.iter().map(|l| l * k).collect();
    }

    let mut x: Vec<f64> = vec![];
    for t in 0..n {
        for j in 0..BODY {
            // unseen pictures start from the last one that was seen
            let k = (0..n).filter(|k| seen[*k]).min_by_key(|k| k.abs_diff(t)).unwrap_or(t);
            let z = far[t].max(0.2) + deep(k, j).clamp(-1.0, 1.0);
            let p = turns[t] * (ray(marks[k].at[j]) * z).extend(z);
            x.extend(p.to_array().map(|v| v as f64));
        }
    }
    let read = |x: &[f64], t: usize, j: usize| { let i = (t * BODY + j) * 3; D3::new(x[i], x[i + 1], x[i + 2]).as_vec3() };
    let mean = |x: &[f64], t: usize, a: usize, b: usize| (read(x, t, a) + read(x, t, b)) / 2.0;
    // which way the hips look; up in the picture is -Y
    let ahead = |x: &[f64]| -> Vec<D3> { (0..n).map(|t| {
        let left = read(x, t, 11) - read(x, t, 12);
        let up = mean(x, t, 5, 6) - mean(x, t, 11, 12);
        left.cross(up).normalize_or(-Vec3::Z).as_dvec3()
    }).collect() };
    let mut p = Problem {
        points: (0..n).map(|t| std::array::from_fn(|j| (ray(marks[t].at[j]).as_dvec2(), sure(t, j) as f64))).collect(),
        depth: (0..n).map(|t| std::array::from_fn(|j| (deep(t, j) as f64, if seen[t] { 0.25 + 0.75 * sure(t, j) as f64 } else { 0.0 }))).collect(),
        turn: turns.iter().map(|q| Mat3::from_quat(*q).as_dmat3()).collect(),
        far: far.iter().map(|f| f.max(0.2) as f64).collect(),
        lengths: lengths.iter().map(|l| *l as f64).collect(),
        ahead: ahead(&x),
        fps: clip.fps as f64,
        size: size as f64,
        travel: false,
        ground: None,
        down: vec![[[false; 2]; 2]; n],
    };
    for _ in 0..2 {
        solve::descend(&mut x, 150, &mut |x, g| p.cost(x, g));
        p.ahead = ahead(&x);
    }

    // the ground
    let mut tilt = s.tilt.unwrap_or(0.1);
    let mut travel = s.camera == CameraMove::Travel;
    let up_of = |tilt: f32| vec3(0.0, -tilt.cos(), -tilt.sin());
    for round in 0..4 {
        let up = up_of(tilt);
        let low: Vec<f32> = (0..n).map(|t| (15..BODY).map(|j| read(&x, t, j).dot(up)).fold(f32::MAX, f32::min)).collect();
        let r = (clip.fps * 0.7) as usize;
        // where the feet are lowest around that time: uneven ground and a camera that rises
        let floor: Vec<f32> = (0..n).map(|t| { let mut v: Vec<(f32, f32)> = low[t.saturating_sub(r)..(t + r + 1).min(n)].iter().map(|l| (*l, 1.0)).collect(); middle(&mut v, 0.25).unwrap_or(0.0) }).collect();
        let sole = |x: &[f64], t: usize, s: usize, k: usize| SOLES[s][k].iter().map(|j| read(x, t, *j)).sum::<Vec3>() / SOLES[s][k].len() as f32;
        let mut down = vec![[[false; 2]; 2]; n];
        let mut slip = (0.0, 0.0f32);
        for s in 0..2 {
            for k in 0..2 {
                let mut on: Vec<bool> = (0..n).map(|t| {
                    let (a, b) = (t.saturating_sub(1), (t + 1).min(n - 1));
                    let v = (sole(&x, b, s, k) - sole(&x, a, s, k)) * clip.fps / (b - a).max(1) as f32 / size;
                    // depth is less certain than what the picture shows
                    let view = read(&x, t, 11).normalize_or(Vec3::Z);
                    let flat = v - view * v.dot(view) * 0.6;
                    let high = (sole(&x, t, s, k).dot(up) - floor[t]) / size;
                    let still = if travel { v.dot(up).abs() < 0.35 && high < 0.05 } else { flat.length() < 0.5 && high < 0.13 };
                    still && (0..2).any(|j| sure(t, SOLES[s][k][j % SOLES[s][k].len()]) > 0.2)
                }).collect();
                // short gaps close, short touches go
                let least = (clip.fps * 0.09).round().max(2.0) as usize;
                for (what, len) in [(false, least), (true, least)] {
                    let mut a = 0;
                    while a < n {
                        let b = (a..n).find(|t| on[*t] != on[a]).unwrap_or(n);
                        if on[a] == what && b - a < len && (what || a > 0 && b < n) { on[a..b].fill(!what) }
                        a = b;
                    }
                }
                for t in 0..n {
                    down[t][s][k] = on[t];
                    if on[t] && t + 1 < n {
                        let v = (sole(&x, t + 1, s, k) - sole(&x, t, s, k)) * clip.fps;
                        slip = (slip.0 + (v - up * v.dot(up)).length(), slip.1 + 1.0);
                    }
                }
            }
        }
        // a camera that turns with a person who still slides is carried, not turned
        if round == 0 && s.camera == CameraMove::Auto && moves && slip.1 > 0.0 {
            let far = clip.turns(focal).0.iter().map(|q| q.angle_between(Quat::IDENTITY)).fold(0.0, f32::max);
            travel = slip.0 / slip.1 > 0.7 && far > 0.02;
            if travel { p.down = down; continue }
        }
        if travel && !p.travel {
            p.travel = true;
            x.extend(vec![0.0; n * 3]);
        }
        if s.tilt.is_none() {
            tilt = find_tilt(n, &seen, &|t, j| read(&x, t, j), &down, travel, size).unwrap_or(tilt);
        }
        let up = up_of(tilt);
        let mut h: Vec<(f32, f32)> = (0..n).flat_map(|t| (0..4).map(move |i| (t, i))).filter(|(t, i)| down[*t][i / 2][i % 2]).map(|(t, i)| (sole(&x, t, i / 2, i % 2).dot(up), 1.0)).collect();
        let h = middle(&mut h, 0.5).unwrap_or_else(|| low.iter().copied().fold(f32::MAX, f32::min)) - 0.02 * size;
        p.ground = Some((up.as_dvec3(), h as f64));
        p.down = down;
        solve::descend(&mut x, if round == 3 { 300 } else { 150 }, &mut |x, g| p.cost(x, g));
        p.ahead = ahead(&x);
    }
    let (up, floor) = p.ground.map_or((up_of(tilt), 0.0), |g| (g.0.as_vec3(), g.1 as f32));
    if p.down.iter().all(|d| d.iter().flatten().all(|d| !d)) {
        warnings.push("no foot was seen standing on the ground (feet out of the picture, or always moving): height and path are estimates".to_string());
    }
    if clip.cut.is_some() {
        warnings.push(format!("the film cuts to another shot after {:.2} s; only the part before was used. Read the next shot with `start`", n as f32 / clip.fps));
    }
    let gaps = n - count;
    if gaps * 10 > n {
        warnings.push(format!("the person was not found in {gaps} of {n} pictures; those are filled in"));
    }

    // into the world: Z up, the camera looks along +Y
    let y = (Vec3::Z - up * up.z).normalize_or(Vec3::Z);
    let to = Mat3::from_cols(y.cross(up), y, up).transpose();
    let first = seen.iter().position(|s| *s).unwrap_or(0);
    let start = to * mean(&x, first, 11, 12);
    let shift = vec3(start.x, start.y, floor);
    let place = |p: Vec3| to * p - shift;
    let eye = |t: usize| if p.travel { let i = (n * BODY + t) * 3; D3::new(x[i], x[i + 1], x[i + 2]).as_vec3() } else { Vec3::ZERO };
    let mut miss = (0.0, 0.0);
    let mut figures: Vec<Figure> = (0..n).map(|t| {
        for j in 0..17 {
            let q = turns[t].inverse() * (read(&x, t, j) - eye(t));
            miss.0 += (q.truncate() / q.z.max(0.1) - ray(marks[t].at[j])).length() * far[t] / s.height * sure(t, j);
            miss.1 += sure(t, j);
        }
        Figure { at: std::array::from_fn(|j| place(read(&x, t, j))), sure: std::array::from_fn(|j| sure(t, j)), hands: [None; 2], face: None, down: p.down[t], seen: seen[t] }
    }).collect();
    let eyes = (0..n).map(|t| {
        // picture axes: right, down, forward -> right, up, back
        let turn = to * Mat3::from_quat(turns[t]) * Mat3::from_diagonal(vec3(1.0, -1.0, -1.0));
        Affine3A::from_mat3_translation(turn, place(eye(t)))
    }).collect();
    hands(clip, &turns, focal, size, &to, &far, &mut figures);
    faces(clip, &mut figures);
    let camera = if p.travel { CameraMove::Travel } else if moves { CameraMove::Pan } else { CameraMove::Fixed };
    Ok(Motion { fps: clip.fps, figures, focal, tilt, camera, eyes, miss: miss.0 / f32::max(miss.1, 1e-6), warnings })
}

/// How far the camera looks down: people stand upright, and their feet on one plane.
fn find_tilt(n: usize, seen: &[bool], at: &dyn Fn(usize, usize) -> Vec3, down: &[[[bool; 2]; 2]], travel: bool, size: f32) -> Option<f32> {
    let mid = |t: usize, a: usize, b: usize| (at(t, a) + at(t, b)) / 2.0;
    let mut stand = Vec3::ZERO;
    let mut count = 0.0;
    for t in (0..n).filter(|t| seen[*t]) {
        let straight = |h: usize, k: usize, a: usize| (at(t, k) - at(t, h)).normalize_or_zero().dot((at(t, a) - at(t, k)).normalize_or_zero());
        let legs = straight(11, 13, 15).max(straight(12, 14, 16));
        let back = mid(t, 5, 6) - mid(t, 11, 12);
        let v = mid(t, 5, 6) - mid(t, 15, 16);
        let w = ((legs - 0.8) / 0.15).clamp(0.0, 1.0) * ((back.normalize_or_zero().dot(v.normalize_or_zero()) - 0.8) / 0.15).clamp(0.0, 1.0);
        stand += v.normalize_or_zero() * w;
        count += w;
    }
    // each time a foot stands: one place on the ground
    let mut spots: Vec<(Vec3, f32)> = vec![];
    if !travel {
        for s in 0..2 {
            for k in 0..2 {
                let mut a = 0;
                while a < n {
                    let b = (a..n).find(|t| down[*t][s][k] != down[a][s][k]).unwrap_or(n);
                    if down[a][s][k] {
                        let v = (a..b).map(|t| SOLES[s][k].iter().map(|j| at(t, *j)).sum::<Vec3>() / SOLES[s][k].len() as f32).sum::<Vec3>() / (b - a) as f32;
                        spots.push((v, ((b - a) as f32).min(10.0) / 10.0));
                    }
                    a = b;
                }
            }
        }
    }
    let body = (count > 2.0).then(|| (-stand.z).atan2(-stand.y));
    if body.is_none() && spots.len() < 4 {
        return None;
    }
    let cost = |tilt: f32| {
        let up = vec3(0.0, -tilt.cos(), -tilt.sin());
        let a = body.map_or(0.0, |b| ((tilt - b) / 0.07).powi(2)) + ((tilt - 0.08) / 0.35).powi(2);
        let sum: f32 = spots.iter().map(|s| s.1).sum();
        let mean = spots.iter().map(|s| s.0.dot(up) * s.1).sum::<f32>() / sum.max(1e-6);
        let give = (0.02f32.powi(2) + (0.07 * tilt.sin()).powi(2)) * size * size;
        a + spots.iter().map(|s| { let e = (s.0.dot(up) - mean).powi(2) / give; s.1 * e / (1.0 + e / 9.0) }).sum::<f32>()
    };
    (-60..170).map(|i| i as f32 * 0.5 * PI / 180.0).min_by(|a, b| cost(*a).total_cmp(&cost(*b)))
}

// ---------------------------------------------------------------- hands

/// An open right hand with the palm to the viewer, one unit from the wrist to the middle finger tip:
/// three joints and the tip of each finger. x: towards the thumb, y: along.
const HAND: [[[f32; 2]; 4]; 5] = [
    [[0.13, 0.13], [0.27, 0.28], [0.36, 0.41], [0.43, 0.52]],
    [[0.115, 0.50], [0.135, 0.72], [0.143, 0.85], [0.147, 0.95]],
    [[0.0, 0.51], [0.0, 0.76], [0.0, 0.90], [0.0, 1.0]],
    [[-0.10, 0.475], [-0.118, 0.70], [-0.127, 0.84], [-0.132, 0.94]],
    [[-0.19, 0.42], [-0.222, 0.585], [-0.24, 0.69], [-0.25, 0.78]],
];
/// turn (small steps around `base`), then for each finger: knuckle, next joint, sideways
type HandSet = [f32; 18];
/// The 21 points of a hand; `side` 1 = right, -1 = left. Palm along +z.
fn hand_points(p: &HandSet, side: f32) -> [Vec3; 21] {
    let mut out = [Vec3::ZERO; 21];
    for f in 0..5 {
        let j: [Vec3; 4] = HAND[f].map(|p| vec3(p[0] * side, p[1], 0.0));
        let [a, b, c] = [p[3 + f * 3], p[4 + f * 3], p[5 + f * 3]];
        let along = (j[1] - j[0]).normalize();
        // the thumb closes across the palm, the fingers towards it
        let hinge = if f == 0 { vec3(0.35 * side, 0.25, 0.9 * side).normalize() } else { along.cross(Vec3::Z) };
        let aside = Quat::from_rotation_z(c * side);
        let mut at = j[0];
        out[1 + f * 4] = at;
        let mut turn = 0.0;
        for k in 0..3 {
            turn += [a, b, b * 0.7][k];
            at += aside * Quat::from_axis_angle(hinge, turn) * (j[k + 1] - j[k]);
            out[2 + f * 4 + k] = at;
        }
    }
    out
}
fn hands(clip: &Clip, turns: &[Quat], focal: f32, size: f32, to: &Mat3, far: &[f32], figures: &mut [Figure]) {
    let n = figures.len();
    let back = to.transpose();
    for s in 0..2 {
        let side = if s == 0 { -1.0 } else { 1.0 };
        // metres to the side of the wrist, y up, towards the camera
        let mut points: Vec<Option<([Vec2; 21], [f32; 21])>> = vec![];
        for t in 0..n {
            let m = &clip.frames[t].hands[s];
            let sure = if m.at.len() == 21 { m.mean_score(0..21) } else { 0.0 };
            let k = far[t] / focal;
            points.push((sure > 0.3 && figures[t].sure[at::WRIST[s]] > 0.0).then(|| (std::array::from_fn(|i| (m.at[i] - m.at[0]) * vec2(k, -k)), std::array::from_fn(|i| weight(m.score[i])))));
        }
        // how large this person's hands are
        let mut long: Vec<(f32, f32)> = points.iter().flatten().map(|(p, w)| (p[9].length() / 0.51, w[9])).collect();
        let usual = 0.18 * size;
        let len = middle(&mut long, 0.85).unwrap_or(usual).clamp(0.6 * usual, 1.4 * usual);
        let mut found: Vec<Option<(Quat, HandSet, f32)>> = vec![None; n];
        let mut last: Option<(Quat, HandSet)> = None;
        for t in 0..n {
            let Some((p, w)) = &points[t] else { last = None; continue };
            // the forearm in the picture's axes: right, up, to the viewer
            let look = |v: Vec3| { let q = turns[t].inverse() * (back * v); vec3(q.x, -q.y, -q.z) };
            let arm = look(figures[t].at[at::WRIST[s]] - figures[t].at[at::ELBOW[s]]).normalize_or(Vec3::NEG_Y);
            let deep: [f32; 5] = std::array::from_fn(|f| { let k = at::HAND[s]; let d = &clip.frames[t].depth; if d.len() == crate::POINTS { (d[k] - d[k + 1 + f * 4]) * size / len } else { 0.0 } });
            let run = |base: Quat, start: HandSet, before: Option<&(Quat, HandSet)>| {
                let mut x = start;
                x[..3].fill(0.0);
                let cost = solve::fit(&mut x, 12, &|x, r| {
                    r.clear();
                    let q = Quat::from_scaled_axis(vec3(x[0], x[1], x[2])) * base;
                    let h = hand_points(x, side);
                    for i in 1..21 {
                        let e = (q * h[i]).truncate() - p[i] / len;
                        let k = w[i] / 0.05;
                        let k = k / (1.0 + (e * k).length_squared() / 9.0).sqrt().sqrt();
                        r.extend([e.x * k, e.y * k]);
                    }
                    for f in 0..5 { r.push(((q * h[1 + f * 4]).z - deep[f]).clamp(-0.6, 0.6) / 0.35) }
                    // a wrist bends by up to 75 degrees
                    r.push((0.25 - (q * Vec3::Y).dot(arm)).max(0.0) / 0.1);
                    r.push((1.0 - (q * Vec3::Y).dot(arm)) * 0.8);
                    for f in 0..5 {
                        let [a, b, c] = [x[3 + f * 3], x[4 + f * 3], x[5 + f * 3]];
                        r.extend([(a - 0.25) / 0.9, (b - 0.35) / 0.9, c / 0.15, (-0.35 - a).max(0.0) / 0.05, (a - 1.6).max(0.0) / 0.05, (-0.05 - b).max(0.0) / 0.05, (b - 1.8).max(0.0) / 0.05]);
                    }
                    if let Some((bq, bx)) = before {
                        let d = (q * bq.inverse()).to_scaled_axis();
                        r.extend((d / 0.5).to_array());
                        r.extend((3..18).map(|i| (x[i] - bx[i]) / 0.5));
                    }
                });
                (cost, Quat::from_scaled_axis(vec3(x[0], x[1], x[2])) * base, x)
            };
            let mut flat = [0.0; 18];
            for f in 0..5 { (flat[3 + f * 3], flat[4 + f * 3]) = (0.25, 0.35) }
            let mut tries = vec![];
            if let Some((q, x)) = &last { tries.push(run(*q, *x, last.as_ref())) }
            // all ways a hand can sit on this arm
            let along = Quat::from_rotation_arc(Vec3::Y, arm);
            if last.is_none() || tries[0].0 > 25.0 || t % 10 == 0 {
                tries.extend((0..6).map(|i| run(along * Quat::from_rotation_y(i as f32 * PI / 3.0), flat, last.as_ref())));
            }
            let Some((cost, q, x)) = tries.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)) else { continue };
            let sure = w.iter().sum::<f32>() / 21.0 * (1.0 - cost / 400.0).clamp(0.05, 1.0);
            last = Some((q, x));
            found[t] = Some((q, x, sure));
        }
        // calm over time, then into the world
        let r = clip.fps * 0.05;
        let sure: Vec<f32> = found.iter().map(|f| f.map_or(0.0, |f| f.2)).collect();
        let world = |t: usize, v: Vec3| *to * (turns[t] * vec3(v.x, -v.y, -v.z));
        let mut rows = vec![vec![0f32; n]; 16];
        for t in 0..n {
            let Some((q, x, _)) = &found[t] else { continue };
            let (a, p) = (world(t, *q * Vec3::Y), world(t, *q * Vec3::Z));
            for (i, v) in a.to_array().into_iter().chain(p.to_array()).enumerate() { rows[i][t] = v }
            for f in 0..5 { (rows[6 + f * 2][t], rows[7 + f * 2][t]) = (x[3 + f * 3], x[4 + f * 3]) }
        }
        rows.iter_mut().for_each(|v| smooth(v, &sure, r));
        for t in 0..n {
            // near a picture where the hand was seen
            let around = (t.saturating_sub(3)..(t + 4).min(n)).map(|k| sure[k]).fold(0.0, f32::max);
            if around < 0.15 { continue }
            let v = |i: usize| vec3(rows[i][t], rows[i + 1][t], rows[i + 2][t]).try_normalize();
            if let (Some(along), Some(palm)) = (v(0), v(3)) {
                let palm = (palm - along * palm.dot(along)).normalize_or(palm);
                figures[t].hands[s] = Some(Hand { along, palm, curl: std::array::from_fn(|f| [rows[6 + f * 2][t], rows[7 + f * 2][t]]), sure: around });
            }
        }
    }
}

// ---------------------------------------------------------------- faces

/// Points of the 106 on each eye (as the person has it, left first): corners, upper lid, lower lid.
const EYES: [([usize; 2], [usize; 3], [usize; 3]); 2] = [([75, 79], [76, 77, 78], [80, 81, 82]), ([66, 70], [67, 68, 69], [71, 72, 73])];
/// How far a face opens its eyes and mouth in one picture; lengths in units of eyes to mouth.
/// Eye left, right (share of its width), mouth open, mouth wide, brows over the eyes.
pub(crate) fn shape(m: &Marks) -> Option<[f32; 5]> {
    if m.at.len() != 106 || m.mean_score(0..106) < 0.35 {
        return None;
    }
    let p = &m.at;
    let mid = |v: &[usize]| v.iter().map(|i| p[*i]).sum::<Vec2>() / v.len() as f32;
    let eyes = (mid(&EYES[0].0) + mid(&EYES[1].0)) / 2.0;
    let mouth = mid(&[84, 90]);
    let unit = eyes.distance(mouth);
    if unit < 6.0 {
        return None;
    }
    let open = |e: &([usize; 2], [usize; 3], [usize; 3])| mid(&e.1).distance(mid(&e.2)) / p[e.0[0]].distance(p[e.0[1]]).max(0.15 * unit);
    let brow = (mid(&[33, 34, 35, 36, 37, 42, 43, 44, 45, 46]).distance(eyes)) / unit;
    Some([open(&EYES[0]), open(&EYES[1]), p[98].distance(p[102]) / unit, p[84].distance(p[90]) / unit, brow])
}
fn faces(clip: &Clip, figures: &mut [Figure]) {
    let shapes: Vec<Option<[f32; 5]>> = clip.frames.iter().map(|f| shape(&f.face)).collect();
    if shapes.iter().flatten().count() < 5 {
        return;
    }
    let usual = |i: usize, share: f32| middle(&mut shapes.iter().flatten().map(|s| (s[i], 1.0)).collect::<Vec<_>>(), share).unwrap_or(0.0);
    let eye = [usual(0, 0.7).max(0.12), usual(1, 0.7).max(0.12)];
    let (shut, wide, brow) = (usual(2, 0.1).min(0.06), usual(3, 0.5), usual(4, 0.5));
    let w: Vec<f32> = shapes.iter().map(|s| s.is_some() as u8 as f32).collect();
    let mut rows: [Vec<f32>; 5] = Default::default();
    for s in &shapes {
        let s = s.unwrap_or([eye[0], eye[1], shut, wide, brow]);
        for k in 0..2 { rows[k].push(((0.8 - s[k] / eye[k]) / 0.5).clamp(0.0, 1.0)) }
        rows[2].push(((s[2] - shut - 0.03) / 0.45).clamp(0.0, 1.0));
        rows[3].push(((s[3] / wide.max(1e-3) - 1.0) / 0.2).clamp(-1.0, 1.0));
        rows[4].push(((s[4] - brow) / 0.12).clamp(-1.0, 1.0));
    }
    // both eyes shut together unless one clearly stays open
    for t in 0..shapes.len() {
        let (a, b) = (rows[0][t], rows[1][t]);
        if (a - b).abs() < 0.6 { (rows[0][t], rows[1][t]) = ((a + b) / 2.0, (a + b) / 2.0) }
    }
    for (i, r) in [(0, 0.012), (1, 0.012), (2, 0.03), (3, 0.05), (4, 0.09)] { smooth(&mut rows[i], &w, r * clip.fps) }
    for (t, f) in figures.iter_mut().enumerate() {
        if w[t.saturating_sub(2)..(t + 3).min(w.len())].iter().any(|w| *w > 0.0) {
            f.face = Some(Face { blink: [rows[0][t], rows[1][t]], open: rows[2][t], wide: rows[3][t], brow: rows[4][t] });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Seen;
    /// Somebody who walks past, 1.7 m tall, Z up; feet that stand do not move.
    fn walker(t: f32) -> [Vec3; BODY] {
        let beat = 0.5;
        let step = 0.62;
        let ahead = vec3(0.94, -0.34, 0.0).normalize();
        let left = Vec3::Z.cross(ahead);
        let hips = ahead * (step * t / beat - 1.4) + Vec3::Z * (0.9 + 0.015 * (t / beat * PI * 2.0).cos());
        let swing = (t / beat * PI).sin();
        let mut p = [Vec3::ZERO; BODY];
        let neck = hips + Vec3::Z * 0.5 + ahead * 0.03;
        let head = neck + Vec3::Z * 0.2;
        p[0] = head + ahead * 0.12;
        for s in 0..2 {
            let out = left * if s == 0 { 1.0 } else { -1.0 };
            let k = if s == 0 { 1.0 } else { -1.0 };
            p[1 + s] = head + ahead * 0.1 + out * 0.032 + Vec3::Z * 0.04;
            p[3 + s] = head + out * 0.075;
            p[5 + s] = neck + out * 0.172;
            let down = (-Vec3::Z + ahead * 0.45 * swing * k + out * 0.12).normalize();
            p[7 + s] = p[5 + s] + down * 0.285;
            p[9 + s] = p[7 + s] + (down + ahead * 0.35).normalize() * 0.255;
            p[11 + s] = hips + out * 0.107;
            let c = t / beat + s as f32;
            let (n, f) = ((c / 2.0).floor() * 2.0, c.rem_euclid(2.0));
            let w = (f - 1.0).clamp(0.0, 1.0);
            let along = step * (n - s as f32 + 0.5 + 2.0 * w * w * (3.0 - 2.0 * w)) - 1.4;
            let ankle = ahead * along + out * 0.107 + Vec3::Z * (0.085 + 0.12 * (w * PI).sin());
            let (h, d) = (p[11 + s], ankle - p[11 + s]);
            let far = d.length().min(0.82);
            let x = (0.415f32.powi(2) - 0.41f32.powi(2) + far * far) / (2.0 * far);
            let dir = d.normalize();
            p[13 + s] = h + dir * x + (ahead - dir * ahead.dot(dir)).normalize() * (0.415f32.powi(2) - x * x).max(0.0).sqrt();
            p[15 + s] = ankle;
            let heel = ankle - ahead * 0.05 - Vec3::Z * 0.065;
            let toe = ankle + ahead * 0.15 - Vec3::Z * 0.065;
            let k = 17 + s * 3;
            (p[k], p[k + 1], p[k + 2]) = (toe - out * 0.03, toe + out * 0.04 - ahead * 0.02, heel);
        }
        p
    }
    fn film(tilt: f32, focal: f32, pan: f32, noise: f32) -> Clip {
        let size = [1280, 720];
        let mut r = Rng::new(9);
        let eye = vec3(0.2, -4.5, 1.7);
        let mut clip = Clip { size, fps: 24.0, ..Default::default() };
        for i in 0..60 {
            let yaw = pan * (i as f32 / 24.0 * 1.2).sin();
            // right, down, forward
            let q = Quat::from_rotation_z(-yaw) * Quat::from_rotation_x(-tilt);
            let see = |p: Vec3| { let v = q.inverse() * (p - eye); vec3(v.x, -v.z, v.y) };
            let at = |p: Vec3| { let v = see(p); vec2(640.0 + v.x / v.z * focal, 360.0 + v.y / v.z * focal) };
            let p = walker(i as f32 / 24.0);
            let mut s = Seen { base: 0, ..Default::default() };
            s.marks = Marks { at: vec![Vec2::ZERO; crate::POINTS], score: vec![0.0; crate::POINTS] };
            s.depth = vec![0.0; crate::POINTS];
            let mid = (see(p[11]).z + see(p[12]).z) / 2.0;
            for j in 0..BODY {
                let mut n = || (r.f32() + r.f32() + r.f32() - 1.5) * 2.0;
                s.marks.at[j] = at(p[j]) + vec2(n(), n()) * noise;
                s.marks.score[j] = 0.8;
                s.depth[j] = see(p[j]).z - mid + n() * 0.05;
            }
            // places on a wall far away
            let wall: Vec<Vec3> = (0..60).map(|k| vec3((k % 12) as f32 * 2.0 - 11.0, 30.0, (k / 12) as f32 * 2.0)).collect();
            let start = |p: Vec3| { let q = Quat::from_rotation_x(-tilt); let v = q.inverse() * (p - eye); vec2(640.0 + v.x / v.y * focal, 360.0 - v.z / v.y * focal) };
            s.still = wall.iter().map(|w| (start(*w), at(*w))).collect();
            clip.frames.push(s);
        }
        clip
    }
    /// Average distance of the joints after one turn about the vertical and one shift, metres.
    fn error(m: &Motion) -> f32 {
        let n = m.figures.len();
        let truth: Vec<_> = (0..n).map(|i| walker(i as f32 / 24.0)).collect();
        let mean = |f: &dyn Fn(usize, usize) -> Vec3| (0..n).flat_map(|t| (0..17).map(move |j| (t, j))).map(|(t, j)| f(t, j)).sum::<Vec3>() / (n * 17) as f32;
        let (a, b) = (mean(&|t, j| m.figures[t].at[j]), mean(&|t, j| truth[t][j]));
        let (mut c, mut s) = (0.0, 0.0);
        for t in 0..n { for j in 0..17 { let (p, q) = (m.figures[t].at[j] - a, truth[t][j] - b); c += p.x * q.x + p.y * q.y; s += p.x * q.y - p.y * q.x } }
        let turn = Quat::from_rotation_z(s.atan2(c));
        (0..n).flat_map(|t| (0..17).map(move |j| (t, j))).map(|(t, j)| (turn * (m.figures[t].at[j] - a)).distance(truth[t][j] - b)).sum::<f32>() / (n * 17) as f32
    }
    #[test]
    fn a_walk_comes_back() {
        for (tilt, pan) in [(0.12, 0.0), (0.35, 0.0), (0.1, 0.2)] {
            let m = solve(&film(tilt, 1200.0, pan, 2.5), &Settings { focal: Some(1200.0), tilt: None, height: 1.7, camera: CameraMove::Auto }).unwrap();
            let e = error(&m);
            println!("tilt {:.3} for {tilt}, camera {:?}, joints off by {:.1} cm, miss {:.4}", m.tilt, m.camera, e * 100.0, m.miss);
            assert!((m.tilt - tilt).abs() < 0.05, "tilt {} for {tilt}", m.tilt);
            assert_eq!(m.camera, if pan > 0.0 { CameraMove::Pan } else { CameraMove::Fixed });
            assert!(e < 0.08, "joints off by {e} m");
            // standing feet stand
            let mut slide = vec![];
            for t in 1..m.figures.len() { for s in 0..2 { if m.figures[t].down[s][0] && m.figures[t - 1].down[s][0] { slide.push(m.figures[t].at[at::HEEL[s]].distance(m.figures[t - 1].at[at::HEEL[s]])) } } }
            assert!(slide.len() > 25, "{} pictures with a foot on the ground", slide.len());
            assert!(slide.iter().sum::<f32>() / (slide.len() as f32) < 0.004, "feet slide");
        }
    }
    #[test]
    fn fingers_that_are_bent_are_found() {
        let mut r = Rng::new(3);
        for side in [1.0, -1.0] {
            let turn = Quat::from_rotation_y(0.5 * side) * Quat::from_rotation_z(0.3);
            let mut x: HandSet = [0.0; 18];
            for f in 0..5 { (x[3 + f * 3], x[4 + f * 3]) = (if f == 1 { 0.05 } else { 1.0 }, if f == 1 { 0.05 } else { 1.1 }) }
            let p = hand_points(&x, side).map(|p| (turn * p).truncate() + vec2(r.f32() - 0.5, r.f32() - 0.5) * 0.02);
            let s = if side > 0.0 { 1 } else { 0 };
            // the hand on a still arm, 200 pixels long, in ten pictures
            let mut clip = Clip { size: [1000, 1000], fps: 24.0, ..Default::default() };
            let m = Marks { at: p.iter().map(|p| vec2(500.0 + p.x * 200.0, 500.0 - p.y * 200.0)).collect(), score: vec![0.9; 21] };
            let mut figures = vec![];
            for _ in 0..10 {
                let mut seen = Seen::default();
                seen.hands[s] = m.clone();
                clip.frames.push(seen);
                let mut f = Figure { at: [Vec3::ZERO; BODY], sure: [1.0; BODY], hands: [None; 2], face: None, down: [[false; 2]; 2], seen: true };
                // picture axes: right, down, away
                f.at[at::ELBOW[s]] = vec3(0.0, 0.25, 0.0);
                figures.push(f);
            }
            // 0.18 m look 200 pixels long
            hands(&clip, &[Quat::IDENTITY; 10], 1000.0, 1.0, &Mat3::IDENTITY, &[0.9; 10], &mut figures);
            let h = figures[5].hands[s].unwrap();
            let palm = turn * Vec3::Z;
            assert!(h.palm.dot(vec3(palm.x, -palm.y, -palm.z)) > 0.85, "palm {} for {palm}", h.palm);
            assert!(h.curl[1][0] + h.curl[1][1] < 0.7 && h.curl[2][0] + h.curl[2][1] > 1.4, "{:?}", h.curl);
        }
    }
}
