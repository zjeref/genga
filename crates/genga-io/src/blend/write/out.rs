//! Records and blocks of a .blend file. A record is one structure from `layout.txt`, filled by field name.

use genga_core::*;
use std::{collections::HashMap, sync::OnceLock};

struct Field {
    kind: usize,
    /// as it is declared: `*mat`, `vec[3][3]`
    decl: &'static str,
    at: usize,
    count: usize,
    pointer: bool,
}
struct Struct {
    name: &'static str,
    fields: Vec<(&'static str, Field)>,
    pads: Vec<(usize, String)>,
    size: usize,
    /// with the values that the fields start with
    blank: Vec<u8>,
}
/// The simple types, in the order that Blender expects, with their sizes.
const SIMPLE: [(&str, usize); 14] = [
    ("char", 1), ("uchar", 1), ("short", 2), ("ushort", 2), ("int", 4), ("long", 4), ("ulong", 4), ("float", 4), ("double", 8), ("int64_t", 8), ("uint64_t", 8), ("void", 0), ("int8_t", 1),
    ("raw_data", 0),
];
struct Layout {
    types: Vec<&'static str>,
    structs: Vec<Struct>,
    find: HashMap<&'static str, usize>,
}

fn layout() -> &'static Layout {
    static LAYOUT: OnceLock<Layout> = OnceLock::new();
    LAYOUT.get_or_init(|| {
        let mut rows: Vec<(&str, Vec<(&str, &str, &str)>)> = vec![];
        for line in include_str!("layout.txt").lines().filter(|l| !l.starts_with('#') && !l.is_empty()) {
            let Some(rest) = line.strip_prefix(' ') else {
                rows.push((line, vec![]));
                continue;
            };
            let (kind, names) = rest.split_once(' ').expect("a type and names in layout.txt");
            let fields = &mut rows.last_mut().expect("a structure first").1;
            fields.extend(names.split(' ').map(|n| n.split_once('=').unwrap_or((n, ""))).map(|(d, start)| (kind, d, start)));
        }
        let mut types: Vec<&str> = SIMPLE.iter().map(|t| t.0).collect();
        for (s, fields) in &rows {
            for k in std::iter::once(s).chain(fields.iter().map(|f| &f.0)) {
                if !types.contains(k) {
                    types.push(k);
                }
            }
        }
        let mut out = Layout { types, structs: vec![], find: HashMap::new() };
        // a structure comes after those inside it
        while out.structs.len() < rows.len() {
            let before = out.structs.len();
            for (name, fields) in &rows {
                let ready = |k: &str, d: &str| d.starts_with('*') || SIMPLE.iter().any(|t| t.0 == k) || out.find.contains_key(k);
                if !out.find.contains_key(name) && fields.iter().all(|f| ready(f.0, f.1)) {
                    let s = out.measure(name, fields);
                    out.find.insert(name, out.structs.len());
                    out.structs.push(s);
                }
            }
            assert!(out.structs.len() > before, "layout.txt holds a structure that is not described");
        }
        out
    })
}
impl Layout {
    fn measure(&self, name: &'static str, fields: &[(&'static str, &'static str, &'static str)]) -> Struct {
        let mut s = Struct { name, fields: vec![], pads: vec![], size: 0, blank: vec![] };
        let mut biggest = 1;
        for &(kind, decl, start) in fields {
            let pointer = decl.starts_with('*');
            let simple = SIMPLE.iter().find(|t| t.0 == kind).map(|t| t.1);
            let inner = self.find.get(kind).map(|i| &self.structs[*i]);
            let (size, align) = match (pointer, simple, inner) {
                (true, ..) => (8, 8),
                (_, Some(n), _) => (n, n),
                (_, _, Some(s)) => (s.size, 8),
                _ => unreachable!(),
            };
            pad(&mut s, align);
            biggest = biggest.max(align);
            let mut parts = decl.split('[');
            let plain = parts.next().unwrap().trim_start_matches('*');
            let count = parts.map(|n| n.trim_end_matches(']').parse::<usize>().unwrap()).product();
            let f = Field { kind: self.types.iter().position(|t| *t == kind).unwrap(), decl, at: s.size, count, pointer };
            match inner.filter(|_| !pointer) {
                Some(i) => (0..count).for_each(|_| s.blank.extend(&i.blank)),
                None => s.blank.resize(s.size + size * count, 0),
            }
            s.size += size * count;
            if !start.is_empty() {
                let v = match start {
                    "I" => V::Floats(Mat4::IDENTITY.to_cols_array().iter().map(|v| *v as f64).collect()),
                    _ if kind == "char" && count > 1 => V::Text(start.into()),
                    _ => V::Floats(start.split(',').map(|v| v.parse().unwrap_or_else(|_| panic!("{name}.{decl}={start}"))).collect()),
                };
                store(&mut s.blank, &f, kind, 0, v);
            }
            s.fields.push((plain, f));
        }
        pad(&mut s, 8);
        s
    }
    fn of(&self, kind: &str) -> usize {
        *self.find.get(kind).unwrap_or_else(|| panic!("{kind} is not in layout.txt"))
    }
}
fn pad(s: &mut Struct, align: usize) {
    let n = s.size.next_multiple_of(align) - s.size;
    if n > 0 {
        s.pads.push((s.fields.len(), format!("_pad{}[{n}]", s.pads.len())));
        s.size += n;
        s.blank.resize(s.size, 0);
    }
}

