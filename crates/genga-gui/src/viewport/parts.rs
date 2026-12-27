//! Editing curves and armatures: points, handles, bones.

use super::{menus::Item, transform::{Kind, Made, Start, auto_handles}, *};
use app::MessageKind::Info;

impl Viewport {
    /// Edit mode commands of curves and armatures.
    pub(super) fn part_command(&mut self, id: &str, app: &mut App) -> bool {
        let doc = &app.session.doc;
        let Some(ob) = doc.selection.active.as_ref().and_then(|n| doc.objects.get(n)) else { return true };
        match ob.data.clone() {
            ObjectData::Curve(c) => self.curve_command(id, app, &c),
            ObjectData::Armature(a) => self.bone_command(id, app, &a),
            _ => false,
        }
    }
    fn curve_command(&mut self, id: &str, app: &mut App, data: &str) -> bool {
        let mut picks: Vec<(usize, usize)> = self.curve_picks.iter().filter(|p| p.2 == 0).map(|p| (p.0 as usize, p.1 as usize)).collect();
        picks.sort();
        if picks.is_empty() && !matches!(id, "mode_vertex" | "mode_edge" | "mode_face") {
            app.say(Info, "Select points of the curve first");
            return true;
        }
        let change = |app: &mut App, label: &str, f: &mut dyn FnMut(&mut Curve)| {
            app.edit(label, |d| {
                if let Some(c) = d.curves.get_mut(data) {
                    let c = Arc::make_mut(c);
                    f(c);
                    auto_handles(c);
                }
            });
            app.finish_edit();
        };
        match id {
            "mode_vertex" | "mode_edge" | "mode_face" => {}
            "extrude" => {
                // the ends grow; points in the middle start a branch
                app.finish_edit();
                let before = app.session.doc.clone();
                let Some(c) = app.session.doc.curves.get_mut(data) else { return true };
                let c = Arc::make_mut(c);
                let mut new = std::collections::HashSet::new();
                for (s, p) in picks.into_iter().rev() {
                    let Some(l) = c.splines.get_mut(s) else { continue };
                    let Some(q) = l.points.get(p).cloned() else { continue };
                    if p + 1 == l.points.len() && !l.use_cyclic {
                        l.points.push(q);
                        new.insert((s as u32, p as u32 + 1, 0));
                    } else if p == 0 && !l.use_cyclic {
                        l.points.insert(0, q);
                        new.insert((s as u32, 0, 0));
                    } else {
                        let l = Spline { points: vec![q.clone(), q], use_cyclic: false, ..l.clone() };
                        c.splines.push(l);
                        new.insert((c.splines.len() as u32 - 1, 1, 0));
                    }
                }
                auto_handles(c);
                self.curve_picks = new;
                self.refresh(app);
                self.transform(app, Kind::Move, Start { made_by: Some(Made { op: "", params: json!({}), before, label: "Extrude Curve" }), ..Default::default() });
            }
            "delete_menu" | "dissolve" => {
                change(app, "Delete Points", &mut |c| {
                    for (s, p) in picks.iter().rev() {
                        if let Some(l) = c.splines.get_mut(*s).filter(|l| *p < l.points.len()) {
                            l.points.remove(*p);
                        }
                    }
                    c.splines.retain(|l| !l.points.is_empty());
                });
                self.curve_picks.clear();
            }
            "subdivide" => {
                change(app, "Subdivide Curve", &mut |c| {
                    for (s, p) in picks.iter().rev() {
                        let Some(l) = c.splines.get_mut(*s) else { continue };
                        let n = l.points.len();
                        let next = if p + 1 < n { p + 1 } else if l.use_cyclic { 0 } else { continue };
                        if !picks.contains(&(*s, next)) {
                            continue;
                        }
                        let (a, b) = (l.points[*p].clone(), l.points[next].clone());
                        // cut the piece in two without changing its shape
                        let mut m = CurvePoint { radius: (a.radius + b.radius) * 0.5, tilt: (a.tilt + b.tilt) * 0.5, ..a.clone() };
                        if l.kind == SplineKind::Bezier {
                            let h = |x: Vec3, y: Vec3| (x + y) * 0.5;
                            let (p1, p2, p3) = (h(a.co, a.handle_right), h(a.handle_right, b.handle_left), h(b.handle_left, b.co));
                            let (q1, q2) = (h(p1, p2), h(p2, p3));
                            (m.co, m.handle_left, m.handle_right) = (h(q1, q2), q1, q2);
                            (m.handle_left_type, m.handle_right_type) = (HandleType::Aligned, HandleType::Aligned);
                            l.points[*p].handle_right = p1;
                            l.points[next].handle_left = p3;
                            for (i, right) in [(*p, true), (next, false)] {
                                let q = &mut l.points[i];
                                let t = if right { &mut q.handle_right_type } else { &mut q.handle_left_type };
                                if matches!(t, HandleType::Auto | HandleType::AutoClamped) {
                                    (q.handle_left_type, q.handle_right_type) = (HandleType::Aligned, HandleType::Aligned);
                                }
                            }
                        } else {
                            m.co = (a.co + b.co) * 0.5;
                        }
                        l.points.insert(p + 1, m);
                    }
                });
                self.curve_picks.clear();
            }
            "fill" => {
                // both ends of one spline: close it; ends of two splines: join them
                let end = |c: &Curve, (s, p): (usize, usize)| c.splines.get(s).is_some_and(|l| !l.use_cyclic && (p == 0 || p + 1 == l.points.len()));
                change(app, "Close Curve", &mut |c| {
                    let ends: Vec<(usize, usize)> = picks.iter().copied().filter(|p| end(c, *p)).collect();
                    match ends[..] {
                        [(a, i), (b, j)] if a != b => {
                            let mut second = c.splines[b].points.clone();
                            if j != 0 {
                                second.reverse();
                                second.iter_mut().for_each(|p| (p.handle_left, p.handle_right, p.handle_left_type, p.handle_right_type) = (p.handle_right, p.handle_left, p.handle_right_type, p.handle_left_type));
                            }
                            let first = &mut c.splines[a].points;
                            if i == 0 {
                                first.reverse();
                                first.iter_mut().for_each(|p| (p.handle_left, p.handle_right, p.handle_left_type, p.handle_right_type) = (p.handle_right, p.handle_left, p.handle_right_type, p.handle_left_type));
                            }
                            first.extend(second);
                            c.splines.remove(b);
                        }
                        _ => {
                            let mut seen = vec![];
                            for (s, _) in &picks {
                                if !seen.contains(s) && *s < c.splines.len() {
                                    c.splines[*s].use_cyclic ^= true;
                                    seen.push(*s);
                                }
                            }
                        }
                    }
                });
                self.curve_picks.clear();
            }
            "rip" => {
                let t = |l: &str, t: HandleType| Item::run(l, None, move |v, a| v.handle_type(a, t));
                self.open_menu("Handle Type", vec![t("Automatic", HandleType::Auto), t("Vector", HandleType::Vector), t("Aligned", HandleType::Aligned), t("Free", HandleType::Free)]);
            }
            "select_linked" | "select_linked_all" => {
                let doc = &app.session.doc;
                if let Ok(c) = doc.curve(data) {
                    let on: Vec<usize> = picks.iter().map(|p| p.0).collect();
                    self.curve_picks.extend(on.iter().filter_map(|s| Some((*s, c.splines.get(*s)?.points.len()))).flat_map(|(s, n)| (0..n).map(move |p| (s as u32, p as u32, 0u8))));
                }
            }
            _ => app.say(Info, "This tool is for meshes: convert the curve first (right click, Convert to Mesh)"),
        }
        self.touch();
        true
    }
    fn handle_type(&mut self, app: &mut App, t: HandleType) {
        let doc = &app.session.doc;
        let Some(ObjectData::Curve(data)) = doc.selection.active.as_ref().and_then(|n| doc.objects.get(n)).map(|o| o.data.clone()) else { return };
        let picks = self.curve_picks.clone();
        app.edit("Handle Type", |d| {
            let Some(c) = d.curves.get_mut(&data) else { return };
            let c = Arc::make_mut(c);
            for (s, p, k) in picks {
                let Some(q) = c.splines.get_mut(s as usize).and_then(|s| s.points.get_mut(p as usize)) else { continue };
                if k != 2 {
                    q.handle_left_type = t;
                }
                if k != 1 {
                    q.handle_right_type = t;
                }
                if t == HandleType::Aligned {
                    let l = (q.handle_right - q.co).length();
                    q.handle_right = q.co + (q.co - q.handle_left).normalize_or_zero() * l;
                }
            }
            auto_handles(c);
        });
        app.finish_edit();
    }

