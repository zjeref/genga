//! An armature prepared for posing: rest matrices, and the order in which bones can be evaluated.

use genga_core::*;
use std::{collections::HashSet, sync::Arc};

pub(crate) struct RigBone {
    pub name: String,
    pub parent: Option<u32>,
    /// bone space -> armature space, at rest
    pub rest: Affine3A,
    pub rest_inv: Affine3A,
    /// bone space -> parent bone space, at rest
    pub local: Affine3A,
    pub length: f32,
    pub connected: bool,
    pub inherit_rotation: bool,
    pub inherit_scale: InheritScale,
    /// where the joint at this bone's head likes to go when its chain bends (armature space, at rest)
    pub bend: Option<Vec3>,
    /// expressions that move or enlarge this bone
    pub cheats: Vec<Cheat>,
}
/// One [`BoneBind`], in the bone's own axes at rest.
pub(crate) struct Cheat {
    pub expression: String,
    pub at: Vec3A,
    pub scale: f32,
}
impl RigBone {
    /// How far the expressions move this bone and by what they enlarge it. `None`: not at all.
    pub fn cheat(&self, values: &IndexMap<String, f32>) -> Option<(Vec3A, f32)> {
        let mut out = None;
        for c in &self.cheats {
            let w = values.get(&c.expression).map_or(0.0, |w| w.clamp(0.0, 1.0));
            if w > 0.0 {
                let (at, scale) = out.unwrap_or((Vec3A::ZERO, 1.0));
                out = Some((at + c.at * w, scale * (1.0 + (c.scale - 1.0) * w).max(0.01)));
            }
        }
        out
    }
}
pub(crate) struct IkChain {
    /// root to tip
    pub bones: Vec<u32>,
    /// index into the tip bone's constraints
    pub constraint: usize,
}
/// Bones that have to be solved together: one bone, or everything an IK chain moves.
pub(crate) struct Unit {
    /// parents first
    pub bones: Vec<u32>,
    pub iks: Vec<IkChain>,
    /// other units it reads
    pub deps: Vec<u32>,
}
pub(crate) struct Rig {
    pub armature: Arc<Armature>,
    pub bones: Vec<RigBone>,
    /// in evaluation order
    pub units: Vec<Unit>,
    pub unit_of: Vec<u32>,
    /// moved by springs, itself or a parent
    pub sprung: Vec<bool>,
    pub has_springs: bool,
    /// some bone has constraints
    pub needs_world: bool,
}

impl Rig {
    pub fn bone(&self, name: &str) -> Option<usize> {
        self.armature.bones.get_index_of(name)
    }

