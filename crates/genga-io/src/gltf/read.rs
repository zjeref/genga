//! The container and the raw data: GLB, buffers, accessors, compressed views. Every number in here
//! comes from a stranger, so everything is checked against the bytes that are really there.

use super::*;
use rayon::prelude::*;
use std::{borrow::Cow, sync::OnceLock, sync::atomic::{AtomicU64, Ordering::Relaxed}};

pub struct File {
    pub json: Value,
    pub path: std::path::PathBuf,
    bytes: Vec<u8>,
    /// the binary chunk of a GLB
    bin: std::ops::Range<usize>,
    buffers: Vec<OnceLock<Result<Cow<'static, [u8]>>>>,
    /// decoded meshopt views
    unpacked: Vec<OnceLock<Result<Vec<u8>>>>,
    /// bytes that may still be produced: small files can describe absurd amounts of data
    budget: AtomicU64,
}

/// Decoders are other people's code; a crash in one becomes "cannot be read".
pub fn guarded<T>(what: &str, f: impl FnOnce() -> Result<T, String>) -> Result<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(r) => r.map_err(|e| Error::invalid(format!("{what} is damaged: {e}"))),
        Err(_) => Err(Error::invalid(format!("{what} is damaged"))),
    }
}

impl File {
    pub fn open(path: &Path) -> Result<File> {
        let bytes = read_file(path)?;
        let damaged = |m: &str| Error::io(path, m);
        let mut bin = 0..0;
        let json = if bytes.starts_with(b"glTF") {
            let word = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize);
            match word(4) {
                Some(2) => {}
                Some(1) => return Err(damaged("this is glTF 1.0, an old format from 2015; convert it to glTF 2.0 first")),
                _ => return Err(damaged("the GLB header is damaged")),
            }
            let mut text = None;
            let mut at = 12;
            while let (Some(len), Some(kind)) = (word(at), word(at + 4)) {
                let data = at + 8..at.saturating_add(8).saturating_add(len).min(bytes.len());
                match kind {
                    0x4E4F_534A if text.is_none() => text = Some(data.clone()),
                    0x004E_4942 if bin.is_empty() => bin = data.clone(),
                    _ => {}
                }
                at = data.end.next_multiple_of(4);
            }
            text.ok_or_else(|| damaged("the GLB has no JSON part; the file is probably cut off"))?
        } else {
            0..bytes.len()
        };
        let text = bytes[json].trim_ascii();
        let text = text.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(text);
        let end = text.iter().rposition(|c| *c != 0).map_or(0, |i| i + 1);
        let json: Value = serde_json::from_slice(&text[..end]).or_else(|e| serde_json::from_str(&String::from_utf8_lossy(&text[..end])).map_err(|_| e)).map_err(|e| damaged(&format!("the glTF description cannot be read ({e}); the file is damaged or cut off")))?;
        if !json.is_object() {
            return Err(damaged("this is not a glTF file"));
        }
        let version = str_of(&json["asset"]["version"]);
        if version.starts_with("1.") || version == "1" || json["meshes"].is_object() {
            return Err(damaged("this is glTF 1.0, an old format from 2015; convert it to glTF 2.0 first"));
        }
        Ok(File::of(json, bytes, bin, path))
    }
    /// A file in memory: its description, its bytes and where in them the binary data is.
    pub fn of(json: Value, bytes: Vec<u8>, bin: std::ops::Range<usize>, path: &Path) -> File {
        let budget = (bytes.len() as u64).saturating_mul(100).clamp(1 << 30, 12 << 30);
        File {
            path: path.into(),
            bin,
            buffers: list(&json["buffers"]).iter().map(|_| OnceLock::new()).collect(),
            unpacked: list(&json["bufferViews"]).iter().map(|_| OnceLock::new()).collect(),
            budget: AtomicU64::new(budget),
            bytes,
            json,
        }
    }
    pub fn spend(&self, bytes: usize) -> Result<()> {
        self.budget.try_update(Relaxed, Relaxed, |b| b.checked_sub(bytes as u64)).map(drop).map_err(|_| Error::invalid("the file describes far more data than it contains"))
    }

    fn buffer(&self, i: usize) -> Result<&[u8]> {
        let Some(slot) = self.buffers.get(i) else { return Err(Error::invalid(format!("buffer {i} does not exist"))) };
        let uri = &self.json["buffers"][i]["uri"];
        if uri.is_null() && i == 0 && !self.bin.is_empty() {
            return Ok(&self.bytes[self.bin.clone()]);
        }
        let r = slot.get_or_init(|| match uri.as_str() {
            Some(u) => self.uri(u).map(Cow::Owned),
            None => Err(Error::invalid(format!("the data of buffer {i} is missing"))),
        });
        r.as_deref().map_err(|e| e.clone())
    }
    /// Bytes behind a `data:` URI or a file name.
    pub fn uri(&self, u: &str) -> Result<Vec<u8>> {
        uri(&self.path, u)
    }
    /// Bytes of a buffer view and the distance between its elements (0 = packed).
    pub fn view(&self, i: usize) -> Result<(&[u8], usize)> {
        let v = &self.json["bufferViews"][i];
        if v.is_null() {
            return Err(Error::invalid(format!("buffer view {i} does not exist")));
        }
        let ext = &v["extensions"];
        for name in ["EXT_meshopt_compression", "KHR_meshopt_compression"] {
            let e = &ext[name];
            if e.is_object() {
                let r = self.unpacked[i].get_or_init(|| self.meshopt(e));
                return r.as_ref().map(|d| (&d[..], index(&e["byteStride"]).unwrap_or(0))).map_err(|e| e.clone());
            }
        }
        Ok((self.slice(v)?, index(&v["byteStride"]).unwrap_or(0)))
    }
    fn slice(&self, v: &Value) -> Result<&[u8]> {
        let b = self.buffer(index(&v["buffer"]).ok_or_else(|| Error::invalid("a buffer view names no buffer"))?)?;
        let (at, len) = (index(&v["byteOffset"]).unwrap_or(0), index(&v["byteLength"]).unwrap_or(0));
        b.get(at..at.saturating_add(len).min(b.len())).filter(|s| !s.is_empty() || len == 0).ok_or_else(|| Error::invalid("part of the data is missing; the file is probably cut off"))
    }
    fn meshopt(&self, e: &Value) -> Result<Vec<u8>> {
        let src = self.slice(e)?;
        let (count, stride) = (index(&e["count"]).unwrap_or(0), index(&e["byteStride"]).unwrap_or(0));
        let bad = || Error::invalid("a compressed (meshopt) part has impossible sizes");
        let size = count.checked_mul(stride).filter(|s| *s <= isize::MAX as usize / 2).ok_or_else(bad)?;
        self.spend(size)?;
        let mode = str_of(&e["mode"]);
        guarded("a compressed (meshopt) part", || {
            let s = |e: meshoptimizer::Error| e.to_string();
            let mut out = vec![0u8; size];
            match mode {
                "TRIANGLES" | "INDICES" => {
                    let mut idx = vec![0u32; count];
                    if mode == "TRIANGLES" {
                        meshoptimizer::decode_index_buffer(&mut idx, count, src, src.len()).map_err(s)?;
                    } else {
                        meshoptimizer::decode_index_sequence(&mut idx, count, src, src.len()).map_err(s)?;
                    }
                    match stride {
                        2 => out.chunks_exact_mut(2).zip(&idx).for_each(|(o, i)| o.copy_from_slice(&(*i as u16).to_le_bytes())),
                        4 => out.chunks_exact_mut(4).zip(&idx).for_each(|(o, i)| o.copy_from_slice(&i.to_le_bytes())),
                        _ => return Err("index size".into()),
                    }
                }
                _ => {
                    if stride == 0 || stride > 256 || stride % 4 != 0 {
                        return Err("element size".into());
                    }
                    meshoptimizer::decode_vertex_buffer(&mut out, count, stride, src, src.len()).map_err(s)?;
                    match str_of(&e["filter"]) {
                        "OCTAHEDRAL" => meshoptimizer::decode_filter_oct(&mut out, count, stride).map_err(s)?,
                        "QUATERNION" => meshoptimizer::decode_filter_quat(&mut out, count, stride).map_err(s)?,
                        "EXPONENTIAL" => meshoptimizer::decode_filter_exp(&mut out, count, stride).map_err(s)?,
                        "COLOR" => meshoptimizer::decode_filter_color(&mut out, count, stride).map_err(s)?,
                        _ => {}
                    }
                }
            }
            Ok(out)
        })
    }

    pub fn accessor(&self, i: usize) -> Result<Accessor<'_>> {
        let j = &self.json["accessors"][i];
        if j.is_null() {
            return Err(Error::invalid(format!("accessor {i} does not exist")));
        }
        let mut a = Accessor {
            count: index(&j["count"]).unwrap_or(0),
            components: match str_of(&j["type"]) {
                "VEC2" => 2,
                "VEC3" => 3,
                "VEC4" | "MAT2" => 4,
                "MAT3" => 9,
                "MAT4" => 16,
                _ => 1,
            },
            component: index(&j["componentType"]).unwrap_or(5126),
            normalized: j["normalized"] == true,
            data: None,
            sparse: None,
        };
        let size = a.element_size()?;
        if let Some(v) = index(&j["bufferView"]) {
            let (b, stride) = self.view(v)?;
            let stride = if stride == 0 { size } else { stride };
            let outside = || Error::invalid(format!("accessor {i} reaches outside of its data; the file is damaged or cut off"));
            let b = b.get(index(&j["byteOffset"]).unwrap_or(0)..).ok_or_else(outside)?;
            if a.count > 0 && a.count.checked_sub(1).and_then(|n| n.checked_mul(stride)).and_then(|n| n.checked_add(size)).is_none_or(|n| n > b.len()) {
                return Err(outside());
            }
            a.data = Some((Cow::Borrowed(b), stride));
        } else if a.count > 1 << 28 {
            return Err(Error::invalid(format!("accessor {i} has an absurd number of elements")));
        }
        let s = &j["sparse"];
        if let Some(n) = index(&s["count"]).filter(|n| *n > 0) {
            let part = |p: &Value, size: usize| -> Result<&[u8]> {
                let (b, _) = self.view(index(&p["bufferView"]).unwrap_or(usize::MAX))?;
                b.get(index(&p["byteOffset"]).unwrap_or(0)..).filter(|b| n.checked_mul(size).is_some_and(|x| x <= b.len())).ok_or_else(|| Error::invalid(format!("the sparse part of accessor {i} reaches outside of its data")))
            };
            let kind = index(&s["indices"]["componentType"]).unwrap_or(5125);
            let width = component_size(kind)?;
            let at = part(&s["indices"], width)?;
            let at: Vec<u32> = (0..n).map(|k| uint(kind, &at[k * width..])).collect();
            if at.iter().any(|k| *k as usize >= a.count) {
                return Err(Error::invalid(format!("the sparse part of accessor {i} changes elements that do not exist")));
            }
            a.sparse = Some((at, part(&s["values"], size)?));
        }
        Ok(a)
    }
    /// All elements as numbers; components that the file does not have come from `fill`.
    pub fn floats<const N: usize>(&self, i: usize, fill: [f32; N]) -> Result<Vec<[f32; N]>> {
        self.accessor(i)?.floats(self, fill)
    }

    /// Decode a Draco-compressed primitive: indices, and an accessor per attribute.
    pub fn draco(&self, p: &Value) -> Result<(Vec<u32>, Vec<(String, Accessor<'static>)>)> {
        let e = &p["extensions"]["KHR_draco_mesh_compression"];
        let (src, _) = self.view(index(&e["bufferView"]).unwrap_or(usize::MAX))?;
        let limit = self.budget.load(Relaxed).min(4 << 30);
        guarded("a compressed (Draco) mesh", || {
            use draco_core::DataType;
            let limits = draco_core::DecodeLimits::default().with_max_points(limit / 12).with_max_faces(limit / 12).with_max_decoded_bytes(limit);
            let m = draco_core::MeshDecoder::new().decode_bytes(src, limits).map_err(|e| e.to_string())?;
            let n = m.num_points();
            let mut out = vec![];
            for (name, id) in e["attributes"].as_object().into_iter().flatten() {
                let Some(a) = index(id).and_then(|i| m.attribute_by_unique_id(i as u32)) else { continue };
                let (component, normalized) = (match a.data_type() {
                    DataType::Int8 => 5120,
                    DataType::Uint8 => 5121,
                    DataType::Int16 => 5122,
                    DataType::Uint16 => 5123,
                    DataType::Uint32 | DataType::Int32 => 5125,
                    DataType::Float32 => 5126,
                    _ => return Err("number type".into()),
                }, a.normalized() || self.json["accessors"][index(&p["attributes"][name]).unwrap_or(usize::MAX)]["normalized"] == true);
                let components = a.num_components() as usize;
                let data = a.read_packed_bytes(n).map_err(|e| e.to_string())?;
                self.spend(data.len()).map_err(|e| e.to_string())?;
                let stride = components * component_size(component).unwrap();
                if data.len() < n * stride {
                    return Err("too little data".into());
                }
                out.push((name.clone(), Accessor { count: n, components, component, normalized, data: Some((Cow::Owned(data), stride)), sparse: None }));
            }
            Ok((m.faces().iter().flat_map(|f| f.map(|i| i.0)).collect(), out))
        })
    }
}