/// A value for a field; it is turned into the type of the field.
pub enum V {
    Floats(Vec<f64>),
    Text(String),
    Pointer(u64),
}
macro_rules! number {
    ($($t:ty)*) => { $(impl From<$t> for V { fn from(v: $t) -> V { V::Floats(vec![v as f64]) } })* };
}
number!(i32 u32 i64 usize f32 f64 i16 u8);
impl From<bool> for V { fn from(v: bool) -> V { V::Floats(vec![v as u8 as f64]) } }
impl From<&str> for V { fn from(v: &str) -> V { V::Text(v.into()) } }
impl From<&String> for V { fn from(v: &String) -> V { V::Text(v.clone()) } }
impl From<&[f32]> for V { fn from(v: &[f32]) -> V { V::Floats(v.iter().map(|v| *v as f64).collect()) } }
impl<const N: usize> From<[f32; N]> for V { fn from(v: [f32; N]) -> V { V::from(&v[..]) } }
impl From<Vec3> for V { fn from(v: Vec3) -> V { V::from(v.to_array()) } }
impl From<Mat3> for V { fn from(v: Mat3) -> V { V::from(v.to_cols_array()) } }
impl From<Mat4> for V { fn from(v: Mat4) -> V { V::from(v.to_cols_array()) } }
/// The address of another record.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct To(pub u64);
impl From<To> for V { fn from(v: To) -> V { V::Pointer(v.0) } }

/// Cuts a text to `most` bytes without breaking a character.
pub fn cut(s: &str, most: usize) -> &str {
    let mut n = s.len().min(most);
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    &s[..n]
}

fn store(bytes: &mut [u8], f: &Field, kind: &str, from: usize, v: V) {
    let size = if f.pointer { 8 } else { SIMPLE[f.kind].1 };
    let out = &mut bytes[f.at + from * size..f.at + f.count * size];
    match v {
        V::Pointer(p) => out[..8].copy_from_slice(&p.to_le_bytes()),
        V::Text(s) => {
            let s = cut(&s, out.len().saturating_sub(1)).as_bytes();
            out.fill(0);
            out[..s.len()].copy_from_slice(s);
        }
        V::Floats(v) => {
            for (o, v) in out.chunks_exact_mut(size).zip(v) {
                match kind {
                    "float" => o.copy_from_slice(&(v as f32).to_le_bytes()),
                    "double" => o.copy_from_slice(&v.to_le_bytes()),
                    // numbers above the sign bit keep their bits
                    _ => o.copy_from_slice(&(v as i64).to_le_bytes()[..size]),
                }
            }
        }
    }
}

