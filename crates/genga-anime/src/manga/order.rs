//! In which order boxes are read.

use super::Direction;

/// Left, top, right, bottom.
pub type Rect = [f32; 4];

/// The reading order of panels or bubbles: a gap from side to side comes first (above before below), then
/// one from top to bottom (in the reading direction), and so on inside.
/// `shapes`: outlines, so that gaps may be slanted. Four equal rows of two are read column by column.
pub fn order(shapes: &[Vec<[f32; 2]>], dir: Direction) -> Vec<usize> {
    let mut out = vec![];
    let all: Vec<usize> = (0..shapes.len()).collect();
    let boxes: Vec<Rect> = shapes.iter().map(|s| bounds(s)).collect();
    if let Some(v) = strips(&boxes, dir) { return v }
    sort(shapes, &boxes, all, dir, &mut out);
    out
}
pub fn bounds(s: &[[f32; 2]]) -> Rect {
    s.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])])
}
/// Yonkoma: two columns of four or five equal boxes, each read from top to bottom.
fn strips(b: &[Rect], dir: Direction) -> Option<Vec<usize>> {
    if !matches!(b.len(), 8 | 10) || dir == Direction::Webtoon { return None }
    let mid = b.iter().map(|b| (b[0] + b[2]) / 2.0).sum::<f32>() / b.len() as f32;
    let (mut left, mut right): (Vec<usize>, Vec<usize>) = (0..b.len()).partition(|i| (b[*i][0] + b[*i][2]) / 2.0 < mid);
    let size = |i: usize| (b[i][2] - b[i][0], b[i][3] - b[i][1]);
    let (w, h) = size(0);
    if left.len() != right.len() || (0..b.len()).any(|i| (size(i).0 - w).abs() > 0.08 * w || (size(i).1 - h).abs() > 0.08 * h) || w < h * 1.1 { return None }
    for c in [&mut left, &mut right] { c.sort_by(|i, j| b[*i][1].total_cmp(&b[*j][1])) }
    let (a, z) = if dir == Direction::Rtl { (right, left) } else { (left, right) };
    Some(a.into_iter().chain(z).collect())
}
/// Split a group at a line that no shape crosses. `flat`: a line from left to right. Lines may be slanted
/// up to 35 degrees: tried is the direction of every edge of the shapes.
fn gap(shapes: &[Vec<[f32; 2]>], group: &[usize], flat: bool, size: f32) -> Option<(Vec<usize>, Vec<usize>)> {
    let mut slopes = vec![0.0f32];
    for i in group {
        let s = &shapes[*i];
        for k in 0..s.len() {
            let (a, b) = (s[k], s[(k + 1) % s.len()]);
            let (d, e) = if flat { (b[0] - a[0], b[1] - a[1]) } else { (b[1] - a[1], b[0] - a[0]) };
            if d.abs() > 0.05 * size && (e / d).abs() < 0.7 { slopes.push(e / d) }
        }
    }
    slopes.sort_by(|a, b| a.abs().total_cmp(&b.abs()));
    slopes.dedup_by(|a, b| (*a - *b).abs() < 0.004);
    for t in slopes {
        // what a shape covers across the line
        let mut v: Vec<(f32, f32, usize)> = group.iter().map(|i| {
            let r = shapes[*i].iter().map(|p| if flat { p[1] - t * p[0] } else { p[0] - t * p[1] }).fold((f32::MAX, f32::MIN), |a, x| (a.0.min(x), a.1.max(x)));
            // panels may touch, and overlap a little
            let slack = ((r.1 - r.0) * 0.12).min(size * 0.02);
            (r.0 + slack, r.1 - slack, *i)
        }).collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut end = v[0].1;
        for k in 1..v.len() {
            if v[k].0 >= end { return Some((v[..k].iter().map(|x| x.2).collect(), v[k..].iter().map(|x| x.2).collect())) }
            end = end.max(v[k].1);
        }
    }
    None
}
fn sort(shapes: &[Vec<[f32; 2]>], boxes: &[Rect], group: Vec<usize>, dir: Direction, out: &mut Vec<usize>) {
    if group.len() < 2 { return out.extend(group) }
    let all = group.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, i| { let c = boxes[*i]; [b[0].min(c[0]), b[1].min(c[1]), b[2].max(c[2]), b[3].max(c[3])] });
    let size = (all[2] - all[0]).max(all[3] - all[1]).max(1e-6);
    if let Some((a, b)) = gap(shapes, &group, true, size) {
        sort(shapes, boxes, a, dir, out);
        return sort(shapes, boxes, b, dir, out);
    }
    if let Some((left, right)) = gap(shapes, &group, false, size) {
        let (a, b) = if dir == Direction::Rtl { (right, left) } else { (left, right) };
        sort(shapes, boxes, a, dir, out);
        return sort(shapes, boxes, b, dir, out);
    }
    // like the blades of a windmill, or one inside the other: first the one that nothing comes before
    let before = |a: usize, b: usize| {
        let (p, q) = (boxes[a], boxes[b]);
        let (w, h) = ((p[2].min(q[2]) - p[0].max(q[0])).max(0.0), (p[3].min(q[3]) - p[1].max(q[1])).max(0.0));
        let small = |k: usize| (p[k + 2] - p[k]).min(q[k + 2] - q[k]).max(1e-6);
        // beside each other, but one begins clearly higher
        if h < 0.35 * small(1) || w < 0.5 * small(0) && (p[1] - q[1]).abs() > 0.4 * small(1) { return p[1] < q[1] }
        if w < 0.5 * small(0) { return if dir == Direction::Rtl { p[0] + p[2] > q[0] + q[2] } else { p[0] + p[2] < q[0] + q[2] } }
        // an inset comes after what it lies on
        let area = |r: Rect| (r[2] - r[0]) * (r[3] - r[1]);
        if area(p) > 2.0 * area(q) || area(q) > 2.0 * area(p) { return area(p) > area(q) }
        p[1] < q[1]
    };
    let first = group.iter().copied().min_by_key(|i| (group.iter().filter(|j| *j != i && before(**j, *i)).count(), (boxes[*i][1] * 1000.0) as i64)).unwrap();
    out.push(first);
    sort(shapes, boxes, group.into_iter().filter(|i| *i != first).collect(), dir, out);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn quads(b: &[Rect]) -> Vec<Vec<[f32; 2]>> {
        b.iter().map(|b| vec![[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]]).collect()
    }
    #[test]
    fn pages_are_read_like_a_reader_does() {
        // a high one on the left, two on the right, one below
        let p = quads(&[[0.0, 0.0, 0.4, 0.6], [0.45, 0.0, 1.0, 0.28], [0.45, 0.32, 1.0, 0.6], [0.0, 0.65, 1.0, 1.0]]);
        assert_eq!(order(&p, Direction::Rtl), [1, 2, 0, 3]);
        assert_eq!(order(&p, Direction::Ltr), [0, 1, 2, 3]);
        // rows that are shifted against each other are columns
        let p = quads(&[[0.0, 0.0, 0.48, 0.4], [0.52, 0.0, 1.0, 0.55], [0.0, 0.44, 0.48, 1.0], [0.52, 0.59, 1.0, 1.0]]);
        assert_eq!(order(&p, Direction::Rtl), [1, 3, 0, 2]);
        // slanted: the boxes overlap, the panels do not
        let p = vec![vec![[0.0, 0.0], [1.0, 0.0], [1.0, 0.5], [0.0, 0.3]], vec![[0.0, 0.33], [1.0, 0.53], [1.0, 1.0], [0.0, 1.0]]];
        assert_eq!(order(&p, Direction::Rtl), [0, 1]);
        // four in a column
        let p: Vec<Rect> = (0..8).map(|i| { let (x, y) = ((i % 2) as f32 * 0.5, (i / 2) as f32 * 0.25); [x, y, x + 0.46, y + 0.22] }).collect();
        assert_eq!(order(&quads(&p), Direction::Rtl), [1, 3, 5, 7, 0, 2, 4, 6]);
        // a windmill
        let p = quads(&[[0.0, 0.0, 0.6, 0.3], [0.64, 0.0, 1.0, 0.6], [0.4, 0.64, 1.0, 1.0], [0.0, 0.34, 0.36, 1.0], [0.4, 0.34, 0.6, 0.6]]);
        assert_eq!(order(&p, Direction::Rtl)[0], 1);
        assert_eq!(order(&p, Direction::Ltr)[0], 0);
        // an inset comes after its panel
        let p = quads(&[[0.6, 0.6, 0.9, 0.9], [0.0, 0.0, 1.0, 1.0]]);
        assert_eq!(order(&p, Direction::Rtl), [1, 0]);
    }
}
