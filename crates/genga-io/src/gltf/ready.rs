//! Last steps on a finished file before it goes to a game engine.

use super::{export::Made, *};

/// A move that goes round ends where it starts. What physics made of hair and cloth does so only nearly; the difference
/// is spread over the whole clip. `loops`: names of the clips, `bones`: the joints that swing.
pub fn close(m: &mut Made, loops: &HashSet<String>, bones: &HashSet<String>) {
    let mut clips = std::mem::take(&mut m.json["animations"]);
    for clip in clips.as_array_mut().into_iter().flatten().filter(|c| loops.contains(str_of(&c["name"]))) {
        for c in 0..list(&clip["channels"]).len() {
            let t = &clip["channels"][c]["target"];
            if t["path"] != "rotation" || !index(&t["node"]).is_some_and(|n| bones.contains(str_of(&m.json["nodes"][n]["name"]))) { continue }
            let mut s = clip["samplers"][index(&clip["channels"][c]["sampler"]).unwrap()].clone();
            let (times, turns) = (read::<1>(m, index(&s["input"]).unwrap()), read::<4>(m, index(&s["output"]).unwrap()));
            let turns: Vec<Quat> = turns.into_iter().map(Quat::from_array).collect();
            let (Some(a), Some(b)) = (turns.first(), turns.last()) else { continue };
            let (start, long) = (times[0][0], times[times.len() - 1][0] - times[0][0]);
            let rest = b.inverse() * *a;
            let rest = if rest.w < 0.0 { -rest } else { rest };
            if long <= 0.0 || turns.len() != times.len() { continue }
            let new: Vec<[f32; 4]> = turns.iter().zip(&times).map(|(q, t)| (*q * Quat::IDENTITY.slerp(rest, (t[0] - start) / long)).normalize().to_array()).collect();
            s["output"] = json!(add(m, &new, "VEC4"));
            let samplers = clip["samplers"].as_array_mut().unwrap();
            samplers.push(s);
            clip["channels"][c]["sampler"] = json!(samplers.len() - 1);
        }
        let used: Vec<usize> = list(&clip["channels"]).iter().filter_map(|c| index(&c["sampler"])).collect();
        let mut kept: IndexSet<usize> = IndexSet::new();
        for (c, s) in used.into_iter().enumerate() { clip["channels"][c]["sampler"] = json!(kept.insert_full(s).0) }
        clip["samplers"] = kept.iter().map(|s| clip["samplers"][*s].clone()).collect();
    }
    if !clips.is_null() { m.json["animations"] = clips }
}

/// Whole numbers of an accessor that we wrote.
pub fn whole<const N: usize>(m: &Made, a: usize) -> Vec<[usize; N]> {
    let a = &m.json["accessors"][a];
    let v = &m.json["bufferViews"][index(&a["bufferView"]).expect("written by us")];
    let at = index(&v["byteOffset"]).unwrap_or(0) + index(&a["byteOffset"]).unwrap_or(0);
    let size = match index(&a["componentType"]) { Some(5121) => 1, Some(5123) => 2, _ => 4 };
    let step = index(&v["byteStride"]).unwrap_or(N * size);
    (0..index(&a["count"]).unwrap_or(0)).map(|i| std::array::from_fn(|k| (0..size).map(|b| (m.bin[at + i * step + k * size + b] as usize) << (8 * b)).sum())).collect()
}

