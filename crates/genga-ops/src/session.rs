use crate::{journal::same, *};
use genga_core::*;
use genga_eval::{Evaluator, Quality};
use genga_geo::bvh::MeshBvh;
use genga_render::Renderer;
use std::{path::Path, sync::Arc};

/// An open document with undo history, evaluation cache and (once needed) a renderer.
pub struct Session {
    pub doc: Doc,
    evaluator: Evaluator,
    renderer: Option<Renderer>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    depth: u32,
    revision: u64,
    saved: u64,
    notes: Vec<String>,
    last: Option<(String, Value)>,
    bvhs: Vec<(Arc<Mesh>, Arc<MeshBvh>)>,
    /// the running operator put a whole new document in place
    replaced: bool,
    /// what was written to disk inside [`Session::step`]
    written: Option<Doc>,
    /// Who is working: "window", "agent", "script". Kept with every step of the history.
    pub who: String,
    /// Steps recorded while this is set belong together: the text of a request, the name of a script.
    pub group: String,
    /// Keep steps in `doc.history`.
    pub recording: bool,
    /// the document after the last recorded step, without history
    pub(crate) tip: Arc<Doc>,
    /// what the running operator wants to be remembered as, when that is not its own call
    pub(crate) as_step: Option<(String, Value)>,
    /// calls at this depth are steps; deeper ones belong to an operator
    root: u32,
    /// Told now and then how far a long operator is (0..1) and what it is doing; returning `false`
    /// cancels it. Set by the window, the MCP server and the command line.
    pub on_progress: Option<ProgressFn>,
    /// `Some` when a window shows this document; inside, what it should show next (`view.show`).
    pub window: Option<Option<domains::view::Show>>,
}
pub type ProgressFn = Box<dyn FnMut(f32, &str) -> bool + Send>;
struct Step {
    label: String,
    doc: Doc,
}
const MAX_UNDO: usize = 256;

/// What a call returns.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Reply {
    pub result: Value,
    /// things that worked but deserve attention
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

/// Boxes of the collection copies that objects without a shape of their own show.
pub(crate) fn shown_by_empties(e: &EvalScene) -> IndexMap<Arc<str>, Aabb> {
    let mut m: IndexMap<Arc<str>, Aabb> = IndexMap::new();
    for i in e.instances.iter().filter(|i| e.objects.get(&*i.object).is_some_and(|o| o.render_mesh.is_none() && o.visible)) {
        let b = i.mesh.bounds.transformed(&i.transform);
        m.entry(i.object.clone()).and_modify(|a| *a = a.union(&b)).or_insert(b);
    }
    m
}
/// The box around a mesh where it stands. The box around its turned box would be up to 1.7 times too large.
pub(crate) fn box_at(m: &RenderMesh, t: &Affine3A) -> Aabb {
    let straight = t.matrix3.to_cols_array_2d().iter().all(|c| c.iter().filter(|v| v.abs() > 1e-6).count() <= 1);
    if straight || m.bounds.is_empty() { return m.bounds.transformed(t) }
    m.positions.iter().fold(Aabb::EMPTY, |b, p| b.union(&Aabb::from_points(&[t.transform_point3(*p)])))
}
/// Its size along its own axes, as object.add and object.transform take it.
pub(crate) fn own_size(m: &RenderMesh, t: &Affine3A) -> Vec3 {
    m.bounds.size() * Vec3::from_array([t.matrix3.x_axis, t.matrix3.y_axis, t.matrix3.z_axis].map(|a| a.length()))
}
impl Session {
    /// The start-up scene: cube, light, camera.
    pub fn new() -> Session {
        Self::with(Doc::startup())
    }
    pub fn with(doc: Doc) -> Session {
        let tip = Arc::new(doc.bare());
        Session {
            doc, evaluator: Evaluator::new(), renderer: None, undo: vec![], redo: vec![], depth: 0, revision: 0, saved: 0, notes: vec![], last: None, bvhs: vec![], replaced: false, written: None,
            who: "script".into(), group: String::new(), recording: true, tip, as_step: None, root: 0, on_progress: None, window: None,
        }
    }
    pub fn open(path: impl AsRef<Path>) -> Result<(Session, Vec<String>)> {
        let l = file::load(path)?;
        Ok((Self::with(l.doc), l.warnings))
    }
    /// Replace the whole document (new file, open file): history starts over. Inside an operator the
    /// old document stays reachable as one undo step.
    pub fn replace(&mut self, doc: Doc) {
        self.doc = doc;
        self.last = None;
        self.revision += 1;
        if self.depth == 0 {
            self.undo.clear();
            self.redo.clear();
            self.saved = self.revision;
        } else {
            // the history goes when the running operator has succeeded
            self.replaced = true;
        }
    }

