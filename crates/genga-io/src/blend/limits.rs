//! A few numbers in a file can ask for billions of faces: subdivision, arrays, instances of
//! instances. What a file may create is limited here, with a warning for everything that is cut.

use super::*;

/// Vertices of one object after its modifiers.
const PER_OBJECT: f64 = 5e6;
/// Of all objects together.
const TOGETHER: f64 = 2.5e7;
const INSTANCES: u64 = 500_000;
/// Of one picture.
const PIXELS: f64 = 6.7e7;

/// Lower `n` until `size(n)` fits into `room`.
fn fit(n: &mut u32, least: u32, room: f64, size: impl Fn(u32) -> f64) -> bool {
    let before = *n;
    while *n > least && size(*n) > room {
        *n = if size(*n / 2) > room { *n / 2 } else { *n - 1 }.max(least);
    }
    *n != before
}

/// Vertices that the modifiers make of `n`, after lowering their numbers to stay within `room`.
fn modifiers(o: &mut Object, n: f64, size: f32, room: f64, long: &HashMap<String, f32>) -> (f64, bool) {
    use ModifierKind::*;
    let mut n = n.max(1.0);
    let mut cut = false;
    for m in &mut o.modifiers {
        // the finer of screen and picture decides
        match &mut m.kind {
            Subsurf { levels, render_levels, .. } => {
                let of = |l: u32| n * 4f64.powi(l as i32);
                cut |= fit(levels, 0, room, of) | fit(render_levels, 0, room, of);
                n = of(*levels.max(render_levels));
            }
            Mirror { use_axis, .. } => n *= 2f64.powi(use_axis.iter().filter(|a| **a).count() as i32),
            Array { fit_type, count, fit_length, relative_offset_displace, use_relative_offset, constant_offset_displace, use_constant_offset, curve, .. } => {
                if *fit_type != ArrayFit::FixedCount {
                    // how many fit in: length over step
                    let step = if *use_relative_offset { relative_offset_displace.abs().max_element() * size } else { 0.0 } + if *use_constant_offset { constant_offset_displace.length() } else { 0.0 };
                    let length = if *fit_type == ArrayFit::FitLength { *fit_length } else { curve.as_ref().and_then(|c| long.get(c)).copied().unwrap_or(0.0) };
                    let most = (room / n).max(1.0);
                    if (length / step.max(1e-9)) as f64 > most {
                        (*fit_type, *count, cut) = (ArrayFit::FixedCount, most as u32, true);
                    } else {
                        n *= (length / step.max(1e-9)).max(1.0) as f64;
                        continue;
                    }
                }
                cut |= fit(count, 1, room, |c| n * c as f64);
                n *= (*count).max(1) as f64;
            }
            Solidify { .. } => n *= 2.0,
            Bevel { segments, .. } => {
                cut |= fit(segments, 1, room * 2.0, |s| n * (1.0 + s as f64).powi(2));
                n *= 3.0;
            }
            Wireframe { .. } | Skin { .. } => n *= 6.0,
            Screw { steps, iterations, .. } => {
                cut |= fit(iterations, 1, room, |i| n * i as f64 * *steps as f64) | fit(steps, 2, room, |s| n * s as f64 * *iterations as f64);
                n *= *steps as f64 * *iterations as f64;
            }
            Remesh { voxel_size, .. } => {
                let least = size / 500.0;
                if *voxel_size < least {
                    (*voxel_size, cut) = (least, true);
                }
                n = 6.0 * (size / voxel_size.max(1e-9)).powi(2) as f64;
            }
            Ocean { resolution, .. } => {
                cut |= *resolution > 32;
                *resolution = (*resolution).clamp(1, 32);
                n = (*resolution as f64).powi(4);
            }
            Decimate { iterations, .. } => *iterations = (*iterations).min(64),
            Smooth { iterations, .. } => *iterations = (*iterations).min(1000),
            Cloth(c) => c.quality = c.quality.clamp(1, 80),
            _ => {}
        }
    }
    (n, cut)
}

