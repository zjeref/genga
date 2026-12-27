//! Builds programs for the shader machine. Values are made in any order with [`Builder`]: equal ones
//! are shared, constant ones are computed on the spot (by the machine itself), and what nothing uses
//! never becomes code. [`Builder::finish`] then puts the rest in order and hands out registers.

use genga_kernel::{
    shade::{NoProbe, ShadeInput},
    svm::{self, op},
};
use std::collections::{HashMap, HashSet};

/// One to eight numbers: a constant or (part of) the result of an instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Val {
    /// index of the instruction, or of the first constant
    id: u32,
    off: u8,
    pub width: u8,
    constant: bool,
}
impl Val {
    /// "nothing connected": the shader takes the surface's own normal or tangent
    pub const NONE: Val = Val { id: u32::MAX, off: 0, width: 0, constant: true };
    pub fn is_constant(self) -> bool {
        self.constant
    }
    /// Numbers `off..off + width` of this value.
    pub fn part(self, off: u8, width: u8) -> Val {
        debug_assert!(off + width <= self.width, "part {off}+{width} of {self:?}");
        Val { off: self.off + off, width, ..self }
    }
}

struct Ins {
    op: u32,
    p: u32,
    width: u8,
    /// range in `args`
    args: (u32, u32),
    /// range in `data`
    data: (u32, u32),
}

/// How a program ends.
pub enum Flow {
    End { op: u32, p: u32, args: Vec<Val> },
    /// go to `second` with this probability, else to `first`
    Pick { second_share: Val, first: Box<Flow>, second: Box<Flow> },
}

#[derive(Default)]
pub struct Builder {
    ins: Vec<Ins>,
    args: Vec<Val>,
    data: Vec<u32>,
    constants: Vec<f32>,
    known_constants: HashMap<([u32; 3], u8), u32>,
    known: HashMap<u64, Vec<u32>>,
    /// the Ambient Occlusion node is in use
    pub traces_rays: bool,
}

pub const fn is_pure(o: u32) -> bool {
    !matches!(
        o,
        op::INPUT | op::IMAGE | op::BUMP | op::NORMAL_MAP | op::FRESNEL | op::LAYER_WEIGHT | op::SPACE | op::TANGENT | op::WIREFRAME | op::IMAGE_PROJECT | op::ENVIRONMENT | op::SKY | op::OPENNESS | op::LIGHT | op::PICK
    )
}

impl Builder {
    pub fn constant(&mut self, v: &[f32]) -> Val {
        let width = v.len() as u8;
        if v.len() > 3 {
            let id = self.constants.len() as u32;
            self.constants.extend_from_slice(v);
            return Val { id, off: 0, width, constant: true };
        }
        let mut key = [0; 3];
        for (k, x) in key.iter_mut().zip(v) {
            // -0 and 0 are the same, NaN would poison everything after it
            *k = if x.is_nan() || *x == 0.0 { 0 } else { x.to_bits() };
        }
        let c = &mut self.constants;
        let id = *self.known_constants.entry((key, width)).or_insert_with(|| {
            c.extend(key[..v.len()].iter().map(|k| f32::from_bits(*k)));
            (c.len() - v.len()) as u32
        });
        Val { id, off: 0, width, constant: true }
    }
    pub fn float(&mut self, x: f32) -> Val {
        self.constant(&[x])
    }
    pub fn vec3(&mut self, v: [f32; 3]) -> Val {
        self.constant(&v)
    }
    /// The numbers of a constant.
    pub fn get(&self, v: Val) -> Option<&[f32]> {
        let a = v.id as usize + v.off as usize;
        (v.constant && v != Val::NONE).then(|| &self.constants[a..a + v.width as usize])
    }
    pub fn get1(&self, v: Val) -> Option<f32> {
        self.get(v).filter(|c| c.len() == 1).map(|c| c[0])
    }
    pub fn is(&self, v: Val, x: f32) -> bool {
        self.get(v).is_some_and(|c| c.iter().all(|y| *y == x))
    }

