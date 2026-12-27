//! Animals with four legs.

use super::*;
use genga_vision::{beast, views::Body};

pub(super) fn rig(s: &mut Session, job: &Job) -> Result<Value> {
    let points: Vec<(usize, Vec3)> = job.points.iter().map(|(n, v)| {
        let i = beast::NAMES.iter().position(|k| k.eq_ignore_ascii_case(n)).ok_or_else(|| Error::not_found("joint", n, beast::NAMES.iter().copied()))?;
        Ok((i, Vec3::from(*v)))
    }).collect::<Result<_>>()?;
    let e = s.eval();
    let body = Body::of(&s.doc, &e, Some(&job.objects));
    let whole = Whole::of(s, &job.objects)?;
    s.progress(0.2, "looking for legs, back and head")?;
    let mut b = beast::shape(&body, &whole.mesh)?;
    if b.sure < 0.15 && points.len() < 5 {
        return Err(Error::invalid(format!("this does not look like an animal on four legs (certainty {:.0} %). It has to stand with Z up (object.transform turns it). For anything else pass `kind`, or name its nose, neck, tail and paws in `points`", b.sure * 100.0)));
    }
    if b.sure < 0.4 {
        s.note("some joints are guesses; look at the picture and correct them with `points`");
    }
    s.progress(0.8, "building the skeleton")?;
    let made = beast::build(&mut b, &whole.mesh, &points)?;
    made.warnings.iter().for_each(|w| s.note(w.clone()));
    let (name, hard, skin) = install(s, job, &whole, made.armature, made.place, Kind::Beast)?;
    let a = s.doc.armature(&name)?.clone();
    let path = show(job, sketch::bones(&body, &a, &made.place, b.front))?;
    let found: serde_json::Map<String, Value> = beast::NAMES.iter().zip(&b.at).filter_map(|(n, p)| Some((n.to_string(), xyz(p.as_ref()?.at)))).collect();
    Ok(json!({
        "armature": name, "parts": [], "bones": a.bones.len(), "height": num(made.height), "certainty": ((b.sure * 100.0).round() / 100.0),
        "facing_degrees": num(b.front.x.atan2(-b.front.y).to_degrees()), "points": found, "stiff": hard, "skin": skin, "picture": path,
        "next": "look at the picture; then asset.move makes it walk"
    }))
}
