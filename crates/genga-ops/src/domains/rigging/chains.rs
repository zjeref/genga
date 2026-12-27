//! Plants, birds and all the rest: skeletons from the shape alone.

use super::*;
use genga_vision::{chains, views::Body};

pub(super) fn rig(s: &mut Session, job: &Job, kind: Kind) -> Result<Value> {
    let points: Vec<(usize, Vec3)> = job.points.iter().map(|(n, v)| {
        let i = chains::NAMES.iter().position(|k| k.eq_ignore_ascii_case(n)).ok_or_else(|| Error::not_found("place in `points`", n, chains::NAMES.iter().copied()))?;
        Ok((i, Vec3::from(*v)))
    }).collect::<Result<_>>()?;
    let whole = Whole::of(s, &job.objects)?;
    s.progress(0.3, "following what sticks out")?;
    let made = match kind {
        Kind::Plant => chains::plant(&whole.mesh, &points)?,
        Kind::Bird => chains::bird(&whole.mesh, &points)?,
        _ => chains::other(&whole.mesh, &points)?,
    };
    made.warnings.iter().for_each(|w| s.note(w.clone()));
    s.progress(0.6, "binding the mesh")?;
    let (name, hard, skin) = install(s, job, &whole, made.armature, made.place, kind)?;
    let a = s.doc.armature(&name)?.clone();
    let e = s.eval();
    let body = Body::of(&s.doc, &e, Some(&job.objects));
    let path = show(job, sketch::bones(&body, &a, &made.place, Vec3::NEG_Y))?;
    Ok(json!({ "armature": name, "parts": [], "bones": a.bones.len(), "height": num(made.height), "stiff": hard, "skin": skin, "picture": path, "next": "look at the picture; asset.move makes it move" }))
}
