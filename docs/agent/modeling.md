# Modelling

Most things are a few simple shapes in the right proportions. Start with boxes and cylinders, look, then refine what the camera sees.

## Shapes
`object.add` types: cube, sphere, ico_sphere, cylinder, cone, torus, plane, grid, circle, capsule, rounded_box, pyramid, prism (a gable roof with its ridge along Y), monkey. `size` is [x, y, z] in metres; `params` are the settings of the shape. `rounded_box` looks better than `cube` for everything that is made by hand or machine: real edges catch light.
```json genga_run
{"ops": [
  {"op": "scene.clear"},
  {"op": "object.add", "type": "rounded_box", "name": "Seat", "size": [0.42, 0.42, 0.04], "location": [0, 0, 0.45], "color": "#a8703f"},
  {"op": "object.add", "type": "cylinder", "name": "Leg", "size": [0.04, 0.04, 0.43], "location": [-0.17, -0.17, 0.215], "parent": "Seat", "color": "#a8703f"},
  {"op": "object.mirror", "objects": "Leg", "axis": "x", "center": [0, 0, 0]},
  {"op": "object.mirror", "objects": "Leg*", "axis": "y", "center": [0, 0, 0]},
  {"op": "object.add", "type": "rounded_box", "name": "Back", "size": [0.42, 0.03, 0.4], "location": [0, 0.195, 0.68], "parent": "Seat", "color": "#a8703f"}
], "look": "sheet"}
```

## Many of the same
- `place.ring`: chairs around a table, columns, petals. `place.grid`: rows, tiles, windows. Both make copies of one object with everything parented to it.
- `object.duplicate` with `count` and `offset`: a fence, stairs. `linked` copies share one mesh: change one, all change; thousands of them cost little.
- `collection.instance` places a whole collection again: build one tree or house, then set it down many times.
```json genga_run
{"ops": [
  {"op": "place.ring", "objects": "Seat", "count": 6, "radius": 1.1, "center": [0, 0, 0.45], "face": "in"},
  {"op": "object.add", "type": "cylinder", "name": "Top", "size": [1.5, 1.5, 0.04], "location": [0, 0, 0.72], "color": "#7a4a28"}
], "look": "three_quarter"}
```

## Working on the mesh
Mesh operators change the inside of one object. `select` says where: `"all"`, `{"side": "top"}`, `{"facing": "top"}`, `{"box": {"min": [..], "max": [..]}}`, `{"sharp": 30}`, `{"loop": edge}`; and combinations with `and`, `or`, `not`, `grow`. What an operator makes stays selected, so the next one can go on without `select`.
```json genga_run
{"ops": [
  {"op": "scene.clear"},
  {"op": "object.add", "type": "cube", "name": "Cup", "size": [0.08, 0.08, 0.1], "location": [0, 0, 0.05]},
  {"op": "mesh.inset", "object": "Cup", "select": {"side": "top"}, "thickness": 0.006},
  {"op": "mesh.extrude", "object": "Cup", "distance": -0.09},
  {"op": "mesh.bevel", "object": "Cup", "select": {"sharp": 30}, "width": 0.004, "segments": 2}
], "look": true}
```

## Modifiers
They stay adjustable. `modifier.types` lists them with their settings.
- BEVEL rounds hard edges, SUBSURF makes smooth forms from coarse ones, SOLIDIFY gives thickness, MIRROR builds one half only, ARRAY repeats, BOOLEAN cuts, DISPLACE makes terrain.
```json genga_run
{"ops": [
  {"op": "modifier.add", "objects": "Cup", "type": "SUBSURF", "settings": {"levels": 2, "render_levels": 3}},
  {"op": "object.shade", "objects": "Cup", "smooth": true}
]}
```
`mesh.boolean` cuts at once: a window out of a wall, a hole through a block.
```json genga_run
{"ops": [
  {"op": "object.add", "type": "cube", "name": "Wall", "size": [4, 0.2, 2.6], "location": [0, 2, 1.3]},
  {"op": "object.add", "type": "cube", "name": "Opening", "size": [1.2, 0.6, 1.1], "location": [0, 2, 1.5]},
  {"op": "mesh.boolean", "object": "Wall", "with": "Opening", "operation": "difference"}
]}
```

## Curves and text
A curve with `radius` is a pipe, cable, rail or branch; with `fill` a flat shape from an outline. `text.add` makes letters with `extrude` and `bevel`.
```json genga_run
{"ops": [
  {"op": "curve.add", "name": "Cable", "points": [[0, 0, 0], [0.3, 0.1, 0.05], [0.6, 0, 0]], "radius": 0.006},
  {"op": "text.add", "name": "Title", "text": "GENGA", "size": 0.4, "extrude": 0.05, "bevel": 0.005, "align": "center", "location": [0, 1, 0.3]}
]}
```

## Exact shapes
`mesh.create` builds a mesh from vertices and faces; `genga_python` is best for shapes from a formula.
```json genga_run
{"ops": [{"op": "mesh.create", "name": "Roof", "vertices": [[-2, -1.5, 0], [2, -1.5, 0], [2, 1.5, 0], [-2, 1.5, 0], [-2, 0, 1.2], [2, 0, 1.2]], "faces": [[0, 1, 5, 4], [2, 3, 4, 5], [0, 4, 3], [1, 2, 5], [0, 3, 2, 1]], "location": [0, 5, 2.6]}]}
```

## Surface and machine parts
`mesh.emboss` presses a pattern into a surface (cast, hammered, scratches, leather, knurl or a picture), `mesh.along` lays welds, hoses, chains, tracks and bolts along a line or a seam, `mesh.uv_parts` gives all parts clean UVs at the same scale. `recipe.list` has machine parts: diesel engine, hydraulic cylinder, gears, pulley, crawler track and more. To move a machine: `rig.mechanism`, then `scene.check_parts`. The guide `programs` has an example.

## Check
`place.overlaps` finds things that run into each other, `place.measure` sizes and distances. In the sheet look for floating objects and gaps.