fn component_size(kind: usize) -> Result<usize> {
    Ok(match kind {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        5125 | 5126 => 4,
        _ => return Err(Error::invalid(format!("number type {kind} does not exist in glTF"))),
    })
}
fn uint(kind: usize, b: &[u8]) -> u32 {
    match kind {
        5120 | 5121 => b[0] as u32,
        5122 | 5123 => u16::from_le_bytes([b[0], b[1]]) as u32,
        5126 => f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as u32,
        _ => u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
    }
}
fn float(kind: usize, normalized: bool, b: &[u8]) -> f32 {
    let (v, max) = match kind {
        5120 => (b[0] as i8 as f32, 127.0),
        5121 => (b[0] as f32, 255.0),
        5122 => (i16::from_le_bytes([b[0], b[1]]) as f32, 32767.0),
        5123 => (u16::from_le_bytes([b[0], b[1]]) as f32, 65535.0),
        5125 => (u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32, u32::MAX as f32),
        _ => return f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
    };
    if normalized { (v / max).max(-1.0) } else { v }
}

/// A typed array inside the file; its size has been checked.
pub struct Accessor<'a> {
    pub count: usize,
    pub components: usize,
    component: usize,
    pub normalized: bool,
    /// bytes and distance between elements; `None` = all zero
    data: Option<(Cow<'a, [u8]>, usize)>,
    sparse: Option<(Vec<u32>, &'a [u8])>,
}
impl Accessor<'_> {
    fn element_size(&self) -> Result<usize> {
        Ok(component_size(self.component)? * self.components)
    }
    fn read<T: Copy + Send + Sync, const N: usize>(&self, f: &File, zero: T, fill: [T; N], get: impl Fn(&[u8]) -> T + Sync) -> Result<Vec<[T; N]>> {
        f.spend(self.count.saturating_mul(size_of::<[T; N]>()))?;
        let (size, n) = (component_size(self.component)?, N.min(self.components));
        let one = |b: &[u8]| {
            let mut v = fill;
            (0..n).for_each(|k| v[k] = get(&b[k * size..]));
            v
        };
        let mut out: Vec<[T; N]> = match &self.data {
            Some((d, stride)) => (0..self.count).into_par_iter().with_min_len(1 << 13).map(|i| one(&d[i * stride..])).collect(),
            None => {
                let mut v = fill;
                v[..n].fill(zero);
                vec![v; self.count]
            }
        };
        if let Some((at, values)) = &self.sparse {
            let e = self.element_size()?;
            at.iter().enumerate().for_each(|(k, i)| out[*i as usize] = one(&values[k * e..]));
        }
        Ok(out)
    }
    pub fn floats<const N: usize>(&self, f: &File, fill: [f32; N]) -> Result<Vec<[f32; N]>> {
        self.read(f, 0.0, fill, |b| float(self.component, self.normalized, b))
    }
    pub fn ints<const N: usize>(&self, f: &File) -> Result<Vec<[u32; N]>> {
        self.read(f, 0, [0; N], |b| uint(self.component, b))
    }
}