    /// Run an operator: the front door for everything.
    pub fn call(&mut self, op: &str, params: Value) -> Result<Reply> {
        let def = registry().get(op)?;
        let step = self.recording && self.depth == self.root;
        if step {
            self.catch_up("");
            self.as_step = None;
        }
        let before = self.doc.clone();
        let outer = std::mem::take(&mut self.notes);
        self.depth += 1;
        let copy = params.clone();
        // a bug in one operator must not take the session down
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| def.run(self, params)));
        self.depth -= 1;
        let warnings = std::mem::replace(&mut self.notes, outer);
        let r = r.unwrap_or_else(|p| {
            let m = p.downcast_ref::<String>().map(|s| &**s).or(p.downcast_ref::<&str>().copied()).unwrap_or("unknown");
            Err(Error::other(format!("{op} crashed ({m}); this is a bug in Genga. The document was not changed")))
        });
        match r {
            Ok(result) => {
                if step && !def.read_only {
                    self.record(op, &copy, &before);
                } else if step {
                    // undo and redo
                    self.tip = Arc::new(self.doc.bare());
                }
                if self.depth == 0 && !def.read_only {
                    let fresh = std::mem::take(&mut self.replaced);
                    if fresh {
                        self.undo.clear();
                        self.redo.clear();
                    }
                    self.push_undo(op, before);
                    self.last = Some((op.into(), copy));
                    if fresh {
                        self.saved = self.revision;
                    }
                } else if self.depth > 0 {
                    self.notes.extend(warnings.iter().cloned());
                }
                Ok(Reply { result, warnings })
            }
            Err(e) => {
                if step {
                    self.tip = Arc::new(before.bare());
                }
                self.doc = before;
                self.replaced &= self.depth > 0;
                Err(e)
            }
        }
    }
    /// Call from inside another operator: no undo step of its own.
    pub fn sub(&mut self, op: &str, params: Value) -> Result<Value> {
        Ok(self.call(op, params)?.result)
    }

    /// Several operators as one undo step. If one fails, nothing is changed and the error says which.
    pub fn batch(&mut self, label: &str, ops: &[(String, Value)]) -> Result<Vec<Reply>> {
        if self.recording && self.depth == self.root {
            self.catch_up("");
        }
        let before = self.doc.clone();
        // each operator is a step of its own, unless this runs inside another operator
        let (root, group) = (self.root, self.group.clone());
        if self.depth == self.root {
            self.root += 1;
            if self.group.is_empty() {
                self.group = label.into();
            }
        }
        self.depth += 1;
        let mut out = vec![];
        let mut failed = None;
        // the document as it was right after opening or making it, if a step did that
        let mut fresh = None;
        for (i, (op, p)) in ops.iter().enumerate() {
            match self.call(op, p.clone()) {
                Ok(r) => {
                    out.push(r);
                    if std::mem::take(&mut self.replaced) {
                        fresh = Some(self.doc.clone());
                    }
                }
                Err(e) => {
                    failed = Some(Error::invalid(format!("step {} of {} ({op}) failed: {e}. Nothing was changed", i + 1, ops.len())));
                    break;
                }
            }
        }
        self.depth -= 1;
        (self.root, self.group) = (root, group);
        self.notes.clear();
        match failed {
            Some(e) => {
                self.doc = before;
                self.tip = Arc::new(self.doc.bare());
                self.replaced = false;
                Err(e)
            }
            None => {
                if fresh.is_some() {
                    self.undo.clear();
                }
                self.push_undo(label, before);
                if fresh.is_some_and(|d| same(&d, &self.doc)) {
                    self.saved = self.revision;
                }
                Ok(out)
            }
        }
    }

    /// Run `f` (a script) as one undo step: operators it calls make no steps of their own. When it
    /// fails, the document is as it was before.
    pub fn step<T, E>(&mut self, label: &str, f: impl FnOnce(&mut Session) -> std::result::Result<T, E>) -> std::result::Result<T, E> {
        let before = self.doc.clone();
        self.depth += 1;
        let r = f(self);
        self.depth -= 1;
        let (replaced, written) = (std::mem::take(&mut self.replaced), self.written.take());
        if r.is_ok() {
            self.push_undo(label, before);
            if replaced || written.is_some_and(|d| same(&d, &self.doc)) {
                self.saved = self.revision;
            }
        } else {
            self.doc = before;
        }
        r
    }

    /// Record a step for edits made directly on `doc` (scripts, interactive dragging).
    pub fn push_undo(&mut self, label: &str, before: Doc) {
        if self.recording && self.depth == self.root {
            self.catch_up(label);
        }
        if same(&before, &self.doc) {
            return;
        }
        self.undo.push(Step { label: label.into(), doc: before });
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.revision += 1;
    }
    /// How many steps can be undone: remember it before a group of calls, for [`Session::squash_undo`].
    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }
    /// Make one step of everything done since [`Session::undo_depth`] was `depth`.
    pub fn squash_undo(&mut self, depth: usize, label: &str) {
        if self.undo.len() > depth {
            self.undo.truncate(depth + 1);
            self.undo[depth].label = label.into();
        }
    }
    /// Returns what was undone.
    pub fn undo(&mut self) -> Option<String> {
        let s = self.undo.pop()?;
        let now = std::mem::replace(&mut self.doc, s.doc);
        self.tip = Arc::new(self.doc.bare());
        self.redo.push(Step { label: s.label.clone(), doc: now });
        self.revision += 1;
        Some(s.label)
    }
    /// Put another state of the document in place as a new undo step: an earlier one, or one that
    /// was worked on elsewhere. Saved versions stay, and it is no step of the history.
    pub fn restore(&mut self, mut doc: Doc, label: &str) {
        if self.doc.history.versions.keys().any(|k| !doc.history.versions.contains_key(k)) {
            let h = Arc::make_mut(&mut doc.history);
            for (k, v) in &self.doc.history.versions {
                h.versions.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
        doc.path = self.doc.path.clone();
        let before = std::mem::replace(&mut self.doc, doc);
        self.tip = Arc::new(self.doc.bare());
        self.push_undo(label, before);
    }
    pub fn redo(&mut self) -> Option<String> {
        let s = self.redo.pop()?;
        let now = std::mem::replace(&mut self.doc, s.doc);
        self.tip = Arc::new(self.doc.bare());
        self.undo.push(Step { label: s.label.clone(), doc: now });
        self.revision += 1;
        Some(s.label)
    }
    /// Labels, oldest first, and how many of them are undone.
    pub fn history(&self) -> (Vec<&str>, usize) {
        (self.undo.iter().map(|s| &*s.label).chain(self.redo.iter().rev().map(|s| &*s.label)).collect(), self.redo.len())
    }
    /// The last operator and its parameters, for "adjust last operation".
    pub fn last_op(&self) -> Option<&(String, Value)> {
        self.last.as_ref()
    }
    /// Undo the last operator and run it again with other parameters.
    pub fn adjust_last(&mut self, params: Value) -> Result<Reply> {
        let (op, old) = self.last.clone().ok_or_else(|| Error::invalid("nothing to adjust"))?;
        self.undo();
        self.redo.clear();
        match self.call(&op, params) {
            Ok(r) => Ok(r),
            Err(e) => {
                self.call(&op, old)?;
                Err(e)
            }
        }
    }
    pub(crate) fn was_replaced(&self) -> bool {
        self.replaced
    }
    /// Goes up with every change; compare to know whether to redraw.
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn is_dirty(&self) -> bool {
        self.revision != self.saved
    }
    pub fn save(&mut self, path: Option<&Path>) -> Result<std::path::PathBuf> {
        let p = path.map(|p| p.to_path_buf()).or(self.doc.path.clone()).ok_or_else(|| Error::invalid("this document has no file yet; give a path"))?;
        let p = if p.extension().is_none() { p.with_extension("genga") } else { p };
        if self.recording {
            self.catch_up("");
        }
        file::save(&self.doc, &p)?;
        self.doc.path = Some(p.clone());
        self.saved = self.revision;
        if self.depth > 0 {
            self.written = Some(self.doc.clone());
        }
        Ok(p)
    }

    // ------------------------------------------------------------ helpers for operators

    /// Add a warning to the reply of the running operator.
    pub fn note(&mut self, warning: impl Into<String>) {
        self.notes.push(warning.into());
    }
    /// The notes so far, taken away: for operators that call others and word them anew.
    pub(crate) fn take_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notes)
    }
    /// The scene at the current frame, viewport quality. Cheap when nothing changed.
    pub fn eval(&mut self) -> Arc<EvalScene> {
        let f = self.doc.scene.frame_current;
        self.evaluator.eval(&self.doc, f, Quality::Viewport)
    }
    /// Objects at many frames, without evaluating the rest of the scene. One list per object.
    pub fn range(&mut self, objects: &[&str], frames: &[f32]) -> Result<Vec<Vec<genga_eval::Sample>>> {
        self.evaluator.range(&self.doc, objects, frames)
    }
    /// What is wrong with the scene as it is now: dependency cycles, drivers and modifiers that fail.
    pub fn scene_warnings(&mut self) -> Vec<String> {
        self.eval();
        self.evaluator.warnings().to_vec()
    }
    /// How far the simulations of the scene are computed, and what they complain about.
    pub fn simulated(&mut self) -> Vec<genga_eval::Simulated> {
        self.evaluator.simulated(&self.doc)
    }
    /// The scene at another frame, without going there: for baking and measuring over time.
    pub fn eval_at(&mut self, frame: f32) -> Arc<EvalScene> {
        self.evaluator.eval(&self.doc, frame, Quality::Viewport)
    }
    pub fn matrix_world(&mut self, object: &str) -> Result<Affine3A> {
        self.doc.object(object)?;
        self.eval().objects.get(object).map(|o| o.matrix_world).ok_or_else(|| Error::other(format!("\"{object}\" was not evaluated")))
    }
    /// Move an object so that its world transform becomes `m`, whatever its parent.
    pub fn set_matrix_world(&mut self, object: &str, m: Affine3A) -> Result<()> {
        let now = self.matrix_world(object)?;
        let o = self.doc.object_mut(object)?;
        // world = P * basis  =>  basis' = basis * now^-1 * m
        let basis = o.matrix_basis() * Mat4::from(now.inverse()) * Mat4::from(m);
        o.set_matrix_basis(&basis);
        Ok(())
    }
    /// World-space box of an object's evaluated geometry and that of its children; its origin when
    /// there is none.
    pub fn bounds(&mut self, object: &str) -> Result<Aabb> {
        let origin = self.matrix_world(object)?.translation.into();
        let names = self.doc.with_descendants(object);
        let e = self.eval();
        let b = names.iter().fold(Aabb::EMPTY, |b, n| match e.objects.get(n) {
            Some(EvalObject { render_mesh: Some(m), matrix_world, .. }) => b.union(&box_at(m, matrix_world)),
            _ => b,
        });
        // what an empty shows of a collection
        let b = if names.iter().any(|n| e.objects.get(n).is_some_and(|o| o.render_mesh.is_none())) {
            shown_by_empties(&e).iter().filter(|(k, _)| names.iter().any(|n| **n == ***k)).fold(b, |b, x| b.union(x.1))
        } else {
            b
        };
        Ok(if b.is_empty() { Aabb::new(origin, origin) } else { b })
    }
    /// A document (this one, or a copy with other settings) at any frame as it will be rendered: render
    /// levels of subdivision, `hide_render`.
    pub fn eval_render(&mut self, doc: &Doc, frame: f32) -> Arc<EvalScene> {
        self.evaluator.eval(doc, frame, Quality::Render)
    }
    /// The scene as the film shows it at a frame: figures hold their drawing ([`Scene::figures_every`]).
    pub fn picture(&mut self) -> Arc<EvalScene> {
        let f = self.doc.scene.frame_current;
        self.evaluator.picture(&self.doc, f, f, Quality::Viewport)
    }
    /// The same for the final render, of any document. `moment`: see [`genga_eval::Evaluator::picture`].
    pub fn picture_render(&mut self, doc: &Doc, frame: f32, moment: f32) -> Arc<EvalScene> {
        self.evaluator.picture(doc, frame, moment, Quality::Render)
    }
    /// What the scene is about: the box around the given objects, or around everything except oversized
    /// grounds and backdrops; the names in it, and the names left out.
    pub fn subject(&mut self, names: Option<&Names>) -> Result<(Aabb, Vec<String>, Vec<String>)> {
        crate::domains::stage(self, names)
    }
    /// Spatial index of an object's evaluated mesh (object space), for picking, dropping and
    /// measuring; `None` when it has no faces. Kept until the mesh changes.
    pub fn bvh(&mut self, object: &str) -> Option<Arc<MeshBvh>> {
        let m = self.eval().objects.get(object)?.mesh.clone().filter(|m| m.face_count() > 0)?;
        if let Some(i) = self.bvhs.iter().position(|(k, _)| Arc::ptr_eq(k, &m)) {
            let hit = self.bvhs.remove(i);
            self.bvhs.push(hit);
        } else {
            let b = Arc::new(MeshBvh::new(&m));
            self.bvhs.push((m, b));
            if self.bvhs.len() > 256 {
                self.bvhs.remove(0);
            }
        }
        self.bvhs.last().map(|b| b.1.clone())
    }
    /// Which objects an operator works on: the given names/patterns, else the selection, else the
    /// active object. Never empty.
    pub fn targets(&self, names: Option<&Names>) -> Result<Vec<String>> {
        let Some(names) = names else {
            let sel: Vec<String> = self.doc.selection.objects.iter().filter(|n| self.doc.objects.contains_key(*n)).cloned().collect();
            if !sel.is_empty() {
                return Ok(sel);
            }
            return self.doc.selection.active.clone().map(|a| vec![a]).ok_or_else(|| Error::invalid("nothing is selected; pass \"objects\""));
        };
        let mut out = IndexSet::new();
        for n in names.list() {
            if n.contains('*') && !self.doc.objects.contains_key(n) {
                let hits: Vec<_> = self.doc.objects.keys().filter(|k| matches(n, k)).cloned().collect();
                if hits.is_empty() {
                    return Err(Error::invalid(format!("no object matches \"{n}\"")));
                }
                out.extend(hits);
            } else {
                self.doc.object(n)?;
                out.insert(n.clone());
            }
        }
        if out.is_empty() { Err(Error::invalid("\"objects\" is an empty list")) } else { Ok(out.into_iter().collect()) }
    }
    /// One object: the given name, else the active one.
    pub fn target(&self, name: Option<&str>) -> Result<String> {
        match name {
            Some(n) => self.doc.object(n).map(|_| n.to_string()),
            None => self.doc.selection.active.clone().ok_or_else(|| Error::invalid("no active object; pass \"object\"")),
        }
    }
    /// For long operators: report progress. The error means "cancelled": pass it on with `?`.
    pub fn progress(&mut self, done: f32, what: &str) -> Result<()> {
        match &mut self.on_progress {
            Some(f) => f(done.clamp(0.0, 1.0), what).then_some(()).ok_or_else(|| Error::other("cancelled")),
            None => Ok(()),
        }
    }
    /// Lend the renderer to another session or thread, so that the scene is in graphics memory once.
    pub fn take_renderer(&mut self) -> Option<Renderer> {
        self.renderer.take()
    }
    pub fn give_renderer(&mut self, r: Renderer) {
        self.renderer = Some(r);
    }
    /// The renderer of this session, made on first use.
    pub fn renderer(&mut self) -> Result<&mut Renderer> {
        let want = self.doc.scene.render.device;
        if self.renderer.as_ref().is_none_or(|r| want != Device::Auto && r.device() != want) {
            self.renderer = Some(Renderer::new(want)?);
        }
        Ok(self.renderer.as_mut().unwrap())
    }
}
