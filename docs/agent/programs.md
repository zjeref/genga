# What you know from other programs, and its call here

One call each, with good defaults, and the answer holds a picture: look at it, then change one number.

| Known as | Here |
|---|---|
| **ZBrush:** alphas, surface noise | `mesh.emboss` presses a pattern into the whole surface; `mesh.sculpt` takes `pattern` and `stamp` |
| subdivision levels, layers | `mesh.levels`; a layer is a shape key: `mesh.sculpt` with `shape_key` |
| polygroups | `mesh.face_groups {"by": "sharp"}` (or `"pieces"`) paints a number on each; name them with `names` |
| DynaMesh, ZRemesher | `mesh.sculpt` with `detail` adds faces where the brush works; `mesh.quads`, `mesh.retopo` |
| IMM brushes, curves | `mesh.along`: weld, hose, chain, track, bolts along a line |
| **Substance Painter:** fill layers, smart masks | `material.layers`: materials on top of each other, masks that follow the shape |
| smart materials, generators | `material.wear`, presets of `material.presets` |
| bake mesh maps | `mesh.bake`, `asset.finish` |
| texel density | `mesh.uv_parts`: the same pixels per metre on every part |
| **Marmoset Toolbag:** viewer | `file.web_page`: one page that everybody can turn and inspect |
| turntable | `anim.turntable`, then `genga_film` |
| **Maya:** rigs of machines, set driven keys | `rig.mechanism`: hinge, slide, piston, gears, wheel, rope, track; `driver.add` |
| does it collide? | `scene.check_parts` looks at every frame |
| **Houdini:** Voronoi fracture, RBD | `sim.shatter` |
| copy to points | `place.ring`, `place.grid`, `mesh.along`, `particles.add` |
| a tool with sliders (HDA) | a recipe: `recipe.save`, `recipe.run`, `recipe.set` |
| **Nuke:** Keylight | `comp.key` takes a green or blue screen away |
| Cryptomatte, render passes | `render.image` to an `.exr` has Cryptomatte with the names of all objects |
| layers, merge, grade each | `comp.cutout`, then `comp.merge` |
| **DaVinci Resolve:** wheels, curves, LUT | `grade.set`; `grade.lut` writes a `.cube` |
| shot match, scopes | `grade.match`, `grade.scopes` |
| **Blender** | `file.open` and `file.export` with `.blend`: modifiers, nodes, rigs and movement stay |

## A part that looks made
Shape, seams and bolts, surface, then materials from the bottom up. Each mask finds its places by itself: `edges`, `corners`, `top`, `ground`, `streaks`, `scratches`, `stripes`, `patches`, `painted`, `picture`.
```json genga_run
{"ops": [
  {"op": "scene.clear"},
  {"op": "object.add", "type": "cube", "name": "Base", "size": [2, 1, 0.4], "location": [0, 0, 0.2]},
  {"op": "object.add", "type": "cube", "name": "Arm", "size": [0.3, 0.3, 1.6], "location": [0.5, 0, 1.2]},
  {"op": "mesh.along", "kind": "weld", "between": ["Base", "Arm"], "name": "Weld"},
  {"op": "material.add", "name": "Coat", "preset": "paint", "color": "#e0780f", "objects": ["Base", "Arm"]},
  {"op": "material.layers", "material": "Coat", "picture": false, "layers": [
    {"look": "iron", "mask": "edges", "amount": 0.35, "height": -0.0005},
    {"name": "Warning", "color": "#15171a", "mask": {"kind": "stripes", "width": 0.12, "angle": 45}, "only": "top"},
    {"look": "dirt", "mask": ["ground", "corners"], "amount": 0.4}]}
]}
```
`material.layers {"material": "Coat", "action": "list"}` shows them; `remove`, `move` and `set` change them. Nothing is lost: with `clear` the first material is back.

## A machine that moves
From the base outwards: hinge first, then the piston between the two parts. The answer names the one number to animate.
```json genga_run
{"ops": [
  {"op": "rig.mechanism", "kind": "hinge", "objects": ["Arm", "Weld"], "at": [0.5, 0, 0.4], "axis": "y", "min": -10, "max": 60, "on": "Base", "picture": false},
  {"op": "anim.keys", "object": "Arm Hinge", "path": "rotation.z", "keys": [[1, 0], [30, 45], [60, 0]]},
  {"op": "scene.check_parts", "objects": ["Base", "Arm", "Weld"], "picture": false}
]}
```

## Colours and layers of the finished picture
```json genga_run
{"ops": [
  {"op": "grade.set", "look": "teal_orange", "look_strength": 0.6, "contrast": 0.1, "picture": false},
  {"op": "grade.lut", "path": "look.cube"}
]}
```
`grade.match {"reference": "still.jpg"}` takes the colours of another picture; `grade.scopes` says in words what is wrong with a picture. For a single thing: `comp.cutout` renders it as a layer of its own, `comp.merge` puts all layers together, each with its own `grade`.

## Show it
```json genga_run
{"ops": [
  {"op": "file.web_page", "path": "arm.html", "objects": ["Base", "Arm"], "title": "The arm", "texture": 256, "picture": false},
  {"op": "file.export", "path": "arm.blend"}
]}
```

## What these programs do better
Sculpting tens of millions of faces by hand, painting with a pen, particles in the millions, fire and water, node graphs with hundreds of steps, colour panels. Hand over then: `.blend`, `.glb`, `.fbx`, `.exr` with Cryptomatte, `.cube`.
