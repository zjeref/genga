//! clipfilm <ops.json> <out.mp4> <clip*times,clip*times,...> [width] [height]: run operators, then show clips of asset.move
//! one after the other in real speed, 60 pictures a second. The object "Floor" runs away under whoever walks.
use genga_core::*;
use genga_ops::{Session, json};

fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let ops: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
    let mut s = Session::new();
    for mut o in ops {
        let name = o["op"].take().as_str().unwrap().to_string();
        o.as_object_mut().unwrap().remove("op");
        if name == "PROPS" { let to = o["object"].as_str().unwrap(); for (k, v) in o["props"].as_object().unwrap() { s.doc.object_mut(to)?.props.insert(k.clone(), v.clone()); } continue }
        s.call(&name, o).map_err(|e| { println!("{name}: {e}"); e })?;
    }
    let book = s.doc.objects.values().find_map(|o| o.props.get("moves").cloned()).unwrap();
    let k = 60.0 / s.doc.scene.fps;
    s.call("scene.set", json!({ "fps": 60 }))?;
    let mut at = 1.0f32;
    let mut floor = [FCurve::new("location".to_string(), 0), FCurve::new("location".to_string(), 1)];
    let mut said = vec![];
    let names: Vec<String> = s.doc.objects.keys().cloned().collect();
    for part in a[3].split(',') {
        let (clip, times) = part.split_once('*').map_or((part, 1), |(c, t)| (c, t.parse::<usize>().unwrap()));
        let c = &book[clip];
        let long = (c["frames"][1].as_f64().unwrap() - c["frames"][0].as_f64().unwrap()) as f32 * k;
        let loops = c["loop"].as_bool().unwrap();
        let way = |i: usize| c["way"][i].as_f64().unwrap_or(0.0) as f32;
        // what does not go round gets time to be seen at the end
        let pause = if loops { 0.0 } else { 24.0 };
        let from = at;
        for n in 0..times {
            for o in &names {
                let tracks = &s.doc.objects[o].animation.nla_tracks;
                let Some(old) = tracks.iter().find(|t| t.mute && t.name == clip).map(|t| t.strips[0].clone()) else { continue };
                let strip = NlaStrip { name: format!("{clip} {n} {at}"), frame_start: at, frame_end: at + long, scale: k, repeat: 1.0, ..old };
                let tracks = &mut s.doc.object_mut(o)?.animation.nla_tracks;
                if !tracks.iter().any(|t| t.name == "Film") { tracks.push(NlaTrack { name: "Film".into(), ..Default::default() }) }
                tracks.iter_mut().find(|t| t.name == "Film").unwrap().strips.push(strip);
            }
            at += long + pause;
        }
        if loops {
            for (i, sign) in [(0usize, -1.0), (1, 1.0)] {
                let d = sign * way(i) * times as f32;
                floor[i].keyframes.push(Keyframe { interpolation: Interpolation::Linear, ..Keyframe::new(from, 0.0) });
                floor[i].keyframes.push(Keyframe { interpolation: Interpolation::Constant, ..Keyframe::new(at - 0.01, d) });
            }
        }
        said.push(json!({ "name": clip, "from": (from - 1.0) / 60.0, "to": (at - 1.0) / 60.0 }));
    }
    if s.doc.objects.contains_key("Floor") {
        let mut action = Action::default();
        for mut c in floor { c.update_handles(); action.fcurves.push(c) }
        let n = s.doc.add_action("Floor runs", action);
        s.doc.object_mut("Floor")?.animation.action = Some(n);
    }
    let (w, h) = (a.get(4).map_or(1280, |x| x.parse().unwrap()), a.get(5).map_or(720, |x| x.parse().unwrap()));
    let t = std::time::Instant::now();
    s.call("film.render", json!({ "path": a[2], "frame_start": 1, "frame_end": at as i32 - 1, "width": w, "height": h, "engine": std::env::var("ENGINE").unwrap_or("FAST".into()), "sound": false }))?;
    println!("{}", json!({ "clips": said, "seconds": t.elapsed().as_secs_f32() }));
    Ok(())
}