/// One structure of the file. It has its address from the start, so that others can point to it.
#[derive(Clone)]
pub struct Rec {
    kind: usize,
    pub address: To,
    bytes: Vec<u8>,
}
impl Rec {
    /// `r.cfra`, `cm[2].curve`, `limit[1]`
    fn find(&self, path: &str) -> Option<(&'static Field, usize, usize)> {
        let all = layout();
        let (mut s, mut base) = (&all.structs[self.kind], 0);
        let mut rest = path;
        loop {
            let (part, more) = rest.split_once('.').map_or((rest, None), |(a, b)| (a, Some(b)));
            let (name, i) = part.split_once('[').map_or((part, 0), |(n, i)| (n, i.trim_end_matches(']').parse().unwrap_or(0)));
            let f = &s.fields.iter().find(|f| f.0 == name)?.1;
            match more {
                None => return (i < f.count).then_some((f, base, i)),
                Some(m) => {
                    s = &all.structs[*all.find.get(all.types[f.kind]).filter(|_| !f.pointer && i < f.count)?];
                    base += f.at + i * s.size;
                    rest = m;
                }
            }
        }
    }
    pub fn has(&self, path: &str) -> bool {
        self.find(path).is_some()
    }
    pub fn set(&mut self, path: &str, v: impl Into<V>) -> &mut Self {
        let (f, base, i) = self.find(path).unwrap_or_else(|| panic!("{}.{path} is not in layout.txt", layout().structs[self.kind].name));
        store(&mut self.bytes[base..], f, layout().types[f.kind], i, v.into());
        self
    }
    /// A whole number as it stands.
    pub fn int(&self, path: &str) -> i64 {
        let (f, base, i) = self.find(path).expect("a field of layout.txt");
        let size = SIMPLE[f.kind].1;
        let b = &self.bytes[base + f.at + i * size..][..size];
        let mut all = [if b[size - 1] & 128 != 0 && !layout().types[f.kind].starts_with('u') { 255 } else { 0 }; 8];
        all[..size].copy_from_slice(b);
        i64::from_le_bytes(all)
    }
    /// Switches bits on or off.
    pub fn bit(&mut self, path: &str, bits: i64, on: bool) -> &mut Self {
        let v = self.int(path);
        self.set(path, if on { v | bits } else { v & !bits })
    }
}

/// The file while it grows.
#[derive(Default)]
pub struct Out {
    body: Vec<u8>,
    /// what belongs to the datablock that is being made; it follows it in the file
    data: Vec<u8>,
    last: u64,
    pub too_big: bool,
}
impl Out {
    pub fn rec(&mut self, kind: &str) -> Rec {
        let k = layout().of(kind);
        Rec { kind: k, address: self.place(), bytes: layout().structs[k].blank.clone() }
    }
    fn place(&mut self) -> To {
        self.last += 16;
        To(0x1000_0000 + self.last)
    }
    fn block(&mut self, code: &[u8; 4], kind: usize, address: To, count: usize, bytes: &[u8]) {
        let len = bytes.len().next_multiple_of(4);
        self.too_big |= len > i32::MAX as usize;
        // addresses of a block must not be used by another one
        self.last += len as u64;
        let b = &mut self.data;
        b.extend(code);
        b.extend((len as i32).to_le_bytes());
        b.extend(address.0.to_le_bytes());
        b.extend((kind as i32).to_le_bytes());
        b.extend((count as i32).to_le_bytes());
        b.extend(bytes);
        b.resize(b.len() + len - bytes.len(), 0);
    }
    pub fn put(&mut self, r: &Rec) -> To {
        self.block(b"DATA", r.kind, r.address, 1, &r.bytes);
        r.address
    }
    /// Several structures of one kind side by side.
    pub fn array(&mut self, all: &[Rec]) -> To {
        let Some(first) = all.first() else { return To(0) };
        let bytes = all.iter().flat_map(|r| &r.bytes).copied().collect::<Vec<_>>();
        self.block(b"DATA", first.kind, first.address, all.len(), &bytes);
        first.address
    }
    /// The same from bytes that are laid out already.
    pub fn rows(&mut self, kind: &str, count: usize, bytes: &[u8]) -> To {
        let a = self.place();
        self.block(b"DATA", layout().of(kind), a, count, bytes);
        a
    }
    pub fn raw(&mut self, bytes: &[u8]) -> To {
        if bytes.is_empty() {
            return To(0);
        }
        let a = self.place();
        self.block(b"DATA", 0, a, 1, bytes);
        a
    }
    pub fn text(&mut self, s: &str) -> To {
        self.raw(&[s.as_bytes(), &[0]].concat())
    }
    pub fn pointers(&mut self, all: &[To]) -> To {
        self.raw(&all.iter().flat_map(|a| a.0.to_le_bytes()).collect::<Vec<_>>())
    }
    /// A chain of structures whose ends are kept in `field` of `owner`.
    pub fn list(&mut self, owner: &mut Rec, field: &str, mut all: Vec<Rec>) {
        let Some(first) = all.first().map(|r| r.address) else { return };
        // the links come first in every structure, and in the head of a modifier
        let head = if all[0].has("modifier.next") { "modifier." } else { "" };
        for i in 0..all.len() {
            let near = |i: Option<usize>| i.and_then(|i| all.get(i)).map_or(To(0), |r| r.address);
            let (next, prev) = (near(Some(i + 1)), near(i.checked_sub(1)));
            all[i].set(&format!("{head}next"), next).set(&format!("{head}prev"), prev);
            self.put(&all[i]);
        }
        owner.set(&format!("{field}.first"), first).set(&format!("{field}.last"), all[all.len() - 1].address);
    }
    /// Sets aside the datablock that is being made, to write another one in between.
    pub fn park(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.data)
    }
    pub fn unpark(&mut self, data: Vec<u8>) {
        self.data = data;
    }
    /// Finishes a datablock; everything written since the last one belongs to it.
    pub fn id(&mut self, code: &[u8; 2], r: &Rec) {
        let data = std::mem::take(&mut self.data);
        self.block(&[code[0], code[1], 0, 0], r.kind, r.address, 1, &r.bytes);
        self.body.append(&mut self.data);
        self.body.extend(data);
    }
    pub fn finish(mut self, global: &Rec) -> Vec<u8> {
        self.data.clear();
        self.block(b"GLOB", global.kind, global.address, 1, &global.bytes);
        let head = std::mem::take(&mut self.data);
        let map = structures();
        self.block(b"DNA1", 0, To(8), 1, &map);
        self.block(b"ENDB", 0, To(0), 0, &[]);
        [&b"BLENDER-v402"[..], &head, &self.body, &self.data].concat()
    }
}

