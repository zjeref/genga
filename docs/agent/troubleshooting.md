# When something looks wrong

First `genga_scene`: it lists likely mistakes; `scene.check` looks closer and gives the call that repairs each one. Then `genga_look` with `"view": "sheet"`.

## The picture is black or very dark
- No light, or the light is inside something. `light.rig {"preset": "studio"}` settles whether it is the light.
- The camera is inside an object or behind a wall: look from `"three_quarter"`, then `camera.frame`.
- A closed room: light has to be inside. Hide the ceiling for the check: `genga_look {"hide": "Ceiling"}`.
```json genga_run
{"ops": [
  {"op": "light.rig", "preset": "studio"},
  {"op": "camera.frame", "direction": "three_quarter"}
], "look": true}
```

## The picture is white
Too much light: `light.rig` with `"strength": 0.5`, or a lamp's energy with `prop.set {"kind": "light", "name": "...", "path": "energy"}`.

## Something is missing
- Outside the picture or hidden behind something: the note under `genga_look` names it.
- Not where you think: `object.info`, `place.measure`. Often the parent moved it: `location` in `object.transform` counts from the world unless `space` says otherwise.
- Hidden or in a hidden collection: `object.hide {"objects": "...", "hide": false}`.
```json genga_look
{"objects": "Cube", "alone": true}
```

## Things float, or stick in each other
```json genga_run
{"ops": [
  {"op": "place.drop", "objects": "Cube"},
  {"op": "place.overlaps"}
]}
```

## Faces look dark or shading is blotchy
Normals point inside after mirroring or building by hand: `mesh.normals {"action": "outside"}`. Blotches on flat faces: `object.shade {"smooth": true, "angle": 30}`.

## Flickering stripes
Two faces in the same place. Move one by a millimetre or delete it.

## A step fails again and again
Read `genga_help {"operator": "..."}`; the example works. Names with typing errors get a suggestion in the error. What has no operator is a property: `prop.get {"kind": "object", "name": "Cube"}`.

## Noise, fireflies
More `samples`, larger lights, no tiny very bright lamps, roughness not below 0.05 where glass lights the scene.

## Slow
- `genga_look {"engine": "solid"}` needs no graphics card.
- Copies: `linked` duplicates and `collection.instance` instead of separate meshes; lower SUBSURF levels.
- Films: render small first, then full size; TOON and FAST are many times quicker than PATH.

## "not found: operator"
This version of Genga does not have it. `genga_help {"query": "..."}` finds what there is; `genga_python` can do most of the rest.