/// What a `data:` URI holds, or the file that is meant next to `path`.
pub fn uri(path: &Path, u: &str) -> Result<Vec<u8>> {
    if let Some(d) = u.strip_prefix("data:") {
        let (head, body) = d.split_once(',').ok_or_else(|| Error::invalid("an embedded file is damaged"))?;
        if !head.contains("base64") {
            return Ok(percent(body));
        }
        use base64::Engine;
        let engine = base64::engine::GeneralPurpose::new(&base64::alphabet::STANDARD, base64::engine::GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true).with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent));
        let clean: Cow<str> = if body.contains(|c: char| c.is_whitespace() || c == '%') { String::from_utf8_lossy(&percent(body)).split_whitespace().collect::<String>().into() } else { body.into() };
        return engine.decode(&*clean).map_err(|e| Error::invalid(format!("an embedded file is damaged ({e})")));
    }
    read_sibling(path, &String::from_utf8_lossy(&percent(u)), true).or_else(|e| read_sibling(path, u, true).map_err(|_| e))
}
/// "a%20b" -> "a b"
fn percent(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        match b[i..] {
            [b'%', h, l, ..] if hex(h).is_some() && hex(l).is_some() => {
                out.push((hex(h).unwrap() * 16 + hex(l).unwrap()) as u8);
                i += 3;
            }
            _ => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    out
}