    /// The result of an instruction: `width` numbers.
    pub fn op(&mut self, o: u32, p: u32, width: u8, args: &[Val], data: &[u32]) -> Val {
        if is_pure(o) && args.iter().all(|a| a.constant) {
            return self.fold(o, p, width, args, data);
        }
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (o, p, args, data).hash(&mut h);
        let h = h.finish();
        for i in self.known.get(&h).into_iter().flatten() {
            let n = &self.ins[*i as usize];
            if (n.op, n.p) == (o, p) && self.args_of(n) == args && self.data_of(n) == data {
                return Val { id: *i, off: 0, width: n.width, constant: false };
            }
        }
        let id = self.ins.len() as u32;
        let (a, d) = (self.args.len() as u32, self.data.len() as u32);
        self.args.extend_from_slice(args);
        self.data.extend_from_slice(data);
        self.ins.push(Ins { op: o, p, width, args: (a, self.args.len() as u32), data: (d, self.data.len() as u32) });
        self.known.entry(h).or_default().push(id);
        Val { id, off: 0, width, constant: false }
    }
    fn args_of(&self, n: &Ins) -> &[Val] {
        &self.args[n.args.0 as usize..n.args.1 as usize]
    }
    fn data_of(&self, n: &Ins) -> &[u32] {
        &self.data[n.data.0 as usize..n.data.1 as usize]
    }
    /// Run one instruction right now, so that a folded value is exactly what the device would get.
    fn fold(&mut self, o: u32, p: u32, width: u8, args: &[Val], data: &[u32]) -> Val {
        let mut code = vec![0u32, o | p << 16];
        let mut pool: Vec<u32> = vec![];
        let operands: Vec<u32> = args
            .iter()
            .map(|a| {
                let Some(c) = self.get(*a) else { return svm::NONE };
                let at = pool.len() as u32;
                pool.extend(c.iter().map(|x| x.to_bits()));
                svm::CONST | at | if a.width == 1 { svm::SPLAT } else { 0 }
            })
            .collect();
        push_operands(&mut code, &operands);
        code.extend_from_slice(data);
        for i in 0..width as u32 {
            code.push(op::END_VALUE);
            push_operands(&mut code, &[svm::SPLAT | i]);
        }
        code[0] = code.len() as u32;
        code.extend(pool);
        let p = svm::Programs { code: code.as_ptr(), images: std::ptr::null() };
        let mut out = [0f32; 12];
        unsafe {
            let mut vm = svm::Vm::new(&p, 0, 0.5);
            for x in &mut out[..width as usize] {
                vm.run(&ShadeInput::NEUTRAL, &NoProbe);
                *x = vm.end_value().x;
            }
        }
        self.constant(&out[..width as usize])
    }

    /// A yes-or-no question about the ray?
    pub fn is_ray_bit(&self, v: Val) -> bool {
        !v.constant && v.width == 1 && self.ins[v.id as usize].op == op::INPUT && self.ins[v.id as usize].p >= svm::input::RAY_BIT
    }
    /// Does any value ask for this input?
    pub fn reads(&self, input: u32) -> bool {
        self.ins.iter().any(|n| n.op == op::INPUT && n.p & 63 == input)
    }

    /// What these values are made of: one bit for each input (`svm::input`) and operation (`svm::op`).
    pub fn made_of(&self, values: &[Val]) -> (u64, u64) {
        let (mut inputs, mut ops) = (0, 0);
        let mut seen = vec![false; self.ins.len()];
        let mut open: Vec<Val> = values.to_vec();
        while let Some(v) = open.pop() {
            if v.constant || std::mem::replace(&mut seen[v.id as usize], true) {
                continue;
            }
            let n = &self.ins[v.id as usize];
            ops |= 1 << n.op;
            if n.op == op::INPUT {
                inputs |= 1 << (n.p & 63);
            }
            open.extend_from_slice(self.args_of(n));
        }
        (inputs, ops)
    }

