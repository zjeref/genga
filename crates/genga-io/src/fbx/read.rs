//! The container of FBX files: a tree of named records with properties, binary or text.

use crate::*;
use std::borrow::Cow;
use std::io::Read;
use std::ops::Range;

#[derive(Clone, Debug)]
pub enum Prop {
    Int(i64),
    Float(f64),
    /// text as bytes: names may be in any encoding
    Text(Vec<u8>),
    /// an array still in the file: type letter, count, packed?, place
    Packed(u8, usize, bool, Range<usize>),
}
#[derive(Clone, Debug, Default)]
pub struct Record {
    pub name: String,
    pub props: Vec<Prop>,
    pub children: Vec<Record>,
}
pub struct Tree {
    pub root: Record,
    pub version: u32,
    pub bytes: Vec<u8>,
    big: bool,
}
impl Record {
    pub fn child(&self, name: &str) -> Option<&Record> {
        self.children.iter().find(|c| c.name == name)
    }
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Record> {
        self.children.iter().filter(move |c| c.name == name)
    }
    pub fn int(&self, i: usize) -> Option<i64> {
        match self.props.get(i)? {
            Prop::Int(v) => Some(*v),
            Prop::Float(v) => Some(*v as i64),
            _ => None,
        }
    }
    pub fn float(&self, i: usize) -> Option<f64> {
        match self.props.get(i)? {
            Prop::Int(v) => Some(*v as f64),
            Prop::Float(v) => Some(*v),
            _ => None,
        }
    }
    pub fn raw(&self, i: usize) -> Option<&[u8]> {
        match self.props.get(i)? {
            Prop::Text(t) => Some(t),
            _ => None,
        }
    }
    pub fn text(&self, i: usize) -> Cow<'_, str> {
        self.raw(i).map_or(Cow::Borrowed(""), String::from_utf8_lossy)
    }
    /// First property of a child, as text.
    pub fn child_text(&self, name: &str) -> Cow<'_, str> {
        self.child(name).map_or(Cow::Borrowed(""), |c| c.text(0))
    }
}

const DEEPEST: usize = 64;
/// More numbers than this in one array are a damaged file.
const LONGEST: usize = 1 << 29;

pub fn open(path: &Path) -> Result<Tree> {
    parse(read_file(path)?)
}
pub fn parse(bytes: Vec<u8>) -> Result<Tree> {
    let bad = |what: &str| Error::invalid(format!("not a readable FBX file: {what}"));
    if let Some(rest) = bytes.strip_prefix(b"Kaydara FBX Binary  \0") {
        // 0x1a, then 1 when numbers are big-endian, then the version
        let big = rest.get(1) == Some(&1);
        let v: [u8; 4] = bytes.get(23..27).ok_or_else(|| bad("it ends in the header"))?.try_into().unwrap();
        let version = if big { u32::from_be_bytes(v) } else { u32::from_le_bytes(v) };
        let mut t = Tree { root: Record::default(), version, bytes, big };
        let mut at = 27;
        while let Some(r) = t.record(&mut at, 0)? {
            t.root.children.push(r);
        }
        return Ok(t);
    }
    let head = &bytes[..bytes.len().min(4096)];
    if head.contains(&0) || !(head.windows(9).any(|w| w.eq_ignore_ascii_case(b"FBXHeader")) || head.windows(4).any(|w| w == b"; FB")) {
        return Err(bad("the first bytes are something else"));
    }
    let root = Text { b: &bytes, at: 0 }.records(0)?;
    let version = root.child("FBXHeaderExtension").and_then(|h| h.child("FBXVersion")).and_then(|v| v.int(0)).unwrap_or(0) as u32;
    Ok(Tree { root, version, bytes, big: false })
}