    // ------------------------------------------------------------ bones

    fn bone_command(&mut self, id: &str, app: &mut App, data: &str) -> bool {
        let whole: Vec<String> = app.session.doc.selection.bones.iter().cloned().collect();
        let change = |v: &mut Viewport, app: &mut App, label: &str, f: &mut dyn FnMut(&mut Armature)| {
            app.edit(label, |d| {
                if let Some(a) = d.armatures.get_mut(data) {
                    f(Arc::make_mut(a));
                }
            });
            app.finish_edit();
            v.touch();
        };
        match id {
            "mode_vertex" | "mode_edge" | "mode_face" => {}
            "extrude" => {
                // new bones from the selected ends
                app.finish_edit();
                let before = app.session.doc.clone();
                let mut ends: Vec<(String, u8)> = self.bone_ends.iter().cloned().chain(whole.iter().map(|b| (b.clone(), 2))).collect();
                ends.sort();
                ends.dedup();
                // a joint shared by a tail and its child's head grows one bone
                let Some(a) = app.session.doc.armatures.get_mut(data) else { return true };
                let a = Arc::make_mut(a);
                let mut spots: Vec<Vec3> = vec![];
                let mut new = std::collections::HashSet::new();
                for want in [2, 1] {
                    for (b, k) in ends.iter().filter(|e| e.1 == want) {
                        let Some(old) = a.bones.get(b).cloned() else { continue };
                        let at = if *k == 2 { old.tail } else { old.head };
                        if spots.iter().any(|s| s.distance(at) < 1e-5) {
                            continue;
                        }
                        spots.push(at);
                        let name = next_name(b, |n| a.bones.contains_key(n));
                        let bone = Bone { parent: if *k == 2 { Some(b.clone()) } else { old.parent.clone() }, head: at, tail: at + vec3(0.0, 0.0, 1e-4), roll: 0.0, use_connect: *k == 2, use_deform: true, hide: false, ..Default::default() };
                        a.bones.insert(name.clone(), bone);
                        new.insert((name, 2));
                    }
                }
                if new.is_empty() {
                    app.say(Info, "Select the end of a bone");
                    return true;
                }
                self.bone_ends = new;
                app.session.doc.selection.bones.clear();
                self.refresh(app);
                self.transform(app, Kind::Move, Start { made_by: Some(Made { op: "", params: json!({}), before, label: "Extrude Bone" }), ..Default::default() });
            }
            "delete_menu" | "dissolve" => {
                if whole.is_empty() {
                    app.say(Info, "Select whole bones to delete");
                    return true;
                }
                change(self, app, "Delete Bones", &mut |a| {
                    for b in &whole {
                        let Some(gone) = a.bones.shift_remove(b) else { continue };
                        for c in a.bones.values_mut().filter(|c| c.parent.as_ref() == Some(b)) {
                            (c.parent, c.use_connect) = (gone.parent.clone(), false);
                        }
                    }
                });
                self.bone_ends.clear();
                app.session.doc.selection.bones.clear();
                app.session.doc.selection.active_bone = None;
            }
            "subdivide" => change(self, app, "Subdivide Bones", &mut |a| {
                for b in &whole {
                    let Some(old) = a.bones.get(b).cloned() else { continue };
                    let mid = (old.head + old.tail) * 0.5;
                    let name = next_name(b, |n| a.bones.contains_key(n));
                    a.bones.values_mut().filter(|c| c.parent.as_ref() == Some(b)).for_each(|c| c.parent = Some(name.clone()));
                    a.bones[b].tail = mid;
                    a.bones.insert(name, Bone { parent: Some(b.clone()), head: mid, use_connect: true, ..old });
                }
            }),
            "parent_vertices" => {
                let Some(p) = app.session.doc.selection.active_bone.clone() else {
                    app.say(Info, "Select the children, then the parent bone");
                    return true;
                };
                change(self, app, "Parent Bones", &mut |a| {
                    // no circles
                    let mut up = a.bones.get(&p).and_then(|b| b.parent.clone());
                    let mut above = vec![p.clone()];
                    while let Some(x) = up {
                        up = a.bones.get(&x).and_then(|b| b.parent.clone());
                        above.push(x);
                    }
                    for b in whole.iter().filter(|b| !above.contains(b)) {
                        if let Some(b) = a.bones.get_mut(b) {
                            (b.parent, b.use_connect) = (Some(p.clone()), false);
                        }
                    }
                });
            }
            "normals_outside" => change(self, app, "Recalculate Roll", &mut |a| {
                for b in &whole {
                    if let Some(b) = a.bones.get_mut(b) {
                        b.roll = b.roll_for_z(Vec3::NEG_Y);
                    }
                }
            }),
            "hide" | "hide_others" | "show" => change(self, app, "Hide Bones", &mut |a| {
                for (n, b) in a.bones.iter_mut() {
                    b.hide = match id {
                        "show" => false,
                        "hide" => b.hide || whole.contains(n),
                        _ => b.hide || !whole.contains(n),
                    };
                }
            }),
            "select_linked" | "select_linked_all" => {
                let doc = &mut app.session.doc;
                let Ok(a) = doc.armature(data).cloned() else { return true };
                let root = |b: &str| {
                    let mut b = b.to_string();
                    for _ in 0..1000 {
                        match a.bones.get(&b).and_then(|x| x.parent.clone()) {
                            Some(p) => b = p,
                            None => break,
                        }
                    }
                    b
                };
                let roots: Vec<String> = whole.iter().map(|b| root(b)).collect();
                doc.selection.bones = a.bones.keys().filter(|b| roots.contains(&root(b))).cloned().collect();
            }
            _ => app.say(Info, "This tool is for meshes"),
        }
        self.touch();
        true
    }
    /// Shift+A while editing an armature: a bone at the cursor.
    pub(super) fn add_bone(&mut self, app: &mut App) {
        let doc = &app.session.doc;
        let Some(n) = doc.selection.active.clone() else { return };
        let Some(ObjectData::Armature(data)) = doc.objects.get(&n).map(|o| o.data.clone()) else { return };
        let Some(m) = self.world_of(&n) else { return };
        let at = m.inverse().transform_point3(doc.scene.cursor_location);
        let mut made = String::new();
        app.edit("Add Bone", |d| {
            if let Some(a) = d.armatures.get_mut(&data) {
                let a = Arc::make_mut(a);
                made = next_name("Bone", |n| a.bones.contains_key(n));
                a.bones.insert(made.clone(), Bone { head: at, tail: at + Vec3::Z, ..Default::default() });
            }
            d.selection.bones = [made.clone()].into_iter().collect();
            d.selection.active_bone = Some(made.clone());
        });
        app.finish_edit();
        self.bone_ends.clear();
        self.touch();
    }
}
/// "Bone" -> "Bone.001" -> "Bone.002"
fn next_name(like: &str, taken: impl Fn(&str) -> bool) -> String {
    let stem = like.rsplit_once('.').filter(|x| x.1.len() == 3 && x.1.bytes().all(|b| b.is_ascii_digit())).map_or(like, |x| x.0);
    if !taken(stem) {
        return stem.into();
    }
    (1..).map(|i| format!("{stem}.{i:03}")).find(|n| !taken(n)).unwrap()
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_count_up() {
        let has = ["Bone", "Bone.001"];
        assert_eq!(super::next_name("Bone.001", |n| has.contains(&n)), "Bone.002");
        assert_eq!(super::next_name("Arm.L", |n| has.contains(&n)), "Arm.L");
    }
}
