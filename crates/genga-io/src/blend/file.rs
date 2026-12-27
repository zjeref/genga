//! The container of a .blend file: blocks of memory, and the description of every struct ("DNA") that
//! the program which wrote the file put at its end. All fields are found by name through it.

use genga_core::*;
use rayon::prelude::*;
use std::{borrow::Cow, collections::HashMap, io::Read, ops::Range};

pub struct File {
    bytes: Vec<u8>,
    pub blocks: Vec<Block>,
    /// (address in the memory of the program that wrote it, block), sorted
    places: Vec<(u64, u32)>,
    dna: Dna,
    /// 293, 403, 503
    pub version: u32,
    wide: bool,
}
pub struct Block {
    pub code: [u8; 4],
    pub address: u64,
    pub count: usize,
    /// the datablock it belongs to; addresses are only unique among the blocks of one datablock
    owner: u32,
    kind: u32,
    data: Range<usize>,
}
struct Dna {
    structs: Vec<Struct>,
    by_name: HashMap<String, usize>,
}
struct Struct {
    name: String,
    size: usize,
    fields: HashMap<String, Field>,
    order: Vec<String>,
}
#[derive(Clone, Copy)]
struct Field {
    offset: usize,
    kind: Kind,
    /// how many in an array, all dimensions together
    count: usize,
    /// bytes of one
    size: usize,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Pointer,
    Char,
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
    F32,
    F64,
    Struct(usize),
    Unknown,
}

fn cut() -> Error {
    Error::invalid("the .blend file is damaged or not complete")
}

/// Larger files are refused: they would not leave memory for anything else.
pub const MOST: usize = 4 << 30;

fn too_big() -> Error {
    Error::invalid(format!("the .blend file is damaged, or larger than {} GB when unpacked, which Genga does not open", MOST >> 30))
}
/// What so many packed bytes may grow to. Real files grow 2 to 20 times.
fn allowed(packed: usize) -> usize {
    packed.saturating_mul(300).clamp(64 << 20, MOST)
}
/// Reads the bytes and unpacks them: plain, gzip (up to 2.93) and Zstandard (3.0 and newer).
fn unpacked(bytes: Vec<u8>) -> Result<Vec<u8>> {
    let limit = allowed(bytes.len());
    if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut out = vec![];
        // a file that is cut off still gives what was there
        flate2::read::MultiGzDecoder::new(&bytes[..]).take(limit as u64 + 1).read_to_end(&mut out).ok();
        return if out.len() > limit { Err(too_big()) } else { Ok(out) };
    }
    if !bytes.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        return Ok(bytes);
    }
    // many frames with a table at the end that says where each of them is
    if let Some(frames) = table(&bytes) {
        let total = frames.iter().fold(0usize, |a, f| a.saturating_add(f.1));
        if total > limit {
            return Err(too_big());
        }
        let mut out = vec![0; total];
        let mut rest = &mut out[..];
        let mut parts = Vec::with_capacity(frames.len());
        for (r, n) in frames {
            let (mine, more) = rest.split_at_mut(n);
            parts.push((&bytes[r], mine));
            rest = more;
        }
        parts.into_par_iter().try_for_each(|(b, out)| {
            let mut b = b;
            ruzstd::decoding::StreamingDecoder::new(&mut b).map_err(|_| cut())?.read_exact(out).map_err(|_| cut())
        })?;
        return Ok(out);
    }
    let (mut out, mut rest) = (vec![], &bytes[..]);
    while rest.len() > 4 {
        // frames that only carry notes
        if rest[1..4] == [0x2a, 0x4d, 0x18] && rest[0] >> 4 == 5 {
            let n = u32::from_le_bytes(rest.get(4..8).ok_or_else(cut)?.try_into().unwrap()) as usize;
            rest = rest.get(8 + n..).unwrap_or(&[]);
            continue;
        }
        let left = limit - out.len();
        ruzstd::decoding::StreamingDecoder::new(&mut rest).map_err(|_| cut())?.take(left as u64 + 1).read_to_end(&mut out).map_err(|_| cut())?;
        if out.len() > limit {
            return Err(too_big());
        }
    }
    Ok(out)
}
fn table(b: &[u8]) -> Option<Vec<(Range<usize>, usize)>> {
    let word = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize);
    let end = b.len().checked_sub(9)?;
    if word(end + 5)? != 0x8F92_EAB1 {
        return None;
    }
    let (n, each) = (word(end)?, if b[end + 4] & 0x80 != 0 { 12 } else { 8 });
    let start = end.checked_sub(n.checked_mul(each)?)?;
    let (mut at, mut out) = (0usize, Vec::with_capacity(n));
    for i in 0..n {
        let (packed, plain) = (word(start + i * each)?, word(start + i * each + 4)?);
        let r = at..at.checked_add(packed)?;
        if r.end > start || plain > packed.saturating_mul(100_000) {
            return None;
        }
        at = r.end;
        out.push((r, plain));
    }
    Some(out)
}

