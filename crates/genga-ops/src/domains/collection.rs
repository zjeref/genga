//! Collections: named groups of objects that can be hidden and instanced as a whole.

use crate::{
    domains::{object::{Placement, place_new}, places},
    *,
};
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;

/// Make a collection, optionally with objects in it.
#[derive(Deserialize, JsonSchema)]
struct Add {
    name: String,
    objects: Option<Names>,
    /// put it inside this collection
    parent: Option<String>,
}
fn add(s: &mut Session, p: Add) -> Result<Value> {
    let n = s.doc.add_collection(&p.name, Collection::default());
    if let Some(q) = &p.parent {
        s.doc.collection_mut(q)?.children.push(n.clone());
    }
    if let Some(o) = &p.objects {
        s.sub("collection.link", json!({ "collection": n, "objects": o }))?;
    }
    Ok(json!({ "name": n, "objects": s.doc.collection(&n)?.objects }))
}

/// Put objects into a collection (made if missing). They leave the collections they were in unless `also` is true.
#[derive(Deserialize, JsonSchema)]
struct Link {
    collection: String,
    objects: Option<Names>,
    /// stay in the other collections too
    #[serde(default)]
    also: bool,
}
fn link(s: &mut Session, p: Link) -> Result<Value> {
    let names = s.targets(p.objects.as_ref())?;
    if !s.doc.collections.contains_key(&p.collection) {
        s.doc.add_collection(&p.collection, Collection::default());
    }
    let set: IndexSet<&String> = names.iter().collect();
    if !p.also {
        let from: Vec<String> = s.doc.collections.iter().filter(|(n, c)| **n != p.collection && c.objects.iter().any(|o| set.contains(o))).map(|(n, _)| n.clone()).collect();
        for c in from {
            s.doc.collection_mut(&c)?.objects.retain(|o| !set.contains(o));
        }
    }
    let c = s.doc.collection_mut(&p.collection)?;
    let have: IndexSet<String> = c.objects.iter().cloned().collect();
    c.objects.extend(names.iter().filter(|n| !have.contains(*n)).cloned());
    Ok(json!({ "collection": p.collection, "objects": c.objects.len() }))
}

/// Take objects out of a collection (they stay in the scene).
#[derive(Deserialize, JsonSchema)]
struct Unlink {
    collection: String,
    objects: Option<Names>,
}
fn unlink(s: &mut Session, p: Unlink) -> Result<Value> {
    let names = s.targets(p.objects.as_ref())?;
    let c = s.doc.collection_mut(&p.collection)?;
    c.objects.retain(|o| !names.contains(o));
    Ok(json!({ "collection": p.collection, "objects": c.objects.len() }))
}

/// Place a copy of a whole collection: a tree, a street lamp, a house. Costs almost no memory; editing the collection changes all copies.
#[derive(Deserialize, JsonSchema)]
struct Instance {
    #[serde(flatten)]
    place: Placement,
    /// the collection to copy (`collection` says where the new object goes)
    source: String,
    /// hide the original objects, so that only copies show
    #[serde(default)]
    hide_source: bool,
}
fn instance(s: &mut Session, p: Instance) -> Result<Value> {
    s.doc.collection(&p.source)?;
    let n = place_new(s, ObjectData::Empty, &p.source, &p.place)?;
    let o = s.doc.object_mut(&n)?;
    o.instance_collection = Some(p.source.clone());
    o.empty_display_size = 0.5;
    if p.hide_source {
        let c = s.doc.collection_mut(&p.source)?;
        (c.hide_viewport, c.hide_render) = (true, true);
    }
    Ok(places(s, &[n]))
}

/// Hide or show a collection with everything in it.
#[derive(Deserialize, JsonSchema)]
struct Hide {
    collection: String,
    /// false = show again
    hide: Option<bool>,
}
fn hide(s: &mut Session, p: Hide) -> Result<Value> {
    let c = s.doc.collection_mut(&p.collection)?;
    (c.hide_viewport, c.hide_render) = (p.hide.unwrap_or(true), p.hide.unwrap_or(true));
    Ok(json!({ "collection": p.collection, "hidden": c.hide_viewport }))
}

/// Remove a collection. Its objects stay in the scene unless `objects` is true.
#[derive(Deserialize, JsonSchema)]
struct Remove {
    collection: String,
    /// delete the objects in it too
    #[serde(default)]
    objects: bool,
}
fn remove(s: &mut Session, p: Remove) -> Result<Value> {
    let all = s.doc.collection_objects(&p.collection);
    s.doc.remove(Kind::Collection, &p.collection)?;
    if p.objects && !all.is_empty() {
        s.sub("object.delete", json!({ "objects": all }))?;
    }
    Ok(json!({ "removed": p.collection, "deleted_objects": if p.objects { all.len() } else { 0 } }))
}

pub(crate) fn register(r: &mut Registry) {
    r.op("collection.add", add);
    r.op("collection.link", link);
    r.op("collection.unlink", unlink);
    r.op("collection.instance", instance);
    r.op("collection.hide", hide);
    r.op("collection.remove", remove);
}