impl Import<'_> {
    pub fn limit(&mut self) {
        if let Some([screen, picture]) = self.simplify {
            let names: Vec<String> = self.doc.objects.iter().filter(|(_, o)| o.modifiers.iter().any(|m| matches!(m.kind, ModifierKind::Subsurf { .. }))).map(|o| o.0.clone()).collect();
            for n in names {
                for m in &mut self.doc.object_mut(&n).expect("just listed").modifiers {
                    if let ModifierKind::Subsurf { levels, render_levels, .. } = &mut m.kind {
                        (*levels, *render_levels) = ((*levels).min(screen), (*render_levels).min(picture));
                    }
                }
            }
        }
        // ---- curves
        let names: Vec<String> = self.doc.curves.keys().cloned().collect();
        let mut curve_size = HashMap::new();
        for name in names {
            let c = self.doc.curve_mut(&name).expect("just listed");
            let points: f64 = c.splines.iter().map(|s| s.points.len() as f64).sum();
            let ring = if c.bevel_depth != 0.0 { 4.0 + 2.0 * c.bevel_resolution as f64 } else if c.bevel_object.is_some() { 64.0 } else { 2.0 };
            let mut r = c.resolution_u;
            let of = |r: u32| points * r as f64 * ring;
            if fit(&mut r, 1, PER_OBJECT / 4.0, of) {
                c.resolution_u = r;
                self.lacks("a curve so fine that its resolution was lowered", &name);
            }
            curve_size.insert(name, of(r));
        }

        // ---- objects: first alone, then all together
        let names: Vec<String> = self.doc.objects.keys().cloned().collect();
        let mut sizes = vec![];
        // length of curve objects, for arrays that fill them; handles make a curve longer than its points say
        let mut long = HashMap::new();
        for (n, o) in &self.doc.objects {
            if let ObjectData::Curve(c) = &o.data {
                let l: f32 = self.doc.curves[c].splines.iter().flat_map(|s| s.points.windows(2)).map(|p| p[0].co.distance(p[0].handle_right) + p[0].handle_right.distance(p[1].handle_left) + p[1].handle_left.distance(p[1].co)).sum();
                long.insert(n.clone(), l * o.scale.abs().max_element());
            }
        }
        for name in &names {
            let (n, extent) = match &self.doc.objects[name].data {
                ObjectData::Mesh(m) => self.doc.meshes.get(m).map_or((0.0, 0.0), |m| (m.vert_count() as f64, m.bounds().size().max_element())),
                ObjectData::Curve(c) => (curve_size.get(c).copied().unwrap_or(0.0), 1.0),
                ObjectData::Font(t) => (self.doc.texts.get(t).map_or(0.0, |t| t.body.len() as f64 * 100.0), 1.0),
                _ => continue,
            };
            if self.doc.objects[name].modifiers.is_empty() {
                sizes.push((n, n, extent, name));
                continue;
            }
            let o = self.doc.object_mut(name).expect("just listed");
            let (all, cut) = modifiers(o, n, extent, PER_OBJECT.max(n * 1.01), &long);
            if cut {
                self.lacks("modifiers that would make millions of faces; their levels or counts were lowered", name);
            }
            sizes.push((all, n, extent, name));
        }
        let mut total: f64 = sizes.iter().map(|s| s.0).sum();
        let mut room = PER_OBJECT / 2.0;
        while total > TOGETHER && room > 1000.0 {
            for s in sizes.iter_mut().filter(|s| s.0 > room && s.0 > s.1) {
                let (all, cut) = modifiers(self.doc.object_mut(s.3).expect("just listed"), s.1, s.2, room.max(s.1 * 1.01), &long);
                if cut {
                    self.missing.entry("modifiers that were lowered so that the whole scene fits into memory".into()).or_default().push(s.3.clone());
                    total += all - s.0;
                    s.0 = all;
                }
            }
            room /= 2.0;
        }

        // ---- instances of instances
        let mut known: HashMap<String, u64> = HashMap::new();
        let mut sum = 0u64;
        for name in &names {
            let Some(c) = self.doc.objects[name].instance_collection.clone() else { continue };
            sum = sum.saturating_add(count(&self.doc, &c, &mut known));
            if sum > INSTANCES {
                sum = 0;
                self.doc.object_mut(name).expect("just listed").instance_collection = None;
                self.lacks("collection instances that make too many objects; they were left out", name);
                known.clear();
            }
        }

        // ---- the picture
        let r = &mut self.doc.scene_mut().render;
        let pixels = |r: &RenderSettings| r.resolution_x as f64 * r.resolution_y as f64 * (r.resolution_percentage as f64 / 100.0).powi(2);
        if pixels(r) > PIXELS {
            r.resolution_percentage = ((r.resolution_percentage as f64 * (PIXELS / pixels(r)).sqrt()) as u32).max(1);
            let p = r.resolution_percentage;
            self.warn(format!("the picture of the file is larger than Genga can hold; it renders at {p} percent"));
        }
    }
}

/// How many objects an instance of a collection draws; far too many when it contains itself.
fn count(doc: &Doc, name: &str, known: &mut HashMap<String, u64>) -> u64 {
    if let Some(n) = known.get(name) {
        return *n;
    }
    // while it is being counted; nesting deeper than this has no use either
    known.insert(name.into(), u64::MAX / 4);
    if known.len() > 2000 {
        return u64::MAX / 4;
    }
    let mut n = 0u64;
    for o in doc.collection_objects(name) {
        n = n.saturating_add(1);
        if let Some(c) = doc.objects.get(&o).and_then(|o| o.instance_collection.clone()) {
            n = n.saturating_add(count(doc, &c, known));
        }
    }
    known.insert(name.into(), n);
    n
}