impl File {
    pub fn parse(bytes: Vec<u8>) -> Result<File> {
        let bytes = unpacked(bytes)?;
        if !bytes.starts_with(b"BLENDER") || bytes.len() < 17 {
            return Err(Error::invalid("this is not a .blend file"));
        }
        let number = |r: Range<usize>| std::str::from_utf8(&bytes[r]).ok().and_then(|t| t.parse::<u32>().ok()).ok_or_else(cut);
        // BLENDER-v300: pointers of 8 bytes ('_': 4), little end first ('V': big), version
        // BLENDER17-01v0503: size of this header, format, version
        let (version, wide, big, start, modern) = match bytes[7] {
            b'-' | b'_' => (number(9..12)?, bytes[7] == b'-', bytes[8] == b'V', 12, false),
            _ => {
                let format = number(10..12)?;
                if format != 1 {
                    return Err(Error::unsupported(format!("this .blend file has the newer format {format}; save it with an older Blender, or export glTF")));
                }
                (number(13..17)?, true, bytes[12] == b'V', number(7..9)? as usize, true)
            }
        };
        if big {
            return Err(Error::unsupported("this .blend file was written by an old PowerPC machine; open and save it with Blender 2.8 to 4.5 first"));
        }
        let mut blocks: Vec<Block> = vec![];
        let mut owner = 0;
        let (mut at, mut dna) = (start, None);
        let u32_at = |i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
        let u64_at = |i: usize| u64::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
        let head = if modern { 32 } else if wide { 24 } else { 20 };
        while at + head <= bytes.len() {
            let code: [u8; 4] = bytes[at..at + 4].try_into().unwrap();
            let (kind, address, size, count) = if modern {
                (u32_at(at + 4), u64_at(at + 8), u64_at(at + 16), u64_at(at + 24))
            } else if wide {
                (u32_at(at + 16), u64_at(at + 8), u32_at(at + 4) as u64, u32_at(at + 20) as u64)
            } else {
                (u32_at(at + 12), u32_at(at + 8) as u64, u32_at(at + 4) as u64, u32_at(at + 16) as u64)
            };
            at += head;
            if &code == b"ENDB" {
                break;
            }
            let end = usize::try_from(size).ok().and_then(|s| at.checked_add(s)).filter(|e| *e <= bytes.len()).ok_or_else(cut)?;
            if &code == b"DNA1" {
                dna = Some(at..end);
            }
            if &code != b"DATA" {
                owner = blocks.len() as u32;
            }
            blocks.push(Block { code, address, count: count as usize, owner, kind, data: at..end });
            at = end;
        }
        let dna = Dna::parse(&bytes[dna.ok_or_else(cut)?], if wide { 8 } else { 4 })?;
        let mut places: Vec<(u64, u32)> = blocks.iter().enumerate().filter(|(_, b)| b.address != 0).map(|(i, b)| (b.address, i as u32)).collect();
        places.par_sort_unstable();
        Ok(File { bytes, blocks, places, dna, version, wide })
    }
    /// What a pointer in the datablock `owner` leads to: its own data, or another datablock.
    fn at_address(&self, address: u64, owner: u32) -> Option<&Block> {
        let i = self.places.partition_point(|p| p.0 < address);
        let all = || self.places[i..].iter().take_while(|p| p.0 == address && address != 0).map(|p| &self.blocks[p.1 as usize]);
        all().find(|b| &b.code == b"DATA" && b.owner == owner).or_else(|| all().find(|b| &b.code != b"DATA"))
    }
    /// Bytes in the file, unpacked: more things than this cannot be in it.
    pub fn size(&self) -> usize {
        self.bytes.len()
    }
    pub fn raw(&self, b: &Block) -> &[u8] {
        &self.bytes[b.data.clone()]
    }
    /// The first struct in a block.
    pub fn open(&self, b: &Block) -> Option<At<'_>> {
        self.each(b).next()
    }
    /// All structs in a block, as the file describes them.
    pub fn each(&self, b: &Block) -> impl Iterator<Item = At<'_>> + use<'_> {
        let owner = b.owner;
        let kind = b.kind as usize;
        let size = self.dna.structs.get(kind).map_or(0, |s| s.size).max(1);
        self.raw(b).chunks_exact(size).take(b.count).map(move |data| At { file: self, owner, kind, data })
    }
    fn rows(&self, address: u64, owner: u32, kind: &str) -> Option<Rows<'_>> {
        let kind = *self.dna.by_name.get(kind)?;
        let b = self.at_address(address, owner)?;
        Some(Rows { file: self, owner, kind, data: self.raw(b), size: self.dna.structs[kind].size.max(1) })
    }
    /// The datablock at an address: its two-letter code and the struct.
    pub fn datablock(&self, address: u64) -> Option<([u8; 2], At<'_>)> {
        let b = self.at_address(address, u32::MAX).filter(|b| b.code[2..] == [0, 0])?;
        Some(([b.code[0], b.code[1]], self.open(b)?))
    }
    /// The same with a known struct, for blocks that say nothing about it.
    fn each_as(&self, b: &Block, name: &str) -> Vec<At<'_>> {
        let Some(kind) = self.dna.by_name.get(name).copied() else { return vec![] };
        self.raw(b).chunks_exact(self.dna.structs[kind].size.max(1)).take(MANY).map(|data| At { file: self, owner: b.owner, kind, data }).collect()
    }
    /// The unpacked bytes, and where every whole number of the file is in them: for tests that damage it.
    pub fn whole_numbers(&self) -> (&[u8], Vec<(String, Range<usize>)>) {
        let mut out = vec![];
        for b in &self.blocks {
            let Some(s) = self.dna.structs.get(b.kind as usize).filter(|s| s.size <= b.data.len()) else { continue };
            let mut open = vec![(s, String::new(), b.data.start)];
            while let Some((s, path, at)) = open.pop() {
                for name in &s.order {
                    let f = s.fields[name];
                    match f.kind {
                        Kind::Struct(k) => open.push((&self.dna.structs[k], format!("{path}{name}."), at + f.offset)),
                        Kind::I16 | Kind::I32 | Kind::Char | Kind::I64 => out.push((format!("{}.{path}{name}", s.name), at + f.offset..at + f.offset + f.size)),
                        _ => {}
                    }
                }
            }
        }
        (&self.bytes, out)
    }
    /// For looking at files by hand.
    pub fn describe(&self, name: &str) -> String {
        let Some(s) = self.dna.by_name.get(name).map(|k| &self.dna.structs[*k]) else { return format!("no struct {name}") };
        s.order.iter().map(|f| {
            let d = s.fields[f];
            let kind = match d.kind {
                Kind::Struct(k) => self.dna.structs[k].name.clone(),
                k => format!("{k:?}"),
            };
            format!("{f}:{kind}{}", if d.count == 1 { String::new() } else { format!("[{}]", d.count) })
        }).collect::<Vec<_>>().join(" ")
    }
}