/// Floats of an accessor that we wrote.
pub fn read<const N: usize>(m: &Made, a: usize) -> Vec<[f32; N]> {
    let a = &m.json["accessors"][a];
    let v = &m.json["bufferViews"][index(&a["bufferView"]).expect("written by us")];
    let at = index(&v["byteOffset"]).unwrap_or(0) + index(&a["byteOffset"]).unwrap_or(0);
    let n = index(&a["count"]).unwrap_or(0);
    m.bin[at..at + n * N * 4].chunks_exact(N * 4).map(|c| std::array::from_fn(|k| f32::from_le_bytes(c[k * 4..k * 4 + 4].try_into().unwrap()))).collect()
}
pub fn add<const N: usize>(m: &mut Made, v: &[[f32; N]], kind: &str) -> usize {
    m.bin.resize(m.bin.len().next_multiple_of(4), 0);
    let at = m.bin.len();
    m.bin.extend(v.iter().flatten().flat_map(|x| (x + 0.0).to_le_bytes()));
    let views = m.json["bufferViews"].as_array_mut().unwrap();
    views.push(json!({"buffer": 0, "byteOffset": at, "byteLength": v.len() * N * 4}));
    let mut a = json!({"bufferView": views.len() - 1, "componentType": 5126, "count": v.len(), "type": kind});
    if kind == "SCALAR" {
        let ends = v.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |e, x| (e.0.min(x[0]), e.1.max(x[0])));
        (a["min"], a["max"]) = (json!([ends.0]), json!([ends.1]));
    }
    let all = m.json["accessors"].as_array_mut().unwrap();
    all.push(a);
    all.len() - 1
}
/// Every material takes the light of the level: rough and without metal instead of the shading of the toon engine, without
/// the pictures that only that one reads. Other materials stay as they are.
pub fn lit(m: &mut Made) {
    for x in m.json["materials"].as_array_mut().into_iter().flatten().filter_map(|x| x.as_object_mut()) {
        let Some(e) = x.get_mut("extensions").and_then(|e| e.as_object_mut()) else { continue };
        let toon = e.remove("VRMC_materials_mtoon").is_some();
        if e.remove("KHR_materials_unlit").is_none() && !toon { continue }
        if e.is_empty() { x.remove("extensions"); }
        if let Some(e) = x.get_mut("extras").and_then(|e| e.as_object_mut()) { e.remove("genga_toon"); }
        if x.get("extras").is_some_and(|e| e == &json!({})) { x.remove("extras"); }
        let p = x.entry("pbrMetallicRoughness").or_insert(json!({}));
        p["metallicFactor"] = json!(0);
        p["roughnessFactor"] = json!(1);
    }
    if let Some(u) = m.json["extensionsUsed"].as_array_mut() { u.retain(|e| e != "VRMC_materials_mtoon" && e != "KHR_materials_unlit") }
    if m.json["extensionsUsed"].as_array().is_some_and(|u| u.is_empty()) { m.json["extensionsUsed"] = Value::Null }
    // pictures nobody asks for any more
    fn each(v: &mut Value, f: &mut dyn FnMut(&mut Value)) {
        match v {
            Value::Object(o) => for (k, v) in o.iter_mut() { if k.ends_with("Texture") && v["index"].is_u64() { f(&mut v["index"]) } else { each(v, f) } },
            Value::Array(a) => a.iter_mut().for_each(|v| each(v, f)),
            _ => {}
        }
    }
    let mut used: IndexSet<usize> = IndexSet::new();
    each(&mut m.json["materials"], &mut |i| *i = json!(used.insert_full(index(i).unwrap()).0));
    let old = std::mem::take(&mut m.json["textures"]);
    let mut pictures: IndexSet<usize> = IndexSet::new();
    let mut keep = |v: &mut Value| if let Some(i) = index(v) { *v = json!(pictures.insert_full(i).0) };
    let new: Vec<Value> = used.iter().map(|i| {
        let mut t = old[*i].clone();
        if t.get("source").is_some() { keep(&mut t["source"]) }
        for e in t.get_mut("extensions").and_then(|e| e.as_object_mut()).into_iter().flatten() { if e.1.get("source").is_some() { keep(&mut e.1["source"]) } }
        t
    }).collect();
    let old = std::mem::take(&mut m.json["images"]);
    for (k, list) in [("textures", new), ("images", pictures.iter().map(|i| old[*i].clone()).collect())] {
        m.json[k] = if list.is_empty() { Value::Null } else { list.into() };
    }
    if m.json["textures"].is_null() { m.json["samplers"] = Value::Null }
    compact(m);
}

/// Take out data that nothing points to any more.
pub fn compact(m: &mut Made) {
    fn each(j: &mut Value, f: &mut dyn FnMut(&mut Value)) {
        for p in j["meshes"].as_array_mut().into_iter().flatten().flat_map(|m| m["primitives"].as_array_mut().into_iter().flatten()) {
            for (k, v) in p.as_object_mut().unwrap() {
                match &**k {
                    "indices" => f(v),
                    "attributes" => v.as_object_mut().into_iter().flatten().for_each(|x| f(x.1)),
                    "targets" => v.as_array_mut().into_iter().flatten().flat_map(|t| t.as_object_mut().into_iter().flatten()).for_each(|x| f(x.1)),
                    _ => {}
                }
            }
        }
        for s in j["skins"].as_array_mut().into_iter().flatten().filter(|s| !s["inverseBindMatrices"].is_null()) {
            f(&mut s["inverseBindMatrices"]);
        }
        for s in j["animations"].as_array_mut().into_iter().flatten().flat_map(|a| a["samplers"].as_array_mut().into_iter().flatten()) {
            f(&mut s["input"]);
            f(&mut s["output"]);
        }
    }
    let mut used: IndexSet<usize> = IndexSet::new();
    each(&mut m.json, &mut |v| *v = json!(used.insert_full(index(v).unwrap()).0));
    let old = std::mem::take(&mut m.json["accessors"]);
    let mut views: IndexSet<usize> = IndexSet::new();
    m.json["accessors"] = used.iter().map(|a| {
        let mut a = old[*a].clone();
        let mut keep = |v: &mut Value| if let Some(i) = index(v) { *v = json!(views.insert_full(i).0) };
        if a.get("bufferView").is_some() {
            keep(&mut a["bufferView"]);
        }
        if a.get("sparse").is_some() {
            keep(&mut a["sparse"]["indices"]["bufferView"]);
            keep(&mut a["sparse"]["values"]["bufferView"]);
        }
        a
    }).collect();
    for i in m.json["images"].as_array_mut().into_iter().flatten().filter(|i| !i["bufferView"].is_null()) {
        i["bufferView"] = json!(views.insert_full(index(&i["bufferView"]).unwrap()).0);
    }
    let old = std::mem::take(&mut m.json["bufferViews"]);
    let mut bin: Vec<u8> = Vec::with_capacity(m.bin.len());
    m.json["bufferViews"] = views.iter().map(|v| {
        let mut v = old[*v].clone();
        let (at, n) = (index(&v["byteOffset"]).unwrap_or(0), index(&v["byteLength"]).unwrap_or(0));
        bin.resize(bin.len().next_multiple_of(4), 0);
        v["byteOffset"] = json!(bin.len());
        bin.extend_from_slice(&m.bin[at..at + n]);
        v
    }).collect();
    m.bin = bin;
    // looking at a list that is not there made an empty one
    m.json.as_object_mut().unwrap().retain(|_, v| !v.is_null());
}
