//! The binary side of a glTF file: buffer views and accessors, and the finished file.

use super::*;
use rayon::prelude::*;

/// The shortest number that reads back as the same f32.
pub fn short(v: f32) -> Value {
    let v = if v.is_finite() { v + 0.0 } else { 0.0 };
    if v.fract() == 0.0 && v.abs() < 1e9 { json!(v as i64) } else { json!(v.to_string().parse::<f64>().unwrap_or(v as f64)) }
}
pub fn shorts(v: &[f32]) -> Value {
    Value::Array(v.iter().map(|x| short(*x)).collect())
}
/// Limits of an accessor have to be exact.
fn exact(v: &[f32]) -> Value {
    json!(v.iter().map(|x| *x as f64).collect::<Vec<_>>())
}

pub const VERTICES: Option<u32> = Some(34962);
pub const INDICES: Option<u32> = Some(34963);

#[derive(Default)]
pub struct Bin {
    pub data: Vec<u8>,
    pub views: Vec<Value>,
    pub accessors: Vec<Value>,
    /// accessors that may be used again, by content
    known: HashMap<Vec<u8>, usize>,
}
impl Bin {
    pub fn view(&mut self, bytes: &[u8], target: Option<u32>) -> usize {
        self.data.resize(self.data.len().next_multiple_of(4), 0);
        let mut v = json!({"buffer": 0, "byteOffset": self.data.len(), "byteLength": bytes.len()});
        if let Some(t) = target {
            v["target"] = json!(t);
        }
        self.data.extend_from_slice(bytes);
        self.views.push(v);
        self.views.len() - 1
    }
    fn add(&mut self, a: Value) -> usize {
        self.accessors.push(a);
        self.accessors.len() - 1
    }
    fn kind(n: usize) -> &'static str {
        ["SCALAR", "SCALAR", "VEC2", "VEC3", "VEC4"].get(n).copied().unwrap_or("MAT4")
    }
    fn limits<const N: usize>(v: &[[f32; N]]) -> (Value, Value) {
        let (mut lo, mut hi) = ([f32::INFINITY; N], [f32::NEG_INFINITY; N]);
        for p in v {
            for k in 0..N {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        (exact(&lo), exact(&hi))
    }
    pub fn floats<const N: usize>(&mut self, v: &[[f32; N]], target: Option<u32>, limits: bool) -> usize {
        // the format has no infinite numbers
        let clean: Vec<[f32; N]>;
        let v = if v.par_iter().with_min_len(1 << 14).all(|r| r.iter().all(|x| x.is_finite())) { v } else {
            clean = v.iter().map(|r| r.map(|x| if x.is_finite() { x } else { 0.0 })).collect();
            &clean
        };
        let view = self.view(bytemuck::cast_slice(v.as_flattened()), target);
        let mut a = json!({"bufferView": view, "componentType": 5126, "count": v.len(), "type": Self::kind(N)});
        if limits {
            (a["min"], a["max"]) = Self::limits(v);
        }
        self.add(a)
    }
    /// Key times: many channels share them.
    pub fn times(&mut self, t: &[f32]) -> usize {
        let key: Vec<u8> = bytemuck::cast_slice(t).to_vec();
        if let Some(i) = self.known.get(&key) {
            return *i;
        }
        let v: Vec<[f32; 1]> = t.iter().map(|t| [*t]).collect();
        let i = self.floats(&v, None, true);
        self.known.insert(key, i);
        i
    }
    pub fn bytes<const N: usize>(&mut self, v: &[[u8; N]], normalized: bool) -> usize {
        self.whole(v.as_flattened(), 5121, v.len(), N, normalized)
    }
    pub fn words<const N: usize>(&mut self, v: &[[u16; N]], normalized: bool) -> usize {
        self.whole(bytemuck::cast_slice(v.as_flattened()), 5123, v.len(), N, normalized)
    }
    fn whole(&mut self, bytes: &[u8], component: u32, count: usize, n: usize, normalized: bool) -> usize {
        let view = self.view(bytes, VERTICES);
        let mut a = json!({"bufferView": view, "componentType": component, "count": count, "type": Self::kind(n)});
        if normalized {
            a["normalized"] = json!(true);
        }
        self.add(a)
    }
    pub fn indices(&mut self, i: &[u32], verts: usize) -> usize {
        // the largest 16-bit number is reserved
        let (view, component) = if verts <= u16::MAX as usize {
            let s: Vec<u16> = i.iter().map(|i| *i as u16).collect();
            (self.view(bytemuck::cast_slice(&s), INDICES), 5123)
        } else {
            (self.view(bytemuck::cast_slice(i), INDICES), 5125)
        };
        self.add(json!({"bufferView": view, "componentType": component, "count": i.len(), "type": "SCALAR"}))
    }
    /// Differences that are mostly zero, as shape keys have them.
    pub fn deltas(&mut self, v: &[[f32; 3]], limits: bool) -> usize {
        let used: Vec<u32> = (0..v.len() as u32).filter(|i| v[*i as usize] != [0.0; 3]).collect();
        if used.len() * 4 >= v.len() * 3 {
            return self.floats(v, VERTICES, limits);
        }
        let mut a = json!({"componentType": 5126, "count": v.len(), "type": "VEC3"});
        if limits {
            (a["min"], a["max"]) = Self::limits(v);
        }
        if !used.is_empty() {
            let values: Vec<[f32; 3]> = used.iter().map(|i| v[*i as usize]).collect();
            let small = v.len() <= u16::MAX as usize;
            let i = if small { self.view(bytemuck::cast_slice(&used.iter().map(|i| *i as u16).collect::<Vec<_>>()), None) } else { self.view(bytemuck::cast_slice(&used), None) };
            let x = self.view(bytemuck::cast_slice(values.as_flattened()), None);
            a["sparse"] = json!({"count": used.len(), "indices": {"bufferView": i, "componentType": if small { 5123 } else { 5125 }}, "values": {"bufferView": x}});
        }
        self.add(a)
    }
}

/// Put JSON and binary data into one file.
pub fn glb(mut json: Value, mut bin: Vec<u8>) -> Result<Vec<u8>> {
    bin.resize(bin.len().next_multiple_of(4), 0);
    if !bin.is_empty() {
        json["buffers"] = json!([{"byteLength": bin.len()}]);
    }
    let mut text = serde_json::to_vec(&json)?;
    text.resize(text.len().next_multiple_of(4), b' ');
    let total = 12 + 8 + text.len() + if bin.is_empty() { 0 } else { 8 + bin.len() };
    let total32 = u32::try_from(total).map_err(|_| Error::unsupported("a .glb file over 4 GB; export fewer objects or use smaller pictures"))?;
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&total32.to_le_bytes());
    for (kind, chunk) in [(b"JSON", &text), (b"BIN\0", &bin)] {
        if !chunk.is_empty() {
            out.extend_from_slice(&(chunk.len() as u32).to_le_bytes());
            out.extend_from_slice(kind);
            out.extend_from_slice(chunk);
        }
    }
    Ok(out)
}
