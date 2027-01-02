use super::*;

/// A brown box with grey bands, one material with a painted texture.
fn chest() -> Session {
    let mut s = Session::with(Doc::empty());
    s.call("object.add", json!({ "type": "cube", "name": "Chest", "size": [0.8, 0.5, 0.5], "location": [0, 0, 0.25], "color": "#7a4a28" })).unwrap();
    s.call("mesh.uv_unwrap", json!({ "object": "Chest", "method": "smart" })).unwrap();
    let mut p = RgbaImage::from_pixel(256, 256, image::Rgba([122, 74, 40, 255]));
    p.enumerate_pixels_mut().filter(|(x, ..)| x % 64 < 20).for_each(|(.., p)| p.0 = [120, 122, 125, 255]);
    let i = s.doc.add_image("Paint", Image { packed: png(&p).into(), ..Default::default() });
    let m = s.doc.mesh_of("Chest").unwrap().materials[0].clone().or(s.doc.objects["Chest"].materials.first().cloned().flatten()).unwrap();
    let t = &mut s.doc.material_mut(&m).unwrap().node_tree;
    let mut n = Node::new("ShaderNodeTexImage").unwrap();
    n.set_prop("image", &json!(i)).unwrap();
    let (n, shader) = (t.add(n), t.main_shader().unwrap());
    t.link(&n, "Color", &shader, "Base Color").unwrap();
    s
}
fn material(s: &Session, object: &str) -> String {
    gather(&mut Session::with(s.doc.clone()), object).unwrap().material
}

#[test]
fn it_knows_wood_from_iron() {
    let mut s = chest();
    let before = s.doc.materials.clone();
    let r = s.call("asset.detail", json!({ "object": "Chest", "plan": true })).unwrap().result;
    let of = |r: &Value, m: &str| r["materials"].as_array().unwrap().iter().filter(|x| x["material"] == m).map(|x| x["share"].as_f64().unwrap()).sum::<f64>();
    assert!(of(&r, "wood") > 0.5 && of(&r, "iron") > 0.15 && r["taken_for"] == "chest", "{r}");
    assert!(r["shown"].as_f64().unwrap() > 0.85 && r["close_ups"].as_u64().unwrap() <= 18 && r["texture"] == 4096, "{r}");
    let word = r["words"][0].as_str().unwrap();
    assert!(word.contains("wood has fine grain") && !word.contains("chest") && word.contains("iron"), "{word}");
    // the caller knows better
    for say in [json!({ "grey parts": "gold", "lid": "silk", "brown": "slime" }), json!("the grey parts are gold, the lid is silk, the brown parts are slime")] {
        let out = s.call("asset.detail", json!({ "object": "Chest", "plan": true, "materials": say })).unwrap();
        assert!(of(&out.result, "gold") > 0.15 && of(&out.result, "iron") == 0.0 && of(&out.result, "wood") > 0.5, "{}", out.result);
        let notes = json!(out.warnings).to_string();
        assert!(notes.contains("slime") && notes.contains("where \\\"lid\\\" is"), "{notes}");
    }
    assert_eq!(s.doc.materials, before);
}

#[test]
fn what_cannot_be_done_is_said() {
    let mut s = chest();
    s.call("object.add", json!({ "type": "cube", "name": "Tiles", "color": "#888888" })).unwrap();
    let m = s.doc.mesh_of_mut("Tiles").unwrap();
    m.uv_maps[0].data = m.uv_maps[0].data.iter().map(|p| *p * 3.0).collect::<Vec<_>>().into();
    s.call("object.add", json!({ "type": "cube", "name": "Bare" })).unwrap();
    s.doc.mesh_of_mut("Bare").unwrap().uv_maps.clear();
    for (object, more, want) in [("Tiles", json!(null), "asset.finish"), ("Bare", json!(null), "asset.finish"), ("Chest", json!(3.0), "0.7 is usual")] {
        let mut p = json!({ "object": object, "plan": true });
        if !more.is_null() { p["amount"] = more }
        let e = s.call("asset.detail", p).unwrap_err().to_string();
        assert!(e.contains(want), "{object}: {e}");
    }
    let m = material(&s, "Chest");
    s.call("material.toon", json!({ "material": m })).unwrap();
    let r = s.call("asset.detail", json!({ "object": "Chest", "plan": true })).unwrap().result;
    assert!(r["changed"] == false && r["why"].as_str().unwrap().contains("toon"), "{r}");
}

/// New pictures take the place of the old ones, but not in a material that shares them.
#[test]
fn pictures_go_where_they_belong() {
    let mut s = chest();
    let m = material(&s, "Chest");
    let other = s.doc.add_material("Other", s.doc.materials[&m].clone());
    let t = gather(&mut s, "Chest").unwrap();
    let maps = read_maps(&mut s, &t).unwrap();
    assert!(maps.color.width() == 256 && maps.roughness.width() == 1 && maps.normal.get_pixel(0, 0).0 == [128, 128, 255, 255]);
    let flat = |v: u8| RgbaImage::from_pixel(8, 8, image::Rgba([v, v, v, 255]));
    let new = |v: u8| Maps { color: flat(v), roughness: flat(90), metallic: flat(30), normal: maps.normal.clone() };
    put_maps(&mut s, &t, new(77)).unwrap();
    let again = read_maps(&mut s, &t).unwrap();
    assert_eq!([again.color.get_pixel(3, 3).0[0], again.roughness.get_pixel(3, 3).0[0], again.metallic.get_pixel(3, 3).0[0]], [77, 90, 30]);
    assert_eq!(picture_on(&s.doc, &other, "Base Color").as_deref(), Some("Paint"));
    let images = s.doc.images.len();
    put_maps(&mut s, &t, new(50)).unwrap();
    assert!(s.doc.images.len() == images && read_maps(&mut s, &t).unwrap().color.get_pixel(0, 0).0[0] == 50, "the second time there is nothing new to add");
}
