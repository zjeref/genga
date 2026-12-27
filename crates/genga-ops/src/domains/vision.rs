//! What Genga learns from looking: skeletons for meshes, motion from films, the camera of a photo.

mod motion;
mod photo;
mod retarget;

use crate::*;
use genga_core::*;
use genga_vision::models::{self, MODELS, Model};
use schemars::JsonSchema;
use serde::Deserialize;

/// Get the neural networks for motion.from_video, camera.match, image.depth and for asset.rig with `joints` "network". Without `confirm` it only lists them: size, licence, origin, what is here already.
///
/// Those that see people and things were trained on pictures with non-commercial terms, check before you sell.
///
/// They run on this computer; pictures and films never leave it. Files go to `~/.local/share/genga/vision` and are checked against known checksums. A stopped download continues next time.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Setup {
    /// which ones: person, body, lift, hand, face, words, depth, or the operator that needs them ("asset.rig"); default all
    models: Option<Names>,
    /// true = download now
    #[serde(default)]
    confirm: bool,
    /// a folder with files that were downloaded by other means: they are checked and copied
    from: Option<String>,
}
fn setup(s: &mut Session, p: Setup) -> Result<Value> {
    let wanted: Vec<&Model> = match &p.models {
        None => MODELS.iter().collect(),
        Some(n) => {
            let mut v: Vec<&Model> = vec![];
            for n in n.list() {
                let hits: Vec<&Model> = MODELS.iter().filter(|m| m.key == n || m.used_for.split(", ").any(|u| u == n) || n == "all").collect();
                if hits.is_empty() {
                    return Err(Error::not_found("network", n, MODELS.iter().map(|m| m.key).chain(["asset.rig", "character.rig", "motion.from_video", "camera.match", "image.depth"])));
                }
                v.extend(hits.into_iter().filter(|m| !v.iter().any(|x| x.key == m.key)).collect::<Vec<_>>());
            }
            v
        }
    };
    if let Some(dir) = &p.from {
        for m in wanted.iter().filter(|m| !m.ready()) {
            let file = std::path::Path::new(dir).join(m.url.rsplit('/').next().unwrap_or(""));
            if file.is_file() {
                m.adopt(&file)?;
            }
        }
    }
    let missing: Vec<&&Model> = wanted.iter().filter(|m| !m.ready()).collect();
    if p.confirm {
        let total: u64 = missing.iter().map(|m| m.bytes).sum();
        let mut before = 0;
        for m in &missing {
            let mut fail = None;
            m.fetch(&mut |b| match s.progress((before + b) as f32 / total.max(1) as f32, &format!("downloading {} ({:.0} of {:.0} MB)", m.key, (before + b) as f64 / 1e6, total as f64 / 1e6)) {
                Ok(()) => true,
                Err(e) => {
                    fail = Some(e);
                    false
                }
            })?;
            before += m.bytes;
        }
    }
    let list: Vec<Value> = wanted
        .iter()
        .map(|m| {
            let mut v = json!({ "key": m.key, "name": m.name, "for": m.used_for, "ready": m.ready(), "megabytes": (m.bytes as f64 / 1e6).round(), "license": m.license, "training_data": m.data, "source": m.source, "download": m.url });
            if !m.ready() && m.begun() > 0 {
                v["begun_megabytes"] = json!((m.begun() as f64 / 1e6).round());
            }
            v
        })
        .collect();
    let left: u64 = wanted.iter().filter(|m| !m.ready()).map(|m| m.bytes - m.begun().min(m.bytes)).sum();
    let mut r = json!({ "folder": models::folder(), "models": list });
    if left > 0 {
        r["to_download_megabytes"] = json!((left as f64 / 1e6).round());
        r["next"] = json!("call vision.setup again with \"confirm\": true to download them");
    }
    Ok(r)
}

pub(super) fn register(r: &mut Registry) {
    r.op("vision.setup", setup).read_only();
    r.op("character.rig", super::rigging::character);
    r.op("motion.from_video", motion::from_video);
    r.op("camera.match", photo::matching);
    r.op("image.depth", photo::depth);
}
