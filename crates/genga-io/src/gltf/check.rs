//! A strict look at a glTF file against the rules of the specification: what [`super::export`] is
//! tested with, and a way to find out why another program refuses a file.

use super::*;
use std::collections::BTreeSet;

struct Check<'a> {
    j: &'a Value,
    buffers: Vec<Vec<u8>>,
    found: Vec<String>,
    /// per accessor: numbers, component type, components
    data: Vec<Option<Data>>,
    used: BTreeSet<String>,
}
struct Data {
    v: Vec<f64>,
    n: usize,
    component: u64,
    normalized: bool,
    count: usize,
}
impl Data {
    fn rows(&self) -> std::slice::ChunksExact<'_, f64> {
        self.v.chunks_exact(self.n)
    }
}

/// Problems of a .gltf, .glb or .vrm file, each with the place in the file. Empty = by the book.
pub fn check(path: impl AsRef<Path>) -> Result<Vec<String>> {
    let path = path.as_ref();
    let bytes = read_file(path)?;
    let mut found = vec![];
    let (text, bin) = if bytes.starts_with(b"glTF") { container(&bytes, &mut found) } else { (&bytes[..], None) };
    if text.starts_with(&[0xef, 0xbb, 0xbf]) {
        found.push("the JSON starts with a byte order mark".into());
    }
    let j: Value = serde_json::from_slice(text).map_err(|e| Error::invalid(format!("the JSON cannot be read: {e}")))?;
    let mut buffers = vec![];
    for (i, b) in list(&j["buffers"]).iter().enumerate() {
        let len = index(&b["byteLength"]).unwrap_or(0);
        if len == 0 {
            found.push(format!("/buffers/{i}: byteLength must be at least 1"));
        }
        let data = match (b["uri"].as_str(), &bin) {
            (Some(u), _) => read::uri(path, u).unwrap_or_default(),
            (None, Some(b)) if i == 0 => {
                if b.len() < len || b.len() > len + 3 {
                    found.push(format!("/buffers/0: byteLength {len} does not fit the {} bytes in the file", b.len()));
                }
                b.to_vec()
            }
            _ => vec![],
        };
        if data.len() < len {
            found.push(format!("/buffers/{i}: {} bytes instead of {len}", data.len()));
        }
        buffers.push(data);
    }
    let mut c = Check { j: &j, buffers, found, data: vec![], used: BTreeSet::new() };
    c.all();
    Ok(c.found)
}

fn container<'a>(b: &'a [u8], found: &mut Vec<String>) -> (&'a [u8], Option<&'a [u8]>) {
    let u = |i: usize| b.get(i..i + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()) as usize);
    if u(4) != 2 {
        found.push(format!("container version {} instead of 2", u(4)));
    }
    if u(8) != b.len() {
        found.push(format!("the header says {} bytes, the file has {}", u(8), b.len()));
    }
    let (mut at, mut parts) = (12, vec![]);
    while at + 8 <= b.len() {
        let len = u(at);
        if len % 4 != 0 {
            found.push(format!("the chunk at {at} is not padded to 4 bytes"));
        }
        let Some(d) = b.get(at + 8..at + 8 + len) else {
            found.push(format!("the chunk at {at} is longer than the file"));
            break;
        };
        parts.push((&b[at + 4..at + 8], d));
        at += 8 + len;
    }
    if parts.first().is_none_or(|p| p.0 != b"JSON") {
        found.push("the first chunk is not JSON".into());
    }
    (parts.first().map_or(&[], |p| p.1), parts.get(1).filter(|p| p.0 == b"BIN\0").map(|p| p.1))
}

const PARTS: &[(&str, &[&str])] = &[
    ("accessors", &["bufferView", "byteOffset", "componentType", "normalized", "count", "type", "max", "min", "sparse"]),
    ("animations", &["channels", "samplers"]),
    ("buffers", &["uri", "byteLength"]),
    ("bufferViews", &["buffer", "byteOffset", "byteLength", "byteStride", "target"]),
    ("cameras", &["orthographic", "perspective", "type"]),
    ("images", &["uri", "mimeType", "bufferView"]),
    ("materials", &["pbrMetallicRoughness", "normalTexture", "occlusionTexture", "emissiveTexture", "emissiveFactor", "alphaMode", "alphaCutoff", "doubleSided"]),
    ("meshes", &["primitives", "weights"]),
    ("nodes", &["camera", "children", "skin", "matrix", "mesh", "rotation", "scale", "translation", "weights"]),
    ("samplers", &["magFilter", "minFilter", "wrapS", "wrapT"]),
    ("scenes", &["nodes"]),
    ("skins", &["inverseBindMatrices", "skeleton", "joints"]),
    ("textures", &["sampler", "source"]),
];