    // ---------------------------------------------------------------- small conveniences
    pub fn math(&mut self, kind: u32, a: Val, b: Val, c: Val) -> Val {
        use svm::maths::m;
        match kind {
            m::MULTIPLY if self.is(a, 1.0) => return b,
            m::MULTIPLY if self.is(b, 1.0) => return a,
            m::MULTIPLY if self.is(a, 0.0) || self.is(b, 0.0) => return self.float(0.0),
            m::ADD if self.is(a, 0.0) => return b,
            m::ADD | m::SUBTRACT if self.is(b, 0.0) => return a,
            _ => {}
        }
        self.op(op::MATH, kind, 1, &[a, b, c], &[])
    }
    pub fn mul(&mut self, a: Val, b: Val) -> Val {
        self.math(svm::maths::m::MULTIPLY, a, b, a)
    }
    pub fn add(&mut self, a: Val, b: Val) -> Val {
        self.math(svm::maths::m::ADD, a, b, a)
    }
    /// 1 - a
    pub fn rest(&mut self, a: Val) -> Val {
        let one = self.float(1.0);
        self.math(svm::maths::m::SUBTRACT, one, a, one)
    }
    pub fn vmath(&mut self, kind: u32, a: Val, b: Val, c: Val) -> Val {
        use svm::maths::vm;
        match kind {
            vm::MULTIPLY if self.is(a, 1.0) && b.width == 3 => return b,
            vm::MULTIPLY if self.is(b, 1.0) && a.width == 3 => return a,
            vm::MULTIPLY if self.is(a, 0.0) || self.is(b, 0.0) => return self.vec3([0.0; 3]),
            vm::ADD if self.is(a, 0.0) && b.width == 3 => return b,
            vm::ADD | vm::SUBTRACT if self.is(b, 0.0) && a.width == 3 => return a,
            _ => {}
        }
        self.op(op::VMATH, kind, 3, &[a, b, c], &[])
    }
    pub fn vmul(&mut self, a: Val, b: Val) -> Val {
        self.vmath(svm::maths::vm::MULTIPLY, a, b, a)
    }
    pub fn vadd(&mut self, a: Val, b: Val) -> Val {
        self.vmath(svm::maths::vm::ADD, a, b, a)
    }

    // ---------------------------------------------------------------- code
    /// Turn the values that `flow` needs into code. `None` when the program is too big for the machine.
    pub fn finish(&self, flow: &Flow) -> Option<Vec<u32>> {
        // sharing every value costs registers; if there are too few, compute some values twice
        [false, true].iter().find_map(|&frugal| self.try_finish(flow, frugal))
    }
    fn try_finish(&self, flow: &Flow, frugal: bool) -> Option<Vec<u32>> {
        let mut e = Emit { b: self, code: vec![0], pool: HashMap::new(), constants: vec![], cost: vec![0; self.ins.len()], frugal, budget: 200_000 };
        for (i, n) in self.ins.iter().enumerate() {
            // registers needed to compute a value when its most demanding operand goes first
            let mut needs: Vec<(u32, u32)> = self.args_of(n).iter().filter(|a| !a.constant).map(|a| (e.cost[a.id as usize], self.ins[a.id as usize].width as u32)).collect();
            needs.sort_by_key(|n| std::cmp::Reverse(n.0));
            let mut held = 0;
            e.cost[i] = needs.iter().fold(n.width as u32, |most, (cost, width)| {
                held += width;
                most.max(held - width + cost).max(held)
            });
        }
        let scope = Scope { place: HashMap::new(), free: (1u128 << svm::REGISTERS) - 1 };
        e.flow(flow, scope)?;
        let at = e.code.len();
        if e.constants.len() >= 0x3ffc || at > 0x00ff_ffff {
            return None;
        }
        e.code[0] = at as u32;
        e.code.extend(e.constants.iter().map(|c| c.to_bits()));
        Some(e.code)
    }
}
fn push_operands(code: &mut Vec<u32>, a: &[u32]) {
    code.extend(a.chunks(2).map(|c| c[0] | c.get(1).copied().unwrap_or(svm::NONE) << 16));
}