impl Dna {
    fn parse(b: &[u8], pointer: usize) -> Result<Dna> {
        let mut at = 4;
        let u16_at = |i: usize| b.get(i..i + 2).map(|b| u16::from_le_bytes(b.try_into().unwrap()) as usize).ok_or_else(cut);
        let tag = |at: &mut usize, name: &[u8]| -> Result<usize> {
            *at = at.next_multiple_of(4);
            if b.get(*at..*at + 4) != Some(name) {
                return Err(cut());
            }
            *at += 4;
            if name == b"TLEN" {
                return Ok(0);
            }
            let n = b.get(*at..*at + 4).ok_or_else(cut)?;
            *at += 4;
            Ok(u32::from_le_bytes(n.try_into().unwrap()) as usize)
        };
        let words = |at: &mut usize, n: usize| -> Result<Vec<String>> {
            let mut out = Vec::with_capacity(n.min(b.len()));
            for _ in 0..n {
                let rest = b.get(*at..).ok_or_else(cut)?;
                let end = rest.iter().position(|c| *c == 0).ok_or_else(cut)?;
                out.push(String::from_utf8_lossy(&rest[..end]).into_owned());
                *at += end + 1;
            }
            Ok(out)
        };
        if b.get(..4) != Some(b"SDNA") {
            return Err(cut());
        }
        let n = tag(&mut at, b"NAME")?;
        let names = words(&mut at, n)?;
        let n = tag(&mut at, b"TYPE")?;
        let types = words(&mut at, n)?;
        tag(&mut at, b"TLEN")?;
        let sizes = (0..n).map(|i| u16_at(at + i * 2)).collect::<Result<Vec<_>>>()?;
        at += n * 2;
        let n = tag(&mut at, b"STRC")?;
        let mut raw = Vec::with_capacity(n.min(b.len()));
        for _ in 0..n {
            let (kind, fields) = (u16_at(at)?, u16_at(at + 2)?);
            at += 4;
            let list = (0..fields).map(|i| Ok((u16_at(at + i * 4)?, u16_at(at + i * 4 + 2)?))).collect::<Result<Vec<_>>>()?;
            at += fields * 4;
            raw.push((kind, list));
        }
        let of_type: HashMap<usize, usize> = raw.iter().enumerate().map(|(i, r)| (r.0, i)).collect();
        let mut structs = Vec::with_capacity(raw.len());
        for (kind, list) in &raw {
            let (mut fields, mut order, mut offset) = (HashMap::with_capacity(list.len()), vec![], 0);
            for (t, name) in list {
                let (t, name) = (*t, names.get(*name).ok_or_else(cut)?);
                let is_pointer = name.starts_with('*') || name.starts_with('(');
                let size = if is_pointer { pointer } else { *sizes.get(t).ok_or_else(cut)? };
                let count = name.split('[').skip(1).filter_map(|d| d.trim_end_matches(']').parse::<usize>().ok()).fold(1usize, |a, d| a.saturating_mul(d));
                let kind = match types[t].as_str() {
                    _ if is_pointer => Kind::Pointer,
                    "char" => Kind::Char,
                    "int8_t" => Kind::I8,
                    "uchar" | "uint8_t" | "bool" => Kind::U8,
                    "short" => Kind::I16,
                    "ushort" => Kind::U16,
                    "int" => Kind::I32,
                    "uint" | "uint32_t" => Kind::U32,
                    "int64_t" | "long" => Kind::I64,
                    "uint64_t" | "ulong" => Kind::U64,
                    "float" => Kind::F32,
                    "double" => Kind::F64,
                    _ => of_type.get(&t).map_or(Kind::Unknown, |k| Kind::Struct(*k)),
                };
                let plain = name.trim_start_matches(['*', '(']).split(['[', ')']).next().unwrap_or("").to_string();
                fields.insert(plain.clone(), Field { offset, kind, count, size });
                order.push(plain);
                offset = offset.saturating_add(count.saturating_mul(size));
            }
            structs.push(Struct { name: types.get(*kind).ok_or_else(cut)?.clone(), size: *sizes.get(*kind).ok_or_else(cut)?, fields, order });
        }
        let by_name = structs.iter().enumerate().map(|(i, s)| (s.name.clone(), i)).collect();
        Ok(Dna { structs, by_name })
    }
}

