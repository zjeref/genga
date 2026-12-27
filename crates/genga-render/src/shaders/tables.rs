//! Settings that become small tables: colour ramps, curves, spectra.

use genga_core::{Value, Vec2, vec2};
use std::sync::OnceLock;

/// CIE 1931 standard observer (2 degrees): x, y, z every 5 nm from 380 to 780 nm.
#[rustfmt::skip]
const CIE: [[f32; 3]; 81] = [
    [0.0014, 0.0, 0.0065], [0.0022, 0.0001, 0.0105], [0.0042, 0.0001, 0.0201], [0.0076, 0.0002, 0.0362], [0.0143, 0.0004, 0.0679],
    [0.0232, 0.0006, 0.1102], [0.0435, 0.0012, 0.2074], [0.0776, 0.0022, 0.3713], [0.1344, 0.004, 0.6456], [0.2148, 0.0073, 1.0391],
    [0.2839, 0.0116, 1.3856], [0.3285, 0.0168, 1.623], [0.3483, 0.023, 1.7471], [0.3481, 0.0298, 1.7826], [0.3362, 0.038, 1.7721],
    [0.3187, 0.048, 1.7441], [0.2908, 0.06, 1.6692], [0.2511, 0.0739, 1.5281], [0.1954, 0.091, 1.2876], [0.1421, 0.1126, 1.0419],
    [0.0956, 0.139, 0.813], [0.058, 0.1693, 0.6162], [0.032, 0.208, 0.4652], [0.0147, 0.2586, 0.3533], [0.0049, 0.323, 0.272],
    [0.0024, 0.4073, 0.2123], [0.0093, 0.503, 0.1582], [0.0291, 0.6082, 0.1117], [0.0633, 0.71, 0.0782], [0.1096, 0.7932, 0.0573],
    [0.1655, 0.862, 0.0422], [0.2257, 0.9149, 0.0298], [0.2904, 0.954, 0.0203], [0.3597, 0.9803, 0.0134], [0.4334, 0.995, 0.0087],
    [0.5121, 1.0, 0.0057], [0.5945, 0.995, 0.0039], [0.6784, 0.9786, 0.0027], [0.7621, 0.952, 0.0021], [0.8425, 0.9154, 0.0018],
    [0.9163, 0.87, 0.0017], [0.9786, 0.8163, 0.0014], [1.0263, 0.757, 0.0011], [1.0567, 0.6949, 0.001], [1.0622, 0.631, 0.0008],
    [1.0456, 0.5668, 0.0006], [1.0026, 0.503, 0.0003], [0.9384, 0.4412, 0.0002], [0.8544, 0.381, 0.0002], [0.7514, 0.321, 0.0001],
    [0.6424, 0.265, 0.0], [0.5419, 0.217, 0.0], [0.4479, 0.175, 0.0], [0.3608, 0.1382, 0.0], [0.2835, 0.107, 0.0], [0.2187, 0.0816, 0.0],
    [0.1649, 0.061, 0.0], [0.1212, 0.0446, 0.0], [0.0874, 0.032, 0.0], [0.0636, 0.0232, 0.0], [0.0468, 0.017, 0.0], [0.0329, 0.0119, 0.0],
    [0.0227, 0.0082, 0.0], [0.0158, 0.0057, 0.0], [0.0114, 0.0041, 0.0], [0.0081, 0.0029, 0.0], [0.0058, 0.0021, 0.0], [0.0041, 0.0015, 0.0],
    [0.0029, 0.001, 0.0], [0.002, 0.0007, 0.0], [0.0014, 0.0005, 0.0], [0.001, 0.0004, 0.0], [0.0007, 0.0002, 0.0], [0.0005, 0.0002, 0.0],
    [0.0003, 0.0001, 0.0], [0.0002, 0.0001, 0.0], [0.0002, 0.0001, 0.0], [0.0001, 0.0, 0.0], [0.0001, 0.0, 0.0], [0.0001, 0.0, 0.0], [0.0, 0.0, 0.0],
];
/// Response of the eye at a wavelength in nanometres.
pub fn cie_xyz(nm: f32) -> [f32; 3] {
    let x = (nm - 380.0) / 5.0;
    if !(0.0..80.0).contains(&x) {
        return [0.0; 3];
    }
    let (i, t) = (x as usize, x.fract());
    std::array::from_fn(|k| CIE[i][k] + (CIE[i + 1][k] - CIE[i][k]) * t)
}
/// CIE XYZ to linear Rec.709.
pub fn xyz_to_rgb([x, y, z]: [f32; 3]) -> [f32; 3] {
    [3.2404542 * x - 1.5371385 * y - 0.4985314 * z, -0.969266 * x + 1.8760108 * y + 0.041556 * z, 0.0556434 * x - 0.2040259 * y + 1.0572252 * z]
}

