//! Writes the container of a binary FBX file, version 7.4: records with typed properties.

use std::io::Write;

/// The date in the header belongs to the number before it and to the code at the end of the file; readers
/// compare the three. These are from a file written by Autodesk's own library, so every export of the
/// same thing has the same bytes.
const ID: [u8; 16] = [0x2a, 0xb2, 0x2b, 0xe8, 0xb6, 0x25, 0xce, 0xc0, 0xb9, 0xc9, 0xb2, 0x21, 0xa7, 0x25, 0xf1, 0xfa];
const DATE: &str = "2020-03-31 21:36:23:473";
const CODE: [u8; 16] = [0xfa, 0xbc, 0xa9, 0x08, 0xd3, 0xca, 0xd7, 0x65, 0xb0, 0x77, 0xfc, 0x83, 0x19, 0xfc, 0x2d, 0x7b];
const LAST: [u8; 16] = [0xf8, 0x5a, 0x8c, 0x6a, 0xde, 0xf5, 0xd9, 0x7e, 0xec, 0xe9, 0x0c, 0xe3, 0x75, 0x8f, 0x29, 0x0b];
const VERSION: u32 = 7400;

#[derive(Clone, Debug)]
pub enum P {
    Bool(bool),
    Int(i32),
    Long(i64),
    Double(f64),
    Text(String),
    Bytes(Vec<u8>),
    Ints(Vec<i32>),
    Longs(Vec<i64>),
    Floats(Vec<f32>),
    Doubles(Vec<f64>),
}
macro_rules! from {
    ($($t:ty => $v:ident),*) => { $(impl From<$t> for P { fn from(v: $t) -> P { P::$v(v.into()) } })* };
}
from!(bool => Bool, i32 => Int, i64 => Long, f64 => Double, &str => Text, String => Text, Vec<i32> => Ints, Vec<i64> => Longs, Vec<f32> => Floats, Vec<f64> => Doubles);

#[derive(Clone, Debug, Default)]
pub struct Rec {
    pub name: String,
    pub props: Vec<P>,
    pub children: Vec<Rec>,
}
/// A record: name, properties, children.
pub fn rec(name: &str, props: impl IntoIterator<Item = P>, children: impl IntoIterator<Item = Rec>) -> Rec {
    Rec { name: name.into(), props: props.into_iter().collect(), children: children.into_iter().collect() }
}
/// A record with one value.
pub fn one(name: &str, v: impl Into<P>) -> Rec {
    rec(name, [v.into()], [])
}
/// `Name\0\x01Class`: how objects are called.
pub fn title(name: &str, class: &str) -> P {
    P::Text(format!("{}\0\u{1}{class}", name.replace('\0', "")))
}
/// The list of settings of an object: name, type, second type, flags, values.
pub fn settings<'a>(all: impl IntoIterator<Item = (&'a str, &'a str, &'a str, &'a str, Vec<P>)>) -> Rec {
    rec("Properties70", [], all.into_iter().map(|(n, t, u, f, v)| {
        Rec { name: "P".into(), props: [n, t, u, f].into_iter().map(P::from).chain(v).collect(), children: vec![] }
    }))
}

fn prop(out: &mut Vec<u8>, p: &P) {
    fn list<const N: usize>(out: &mut Vec<u8>, kind: u8, n: usize, bytes: impl Iterator<Item = [u8; N]>) {
        let raw: Vec<u8> = bytes.flatten().collect();
        // short ones are not worth packing
        let small = if raw.len() > 256 {
            let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::fast());
            z.write_all(&raw).and_then(|_| z.finish()).ok().filter(|z| z.len() < raw.len())
        } else {
            None
        };
        out.push(kind);
        out.extend((n as u32).to_le_bytes());
        out.extend((small.is_some() as u32).to_le_bytes());
        let body = small.unwrap_or(raw);
        out.extend((body.len() as u32).to_le_bytes());
        out.extend(body);
    }
    match p {
        P::Bool(v) => out.extend([b'C', *v as u8]),
        P::Int(v) => { out.push(b'I'); out.extend(v.to_le_bytes()) }
        P::Long(v) => { out.push(b'L'); out.extend(v.to_le_bytes()) }
        P::Double(v) => { out.push(b'D'); out.extend(v.to_le_bytes()) }
        P::Text(v) => { out.push(b'S'); out.extend((v.len() as u32).to_le_bytes()); out.extend(v.as_bytes()) }
        P::Bytes(v) => { out.push(b'R'); out.extend((v.len() as u32).to_le_bytes()); out.extend(v) }
        P::Ints(v) => list(out, b'i', v.len(), v.iter().map(|x| x.to_le_bytes())),
        P::Longs(v) => list(out, b'l', v.len(), v.iter().map(|x| x.to_le_bytes())),
        P::Floats(v) => list(out, b'f', v.len(), v.iter().map(|x| x.to_le_bytes())),
        P::Doubles(v) => list(out, b'd', v.len(), v.iter().map(|x| x.to_le_bytes())),
    }
}
/// Every record starts with the place where it ends, the number and size of its properties, its name.
fn write(out: &mut Vec<u8>, r: &Rec) {
    let at = out.len();
    out.extend([0; 12]);
    out.push(r.name.len() as u8);
    out.extend(r.name.as_bytes());
    let from = out.len();
    r.props.iter().for_each(|p| prop(out, p));
    let size = out.len() - from;
    if !r.children.is_empty() || r.props.is_empty() {
        r.children.iter().for_each(|c| write(out, c));
        out.extend([0; 13]);
    }
    let words = [out.len(), r.props.len(), size];
    for (k, w) in words.into_iter().enumerate() {
        out[at + k * 4..at + k * 4 + 4].copy_from_slice(&(w as u32).to_le_bytes());
    }
}
/// The whole file. `None`: over 4 GB, more than this version can hold.
pub fn file(mut header: Rec, rest: Vec<Rec>) -> Option<Vec<u8>> {
    let mut out = b"Kaydara FBX Binary  \0\x1a\0".to_vec();
    out.extend(VERSION.to_le_bytes());
    header.children.insert(0, one("FBXVersion", VERSION as i32));
    header.children.insert(0, one("FBXHeaderVersion", 1003));
    write(&mut out, &header);
    write(&mut out, &Rec { name: "FileId".into(), props: vec![P::Bytes(ID.to_vec())], children: vec![] });
    write(&mut out, &one("CreationTime", DATE));
    rest.iter().for_each(|r| write(&mut out, r));
    out.extend([0; 13]);
    out.extend(CODE);
    out.resize(out.len() + 16 - out.len() % 16 + 4, 0);
    out.extend(VERSION.to_le_bytes());
    out.extend([0; 120]);
    out.extend(LAST);
    (out.len() <= u32::MAX as usize).then_some(out)
}
