//! Bars on a time line: NLA strips and the strips of the film. Hit areas, snapping, painting and
//! the drag itself; what a drag means for the data is up to the editors.

use crate::{canvas::*, *};
use egui::{Color32, CornerRadius, CursorIcon, Id, Pos2, Rect, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Body,
    Left,
    Right,
    FadeIn,
    FadeOut,
}
/// One bar as the drag sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub start: f32,
    pub end: f32,
    pub row: i32,
    pub fade_in: f32,
    pub fade_out: f32,
}
/// What a drag makes of the bars, always relative to where they were.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shift {
    pub part: Part,
    /// frames
    pub by: f32,
    pub rows: i32,
    /// scaling from this frame by this factor instead
    pub scale: Option<(f32, f32)>,
}

/// Which part of a bar is under the mouse. Fade grips sit in the upper corners.
pub fn part(r: Rect, m: Pos2, c: &Canvas, s: &Span) -> Option<Part> {
    if !r.expand2(vec2(3.0, 0.0)).contains(m) {
        return None;
    }
    let room = r.width() > 34.0;
    let grip = |x: f32| (m - pos2(x, r.top())).abs().max_elem() < 8.0;
    if room && grip(c.x(s.start + s.fade_in) + if s.fade_in > 0.0 { 0.0 } else { 9.0 }) && m.y < r.top() + 8.0 && m.x > r.left() + 5.0 {
        return Some(Part::FadeIn);
    }
    if room && grip(c.x(s.end - s.fade_out) - if s.fade_out > 0.0 { 0.0 } else { 9.0 }) && m.y < r.top() + 8.0 && m.x < r.right() - 5.0 {
        return Some(Part::FadeOut);
    }
    let edge = (r.width() * 0.25).min(6.0);
    if m.x < r.left() + edge {
        return Some(Part::Left);
    }
    if m.x > r.right() - edge {
        return Some(Part::Right);
    }
    Some(Part::Body)
}
pub fn cursor(ui: &Ui, p: Part) {
    ui.ctx().set_cursor_icon(match p { Part::Body => CursorIcon::Grab, Part::Left | Part::Right => CursorIcon::ResizeHorizontal, _ => CursorIcon::ResizeNwSe });
}

/// Paint a bar with its fades. `inside` draws the content (waveform, words...).
#[allow(clippy::too_many_arguments)]
pub fn bar(p: &egui::Painter, r: Rect, c: &Canvas, s: &Span, color: Color32, label: &str, selected: bool, active: bool, muted: bool, hot: Option<Part>, inside: impl FnOnce(&egui::Painter, Rect)) {
    let round = CornerRadius::same(4);
    let color = if muted { color.lerp_to_gamma(Color32::from_gray(0x40), 0.75) } else { color };
    p.rect_filled(r, round, color.lerp_to_gamma(Color32::BLACK, 0.45));
    let head = 15.0f32.min(r.height());
    p.rect_filled(r.with_max_y(r.top() + head), CornerRadius { sw: 0, se: 0, ..round }, color.lerp_to_gamma(Color32::BLACK, 0.12));
    let clip = r.intersect(p.clip_rect());
    if r.height() > head + 6.0 {
        inside(&p.with_clip_rect(clip.shrink2(vec2(1.0, 1.0))), r.with_min_y(r.top() + head));
    }
    // fades darken their corner
    let dark = Color32::from_black_alpha(120);
    for (f, left) in [(s.fade_in, true), (s.fade_out, false)] {
        let (x, e) = if left { (c.x(s.start + f), r.left()) } else { (c.x(s.end - f), r.right()) };
        if f > 0.0 {
            p.add(Shape::convex_polygon(vec![pos2(e, r.top()), pos2(x, r.top()), pos2(e, r.bottom())], dark, Stroke::NONE));
            p.line_segment([pos2(x, r.top()), pos2(e, r.bottom())], Stroke::new(1.2, Color32::from_white_alpha(170)));
        }
        if hot.is_some() && r.width() > 34.0 {
            let x = if f > 0.0 { x } else if left { e + 9.0 } else { e - 9.0 };
            let on = hot == Some(if left { Part::FadeIn } else { Part::FadeOut });
            p.circle(pos2(x, r.top() + 4.0), if on { 4.5 } else { 3.2 }, if on { Color32::WHITE } else { Color32::from_white_alpha(160) }, Stroke::new(1.0, Color32::from_black_alpha(150)));
        }
    }
    let text = clip.with_max_y(r.top() + head).shrink2(vec2(6.0, 0.0));
    if text.width() > 12.0 {
        text_in(p, text, egui::Align2::LEFT_CENTER, label, 11.0, if muted { theme::TEXT_DIM } else { Color32::WHITE });
    }
    if let Some(h @ (Part::Left | Part::Right)) = hot {
        let x = if h == Part::Left { r.left() } else { r.right() - 3.0 };
        p.rect_filled(Rect::from_min_size(pos2(x, r.top()), vec2(3.0, r.height())), 1.0, Color32::WHITE);
    }
    let line = if active { Color32::WHITE } else if selected { theme::ACTIVE } else { Color32::from_black_alpha(130) };
    p.rect_stroke(r, round, Stroke::new(if selected { 1.6 } else { 1.0 }, line), StrokeKind::Inside);
}