/// Rows of an evenly spaced table with the range it covers.
type Table = (f32, f32, &'static [[f32; 3]]);

/// Colour of a glowing body per kelvin, with brightness 1.
pub fn blackbody() -> Table {
    static T: OnceLock<Vec<[f32; 3]>> = OnceLock::new();
    let (lo, hi) = (800.0, 12000.0);
    let rows = T.get_or_init(|| {
        (0..449)
            .map(|i| {
                let t = lo as f64 + (hi - lo) as f64 * i as f64 / 448.0;
                let mut xyz = [0f64; 3];
                for (k, c) in CIE.iter().enumerate() {
                    // Planck's law; constant factors cancel out below
                    let m = (380.0 + 5.0 * k as f64) * 1e-9;
                    let power = 1e-30 / (m.powi(5) * ((1.438776877e-2 / (m * t)).exp() - 1.0));
                    for j in 0..3 {
                        xyz[j] += power * c[j] as f64;
                    }
                }
                xyz_to_rgb([(xyz[0] / xyz[1]) as f32, 1.0, (xyz[2] / xyz[1]) as f32]).map(|c| c.max(0.0))
            })
            .collect()
    });
    (lo, hi, rows)
}
/// Colour of light of one wavelength, scaled so that no channel goes above 1.
pub fn wavelength() -> Table {
    static T: OnceLock<Vec<[f32; 3]>> = OnceLock::new();
    let rows = T.get_or_init(|| (0..=160).map(|i| xyz_to_rgb(cie_xyz(380.0 + 2.5 * i as f32)).map(|c| (c / 2.52).max(0.0))).collect());
    (380.0, 780.0, rows)
}

pub enum Ramp {
    /// `mode`: 0 constant, 1 linear, 2 ease
    Direct { mode: u32, elements: Vec<(f32, [f32; 4])> },
    /// evenly spaced over 0..1
    Table(Vec<[f32; 4]>),
}
/// `{"interpolation", "color_mode"?, "hue_interpolation"?, "elements": [{"position", "color"}]}`
pub fn ramp(v: Option<&Value>) -> Ramp {
    let text = |k: &str| v.and_then(|v| v.get(k)).and_then(|v| v.as_str()).unwrap_or("");
    let mut e: Vec<(f32, [f32; 4])> = v
        .and_then(|v| v.get("elements"))
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|e| Some((e.get("position")?.as_f64()? as f32, genga_core::color::parse_color(e.get("color")?).ok()?)))
        .filter(|(p, _)| p.is_finite())
        .collect();
    e.sort_by(|a, b| a.0.total_cmp(&b.0));
    if e.is_empty() {
        e = vec![(0.0, [0.0, 0.0, 0.0, 1.0]), (1.0, [1.0; 4])];
    }
    let mode = text("interpolation");
    let space = text("color_mode");
    if e.len() == 1 || (space != "HSV" && space != "HSL" && !matches!(mode, "CARDINAL" | "B_SPLINE")) {
        let mode = match mode {
            "CONSTANT" => {
                // Blender changes colour at the next of 256 steps
                e.iter_mut().for_each(|k| k.0 = (k.0 * 256.0).ceil() / 256.0);
                0
            }
            "EASE" => 2,
            _ => 1,
        };
        return Ramp::Direct { mode, elements: e };
    }
    Ramp::Table((0..=256).map(|i| ramp_at(&e, mode, space, text("hue_interpolation"), i as f32 / 256.0)).collect())
}
fn ramp_at(e: &[(f32, [f32; 4])], mode: &str, space: &str, hue: &str, x: f32) -> [f32; 4] {
    let i = e.partition_point(|k| k.0 <= x);
    let last = e.len() - 1;
    if space == "HSV" || space == "HSL" {
        if i == 0 || i > last {
            return e[i.min(last)].1;
        }
        let t = (x - e[i - 1].0) / (e[i].0 - e[i - 1].0);
        return in_hue(e[i - 1].1, e[i].1, t, space == "HSL", hue);
    }
    // cubic through (cardinal) or near (B-spline) four neighbours; the end colours go on, with one more
    // element at each end of the ramp
    let k = |j: usize| e[(i + j).saturating_sub(2).min(last)].1;
    let a = if i == 0 { 0.0 } else { e[i - 1].0 };
    let b = if i > last { 1.0 } else { e[i].0 };
    let t = if b > a { ((x - a) / (b - a)).clamp(0.0, 1.0) } else { 0.0 };
    let w = if mode == "B_SPLINE" {
        let s = 1.0 - t;
        [s * s * s / 6.0, (3.0 * t * t * t - 6.0 * t * t + 4.0) / 6.0, (3.0 * s * s * s - 6.0 * s * s + 4.0) / 6.0, t * t * t / 6.0]
    } else {
        let c = 0.71;
        let (t2, t3) = (t * t, t * t * t);
        [-c * t3 + 2.0 * c * t2 - c * t, (2.0 - c) * t3 + (c - 3.0) * t2 + 1.0, (c - 2.0) * t3 + (3.0 - 2.0 * c) * t2 + c * t, c * t3 - c * t2]
    };
    std::array::from_fn(|c| (0..4).map(|j| k(j)[c] * w[j]).sum::<f32>().clamp(0.0, 1.0))
}
fn in_hue(a: [f32; 4], b: [f32; 4], t: f32, hsl: bool, way: &str) -> [f32; 4] {
    use genga_kernel::{math::*, svm::color::*};
    let v = |c: [f32; 4]| v3(c[0], c[1], c[2]);
    let (x, y) = if hsl { (rgb_to_hsl(v(a)), rgb_to_hsl(v(b))) } else { (rgb_to_hsv(v(a)), rgb_to_hsv(v(b))) };
    let mut d = y.x - x.x;
    match way {
        "FAR" => {
            if d > 0.0 && d < 0.5 {
                d -= 1.0;
            } else if d < 0.0 && d > -0.5 {
                d += 1.0;
            }
        }
        "CW" => if d < 0.0 { d += 1.0 },
        "CCW" => if d > 0.0 { d -= 1.0 },
        _ => d -= d.round(),
    }
    let m = v3(fract(x.x + d * t), mix(x.y, y.y, t), mix(x.z, y.z, t));
    let c = if hsl { hsl_to_rgb(m) } else { hsv_to_rgb(m) };
    [c.x, c.y, c.z, a[3] + (b[3] - a[3]) * t]
}