/// Registers at one point of a straight piece of code.
#[derive(Clone)]
struct Scope {
    /// instruction -> its first register
    place: HashMap<u32, u8>,
    free: u128,
}
struct Emit<'a> {
    b: &'a Builder,
    code: Vec<u32>,
    pool: HashMap<Vec<u32>, u32>,
    constants: Vec<f32>,
    cost: Vec<u32>,
    frugal: bool,
    /// instructions that may still be written, against explosions
    budget: usize,
}
impl Emit<'_> {
    fn flow(&mut self, f: &Flow, mut s: Scope) -> Option<()> {
        // values the other side of the branch wanted
        let mut wanted = HashMap::new();
        self.uses(f, &mut wanted);
        for i in s.place.keys().copied().filter(|i| !wanted.contains_key(i)).collect::<Vec<_>>() {
            self.release(i, &mut s);
        }
        match f {
            Flow::End { op, p, args } => {
                self.values(args, &HashMap::new(), &mut s)?;
                self.instruction(*op, *p, 0, args, &[], &s)
            }
            Flow::Pick { second_share, first, second } => {
                let mut later = HashMap::new();
                if !self.frugal {
                    self.uses(first, &mut later);
                    self.uses(second, &mut later);
                }
                self.values(&[*second_share], &later, &mut s)?;
                self.instruction(op::PICK, 0, 0, &[*second_share], &[0], &s)?;
                let jump = self.code.len() - 1;
                self.flow(first, s.clone())?;
                self.code[jump] = self.code.len() as u32;
                self.flow(second, s)
            }
        }
    }
    /// Values that both sides of a branch may want stay in their registers.
    fn uses(&self, f: &Flow, out: &mut HashMap<u32, u32>) {
        match f {
            Flow::End { args, .. } => self.reach(args, out),
            Flow::Pick { second_share, first, second } => {
                self.reach(&[*second_share], out);
                self.uses(first, out);
                self.uses(second, out);
            }
        }
    }
    fn reach(&self, args: &[Val], out: &mut HashMap<u32, u32>) {
        let mut todo: Vec<u32> = args.iter().filter(|a| !a.constant).map(|a| a.id).collect();
        while let Some(i) = todo.pop() {
            let n = out.entry(i).or_insert(0);
            *n += 1;
            if *n == 1 {
                todo.extend(self.b.args_of(&self.b.ins[i as usize]).iter().filter(|a| !a.constant).map(|a| a.id));
            }
        }
    }
    /// Compute `args` and everything they depend on. `later`: values to keep for code further down.
    fn values(&mut self, args: &[Val], later: &HashMap<u32, u32>, s: &mut Scope) -> Option<()> {
        let mut roots: Vec<u32> = vec![];
        for a in args.iter().filter(|a| !a.constant) {
            if !roots.contains(&a.id) {
                roots.push(a.id);
            }
        }
        roots.sort_by_key(|r| std::cmp::Reverse(self.cost[*r as usize]));
        // when frugal, every root on its own: what is left over from it is thrown away
        for part in roots.chunks(if self.frugal { 1 } else { usize::MAX }) {
            let (order, mut left) = self.schedule(part, s);
            for r in &roots {
                *left.entry(*r).or_insert(0) += 1;
            }
            self.write(&order, &mut left, later, s)?;
        }
        Some(())
    }
    /// What to compute in which order (depth first, the operand that needs most registers first), and
    /// how often each value is read.
    fn schedule(&self, roots: &[u32], s: &Scope) -> (Vec<u32>, HashMap<u32, u32>) {
        enum Step {
            Visit(u32),
            Emit(u32),
        }
        let (mut order, mut left, mut seen) = (vec![], HashMap::new(), HashSet::new());
        let mut todo: Vec<Step> = roots.iter().rev().map(|r| Step::Visit(*r)).collect();
        while let Some(step) = todo.pop() {
            match step {
                Step::Emit(i) => order.push(i),
                Step::Visit(i) => {
                    if s.place.contains_key(&i) || !seen.insert(i) {
                        continue;
                    }
                    todo.push(Step::Emit(i));
                    let mut need: Vec<u32> = vec![];
                    for a in self.b.args_of(&self.b.ins[i as usize]).iter().filter(|a| !a.constant) {
                        if !need.contains(&a.id) {
                            need.push(a.id);
                            *left.entry(a.id).or_insert(0) += 1;
                        }
                    }
                    // popped last = computed last
                    need.sort_by_key(|n| self.cost[*n as usize]);
                    todo.extend(need.into_iter().map(Step::Visit));
                }
            }
        }
        (order, left)
    }
    fn write(&mut self, order: &[u32], left: &mut HashMap<u32, u32>, later: &HashMap<u32, u32>, s: &mut Scope) -> Option<()> {
        for &i in order {
            let n = &self.b.ins[i as usize];
            let args = self.b.args_of(n);
            // operands are read before the result is written, so their registers can be reused at once
            let before = s.clone();
            let mut done: Vec<u32> = vec![];
            for a in args.iter().filter(|a| !a.constant) {
                if done.contains(&a.id) {
                    continue;
                }
                done.push(a.id);
                if let Some(c) = left.get_mut(&a.id) {
                    *c = c.saturating_sub(1);
                    if *c == 0 && !later.contains_key(&a.id) {
                        self.release(a.id, s);
                    }
                }
            }
            let width = n.width as u32;
            let run = (1u128 << width) - 1;
            let at = (0..=svm::REGISTERS as u32 - width).find(|r| s.free >> r & run == run)?;
            s.free &= !(run << at);
            s.place.insert(i, at as u8);
            self.budget = self.budget.checked_sub(1)?;
            self.instruction(n.op, n.p, at, args, self.b.data_of(n), &before)?;
        }
        Some(())
    }
    fn release(&self, i: u32, s: &mut Scope) {
        if let Some(r) = s.place.remove(&i) {
            s.free |= ((1u128 << self.b.ins[i as usize].width) - 1) << r;
        }
    }
    fn instruction(&mut self, o: u32, p: u32, out: u32, args: &[Val], data: &[u32], s: &Scope) -> Option<()> {
        self.code.push(o | out << 8 | p << 16);
        let mut words = Vec::with_capacity(args.len());
        for a in args {
            if *a == Val::NONE {
                words.push(svm::NONE);
                continue;
            }
            let splat = if a.width == 1 { svm::SPLAT } else { 0 };
            words.push(match self.b.get(*a) {
                Some(c) => {
                    let key: Vec<u32> = c.iter().map(|x| x.to_bits()).collect();
                    let pool = &mut self.constants;
                    let at = *self.pool.entry(key).or_insert_with(|| {
                        // a number that is already there, or three equal ones, need no new room
                        if let Some(i) = pool.windows(c.len()).position(|w| w.iter().zip(c).all(|(a, b)| a.to_bits() == b.to_bits())) {
                            return i as u32;
                        }
                        pool.extend_from_slice(c);
                        (pool.len() - c.len()) as u32
                    });
                    svm::CONST | splat | at & 0x3fff
                }
                None => splat | (*s.place.get(&a.id)? as u32 + a.off as u32),
            });
        }
        push_operands(&mut self.code, &words);
        self.code.extend_from_slice(data);
        Some(())
    }
}