/// An array of structs, read one column at a time.
pub struct Rows<'a> {
    file: &'a File,
    owner: u32,
    kind: usize,
    data: &'a [u8],
    size: usize,
}
impl<'a> Rows<'a> {
    /// Only the first `n` rows.
    pub fn first(mut self, n: usize) -> Self {
        self.data = &self.data[..self.data.len().min(n.saturating_mul(self.size))];
        self
    }
    pub fn len(&self) -> usize {
        self.data.len() / self.size
    }
    /// The first `N` numbers of a field in every row; 0 where the field does not exist.
    pub fn floats<const N: usize>(&self, name: &str) -> Vec<[f32; N]> {
        match self.file.dna.structs[self.kind].fields.get(name) {
            Some(f) if f.count >= N => self.data.par_chunks_exact(self.size).map(|r| std::array::from_fn(|i| r.get(f.offset + i * f.size..f.offset + (i + 1) * f.size).map_or(0.0, |b| number(f.kind, b) as f32))).collect(),
            _ => vec![[0.0; N]; self.len()],
        }
    }
    pub fn ints(&self, name: &str) -> Vec<i32> {
        match self.file.dna.structs[self.kind].fields.get(name) {
            Some(f) => self.data.par_chunks_exact(self.size).map(|r| r.get(f.offset..f.offset + f.size).map_or(0, |b| number(f.kind, b) as i32)).collect(),
            _ => vec![0; self.len()],
        }
    }
    pub fn row(&self, i: usize) -> Option<At<'a>> {
        Some(At { file: self.file, owner: self.owner, kind: self.kind, data: self.data.get(i * self.size..(i + 1) * self.size)? })
    }
}