/// `{"curves": [[[x, y], ...] x 4], "extend"?: "HORIZONTAL"}` (red, green, blue, all) to evenly spaced
/// rows and the range they cover. `None` when the curves change nothing.
pub fn curves(v: Option<&Value>) -> Option<(f32, f32, Vec<[f32; 3]>)> {
    let read = |i: usize| -> Vec<[f32; 2]> {
        let mut p: Vec<[f32; 2]> = v
            .and_then(|v| v.get("curves")?.get(i)?.as_array())
            .into_iter()
            .flatten()
            .filter_map(|p| Some([p.get(0)?.as_f64()? as f32, p.get(1)?.as_f64()? as f32]))
            .filter(|p| p[0].is_finite() && p[1].is_finite())
            .collect();
        p.sort_by(|a, b| a[0].total_cmp(&b[0]));
        if p.is_empty() { vec![[0.0, 0.0], [1.0, 1.0]] } else { p }
    };
    let flat = v.and_then(|v| v.get("extend")).and_then(|v| v.as_str()) == Some("HORIZONTAL");
    let curves: [Curve; 4] = std::array::from_fn(|i| Curve::new(read(i), flat));
    if !flat && curves.iter().all(|c| c.points.len() == 2 && c.points.iter().all(|p| p[0] == p[1]) && c.points[0][0] != c.points[1][0]) {
        return None;
    }
    let lo = curves.iter().map(|c| c.points[0][0]).fold(f32::MAX, f32::min);
    let hi = curves.iter().map(|c| c.points[c.points.len() - 1][0]).fold(f32::MIN, f32::max).max(lo + 1e-4);
    let mut rows: Vec<[f32; 3]> = (0..256)
        .map(|i| {
            let x = curves[3].at(lo + (hi - lo) * i as f32 / 255.0);
            [curves[0].at(x), curves[1].at(x), curves[2].at(x)]
        })
        .collect();
    if flat {
        // the machine goes on straight after the last two rows: make them equal, just outside
        let step = (hi - lo) / 255.0;
        rows.insert(0, rows[0]);
        rows.push(rows[rows.len() - 1]);
        return Some((lo - step, hi + step, rows));
    }
    Some((lo, hi, rows))
}
/// A smooth curve through points: Bezier pieces with automatic handles.
pub struct Curve {
    points: Vec<[f32; 2]>,
    /// the two inner control points of every piece
    handles: Vec<[[f32; 2]; 2]>,
    /// the curve at evenly spaced x from the first to the last point; straight between them
    steps: Vec<f32>,
    /// stay level beyond the ends instead of going on straight
    flat: bool,
}
impl Curve {
    pub fn new(p: Vec<[f32; 2]>, flat: bool) -> Curve {
        let v = |a: [f32; 2]| Vec2::from(a);
        let n = p.len();
        // handles of the inner points lie along the average direction of their neighbours
        let near = |i: usize, side: f32| -> Vec2 {
            let (a, b) = (v(p[i]) - v(p[i - 1]), v(p[i + 1]) - v(p[i]));
            let d = (a.normalize_or_zero() + b.normalize_or_zero()).normalize_or_zero();
            d * HANDLE * if side < 0.0 { -a.length() } else { b.length() }
        };
        let handles: Vec<[[f32; 2]; 2]> = (0..n.saturating_sub(1))
            .map(|i| {
                let (a, b) = (v(p[i]), v(p[i + 1]));
                let (first, last, long) = (i == 0, i + 2 == n, (b - a).length() * HANDLE);
                let mut l = if first { Vec2::ZERO } else { near(i, 1.0) };
                let mut r = if last { Vec2::ZERO } else { near(i + 1, -1.0) };
                // those of the two end points look at the next handle, never backwards
                if first {
                    let d = b + r - a;
                    l = vec2(d.x.max(0.0), d.y).normalize_or_zero() * long;
                }
                if last {
                    let d = a + if first { Vec2::ZERO } else { l } - b;
                    r = vec2(d.x.min(0.0), d.y).normalize_or_zero() * long;
                }
                // together not wider than the piece, or the curve would turn back
                let (wide, room) = (l.x.abs() + r.x.abs(), b.x - a.x);
                let k = if wide > room { room / wide } else { 1.0 };
                [(a + l * k).to_array(), (b + r * k).to_array()]
            })
            .collect();
        // like Blender: a string of straight lines, then even steps along it
        let mut line = vec![p[0]];
        for (i, h) in handles.iter().enumerate() {
            line.extend((1..PIECES).map(|t| bezier(p[i], *h, p[i + 1], t as f32 / (PIECES - 1) as f32)));
        }
        let mut k = 0;
        let steps = (0..=STEPS)
            .map(|i| {
                let x = p[0][0] + (p[n - 1][0] - p[0][0]) * i as f32 / STEPS as f32;
                while k + 2 < line.len() && line[k + 1][0] < x {
                    k += 1;
                }
                let (a, b) = (line[k], line[(k + 1).min(line.len() - 1)]);
                a[1] + if b[0] > a[0] { (b[1] - a[1]) * ((x - a[0]) / (b[0] - a[0])).clamp(0.0, 1.0) } else { 0.0 }
            })
            .collect();
        Curve { points: p, handles, steps, flat }
    }
    pub fn at(&self, x: f32) -> f32 {
        let (p, n) = (&self.points, self.points.len());
        // straight on along the handle; a vertical one jumps far away, like Blender
        let beyond = |from: [f32; 2], h: [f32; 2]| {
            let (dx, dy) = (from[0] - h[0], from[1] - h[1]);
            from[1] + if dx.abs() > 1e-6 { (x - from[0]) * dy / dx } else if dy != 0.0 { 1e4 * dy.signum() } else { 0.0 }
        };
        match (x, self.flat || n == 1) {
            (x, true) if x <= p[0][0] => p[0][1],
            (x, true) if x >= p[n - 1][0] => p[n - 1][1],
            (x, _) if x < p[0][0] => beyond(p[0], self.handles[0][0]),
            (x, _) if x > p[n - 1][0] => beyond(p[n - 1], self.handles[n - 2][1]),
            _ => {
                let u = (x - p[0][0]) / (p[n - 1][0] - p[0][0]) * STEPS as f32;
                let i = (u as usize).min(STEPS - 1);
                self.steps[i] + (self.steps[i + 1] - self.steps[i]) * (u - i as f32)
            }
        }
    }
}
fn bezier(a: [f32; 2], [b, c]: [[f32; 2]; 2], d: [f32; 2], t: f32) -> [f32; 2] {
    let s = 1.0 - t;
    std::array::from_fn(|k| s * s * s * a[k] + 3.0 * s * s * t * b[k] + 3.0 * s * t * t * c[k] + t * t * t * d[k])
}
/// Points along one Bezier piece.
const PIECES: usize = 32;
/// Steps of a whole curve.
const STEPS: usize = 256;
/// Length of an automatic handle in parts of the distance to the next point.
const HANDLE: f32 = 0.390411;
