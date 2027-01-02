//! Clean UVs for many parts at one texture scale.

use super::*;
use crate::domains::num;
use genga_geo::uv::{self, Even};
use rayon::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Share {
    /// every part has a texture of its own
    #[default]
    Each,
    /// all parts lie side by side in one texture: for games and web pages
    One,
}
/// Clean UVs for many objects in one call: each lies flat without overlap or stretching, and one metre
/// has the same number of pixels on every part. Layouts that are clean already only change their
/// scale. Reports what was laid out anew and everything that is not perfect.
/// `share: "one"` puts all parts into a single texture; with the default every part fills its own.
/// Check the result with mesh.uv_layout; bake into it with mesh.bake.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PartsP {
    /// default: all mesh objects
    objects: Option<Names>,
    #[serde(default)]
    share: Share,
    /// metres that one texture covers, the same for every part. Default: the smallest with which the
    /// biggest part still fits
    size: Option<f32>,
    /// pixels along one side of the texture, for the gaps and the numbers in the answer
    #[serde(default = "pixels")]
    pixels: u32,
    /// pixels between two islands
    #[serde(default = "gap")]
    gap: f32,
    /// false: lay everything out anew, also what is clean
    #[serde(default = "super::edit::yes")]
    keep: bool,
    /// cut pieces longer than this, metres. Default: a little more than the side of a square with the
    /// part's surface
    longest: Option<f32>,
    /// UV map to write; default: the active one
    name: Option<String>,
}
fn pixels() -> u32 {
    4096
}
fn gap() -> f32 {
    8.0
}
/// One mesh, which several objects may use.
struct Part {
    object: String,
    mesh: Arc<Mesh>,
    size: Vec3,
    uv: Vec<Vec2>,
    flaws: uv::Flaws,
    new: bool,
    /// metres the square must cover to hold it
    wide: f32,
}
fn parts(s: &mut Session, p: PartsP) -> Result<Value> {
    finite("size", [p.size.unwrap_or(1.0), p.longest.unwrap_or(1.0), p.gap])?;
    if p.size.is_some_and(|x| x <= 0.0) || p.longest.is_some_and(|x| x <= 0.0) || p.pixels < 16 {
        return Err(Error::invalid("\"size\" and \"longest\" must be more than 0, \"pixels\" at least 16"));
    }
    let names = match &p.objects {
        Some(n) => s.targets(Some(n))?,
        None => s.doc.objects.iter().filter(|(_, o)| matches!(o.data, ObjectData::Mesh(_))).map(|(n, _)| n.clone()).collect(),
    };
    let mut list: Vec<Part> = vec![];
    let mut users = HashMap::<String, usize>::new();
    let mut sizes = 0;
    for n in &names {
        let ObjectData::Mesh(data) = s.doc.object(n)?.data.clone() else { continue };
        let w = Work::sized(s, Some(n))?;
        if w.mesh.face_count() == 0 {
            continue;
        }
        let size = Vec3::from_array([w.basis.x_axis.x, w.basis.y_axis.y, w.basis.z_axis.z]);
        if let Some(i) = users.get(&data) {
            sizes += ((list[*i].size / size) - 1.0).abs().max_element().gt(&0.02) as usize;
            continue;
        }
        users.insert(data, list.len());
        list.push(Part { object: n.clone(), mesh: w.base, size, uv: vec![], flaws: Default::default(), new: false, wide: 0.0 });
    }
    if list.is_empty() {
        return Err(Error::invalid("there is no mesh with faces among these objects; turn curves and text into meshes with object.convert {\"to\": \"mesh\"}"));
    }
    if sizes > 0 {
        s.note(format!("{sizes} object(s) share a mesh with one of another size, so their texture scale differs; object.single_user and object.apply {{\"scale\": true}} give them their own"));
    }
    let margin = (p.gap.max(0.0) / p.pixels as f32).min(0.1);
    let o = Even { keep: p.keep, longest: p.longest.or(p.size.map(|x| x * 0.9)), ..Default::default() };
    let share = p.share == Share::One;
    let total = list.len();
    for (i, chunk) in list.chunks_mut(32).enumerate() {
        s.progress((i * 32) as f32 / total as f32 * 0.8, "laying parts flat")?;
        chunk.par_iter_mut().for_each(|x| {
            let t = Topo::new(&x.mesh);
            (x.uv, x.flaws, x.new) = uv::lay_true(&t, x.size, &o);
            if !share {
                x.wide = uv::pack_true(&t, &mut x.uv, margin);
            }
        });
    }
    let (wide, fill) = if share {
        // one big mesh, whose corners are those of the parts one after another
        let all = genga_geo::join::join(&list.iter().map(|x| genga_geo::join::Part { mesh: &x.mesh, transform: Affine3A::from_scale(x.size), materials: None }).collect::<Vec<_>>());
        let mut uv: Vec<Vec2> = list.iter().flat_map(|x| x.uv.iter().copied()).collect();
        let t = Topo::new(&all);
        let wide = uv::pack_true(&t, &mut uv, margin);
        let faces: Vec<u32> = (0..all.face_count() as u32).collect();
        let fill = uv::overlap(&all, &uv, &faces).1;
        let mut rest = &uv[..];
        for x in &mut list {
            let (a, b) = rest.split_at(x.uv.len());
            x.uv.copy_from_slice(a);
            (rest, x.wide) = (b, wide);
        }
        (wide, Some(fill))
    } else {
        (list.iter().map(|x| x.wide).fold(0.0, f32::max), None)
    };
    let used = p.size.unwrap_or(wide);
    let mut big = vec![];
    let mut flawed = vec![];
    let mut fresh = 0;
    for mut x in list {
        // the corner at 0, 0 stays: what was packed for a smaller square lies in the corner of this one
        let k = x.wide / used;
        x.uv.iter_mut().for_each(|u| *u *= k);
        if k > 1.0001 {
            big.push((x.object.clone(), x.wide));
        }
        if !x.flaws.clean() {
            flawed.push(json!({ "object": x.object, "overlap": x.flaws.overlap, "stretch": x.flaws.stretch, "mirrored_faces": x.flaws.mirrored }));
        }
        fresh += x.new as usize;
        let mut m = (*x.mesh).clone();
        uv::set_uv(&mut m, p.name.as_deref(), x.uv);
        *s.doc.mesh_of_mut(&x.object)? = m;
    }
    if !big.is_empty() {
        big.sort_by(|a, b| b.1.total_cmp(&a.1));
        s.note(format!("{} part(s) need more than one texture of {} m: {}; pass \"size\": {} or a smaller \"longest\"", big.len(), num(used), big.iter().take(5).map(|(n, w)| format!("\"{n}\" ({} m)", num(*w))).collect::<Vec<_>>().join(", "), num(big[0].1)));
    }
    let more = flawed.len().saturating_sub(20);
    flawed.truncate(20);
    let mut r = json!({
        "parts": total,
        "laid_out_anew": fresh,
        "metres_per_texture": used,
        "pixels_per_metre": p.pixels as f32 / used,
        "textures": if share { 1 } else { total },
        "not_perfect": flawed,
    });
    if more > 0 { r["not_perfect_more"] = json!(more) }
    if let Some(f) = fill { r["fill"] = json!(f * ((wide / used) as f64).powi(2)) }
    Ok(tidy(r))
}

pub(super) fn register(r: &mut Registry) {
    r.op("mesh.uv_parts", parts);
}