/// More structs than this are never opened one by one; long arrays are read as [`Rows`].
const MANY: usize = 1 << 20;

/// One struct in the file. Fields that the file does not have read as nothing: 0, "", `None`.
#[derive(Clone, Copy)]
pub struct At<'a> {
    file: &'a File,
    owner: u32,
    kind: usize,
    data: &'a [u8],
}
impl std::fmt::Debug for At<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}", self.kind())
    }
}
impl PartialEq for At<'_> {
    fn eq(&self, o: &Self) -> bool {
        std::ptr::eq(self.data, o.data)
    }
}
impl<'a> At<'a> {
    pub fn file(&self) -> &'a File {
        self.file
    }
    /// Name of the struct.
    pub fn kind(&self) -> &'a str {
        self.file.dna.structs.get(self.kind).map_or("", |s| &s.name)
    }
    fn field(&self, name: &str) -> Option<(Field, &'a [u8])> {
        let f = *self.file.dna.structs.get(self.kind)?.fields.get(name)?;
        Some((f, self.data.get(f.offset..f.offset.checked_add(f.size.checked_mul(f.count)?)?)?))
    }
    pub fn has(&self, name: &str) -> bool {
        self.field(name).is_some()
    }
    /// All numbers of a field.
    pub fn numbers(&self, name: &str) -> Vec<f64> {
        let Some((f, d)) = self.field(name) else { return vec![] };
        d.chunks_exact(f.size.max(1)).map(|d| number(f.kind, d)).collect()
    }
    pub fn try_num(&self, name: &str) -> Option<f64> {
        let (f, d) = self.field(name)?;
        Some(number(f.kind, d.get(..f.size)?))
    }
    /// The first number of a field, 0 when there is none.
    pub fn num(&self, name: &str) -> f64 {
        self.try_num(name).unwrap_or(0.0)
    }
    pub fn int(&self, name: &str) -> i64 {
        self.num(name) as i64
    }
    pub fn on(&self, name: &str, bit: i64) -> bool {
        self.int(name) & bit != 0
    }
    /// A finite number.
    pub fn f(&self, name: &str) -> f32 {
        let v = self.num(name) as f32;
        if v.is_finite() { v } else { 0.0 }
    }
    pub fn f_or(&self, name: &str, or: f32) -> f32 {
        if self.has(name) { self.f(name) } else { or }
    }
    pub fn floats<const N: usize>(&self, name: &str) -> [f32; N] {
        let v = self.numbers(name);
        std::array::from_fn(|i| v.get(i).map_or(0.0, |v| if v.is_finite() { *v as f32 } else { 0.0 }))
    }
    pub fn vec3(&self, name: &str) -> Vec3 {
        Vec3::from_array(self.floats(name))
    }
    pub fn mat4(&self, name: &str) -> Mat4 {
        Mat4::from_cols_array(&self.floats(name))
    }
    /// Text in an array of characters.
    pub fn text(&self, name: &str) -> String {
        let Some((f, d)) = self.field(name) else { return String::new() };
        if f.kind == Kind::Pointer {
            return self.text_at(name);
        }
        plain(d)
    }
    /// Text behind a pointer.
    pub fn text_at(&self, name: &str) -> String {
        self.bytes_at(name).map_or(String::new(), plain)
    }
    /// A struct inside this one.
    pub fn sub(&self, name: &str) -> At<'a> {
        self.try_sub(name).unwrap_or(At { file: self.file, owner: self.owner, kind: usize::MAX, data: &[] })
    }
    pub fn try_sub(&self, name: &str) -> Option<At<'a>> {
        self.subs(name).into_iter().next()
    }
    /// Structs in an array inside this one.
    pub fn subs(&self, name: &str) -> Vec<At<'a>> {
        match self.field(name) {
            Some((Field { kind: Kind::Struct(kind), size, .. }, d)) if size > 0 => d.chunks_exact(size).map(|data| At { file: self.file, owner: self.owner, kind, data }).collect(),
            _ => vec![],
        }
    }
    pub fn address(&self, name: &str) -> u64 {
        self.addresses(name).first().copied().unwrap_or(0)
    }
    /// The pointers in a field that is a pointer or an array of them.
    pub fn addresses(&self, name: &str) -> Vec<u64> {
        match self.field(name) {
            Some((Field { kind: Kind::Pointer, .. }, d)) => self.file.pointers(d),
            _ => vec![],
        }
    }
    /// Where a pointer leads to.
    pub fn to(&self, name: &str) -> Option<At<'a>> {
        self.file.at_address(self.address(name), self.owner).and_then(|b| self.file.open(b))
    }
    /// All structs in the block that a pointer leads to.
    pub fn all(&self, name: &str) -> Vec<At<'a>> {
        self.file.at_address(self.address(name), self.owner).map_or(vec![], |b| self.file.each(b).take(MANY).collect())
    }
    pub fn all_as(&self, name: &str, kind: &str) -> Vec<At<'a>> {
        self.file.at_address(self.address(name), self.owner).map_or(vec![], |b| self.file.each_as(b, kind))
    }
    /// The structs that an array of pointers behind a pointer leads to; empty places stay.
    pub fn array(&self, name: &str) -> Vec<Option<At<'a>>> {
        self.array_addresses(name).into_iter().map(|p| self.file.at_address(p, self.owner).and_then(|b| self.file.open(b))).collect()
    }
    /// The addresses in an array of pointers behind a pointer.
    pub fn array_addresses(&self, name: &str) -> Vec<u64> {
        self.bytes_at(name).map_or(vec![], |b| self.file.pointers(b))
    }
    /// The array of `kind` that a pointer leads to.
    pub fn rows(&self, name: &str, kind: &str) -> Option<Rows<'a>> {
        self.file.rows(self.address(name), self.owner, kind)
    }
    /// Every pointer in the struct that leads somewhere: field and address.
    pub fn pointers(&self) -> Vec<(&'a str, u64)> {
        let Some(s) = self.file.dna.structs.get(self.kind) else { return vec![] };
        s.order.iter().filter(|f| s.fields[*f].kind == Kind::Pointer).flat_map(|f| self.addresses(f).into_iter().map(move |a| (&**f, a))).filter(|p| p.1 != 0).collect()
    }
    /// A field as JSON: whole numbers stay whole.
    pub fn value(&self, name: &str) -> serde_json::Value {
        let Some((f, _)) = self.field(name) else { return serde_json::Value::Null };
        let one = |v: f64| if matches!(f.kind, Kind::F32 | Kind::F64) { serde_json::json!(v) } else { serde_json::json!(v as i64) };
        let mut all: Vec<serde_json::Value> = self.numbers(name).into_iter().map(one).collect();
        if f.count == 1 { all.pop().unwrap_or_default() } else { all.into() }
    }
    /// Follows a path like `data.flag` or `iuser.scene` through structs and pointers to its last part.
    pub fn walk<'p>(&self, path: &'p str) -> Option<(At<'a>, &'p str)> {
        let (mut here, mut parts) = (*self, path);
        while let Some((first, rest)) = parts.split_once('.') {
            here = here.try_sub(first).or_else(|| here.to(first))?;
            parts = rest;
        }
        Some((here, parts))
    }
    pub fn bytes_at(&self, name: &str) -> Option<&'a [u8]> {
        self.file.at_address(self.address(name), self.owner).map(|b| self.file.raw(b))
    }
    /// A linked list, here or behind a pointer.
    pub fn list(&self, name: &str) -> Vec<At<'a>> {
        let Some(head) = self.try_sub(name) else { return vec![] };
        // a damaged list may run in a circle
        let mut seen = std::collections::HashSet::new();
        let (mut out, mut address) = (vec![], head.address("first"));
        while address != 0 && seen.insert(address) {
            let Some(x) = self.file.at_address(address, self.owner).and_then(|b| self.file.open(b)) else { break };
            out.push(x);
            // every member of a list starts with the place of the next one
            address = self.file.pointers(x.data.get(..if self.file.wide { 8 } else { 4 }).unwrap_or(&[])).first().copied().unwrap_or(0);
        }
        out
    }
}
impl At<'_> {
    /// The struct and what is below it, for looking at files by hand. Stops after `left` fields:
    /// pointers lead from anything to anything, and all of it does not fit into memory.
    pub fn json(&self, depth: usize, left: &mut usize) -> serde_json::Value {
        let Some(s) = self.file.dna.structs.get(self.kind) else { return serde_json::Value::Null };
        let mut out = serde_json::Map::new();
        for name in &s.order {
            if *left == 0 {
                break;
            }
            *left -= 1;
            let f = s.fields[name];
            if name.starts_with("_pad") || matches!(&**name, "prev" | "next" | "runtime") {
                continue;
            }
            let v = match f.kind {
                Kind::Struct(k) if self.file.dna.structs[k].name == "ListBase" => if depth == 0 { serde_json::Value::Null } else { self.list(name).iter().map(|x| x.json(depth - 1, left)).collect() },
                Kind::Struct(_) if f.count > 1 => self.subs(name).iter().map(|x| x.json(depth, left)).collect(),
                Kind::Struct(_) => self.sub(name).json(depth, left),
                Kind::Pointer => self.addresses(name).iter().map(|p| match self.file.at_address(*p, self.owner) {
                    None => serde_json::Value::Null,
                    Some(b) => match self.file.open(b) {
                        Some(x) if b.code[2..] == [0, 0] => x.sub("id").text("name").into(),
                        Some(_) if depth > 0 && b.kind != 0 && b.count > 1 => self.file.each(b).take(64).map(|x| x.json(depth - 1, left)).collect(),
                        Some(x) if depth > 0 && b.kind != 0 => x.json(depth - 1, left),
                        _ => plain(&self.file.raw(b)[..self.file.raw(b).len().min(200)]).into(),
                    },
                }).collect(),
                Kind::Char if f.count > 1 => self.text(name).into(),
                _ => self.numbers(name).into_iter().take(1000).collect::<Vec<_>>().into(),
            };
            out.insert(name.clone(), match v {
                serde_json::Value::Array(mut a) if a.len() == 1 && f.count == 1 && !matches!(f.kind, Kind::Struct(_)) => a.remove(0),
                v => v,
            });
        }
        out.into()
    }
}
impl File {
    fn pointers(&self, b: &[u8]) -> Vec<u64> {
        if self.wide {
            b.chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect()
        } else {
            b.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap()) as u64).collect()
        }
    }
}
fn plain(b: &[u8]) -> String {
    let b = &b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())];
    match String::from_utf8_lossy(b) {
        Cow::Borrowed(s) => s.to_string(),
        Cow::Owned(s) => s,
    }
}
fn number(kind: Kind, b: &[u8]) -> f64 {
    macro_rules! n {
        ($t:ty) => {
            b.try_into().map_or(0.0, |b| <$t>::from_le_bytes(b) as f64)
        };
    }
    match kind {
        Kind::Char | Kind::I8 => n!(i8),
        Kind::U8 => n!(u8),
        Kind::I16 => n!(i16),
        Kind::U16 => n!(u16),
        Kind::I32 => n!(i32),
        Kind::U32 => n!(u32),
        Kind::I64 => n!(i64),
        Kind::U64 => n!(u64),
        Kind::F32 => n!(f32),
        Kind::F64 => n!(f64),
        _ => 0.0,
    }
}