impl Tree {
    fn get<const N: usize>(&self, at: usize) -> Result<[u8; N]> {
        let end = at.checked_add(N).ok_or_else(cut)?;
        let mut b: [u8; N] = self.bytes.get(at..end).ok_or_else(cut)?.try_into().unwrap();
        if self.big {
            b.reverse();
        }
        Ok(b)
    }
    fn record(&self, at: &mut usize, depth: usize) -> Result<Option<Record>> {
        let start = *at;
        if start >= self.bytes.len() {
            return Ok(None);
        }
        let wide = self.version >= 7500;
        let mut word = || -> Result<usize> {
            let v = if wide { u64::from_le_bytes(self.get(*at)?) as usize } else { u32::from_le_bytes(self.get(*at)?) as usize };
            *at += if wide { 8 } else { 4 };
            Ok(v)
        };
        let (end, count, length) = (word()?, word()?, word()?);
        let name = self.bytes.get(*at).copied().ok_or_else(cut)? as usize;
        *at += 1;
        if end == 0 {
            return Ok(None);
        }
        if end <= start || end > self.bytes.len() || depth > DEEPEST {
            return Err(cut());
        }
        let label = self.bytes.get(*at..*at + name).ok_or_else(cut)?;
        *at += name;
        let mut r = Record { name: String::from_utf8_lossy(label).into_owned(), ..Default::default() };
        let props_end = at.checked_add(length).filter(|e| *e <= end).ok_or_else(cut)?;
        for _ in 0..count.min(length) {
            r.props.push(self.prop(at, props_end)?);
        }
        *at = props_end;
        while *at < end {
            match self.record(at, depth + 1)? {
                Some(c) => r.children.push(c),
                None => break,
            }
        }
        *at = end;
        Ok(Some(r))
    }
    fn prop(&self, at: &mut usize, end: usize) -> Result<Prop> {
        let kind = *self.bytes.get(*at).ok_or_else(cut)?;
        *at += 1;
        let mut take = |n: usize| {
            let a = *at;
            *at = a.checked_add(n).filter(|e| *e <= end).ok_or_else(cut)?;
            Ok::<usize, Error>(a)
        };
        Ok(match kind {
            b'C' | b'B' | b'Z' => Prop::Int(self.bytes[take(1)?] as i8 as i64),
            b'Y' => Prop::Int(i16::from_le_bytes(self.get(take(2)?)?) as i64),
            b'I' => Prop::Int(i32::from_le_bytes(self.get(take(4)?)?) as i64),
            b'L' => Prop::Int(i64::from_le_bytes(self.get(take(8)?)?)),
            b'F' => Prop::Float(f32::from_le_bytes(self.get(take(4)?)?) as f64),
            b'D' => Prop::Float(f64::from_le_bytes(self.get(take(8)?)?)),
            b'S' | b'R' => {
                let n = u32::from_le_bytes(self.get(take(4)?)?) as usize;
                let a = take(n)?;
                Prop::Text(self.bytes[a..a + n].to_vec())
            }
            b'f' | b'd' | b'l' | b'i' | b'b' | b'c' => {
                let a = take(12)?;
                let word = |k: usize| self.get(a + k * 4).map(u32::from_le_bytes);
                let (n, packed, size) = (word(0)? as usize, word(1)? == 1, word(2)? as usize);
                let size = if packed { size } else { n.checked_mul(width(kind)).ok_or_else(cut)? };
                let a = take(size)?;
                if n > LONGEST {
                    return Err(cut());
                }
                Prop::Packed(kind, n, packed, a..a + size)
            }
            _ => return Err(cut()),
        })
    }
    fn unpack(&self, p: &Prop) -> Result<Option<(u8, Vec<u8>)>> {
        let Prop::Packed(kind, n, packed, at) = p else { return Ok(None) };
        let raw = &self.bytes[at.clone()];
        let want = n * width(*kind);
        if !packed {
            return Ok(Some((*kind, raw[..want.min(raw.len())].to_vec())));
        }
        // the packed size limits what a damaged count can ask for
        let mut out = Vec::with_capacity(want.min(raw.len().saturating_mul(1100)));
        flate2::read::ZlibDecoder::new(raw).take(want as u64).read_to_end(&mut out).map_err(|_| Error::invalid("a packed list of numbers in the FBX file is damaged"))?;
        if out.len() < want {
            return Err(Error::invalid("a list of numbers in the FBX file is shorter than it says"));
        }
        Ok(Some((*kind, out)))
    }
    fn numbers<T: Copy>(&self, r: Option<&Record>, from_int: fn(i64) -> T, from_float: fn(f64) -> T) -> Result<Vec<T>> {
        let Some(r) = r else { return Ok(vec![]) };
        // text files, version 6 style: all numbers are properties of the record itself; version 7: a child "a"
        let r = r.child("a").filter(|_| r.props.len() <= 1).unwrap_or(r);
        if let Some((kind, b)) = r.props.first().map(|p| self.unpack(p)).transpose()?.flatten() {
            let big = self.big;
            fn conv<const N: usize, T>(b: &[u8], big: bool, f: impl Fn([u8; N]) -> T) -> Vec<T> {
                b.chunks_exact(N).map(|c| {
                    let mut c: [u8; N] = c.try_into().unwrap();
                    if big {
                        c.reverse();
                    }
                    f(c)
                }).collect()
            }
            return Ok(match kind {
                b'f' => conv(&b, big, |c| from_float(f32::from_le_bytes(c) as f64)),
                b'd' => conv(&b, big, |c| from_float(f64::from_le_bytes(c))),
                b'l' => conv(&b, big, |c| from_int(i64::from_le_bytes(c))),
                b'i' => conv(&b, big, |c| from_int(i32::from_le_bytes(c) as i64)),
                _ => conv(&b, big, |c: [u8; 1]| from_int(c[0] as i64)),
            });
        }
        let mut out = vec![];
        for p in &r.props {
            match p {
                Prop::Int(v) => out.push(from_int(*v)),
                Prop::Float(v) => out.push(from_float(*v)),
                _ => {}
            }
        }
        Ok(out)
    }
    pub fn floats(&self, r: Option<&Record>) -> Result<Vec<f32>> {
        self.numbers(r, |v| v as f32, |v| v as f32)
    }
    /// Text files write some floats as whole numbers with the same bits.
    pub fn bits(&self, r: Option<&Record>) -> Result<Vec<f32>> {
        self.numbers(r, |v| f32::from_bits(v as u32), |v| v as f32)
    }
    pub fn doubles(&self, r: Option<&Record>) -> Result<Vec<f64>> {
        self.numbers(r, |v| v as f64, |v| v)
    }
    pub fn ints(&self, r: Option<&Record>) -> Result<Vec<i32>> {
        self.numbers(r, |v| v as i32, |v| v as i32)
    }
    pub fn longs(&self, r: Option<&Record>) -> Result<Vec<i64>> {
        self.numbers(r, |v| v, |v| v as i64)
    }
}
fn width(kind: u8) -> usize {
    match kind {
        b'd' | b'l' => 8,
        b'f' | b'i' => 4,
        _ => 1,
    }
}
fn cut() -> Error {
    Error::invalid("the FBX file is damaged or not complete")
}