/// The description of all structures, which makes the file readable for every later Blender.
fn structures() -> Vec<u8> {
    let all = layout();
    let mut names: Vec<&str> = vec![];
    let mut number: HashMap<&str, usize> = HashMap::new();
    let mut of = |n: &'static str, names: &mut Vec<&'static str>| *number.entry(n).or_insert_with(|| { names.push(n); names.len() - 1 });
    let mut rows = vec![];
    for s in &all.structs {
        let mut fields = vec![];
        let mut pads = s.pads.iter().peekable();
        for i in 0..=s.fields.len() {
            while let Some((_, n)) = pads.next_if(|p| p.0 == i) {
                fields.push((0, of(n, &mut names)));
            }
            if let Some((_, f)) = s.fields.get(i) {
                fields.push((f.kind, of(f.decl, &mut names)));
            }
        }
        rows.push((all.types.iter().position(|t| *t == s.name).unwrap(), fields));
    }
    let mut b: Vec<u8> = b"SDNA".to_vec();
    let strings = |b: &mut Vec<u8>, tag: &[u8; 4], all: &[&str]| {
        b.extend(tag);
        b.extend((all.len() as i32).to_le_bytes());
        all.iter().for_each(|n| b.extend(n.bytes().chain([0])));
        b.resize(b.len().next_multiple_of(4), 0);
    };
    strings(&mut b, b"NAME", &names);
    strings(&mut b, b"TYPE", &all.types);
    b.extend(b"TLEN");
    for t in &all.types {
        let size = SIMPLE.iter().find(|s| s.0 == *t).map(|s| s.1).or_else(|| all.find.get(t).map(|i| all.structs[*i].size)).unwrap_or(0);
        b.extend((size as i16).to_le_bytes());
    }
    b.resize(b.len().next_multiple_of(4), 0);
    b.extend(b"STRC");
    b.extend((rows.len() as i32).to_le_bytes());
    for (kind, fields) in rows {
        b.extend((kind as i16).to_le_bytes());
        b.extend((fields.len() as i16).to_le_bytes());
        for (k, n) in fields {
            b.extend((k as i16).to_le_bytes());
            b.extend((n as i16).to_le_bytes());
        }
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_hold_what_is_put_in() {
        let mut o = Out::default();
        let mut r = o.rec("Scene");
        r.set("r.cfra", 12).set("r.mblur_shutter_curve.cm[2].curve", To(77)).set("id.name", "SCA very long name ".repeat(9).as_str());
        assert_eq!((r.int("r.cfra"), r.int("r.sfra"), r.int("r.mode")), (12, 1, 1));
        assert_eq!(r.bit("r.mode", 16384, true).int("r.mode"), 16385);
        assert!(!r.has("r.nothing") && r.has("cursor.location"));
        let c = o.rec("Object");
        assert_eq!((c.int("col_mask"), c.int("base_flag")), (-1, 214));
        assert!(layout().structs.iter().all(|s| s.size == s.blank.len() && s.size % 8 == 0 && s.size < 32768));
        assert_eq!(cut("zwölf", 3), "zw");
    }
}