    /// `ik`: (bone, chain_count, constraint index) of every IK constraint.
    pub fn new(object: &str, armature: &Arc<Armature>, o: &Object, ik: &[(&str, u32, usize)], warnings: &mut Vec<String>) -> Rig {
        let n = armature.bones.len();
        let mut parent: Vec<Option<u32>> = armature.bones.iter().map(|(name, b)| b.parent.as_deref().filter(|p| *p != name).and_then(|p| armature.bones.get_index_of(p)).map(|p| p as u32)).collect();
        // a bone that is its own ancestor (a broken file) becomes a root
        let mut order: Vec<u32> = vec![];
        let mut state = vec![0u8; n];
        for i in 0..n {
            let mut path = vec![];
            let mut at = Some(i as u32);
            while let Some(b) = at {
                match state[b as usize] {
                    0 => {
                        state[b as usize] = 1;
                        path.push(b);
                        at = parent[b as usize];
                    }
                    1 => {
                        let last = *path.last().unwrap();
                        parent[last as usize] = None;
                        warnings.push(format!("bone \"{}\" of \"{object}\" is its own ancestor; treated as having no parent", armature.bones.get_index(last as usize).unwrap().0));
                        at = None;
                    }
                    _ => at = None,
                }
            }
            for b in path.into_iter().rev() {
                state[b as usize] = 2;
                order.push(b);
            }
        }
        let rest: Vec<Affine3A> = armature.bones.values().map(|b| Affine3A::from_mat4(b.rest_matrix())).collect();
        let bend = bend_hints(armature);
        let mut bones: Vec<RigBone> = armature
            .bones
            .iter()
            .enumerate()
            .map(|(i, (name, b))| RigBone {
                name: name.clone(),
                parent: parent[i],
                rest: rest[i],
                rest_inv: rest[i].inverse(),
                local: parent[i].map_or(rest[i], |p| rest[p as usize].inverse() * rest[i]),
                length: b.length(),
                connected: b.use_connect && parent[i].is_some(),
                inherit_rotation: b.use_inherit_rotation,
                inherit_scale: b.inherit_scale,
                bend: bend[i],
                cheats: vec![],
            })
            .collect();
        for (expression, e) in &armature.expressions {
            for b in &e.bones {
                if let Some(i) = armature.bones.get_index_of(&b.bone).filter(|_| b.location.is_finite() && b.scale.is_finite()) {
                    let at = bones[i].rest.matrix3.transpose() * Vec3A::from(b.location);
                    bones[i].cheats.push(Cheat { expression: expression.clone(), at, scale: b.scale });
                }
            }
        }

        // bones that share an IK chain are one unit
        let mut group: Vec<u32> = (0..n as u32).collect();
        fn find(g: &[u32], mut i: u32) -> u32 {
            while g[i as usize] != i {
                i = g[i as usize];
            }
            i
        }
        let depth = |mut b: u32| {
            let mut d = 0;
            while let Some(p) = parent[b as usize] {
                (d, b) = (d + 1, p);
            }
            d
        };
        let mut chains: Vec<(u32, IkChain)> = vec![];
        for (name, count, constraint) in ik {
            let Some(tip) = armature.bones.get_index_of(*name) else { continue };
            let mut chain = vec![tip as u32];
            while let Some(p) = parent[*chain.last().unwrap() as usize].filter(|_| *count == 0 || chain.len() < *count as usize) {
                chain.push(p);
            }
            chain.reverse();
            for w in chain.windows(2) {
                let (a, b) = (find(&group, w[0]), find(&group, w[1]));
                group[a.max(b) as usize] = a.min(b);
            }
            chains.push((depth(tip as u32), IkChain { bones: chain, constraint: *constraint }));
        }
        // chains nearer the root first: a spine that bends before the arm on it reaches
        chains.sort_by_key(|(d, c)| (*d, *c.bones.last().unwrap(), c.constraint));

        let mut unit_at: IndexMap<u32, Unit> = IndexMap::new();
        for b in &order {
            unit_at.entry(find(&group, *b)).or_insert_with(|| Unit { bones: vec![], iks: vec![], deps: vec![] }).bones.push(*b);
        }
        for (_, c) in chains {
            unit_at.get_mut(&find(&group, c.bones[0])).unwrap().iks.push(c);
        }
        let mut raw_of = vec![0u32; n];
        for (i, u) in unit_at.values().enumerate() {
            u.bones.iter().for_each(|b| raw_of[*b as usize] = i as u32);
        }
        // what each unit reads: parents, and targets on the same armature
        let mut raw: Vec<Unit> = unit_at.into_values().collect();
        for (i, u) in raw.iter_mut().enumerate() {
            let mut deps: IndexSet<u32> = u.bones.iter().filter_map(|b| parent[*b as usize]).map(|p| raw_of[p as usize]).collect();
            for b in &u.bones {
                let Some(pb) = o.pose.bones.get(&bones[*b as usize].name) else { continue };
                let ready = |s: usize| u.bones.iter().take_while(|x| *x != b).any(|x| *x as usize == s);
                for (ik, (t, sub)) in pb.constraints.iter().flat_map(|c| c.kind.targets().into_iter().map(|t| (matches!(c.kind, ConstraintKind::Ik { .. }), t))).filter(|(_, (t, s))| *t == object && !s.is_empty()) {
                    if let Some(s) = armature.bones.get_index_of(sub) {
                        if raw_of[s] == i as u32 && (ik || !ready(s)) {
                            warnings.push(format!("bone \"{}\" of \"{t}\" depends on \"{sub}\", which it moves itself; its rest position is used", bones[*b as usize].name));
                        }
                        deps.insert(raw_of[s]);
                    }
                }
            }
            deps.shift_remove(&(i as u32));
            u.deps = deps.into_iter().collect();
        }
        // depth-first order; an edge back into the current path is dropped
        let mut cut: HashSet<(u32, u32)> = HashSet::new();
        let (mut state, mut sorted) = (vec![0u8; raw.len()], vec![]);
        for r in 0..raw.len() as u32 {
            if state[r as usize] != 0 {
                continue;
            }
            state[r as usize] = 1;
            let mut path = vec![(r, 0usize)];
            while let Some((u, k)) = path.last_mut() {
                let u = *u;
                let Some(d) = raw[u as usize].deps.get(*k).copied() else {
                    state[u as usize] = 2;
                    sorted.push(u);
                    path.pop();
                    continue;
                };
                *k += 1;
                if state[d as usize] == 0 {
                    state[d as usize] = 1;
                    path.push((d, 0));
                } else if state[d as usize] == 1 {
                    cut.insert((u, d));
                    let name = |u: u32| &bones[*raw[u as usize].bones.last().unwrap() as usize].name;
                    warnings.push(format!("dependency cycle between bones \"{}\" and \"{}\" of \"{object}\"; \"{}\" uses the rest position of \"{}\"", name(u), name(d), name(u), name(d)));
                }
            }
        }
        let mut new_index = vec![0u32; raw.len()];
        sorted.iter().enumerate().for_each(|(i, u)| new_index[*u as usize] = i as u32);
        let mut slots: Vec<Option<Unit>> = raw.into_iter().map(Some).collect();
        let units: Vec<Unit> = sorted
            .iter()
            .map(|r| {
                let mut u = slots[*r as usize].take().unwrap();
                u.deps = u.deps.iter().filter(|d| !cut.contains(&(*r, **d))).map(|d| new_index[*d as usize]).collect();
                u
            })
            .collect();
        let mut unit_of = vec![0u32; n];
        for (i, u) in units.iter().enumerate() {
            u.bones.iter().for_each(|b| unit_of[*b as usize] = i as u32);
        }

        let mut sprung = vec![false; n];
        for b in armature.springs.iter().flat_map(|s| &s.bones).filter_map(|b| armature.bones.get_index_of(b)) {
            sprung[b] = true;
        }
        let has_springs = sprung.contains(&true);
        for b in &order {
            sprung[*b as usize] |= parent[*b as usize].is_some_and(|p| sprung[p as usize]);
        }
        Rig { armature: armature.clone(), bones, units, unit_of, sprung, has_springs, needs_world: o.pose.bones.values().any(|b| !b.constraints.is_empty()) }
    }
}

/// Knees bend forward, elbows backward: known when the armature says which bone is which.
fn bend_hints(a: &Armature) -> Vec<Option<Vec3>> {
    let mut out = vec![None; a.bones.len()];
    let bone = |n: &str| a.humanoid.get(n).and_then(|b| a.bones.get_full(b));
    let head = |n: &str| bone(n).map(|b| b.2.head);
    let (Some(hips), Some(l), Some(r)) = (head("hips"), head("leftUpperLeg").or(head("leftUpperArm")), head("rightUpperLeg").or(head("rightUpperArm"))) else { return out };
    let up = head("head").or(head("chest")).or(head("spine")).map_or(Vec3::Z, |h| h - hips);
    let Some(forward) = (l - r).cross(up).try_normalize() else { return out };
    for (n, dir) in [("leftLowerLeg", forward), ("rightLowerLeg", forward), ("leftLowerArm", -forward), ("rightLowerArm", -forward)] {
        if let Some((i, ..)) = bone(n) {
            out[i] = Some(dir);
        }
    }
    out
}