/// `Name: value, "text", *3 { a: 1,2,3 } { children }`, one record per line, `;` starts a remark.
struct Text<'a> {
    b: &'a [u8],
    at: usize,
}
impl Text<'_> {
    fn skip(&mut self, lines: bool) {
        while let Some(c) = self.b.get(self.at) {
            match c {
                b';' => self.at += self.b[self.at..].iter().position(|c| *c == b'\n').unwrap_or(self.b.len() - self.at),
                b'\n' if !lines => break,
                c if c.is_ascii_whitespace() => self.at += 1,
                _ => break,
            }
        }
    }
    fn records(&mut self, depth: usize) -> Result<Record> {
        let mut out = Record::default();
        if depth > DEEPEST {
            return Err(cut());
        }
        loop {
            self.skip(true);
            match self.b.get(self.at) {
                None => return Ok(out),
                Some(b'}') => {
                    self.at += 1;
                    return Ok(out);
                }
                _ => {}
            }
            let rest = &self.b[self.at..];
            let n = rest.iter().position(|c| *c == b':' || *c == b'\n').ok_or_else(cut)?;
            if rest[n] == b'\n' {
                self.at += n;
                continue;
            }
            let mut r = Record { name: text::name(&rest[..n]), ..Default::default() };
            self.at += n + 1;
            loop {
                self.skip(false);
                match self.b.get(self.at) {
                    None | Some(b'\n' | b'}') => break,
                    Some(b',') => {
                        self.at += 1;
                        // a list goes on in the next line
                        self.skip(true);
                    }
                    Some(b'{') => {
                        self.at += 1;
                        let inner = self.records(depth + 1)?;
                        // `*3 { a: ... }`
                        r.children = inner.children;
                        break;
                    }
                    Some(b'"') => {
                        let rest = &self.b[self.at + 1..];
                        let n = rest.iter().position(|c| *c == b'"').ok_or_else(cut)?;
                        let mut t = rest[..n].to_vec();
                        if t.windows(6).any(|w| w == b"&quot;") {
                            t = String::from_utf8_lossy(&t).replace("&quot;", "\"").into_bytes();
                        }
                        r.props.push(Prop::Text(t));
                        self.at += n + 2;
                    }
                    Some(b'*') => {
                        // the count of a list; its numbers follow in braces
                        let n = self.b[self.at..].iter().position(|c| matches!(c, b'{' | b'\n')).ok_or_else(cut)?;
                        self.at += n;
                    }
                    _ => {
                        let rest = &self.b[self.at..];
                        let n = rest.iter().position(|c| c.is_ascii_whitespace() || matches!(c, b',' | b'{' | b'}')).unwrap_or(rest.len()).max(1);
                        let w = &rest[..n];
                        self.at += n;
                        let number = text::i64_of(w).map(Prop::Int).or_else(|| std::str::from_utf8(w).ok()?.parse().ok().map(Prop::Float));
                        r.props.push(number.unwrap_or_else(|| Prop::Text(w.to_vec())));
                    }
                }
            }
            out.children.push(r);
        }
    }
}