/// A drag of bars that is under way.
pub struct BarDrag {
    pub part: Part,
    grab: Grab,
    pub base: HashMap<String, Span>,
    /// frames that attract
    points: Vec<f32>,
    row_height: f32,
    pivot: f32,
}
impl BarDrag {
    /// With the pressed mouse button on a part of a bar.
    pub fn mouse(ui: &Ui, id: Id, part: Part, base: HashMap<String, Span>, points: Vec<f32>, row_height: f32) -> BarDrag {
        let start = ui.input(|i| i.pointer.press_origin()).unwrap_or_default();
        let only = (part != Part::Body).then_some(0);
        BarDrag { part, grab: Grab::drag(ui, id, start, only), base, points, row_height, pivot: 0.0 }
    }
    /// After G or S; scaling is about `pivot` (a frame).
    pub fn key(ui: &Ui, id: Id, c: &Canvas, scale: bool, pivot: f32, base: HashMap<String, Span>, points: Vec<f32>, row_height: f32) -> BarDrag {
        let mouse = ui.input(|i| i.pointer.latest_pos()).unwrap_or(c.rect.center());
        let grab = Grab::key(ui, id, if scale { GrabKind::Scale } else { GrabKind::Move }, pos2(c.x(pivot), mouse.y), scale.then_some(0));
        BarDrag { part: Part::Body, grab, base, points, row_height, pivot }
    }
    pub fn update(&mut self, ui: &Ui, c: &Canvas, id: Id) -> (Shift, Phase) {
        let a = self.grab.update(ui, c, id);
        if self.grab.kind == GrabKind::Scale {
            note(ui.painter(), c.rect, &self.grab.label(&a));
            return (Shift { part: self.part, by: 0.0, rows: 0, scale: Some((self.pivot, a.scale.x.max(0.01))) }, a.phase);
        }
        let mut by = a.by.x;
        let mut line = None;
        if !a.exact {
            by = by.round();
            if !a.snap {
                // the nearest frame that attracts, within 8 points on the screen
                let ends = self.base.values().flat_map(|s| match self.part {
                    Part::Body => vec![s.start, s.end],
                    Part::Left => vec![s.start],
                    Part::Right => vec![s.end],
                    Part::FadeIn => vec![s.start + s.fade_in],
                    Part::FadeOut => vec![s.end - s.fade_out],
                });
                let mut best = 8.0 / c.scale.x;
                for e in ends {
                    for p in &self.points {
                        let d = p - (e + a.by.x);
                        if d.abs() < best {
                            best = d.abs();
                            by = p - e;
                            line = Some(*p);
                        }
                    }
                }
            }
        }
        if let Some(x) = line {
            ui.painter().with_clip_rect(c.rect).vline(c.x(x), c.rect.y_range(), Stroke::new(1.0, theme::ACTIVE));
        }
        let rows = if self.part == Part::Body { (a.by.y / self.row_height).round() as i32 } else { 0 };
        let what = match self.part { Part::Body => "Move", Part::Left | Part::Right => "Trim", Part::FadeIn => "Fade in", Part::FadeOut => "Fade out" };
        let now = match (self.part, self.base.values().next()) {
            (Part::FadeIn, Some(s)) => format!("{what} {} frames", short((s.fade_in + by).max(0.0))),
            (Part::FadeOut, Some(s)) => format!("{what} {} frames", short((s.fade_out - by).max(0.0))),
            _ => format!("{what} {} frames{}", short(by), if rows != 0 { format!(", {rows:+} rows") } else { String::new() }),
        };
        note(ui.painter(), c.rect, &format!("{now}{}", if a.exact { "  (typed)" } else { "" }));
        (Shift { part: self.part, by, rows, scale: None }, a.phase)
    }
}
impl Shift {
    /// The new place of a bar; never shorter than a frame.
    pub fn apply(&self, s: &Span) -> Span {
        let mut n = *s;
        let len = s.end - s.start;
        match (self.scale, self.part) {
            (Some((p, f)), _) => {
                n.start = (p + (s.start - p) * f).round();
                n.end = (p + (s.end - p) * f).round().max(n.start + 1.0);
            }
            (_, Part::Body) => {
                n.start = s.start + self.by;
                n.end = s.end + self.by;
                n.row = s.row + self.rows;
            }
            (_, Part::Left) => n.start = (s.start + self.by).min(s.end - 1.0),
            (_, Part::Right) => n.end = (s.end + self.by).max(s.start + 1.0),
            (_, Part::FadeIn) => n.fade_in = (s.fade_in + self.by).clamp(0.0, len - s.fade_out),
            (_, Part::FadeOut) => n.fade_out = (s.fade_out - self.by).clamp(0.0, len - s.fade_in),
        }
        n
    }
}
/// Would two bars in one row overlap?
pub fn overlaps(a: &Span, b: &Span) -> bool {
    a.row == b.row && a.start < b.end - 1e-3 && b.start < a.end - 1e-3
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drags_change_the_right_end() {
        let s = Span { start: 10.0, end: 30.0, row: 2, fade_in: 4.0, fade_out: 0.0 };
        let f = |part, by| Shift { part, by, rows: 1, scale: None }.apply(&s);
        assert_eq!((f(Part::Body, 5.0).start, f(Part::Body, 5.0).end, f(Part::Body, 5.0).row), (15.0, 35.0, 3));
        assert_eq!(f(Part::Left, 40.0).start, 29.0);
        assert_eq!(f(Part::Right, -40.0).end, 11.0);
        assert_eq!(f(Part::FadeIn, -9.0).fade_in, 0.0);
        assert_eq!(f(Part::FadeOut, -40.0).fade_out, 16.0);
        assert!(overlaps(&s, &Span { start: 29.0, end: 40.0, ..s }) && !overlaps(&s, &Span { start: 30.0, end: 40.0, ..s }));
    }
}