impl Check<'_> {
    fn bad(&mut self, at: impl std::fmt::Display, what: impl std::fmt::Display) {
        if self.found.len() < 500 {
            self.found.push(format!("{at}: {what}"));
        }
    }
    fn len(&self, what: &str) -> usize {
        list(&self.j[what]).len()
    }
    /// A reference into one of the lists.
    fn refer(&mut self, at: &str, v: &Value, what: &str) -> Option<usize> {
        if v.is_null() {
            return None;
        }
        let i = v.as_u64().map(|u| u as usize).filter(|i| *i < self.len(what));
        if i.is_none() {
            self.bad(at, format!("{v} is not one of the {} {what}", self.len(what)));
        }
        i
    }
    fn range(&mut self, at: &str, v: &Value, lo: f64, hi: f64) {
        if !v.is_null() && !v.as_f64().is_some_and(|x| x >= lo && x <= hi) {
            self.bad(at, format!("{v} is not between {lo} and {hi}"));
        }
    }
    fn vector(&mut self, at: &str, v: &Value, n: usize, lo: f64, hi: f64) {
        if v.is_null() {
            return;
        }
        if list(v).len() != n {
            self.bad(at, format!("{n} numbers expected"));
        }
        for x in list(v) {
            self.range(at, x, lo, hi);
        }
    }

    fn all(&mut self) {
        let j = self.j;
        if j["asset"]["version"] != "2.0" {
            self.bad("/asset", "version must be \"2.0\"");
        }
        for (k, v) in j.as_object().into_iter().flatten() {
            match PARTS.iter().find(|p| p.0 == k) {
                Some((_, known)) => {
                    if list(v).is_empty() {
                        self.bad(format!("/{k}"), "an empty list");
                    }
                    for (i, x) in list(v).iter().enumerate() {
                        for f in x.as_object().into_iter().flatten().map(|x| x.0) {
                            if !known.contains(&&**f) && !["name", "extensions", "extras"].contains(&&**f) {
                                self.bad(format!("/{k}/{i}"), format!("unknown property \"{f}\""));
                            }
                        }
                    }
                }
                None if ["asset", "scene", "extensions", "extras", "extensionsUsed", "extensionsRequired"].contains(&&**k) => {}
                None => self.bad("", format!("unknown property \"{k}\"")),
            }
        }
        self.extensions("", j);
        let used: BTreeSet<String> = list(&j["extensionsUsed"]).iter().map(|e| str_of(e).to_string()).collect();
        for e in self.used.clone().difference(&used) {
            self.bad("/extensionsUsed", format!("{e} is missing"));
        }
        for e in list(&j["extensionsRequired"]) {
            if !used.contains(str_of(e)) {
                self.bad("/extensionsRequired", format!("{e} is not in extensionsUsed"));
            }
        }
        if j.get("extensionsUsed").is_some_and(|e| list(e).is_empty()) {
            self.bad("/extensionsUsed", "an empty list");
        }
        self.views();
        self.accessors();
        self.pictures();
        self.materials();
        self.meshes();
        self.nodes();
        self.skins();
        self.animations();
        self.others();
        self.character();
    }
    fn extensions(&mut self, at: &str, v: &Value) {
        match v {
            Value::Object(m) => {
                for (k, v) in m {
                    if k == "extensions" {
                        for (e, _) in v.as_object().into_iter().flatten() {
                            self.used.insert(e.clone());
                            if e.starts_with("KHR_materials_") && e != "KHR_materials_variants" && !(at.starts_with("/materials/") && at.matches('/').count() == 2) {
                                self.bad(at, format!("{e} belongs into a material"));
                            }
                            if e == "KHR_texture_transform" && !at.to_lowercase().ends_with("texture") {
                                self.bad(at, format!("{e} belongs into a texture reference"));
                            }
                        }
                    }
                    if k != "extras" {
                        self.extensions(&format!("{at}/{k}"), v);
                    }
                }
            }
            Value::Array(a) => a.iter().enumerate().for_each(|(i, v)| self.extensions(&format!("{at}/{i}"), v)),
            _ => {}
        }
    }

    fn views(&mut self) {
        for (i, v) in list(&self.j["bufferViews"]).iter().enumerate() {
            let at = format!("/bufferViews/{i}");
            let Some(b) = self.refer(&at, &v["buffer"], "buffers") else {
                self.bad(&at, "needs a buffer");
                continue;
            };
            let (from, len) = (index(&v["byteOffset"]).unwrap_or(0), index(&v["byteLength"]).unwrap_or(0));
            if len == 0 {
                self.bad(&at, "byteLength must be at least 1");
            }
            if from + len > index(&self.j["buffers"][b]["byteLength"]).unwrap_or(0) {
                self.bad(&at, "reaches past the end of its buffer");
            }
            if !v["target"].is_null() && ![34962, 34963].contains(&v["target"].as_u64().unwrap_or(0)) {
                self.bad(&at, "impossible target");
            }
            if let Some(s) = index(&v["byteStride"]) {
                if !(4..=252).contains(&s) || s % 4 != 0 {
                    self.bad(&at, format!("byteStride {s} must be a multiple of 4 from 4 to 252"));
                }
                if v["target"] == 34963 {
                    self.bad(&at, "indices cannot have a byteStride");
                }
            }
        }
    }
    /// Numbers of a piece of a view.
    fn numbers(&mut self, at: &str, view: usize, offset: usize, count: usize, n: usize, component: u64) -> Option<Vec<f64>> {
        let v = &self.j["bufferViews"][view];
        if v["extensions"].as_object().is_some_and(|e| e.keys().any(|k| k.contains("meshopt"))) {
            // packed; not looked into
            return None;
        }
        let size = match component { 5120 | 5121 => 1, 5122 | 5123 => 2, 5125 | 5126 => 4, _ => return None };
        let start = index(&v["byteOffset"]).unwrap_or(0) + offset;
        if start % size != 0 || offset % size != 0 {
            self.bad(at, format!("its data does not start at a multiple of {size} bytes"));
        }
        let stride = index(&v["byteStride"]).unwrap_or(size * n);
        if stride < size * n {
            self.bad(at, "byteStride is smaller than one element");
        }
        let need = (count - 1).checked_mul(stride)?.checked_add(size * n)?;
        if offset + need > index(&v["byteLength"]).unwrap_or(0) {
            self.bad(at, "reaches past the end of its bufferView");
            return None;
        }
        let b = self.buffers.get(index(&v["buffer"])?)?.get(start..start + need)?;
        let mut out = Vec::with_capacity(count * n);
        for i in 0..count {
            for k in 0..n {
                let p = i * stride + k * size;
                let p = &b[p..p + size];
                out.push(match component {
                    5120 => p[0] as i8 as f64,
                    5121 => p[0] as f64,
                    5122 => i16::from_le_bytes([p[0], p[1]]) as f64,
                    5123 => u16::from_le_bytes([p[0], p[1]]) as f64,
                    5125 => u32::from_le_bytes(p.try_into().unwrap()) as f64,
                    _ => f32::from_le_bytes(p.try_into().unwrap()) as f64,
                });
            }
        }
        Some(out)
    }
    fn accessors(&mut self) {
        for (i, a) in list(&self.j["accessors"]).iter().enumerate() {
            let at = format!("/accessors/{i}");
            let d = self.accessor(&at, a);
            self.data.push(d);
        }
    }
    fn accessor(&mut self, at: &str, a: &Value) -> Option<Data> {
        let n = match str_of(&a["type"]) { "SCALAR" => 1, "VEC2" => 2, "VEC3" => 3, "VEC4" | "MAT2" => 4, "MAT3" => 9, "MAT4" => 16, _ => 0 };
        let component = a["componentType"].as_u64().unwrap_or(0);
        let count = index(&a["count"]).unwrap_or(0);
        if n == 0 || ![5120, 5121, 5122, 5123, 5125, 5126].contains(&component) || count == 0 {
            self.bad(at, "needs a type, a componentType and a count of at least 1");
            return None;
        }
        let normalized = flag(&a["normalized"]);
        if normalized && component >= 5125 {
            self.bad(at, "these numbers cannot be normalized");
        }
        if count > 100_000_000 {
            return None;
        }
        let mut v = match self.refer(at, &a["bufferView"], "bufferViews") {
            Some(view) => self.numbers(at, view, index(&a["byteOffset"]).unwrap_or(0), count, n, component)?,
            None => vec![0.0; count * n],
        };
        let s = &a["sparse"];
        if !s.is_null() {
            let c = index(&s["count"]).unwrap_or(0);
            if c == 0 || c > count {
                self.bad(at, "impossible sparse count");
                return None;
            }
            let part = |k: &str| (index(&s[k]["bufferView"]), index(&s[k]["byteOffset"]).unwrap_or(0));
            let ((iv, io), (vv, vo)) = (part("indices"), part("values"));
            for view in [iv, vv].into_iter().flatten() {
                if !self.j["bufferViews"][view]["target"].is_null() || !self.j["bufferViews"][view]["byteStride"].is_null() {
                    self.bad(at, "sparse data cannot have a target or byteStride");
                }
            }
            let i = self.numbers(at, iv?, io, c, 1, s["indices"]["componentType"].as_u64()?)?;
            let x = self.numbers(at, vv?, vo, c, n, component)?;
            if i.windows(2).any(|w| w[1] <= w[0]) || i.last().is_some_and(|l| *l as usize >= count) {
                self.bad(at, "sparse indices must increase and stay inside");
                return None;
            }
            for (i, x) in i.iter().zip(x.chunks_exact(n)) {
                v[*i as usize * n..][..n].copy_from_slice(x);
            }
        }
        if v.iter().any(|x| !x.is_finite()) {
            self.bad(at, "has numbers that are not finite");
        }
        for (k, f) in [("min", f64::min as fn(f64, f64) -> f64), ("max", f64::max)] {
            let m = &a[k];
            if m.is_null() {
                continue;
            }
            let real: Vec<f64> = (0..n).map(|c| v.iter().skip(c).step_by(n).copied().reduce(f).unwrap()).collect();
            let said: Vec<f64> = list(m).iter().map(|x| x.as_f64().unwrap_or(f64::NAN)).collect();
            if said.len() != n || said.iter().zip(&real).any(|(a, b)| if component == 5126 { *a as f32 != *b as f32 } else { a != b }) {
                self.bad(at, format!("{k} says {said:?}, the data {real:?}"));
            }
        }
        Some(Data { v, n, component, normalized, count })
    }

    fn pictures(&mut self) {
        for (i, m) in list(&self.j["images"]).iter().enumerate() {
            let at = format!("/images/{i}");
            if m["uri"].is_null() == m["bufferView"].is_null() {
                self.bad(&at, "needs either a uri or a bufferView");
            }
            let Some(v) = self.refer(&at, &m["bufferView"], "bufferViews") else { continue };
            let v = &self.j["bufferViews"][v];
            if !v["target"].is_null() || !v["byteStride"].is_null() {
                self.bad(&at, "a picture's bufferView cannot have a target or byteStride");
            }
            let from = index(&v["byteOffset"]).unwrap_or(0);
            let b = self.buffers.get(index(&v["buffer"]).unwrap_or(0)).and_then(|b| b.get(from..)).unwrap_or(&[]);
            let fits = match str_of(&m["mimeType"]) {
                "image/png" => b.starts_with(b"\x89PNG\r\n\x1a\n"),
                "image/jpeg" => b.starts_with(&[0xff, 0xd8, 0xff]),
                "image/webp" => b.starts_with(b"RIFF"),
                "image/ktx2" => b.starts_with(&[0xab, b'K', b'T', b'X']),
                _ => false,
            };
            if !fits {
                self.bad(&at, "mimeType is missing or does not fit the data");
            }
        }
        for (i, s) in list(&self.j["samplers"]).iter().enumerate() {
            let ok = |k: &str, all: &[u64]| s[k].is_null() || s[k].as_u64().is_some_and(|v| all.contains(&v));
            if !(ok("magFilter", &[9728, 9729]) && ok("minFilter", &[9728, 9729, 9984, 9985, 9986, 9987]) && ok("wrapS", &[33071, 33648, 10497]) && ok("wrapT", &[33071, 33648, 10497])) {
                self.bad(format!("/samplers/{i}"), "impossible filter or wrap mode");
            }
        }
        for (i, t) in list(&self.j["textures"]).iter().enumerate() {
            let at = format!("/textures/{i}");
            self.refer(&at, &t["sampler"], "samplers");
            self.refer(&at, &t["source"], "images");
        }
    }
    /// Check the references to textures below `v` and note the sets of UVs they need.
    fn textures(&mut self, at: &str, v: &Value, sets: &mut BTreeSet<usize>) {
        for (k, x) in v.as_object().into_iter().flatten() {
            let at = format!("{at}/{k}");
            if k.ends_with("Texture") {
                if self.refer(&at, &x["index"], "textures").is_none() {
                    self.bad(&at, "needs an index");
                }
                let t = &x["extensions"]["KHR_texture_transform"];
                self.vector(&at, &t["offset"], 2, -1e30, 1e30);
                self.vector(&at, &t["scale"], 2, -1e30, 1e30);
                // the matcap is looked up by direction
                if k != "matcapTexture" {
                    sets.insert(index(&t["texCoord"]).or(index(&x["texCoord"])).unwrap_or(0));
                }
            } else if k != "extras" {
                self.textures(&at, x, sets);
            }
        }
    }
    fn materials(&mut self) {
        for (i, m) in list(&self.j["materials"]).iter().enumerate() {
            let at = format!("/materials/{i}");
            self.textures(&at, m, &mut BTreeSet::new());
            let p = &m["pbrMetallicRoughness"];
            self.vector(&at, &p["baseColorFactor"], 4, 0.0, 1.0);
            self.range(&at, &p["metallicFactor"], 0.0, 1.0);
            self.range(&at, &p["roughnessFactor"], 0.0, 1.0);
            self.vector(&at, &m["emissiveFactor"], 3, 0.0, 1.0);
            self.range(&at, &m["occlusionTexture"]["strength"], 0.0, 1.0);
            self.range(&at, &m["alphaCutoff"], 0.0, 1e30);
            if !m["alphaCutoff"].is_null() && m["alphaMode"] != "MASK" {
                self.bad(&at, "alphaCutoff without alphaMode MASK");
            }
            if !m["alphaMode"].is_null() && !["OPAQUE", "MASK", "BLEND"].contains(&str_of(&m["alphaMode"])) {
                self.bad(&at, "impossible alphaMode");
            }
            let x = &m["extensions"];
            const LIMITS: &[(&str, &str, f64, f64)] = &[
                ("transmission", "transmissionFactor", 0.0, 1.0), ("clearcoat", "clearcoatFactor", 0.0, 1.0), ("clearcoat", "clearcoatRoughnessFactor", 0.0, 1.0), ("sheen", "sheenRoughnessFactor", 0.0, 1.0), ("specular", "specularFactor", 0.0, 1.0),
                ("volume", "thicknessFactor", 0.0, 1e30), ("volume", "attenuationDistance", 1e-30, 1e30), ("emissive_strength", "emissiveStrength", 0.0, 1e30), ("iridescence", "iridescenceFactor", 0.0, 1.0), ("iridescence", "iridescenceIor", 1.0, 1e30),
                ("iridescence", "iridescenceThicknessMinimum", 0.0, 1e30), ("iridescence", "iridescenceThicknessMaximum", 0.0, 1e30), ("anisotropy", "anisotropyStrength", 0.0, 1.0), ("dispersion", "dispersion", 0.0, 1e30),
            ];
            for (e, k, lo, hi) in LIMITS {
                self.range(&format!("{at}/{k}"), &x[format!("KHR_materials_{e}")][*k], *lo, *hi);
            }
            let ior = &x["KHR_materials_ior"]["ior"];
            if ior.as_f64().is_some_and(|v| v != 0.0 && v < 1.0) {
                self.bad(&at, format!("ior {ior} must be 0 or at least 1"));
            }
            self.vector(&at, &x["KHR_materials_sheen"]["sheenColorFactor"], 3, 0.0, 1.0);
            self.vector(&at, &x["KHR_materials_specular"]["specularColorFactor"], 3, 0.0, 1e30);
            self.vector(&at, &x["KHR_materials_volume"]["attenuationColor"], 3, 0.0, 1.0);
            let t = &x["VRMC_materials_mtoon"];
            if !t.is_null() {
                if t["specVersion"] != "1.0" {
                    self.bad(&at, "MToon needs specVersion \"1.0\"");
                }
                self.range(&at, &t["shadingShiftFactor"], -1.0, 1.0);
                self.range(&at, &t["shadingToonyFactor"], 0.0, 1.0);
                self.range(&at, &t["giEqualizationFactor"], 0.0, 1.0);
                self.range(&at, &t["outlineWidthFactor"], 0.0, 1e30);
                self.range(&at, &t["outlineLightingMixFactor"], 0.0, 1.0);
                self.range(&at, &t["rimLightingMixFactor"], 0.0, 1.0);
                self.range(&at, &t["parametricRimFresnelPowerFactor"], 0.0, 1e30);
                self.vector(&at, &t["shadeColorFactor"], 3, 0.0, 1.0);
                self.vector(&at, &t["outlineColorFactor"], 3, 0.0, 1.0);
                self.range(&at, &t["renderQueueOffsetNumber"], if m["alphaMode"] == "BLEND" { -9.0 } else { 0.0 }, if m["alphaMode"] == "BLEND" { 9.0 } else { 0.0 });
            }
        }
    }

    fn data(&self, i: Option<usize>) -> Option<&Data> {
        self.data.get(i?)?.as_ref()
    }
    /// One vertex attribute; gives the number of vertices.
    fn attribute(&mut self, at: &str, k: &str, v: &Value, target: bool) -> Option<usize> {
        let i = self.refer(at, v, "accessors")?;
        let a = &self.j["accessors"][i];
        if let Some(view) = index(&a["bufferView"]) {
            let v = &self.j["bufferViews"][view];
            if v["target"] != 34962 && !v["target"].is_null() {
                self.bad(at, "vertex data in a bufferView that is not for vertices");
            }
            let size = match a["componentType"].as_u64() { Some(5120 | 5121) => 1, Some(5122 | 5123) => 2, _ => 4 };
            let n = self.data(Some(i)).map_or(4, |d| d.n);
            if (size * n) % 4 != 0 && v["byteStride"].is_null() || index(&a["byteOffset"]).unwrap_or(0) % 4 != 0 || index(&v["byteOffset"]).unwrap_or(0) % 4 != 0 && size < 4 && target {
                self.bad(at, "vertex data must be aligned to 4 bytes");
            }
        }
        if k == "POSITION" && (a["min"].is_null() || a["max"].is_null()) {
            self.bad(at, "POSITION needs min and max");
        }
        let quantized = list(&self.j["extensionsUsed"]).iter().any(|e| e == "KHR_mesh_quantization");
        let d = self.data(Some(i))?;
        let (n, f, norm) = (d.n, d.component == 5126, d.normalized);
        let count = d.count;
        let color = norm && [5121, 5123].contains(&d.component);
        let (base, _) = k.rsplit_once('_').filter(|(b, _)| !b.is_empty()).unwrap_or((k, ""));
        let ok = match base {
            "POSITION" | "NORMAL" => n == 3 && (f || quantized),
            "TANGENT" => n == if target { 3 } else { 4 } && (f || quantized),
            "TEXCOORD" => n == 2 && (f || color || quantized),
            "COLOR" => (n == 3 || n == 4) && (f || color),
            "WEIGHTS" => n == 4 && (f || color),
            "JOINTS" => n == 4 && !norm && [5121, 5123].contains(&d.component),
            _ if k.starts_with('_') => d.component != 5125,
            _ => false,
        };
        let long = |r: &[f64]| (r[..3].iter().map(|x| x * x).sum::<f64>().sqrt() - 1.0).abs() > 5e-3;
        let off = if (base == "NORMAL" || base == "TANGENT") && f && !target { d.rows().filter(|r| long(r)).count() } else { 0 };
        let colors = base == "COLOR" && f && d.v.iter().any(|x| *x < 0.0);
        if !ok {
            self.bad(at, format!("{k} cannot have this type"));
        }
        if off > 0 {
            self.bad(at, format!("{off} of {k} do not have length 1"));
        }
        if colors {
            self.bad(at, "negative colours");
        }
        Some(count)
    }
    fn meshes(&mut self) {
        for (i, m) in list(&self.j["meshes"]).iter().enumerate() {
            let at = format!("/meshes/{i}");
            if list(&m["primitives"]).is_empty() {
                self.bad(&at, "needs primitives");
            }
            let mut morphs = BTreeSet::new();
            for (k, p) in list(&m["primitives"]).iter().enumerate() {
                let at = format!("{at}/primitives/{k}");
                morphs.insert(list(&p["targets"]).len());
                self.primitive(&at, p);
            }
            if morphs.len() > 1 {
                self.bad(&at, "all primitives need the same number of targets");
            }
            let n = morphs.first().copied().unwrap_or(0);
            if !m["weights"].is_null() && list(&m["weights"]).len() != n {
                self.bad(&at, "as many weights as targets are needed");
            }
            if !m["extras"]["targetNames"].is_null() && list(&m["extras"]["targetNames"]).len() != n {
                self.bad(&at, "as many targetNames as targets are needed");
            }
        }
    }
    fn primitive(&mut self, at: &str, p: &Value) {
        let empty = serde_json::Map::new();
        let a = p["attributes"].as_object().unwrap_or(&empty);
        if a.is_empty() {
            self.bad(at, "needs attributes");
        }
        let mut counts = BTreeSet::new();
        for (k, v) in a {
            counts.extend(self.attribute(&format!("{at}/{k}"), k, v, false));
        }
        for base in ["TEXCOORD", "COLOR", "JOINTS", "WEIGHTS"] {
            let have: BTreeSet<&str> = a.keys().filter_map(|k| k.strip_prefix(base)?.strip_prefix('_')).collect();
            if (0..have.len()).any(|i| !have.contains(&*i.to_string())) {
                self.bad(at, format!("the sets of {base} must be numbered from 0"));
            }
        }
        if a.keys().filter(|k| k.starts_with("JOINTS")).count() != a.keys().filter(|k| k.starts_with("WEIGHTS")).count() {
            self.bad(at, "JOINTS and WEIGHTS must come in pairs");
        }
        if counts.len() > 1 {
            self.bad(at, "attributes of different length");
        }
        let verts = counts.first().copied().unwrap_or(0);
        // ---- triangles
        let mode = p["mode"].as_u64().unwrap_or(4);
        let mut n = verts;
        if let Some(i) = self.refer(&format!("{at}/indices"), &p["indices"], "accessors") {
            let view = index(&self.j["accessors"][i]["bufferView"]).map(|v| self.j["bufferViews"][v]["target"].clone());
            if view.is_some_and(|t| t != 34963 && !t.is_null()) {
                self.bad(at, "indices in a bufferView that is not for indices");
            }
            if let Some(d) = self.data(Some(i)) {
                n = d.count;
                let top = d.v.iter().copied().fold(0.0, f64::max);
                let most = match d.component { 5121 => 255.0, 5123 => 65535.0, 5125 => u32::MAX as f64, _ => -1.0 };
                let bad = d.n != 1 || d.normalized || most < 0.0;
                if bad {
                    self.bad(at, "indices must be unsigned whole numbers");
                } else if top >= verts as f64 || top == most {
                    self.bad(at, format!("index {top} is too high"));
                }
            }
        }
        let known = verts > 0 && (p["indices"].is_null() || self.data(index(&p["indices"])).is_some());
        if known && (mode > 6 || match mode { 1 => n % 2 != 0 || n < 2, 2 | 3 => n < 2, 4 => n % 3 != 0 || n < 3, 5 | 6 => n < 3, _ => n < 1 }) {
            self.bad(at, format!("{n} vertices do not fit mode {mode}"));
        }
        if let Some(m) = self.refer(at, &p["material"], "materials") {
            let mut sets = BTreeSet::new();
            let before = self.found.len();
            self.textures("", &self.j["materials"][m], &mut sets);
            self.found.truncate(before);
            for s in sets {
                if !a.contains_key(&format!("TEXCOORD_{s}")) {
                    self.bad(at, format!("material {m} needs TEXCOORD_{s}"));
                }
            }
        }
        // ---- shape keys
        let mut kinds = BTreeSet::new();
        for (i, t) in list(&p["targets"]).iter().enumerate() {
            let at = format!("{at}/targets/{i}");
            kinds.insert(t.as_object().map(|t| t.keys().cloned().collect::<BTreeSet<_>>()));
            for (k, v) in t.as_object().into_iter().flatten() {
                if !["POSITION", "NORMAL", "TANGENT"].contains(&&**k) && !k.starts_with("TEXCOORD") && !k.starts_with("COLOR") && !k.starts_with('_') || !a.contains_key(k) {
                    self.bad(&at, format!("{k} cannot be changed here"));
                }
                if self.attribute(&at, k, v, true).is_some_and(|c| c != verts) {
                    self.bad(&at, "another number of vertices than the mesh");
                }
            }
        }
        if kinds.len() > 1 {
            self.bad(at, "all targets need the same attributes");
        }
    }

    fn nodes(&mut self) {
        let nodes = list(&self.j["nodes"]);
        let mut parent = vec![None; nodes.len()];
        for (i, n) in nodes.iter().enumerate() {
            let at = format!("/nodes/{i}");
            if n.get("children").is_some_and(|c| list(c).is_empty()) {
                self.bad(&at, "an empty list of children");
            }
            for c in list(&n["children"]) {
                if let Some(c) = self.refer(&at, c, "nodes") {
                    if parent[c].replace(i).is_some() {
                        self.bad(format!("/nodes/{c}"), "has two parents");
                    }
                }
            }
            if !n["matrix"].is_null() && ["translation", "rotation", "scale"].iter().any(|k| !n[*k].is_null()) {
                self.bad(&at, "matrix together with translation, rotation or scale");
            }
            self.vector(&at, &n["translation"], 3, -1e30, 1e30);
            self.vector(&at, &n["scale"], 3, -1e30, 1e30);
            self.vector(&at, &n["rotation"], 4, -1.0, 1.0);
            let q: f64 = list(&n["rotation"]).iter().filter_map(|x| x.as_f64()).map(|x| x * x).sum();
            if !n["rotation"].is_null() && (q.sqrt() - 1.0).abs() > 1e-4 {
                self.bad(&at, "the rotation does not have length 1");
            }
            self.refer(&at, &n["camera"], "cameras");
            let mesh = self.refer(&at, &n["mesh"], "meshes");
            let skin = self.refer(&at, &n["skin"], "skins");
            let first = mesh.map_or(&Value::Null, |m| &self.j["meshes"][m]["primitives"][0]);
            if !n["weights"].is_null() && list(&n["weights"]).len() != list(&first["targets"]).len() {
                self.bad(&at, "as many weights as the mesh has targets are needed");
            }
            if skin.is_some() != first["attributes"].get("JOINTS_0").is_some() {
                self.bad(&at, "a skin and a mesh with JOINTS belong together");
            }
            if let Some(s) = skin.zip(mesh) {
                self.weights(&at, s.0, s.1);
            }
        }
        for i in 0..nodes.len() {
            let (mut at, mut steps) = (Some(i), 0);
            while let Some(p) = at.filter(|_| steps <= nodes.len()) {
                (at, steps) = (parent[p], steps + 1);
            }
            if steps > nodes.len() {
                self.bad(format!("/nodes/{i}"), "is its own ancestor");
                return;
            }
            if !nodes[i]["skin"].is_null() && parent[i].is_some() {
                self.bad(format!("/nodes/{i}"), "a mesh with a skin should not have a parent");
            }
        }
        for (i, s) in list(&self.j["scenes"]).iter().enumerate() {
            let mut seen = HashSet::new();
            for n in list(&s["nodes"]) {
                let at = format!("/scenes/{i}");
                if let Some(n) = self.refer(&at, n, "nodes") {
                    if parent[n].is_some() || !seen.insert(n) {
                        self.bad(&at, format!("node {n} is not a root, or listed twice"));
                    }
                }
            }
        }
        self.refer("/scene", &self.j["scene"], "scenes");
    }
    /// Joint numbers and weights of a mesh with a skin.
    fn weights(&mut self, at: &str, skin: usize, mesh: usize) {
        let joints = list(&self.j["skins"][skin]["joints"]).len() as f64;
        for p in list(&self.j["meshes"][mesh]["primitives"]) {
            let a = &p["attributes"];
            let sets: Vec<(&Data, &Data)> = (0..).map_while(|k| Some((self.data(index(&a[format!("JOINTS_{k}")]))?, self.data(index(&a[format!("WEIGHTS_{k}")]))?))).filter(|s| s.0.n == 4 && s.1.n == 4).collect();
            let Some(first) = sets.first() else { continue };
            let (mut high, mut sum, mut twice, mut idle) = (0, 0, 0, 0);
            for v in 0..first.0.count {
                let all: Vec<(f64, f64)> = sets.iter().filter(|s| s.0.count > v && s.1.count > v).flat_map(|(j, w)| (0..4).map(move |k| {
                    let x = w.v[v * 4 + k];
                    (j.v[v * 4 + k], match w.component { 5121 => x / 255.0, 5123 => x / 65535.0, _ => x })
                })).collect();
                high += all.iter().any(|x| x.0 >= joints) as usize;
                idle += all.iter().any(|x| x.0 != 0.0 && x.1 == 0.0) as usize;
                let live = all.iter().filter(|x| x.1 != 0.0).count();
                sum += ((all.iter().map(|x| x.1).sum::<f64>() - 1.0).abs() > 2e-7 * live.max(1) as f64 && first.1.component == 5126 || all.iter().any(|x| x.1 < 0.0)) as usize;
                let mut j: Vec<u64> = all.iter().filter(|x| x.1 != 0.0).map(|x| x.0 as u64).collect();
                j.sort_unstable();
                twice += j.windows(2).any(|w| w[0] == w[1]) as usize;
            }
            for (n, what) in [(high, "joints that the skin does not have"), (sum, "weights that do not add up to 1"), (twice, "a joint twice"), (idle, "joints without weight that are not 0")] {
                if n > 0 {
                    self.bad(at, format!("{n} vertices have {what}"));
                }
            }
        }
    }
    fn skins(&mut self) {
        for (i, s) in list(&self.j["skins"]).iter().enumerate() {
            let at = format!("/skins/{i}");
            let joints = list(&s["joints"]);
            if joints.is_empty() || joints.iter().map(|j| j.to_string()).collect::<HashSet<_>>().len() != joints.len() {
                self.bad(&at, "needs joints, each once");
            }
            for j in joints {
                self.refer(&at, j, "nodes");
            }
            self.refer(&at, &s["skeleton"], "nodes");
            if let Some(m) = self.refer(&at, &s["inverseBindMatrices"], "accessors") {
                if let Some(d) = self.data(Some(m)) {
                    let ok = d.n == 16 && d.component == 5126 && d.count >= joints.len();
                    let affine = d.rows().all(|r| r.len() == 16 && [r[3], r[7], r[11], r[15]] == [0.0, 0.0, 0.0, 1.0]);
                    if !ok || !affine {
                        self.bad(&at, "inverseBindMatrices must be one MAT4 per joint, with 0 0 0 1 at the end");
                    }
                }
            }
        }
    }
    fn animations(&mut self) {
        for (i, a) in list(&self.j["animations"]).iter().enumerate() {
            let at = format!("/animations/{i}");
            if list(&a["channels"]).is_empty() || list(&a["samplers"]).is_empty() {
                self.bad(&at, "needs channels and samplers");
            }
            let mut seen = HashSet::new();
            for (k, c) in list(&a["channels"]).iter().enumerate() {
                let at = format!("{at}/channels/{k}");
                let t = &c["target"];
                if t["path"] != "pointer" && !seen.insert(t.to_string()) {
                    self.bad(&at, "another channel moves the same thing");
                }
                let s = &a["samplers"][index(&c["sampler"]).unwrap_or(usize::MAX)];
                if s.is_null() {
                    self.bad(&at, "impossible sampler");
                    continue;
                }
                let (Some(x), Some(y)) = (self.refer(&at, &s["input"], "accessors"), self.refer(&at, &s["output"], "accessors")) else { continue };
                for v in [x, y] {
                    if let Some(v) = index(&self.j["accessors"][v]["bufferView"]) {
                        if !self.j["bufferViews"][v]["target"].is_null() {
                            self.bad(&at, "animation data cannot have a target");
                        }
                    }
                }
                if self.j["accessors"][x]["min"].is_null() || self.j["accessors"][x]["max"].is_null() {
                    self.bad(&at, "the times need min and max");
                }
                let way = str_of(&s["interpolation"]);
                if !["", "LINEAR", "STEP", "CUBICSPLINE"].contains(&way) {
                    self.bad(&at, "impossible interpolation");
                }
                let node = self.refer(&at, &t["node"], "nodes");
                let path = str_of(&t["path"]);
                if node.is_some_and(|n| !self.j["nodes"][n]["matrix"].is_null()) {
                    self.bad(&at, "a node with a matrix cannot be animated");
                }
                let targets = node.and_then(|n| index(&self.j["nodes"][n]["mesh"])).map_or(0, |m| list(&self.j["meshes"][m]["primitives"][0]["targets"]).len());
                let (Some(x), Some(y)) = (self.data(Some(x)), self.data(Some(y))) else { continue };
                let times = x.n == 1 && x.component == 5126 && x.v.windows(2).all(|w| w[1] > w[0]) && x.v[0] >= 0.0;
                let per = if way == "CUBICSPLINE" { 3 } else { 1 };
                let (n, count) = match path {
                    "translation" | "scale" => (3, x.count * per),
                    "rotation" => (4, x.count * per),
                    "weights" => (1, x.count * per * targets),
                    "pointer" => (y.n, y.count),
                    _ => (0, 0),
                };
                let fits = y.n == n && y.count == count;
                let long = path == "rotation" && per == 1 && y.component == 5126 && y.rows().any(|r| (r.iter().map(|x| x * x).sum::<f64>().sqrt() - 1.0).abs() > 1e-3);
                if !times {
                    self.bad(&at, "the times must be increasing seconds from 0 on");
                }
                if !fits {
                    self.bad(&at, format!("the values do not fit {path}"));
                }
                if long {
                    self.bad(&at, "rotations that do not have length 1");
                }
            }
        }
    }
    fn others(&mut self) {
        for (i, c) in list(&self.j["cameras"]).iter().enumerate() {
            let at = format!("/cameras/{i}");
            let kind = str_of(&c["type"]);
            let v = &c[kind];
            if !["perspective", "orthographic"].contains(&kind) || v.is_null() {
                self.bad(&at, "needs a type and its settings");
                continue;
            }
            let (near, far) = (v["znear"].as_f64().unwrap_or(-1.0), v["zfar"].as_f64());
            let ortho = kind == "orthographic";
            if near < 0.0 || (near == 0.0 && !ortho) || far.is_some_and(|f| f <= near) || (ortho && far.is_none()) {
                self.bad(&at, "impossible znear or zfar");
            }
            let ok = |k: &str| v[k].as_f64().is_some_and(|x| x > 0.0);
            if if ortho { !ok("xmag") || !ok("ymag") } else { !ok("yfov") || v["yfov"].as_f64() >= Some(std::f64::consts::PI) || !(v["aspectRatio"].is_null() || ok("aspectRatio")) } {
                self.bad(&at, "impossible size of the picture");
            }
        }
        let lights = list(&self.j["extensions"]["KHR_lights_punctual"]["lights"]);
        for (i, l) in lights.iter().enumerate() {
            let at = format!("/extensions/KHR_lights_punctual/lights/{i}");
            if !["directional", "point", "spot"].contains(&str_of(&l["type"])) {
                self.bad(&at, "impossible type");
            }
            self.vector(&at, &l["color"], 3, 0.0, 1.0);
            self.range(&at, &l["intensity"], 0.0, 1e30);
            let s = &l["spot"];
            let (a, b) = (num(&s["innerConeAngle"], 0.0), num(&s["outerConeAngle"], std::f32::consts::FRAC_PI_4));
            if (l["type"] == "spot") == s.is_null() || a < 0.0 || a >= b || b > std::f32::consts::FRAC_PI_2 + 1e-6 {
                self.bad(&at, "impossible spot angles");
            }
        }
        for (i, n) in list(&self.j["nodes"]).iter().enumerate() {
            let l = &n["extensions"]["KHR_lights_punctual"]["light"];
            if !l.is_null() && index(l).is_none_or(|l| l >= lights.len()) {
                self.bad(format!("/nodes/{i}"), "impossible light");
            }
        }
    }
    /// VRM 1.0: bones, licence, expressions, springs, constraints.
    fn character(&mut self) {
        let j = self.j;
        let v = &j["extensions"]["VRMC_vrm"];
        let word = |c: &mut Self, at: &str, v: &Value, all: &[&str]| {
            if !v.is_null() && !all.contains(&str_of(v)) {
                c.bad(at, format!("{v} is not one of {}", all.join(", ")));
            }
        };
        if v.is_object() {
            let at = "/extensions/VRMC_vrm";
            if v["specVersion"] != "1.0" {
                self.bad(at, "specVersion must be \"1.0\"");
            }
            let m = &v["meta"];
            if str_of(&m["name"]).is_empty() || list(&m["authors"]).is_empty() || list(&m["authors"]).iter().any(|a| str_of(a).is_empty()) || str_of(&m["licenseUrl"]) != "https://vrm.dev/licenses/1.0/" {
                self.bad(at, "meta needs a name, authors and the licenseUrl of VRM 1.0");
            }
            for (k, all) in LICENCE_WORDS {
                word(self, at, &m[*k], all);
            }
            // ---- bones: each its own node, below the bone it belongs to
            let bones: Vec<(&str, usize)> = v["humanoid"]["humanBones"].as_object().into_iter().flatten().filter_map(|(k, b)| Some((&**k, self.refer(at, &b["node"], "nodes")?))).collect();
            for b in ["hips", "spine", "head", "leftUpperArm", "leftLowerArm", "leftHand", "rightUpperArm", "rightLowerArm", "rightHand", "leftUpperLeg", "leftLowerLeg", "leftFoot", "rightUpperLeg", "rightLowerLeg", "rightFoot"] {
                if !bones.iter().any(|x| x.0 == b) {
                    self.bad(at, format!("the bone {b} is missing"));
                }
            }
            let mut parent = vec![None; self.len("nodes")];
            for (i, n) in list(&j["nodes"]).iter().enumerate() {
                for c in list(&n["children"]).iter().filter_map(index).filter(|c| *c < parent.len()).collect::<Vec<_>>() {
                    parent[c] = Some(i);
                }
            }
            let below = |n: usize, up: usize| std::iter::successors(parent[n], |p| parent[*p]).take(parent.len()).any(|p| p == up);
            let mut seen = HashSet::new();
            for (b, n) in &bones {
                if !HUMAN_BONES.contains(b) || !seen.insert(*n) {
                    self.bad(at, format!("the bone {b} is unknown or shares its node"));
                }
                if let Some(up) = human_parent(b).and_then(|p| bones.iter().find(|x| x.0 == p)).filter(|p| !below(*n, p.1)) {
                    self.bad(at, format!("the bone {b} is not below {}", up.0));
                }
            }
            // ---- expressions
            for kind in ["preset", "custom"] {
                for (name, e) in v["expressions"][kind].as_object().into_iter().flatten() {
                    let at = format!("{at}/expressions/{kind}/{name}");
                    if (kind == "preset") != EXPRESSIONS.contains(&&**name) {
                        self.bad(&at, "is in the wrong group");
                    }
                    for b in list(&e["morphTargetBinds"]) {
                        let targets = self.refer(&at, &b["node"], "nodes").and_then(|n| index(&j["nodes"][n]["mesh"])).map_or(0, |m| list(&j["meshes"][m]["primitives"][0]["targets"]).len());
                        if index(&b["index"]).is_none_or(|i| i >= targets) {
                            self.bad(&at, "a shape that the mesh does not have");
                        }
                        self.range(&at, &b["weight"], 0.0, 1.0);
                    }
                    for b in list(&e["materialColorBinds"]) {
                        self.refer(&at, &b["material"], "materials");
                        word(self, &at, &b["type"], &["color", "emissionColor", "shadeColor", "matcapColor", "rimColor", "outlineColor"]);
                        self.vector(&at, &b["targetValue"], 4, 0.0, 1e30);
                    }
                    for b in list(&e["textureTransformBinds"]) {
                        self.refer(&at, &b["material"], "materials");
                        self.vector(&at, &b["scale"], 2, -1e30, 1e30);
                        self.vector(&at, &b["offset"], 2, -1e30, 1e30);
                    }
                    for k in ["overrideBlink", "overrideLookAt", "overrideMouth"] {
                        word(self, &at, &e[k], &["none", "block", "blend"]);
                    }
                }
            }
            word(self, at, &v["lookAt"]["type"], &["bone", "expression"]);
            // ---- springs
            let s = &j["extensions"]["VRMC_springBone"];
            let at = "/extensions/VRMC_springBone";
            let (colliders, groups) = (list(&s["colliders"]).len(), list(&s["colliderGroups"]).len());
            for c in list(&s["colliders"]) {
                self.refer(at, &c["node"], "nodes");
                let (ball, capsule) = (&c["shape"]["sphere"], &c["shape"]["capsule"]);
                if ball.is_object() == capsule.is_object() {
                    self.bad(at, "a collider is either a sphere or a capsule");
                }
            }
            if list(&s["colliderGroups"]).iter().any(|g| list(&g["colliders"]).is_empty() || list(&g["colliders"]).iter().any(|c| index(c).is_none_or(|c| c >= colliders))) {
                self.bad(at, "a group is empty or has colliders that do not exist");
            }
            let mut taken = HashSet::new();
            for (i, x) in list(&s["springs"]).iter().enumerate() {
                let at = format!("{at}/springs/{i}");
                let joints: Vec<usize> = list(&x["joints"]).iter().filter_map(|n| self.refer(&at, &n["node"], "nodes")).collect();
                if joints.is_empty() || joints.windows(2).any(|w| !below(w[1], w[0])) {
                    self.bad(&at, "the joints are not a chain");
                }
                if !joints.iter().all(|n| taken.insert(*n)) {
                    self.bad(&at, "a joint swings in two springs");
                }
                if list(&x["colliderGroups"]).iter().any(|g| index(g).is_none_or(|g| g >= groups)) {
                    self.bad(&at, "a group of colliders that does not exist");
                }
                for n in list(&x["joints"]) {
                    self.range(&at, &n["dragForce"], 0.0, 1.0);
                    self.range(&at, &n["hitRadius"], 0.0, 1e30);
                    self.range(&at, &n["stiffness"], 0.0, 1e30);
                }
            }
        }
        for (i, n) in list(&j["nodes"]).iter().enumerate() {
            let at = format!("/nodes/{i}");
            let Some(c) = n["extensions"]["VRMC_node_constraint"]["constraint"].as_object() else { continue };
            let Some((what, x)) = c.iter().next().filter(|_| c.len() == 1) else { self.bad(&at, "one constraint is needed"); continue };
            if self.refer(&at, &x["source"], "nodes").is_none_or(|s| s == i) {
                self.bad(&at, "the constraint has no source");
            }
            self.range(&at, &x["weight"], 0.0, 1.0);
            match &**what {
                "aim" => word(self, &at, &x["aimAxis"], &["PositiveX", "NegativeX", "PositiveY", "NegativeY", "PositiveZ", "NegativeZ"]),
                "roll" => word(self, &at, &x["rollAxis"], &["X", "Y", "Z"]),
                "rotation" => {}
                _ => self.bad(&at, "unknown constraint"),
            }
        }
    }
}
/// The words that the licence of a VRM 1.0 file may use.
pub const LICENCE_WORDS: &[(&str, &[&str])] = &[
    ("avatarPermission", &["onlyAuthor", "onlySeparatelyLicensedPerson", "everyone"]), ("commercialUsage", &["personalNonProfit", "personalProfit", "corporation"]), ("creditNotation", &["required", "unnecessary"]),
    ("modification", &["prohibited", "allowModification", "allowModificationRedistribution"]),
];
/// The nearest bone above that every character has.
pub fn human_parent(b: &str) -> Option<&'static str> {
    Some(match b {
        "hips" => return None,
        "spine" | "leftUpperLeg" | "rightUpperLeg" => "hips",
        "leftLowerLeg" => "leftUpperLeg",
        "leftFoot" => "leftLowerLeg",
        "leftToes" => "leftFoot",
        "rightLowerLeg" => "rightUpperLeg",
        "rightFoot" => "rightLowerLeg",
        "rightToes" => "rightFoot",
        "leftLowerArm" => "leftUpperArm",
        "leftHand" => "leftLowerArm",
        "rightLowerArm" => "rightUpperArm",
        "rightHand" => "rightLowerArm",
        "leftEye" | "rightEye" | "jaw" => "head",
        b if b.starts_with("left") && ["Thumb", "Index", "Middle", "Ring", "Little"].iter().any(|f| b.contains(f)) => "leftHand",
        b if b.starts_with("right") && ["Thumb", "Index", "Middle", "Ring", "Little"].iter().any(|f| b.contains(f)) => "rightHand",
        _ => "spine",
    })
}
