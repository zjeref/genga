# Start: the way of working

1. `genga_scene` shows what is there. A new document has a cube, a light and a camera: use them or delete them.
2. Plan in real sizes, in metres: a chair seat is 0.45 high, a table 0.74, a door 2.0 x 0.9, a storey 2.7, a person 1.7.
3. Ordinary things (furniture, trees, houses, vehicles) are ready to use with sizes you choose: `recipe.list`. Figures and soft forms: `clay.add`. See the guide `assets`. For a game: `asset.finish` each thing, then one `asset.export {"objects": [...], "path": "game/corner"}` for all that stand together.
4. Build one part at a time. Put 5 to 30 steps into one `genga_run`; with `"look": "sheet"` you see the layout from four sides with names and a metre grid.
5. Read the notes under the picture (hidden, outside, very dark) and correct. Looking costs less than guessing.
6. Materials, then light, then camera, then `genga_look` through the camera.
7. `scene.check` finds what floats, intersects, has the wrong size or is too dark, with the call that repairs it.
8. `genga_render` for the final picture, `file.save` for the document. Nothing is written to a .genga file before that. A short path like `out/cart` starts in the folder of the saved document; before the first save, in the folder where Genga was started.

## The first scene
```json genga_run
{"ops": [
  {"op": "scene.clear"},
  {"op": "object.add", "type": "cube", "name": "Table", "size": [1.4, 0.8, 0.74], "location": [0, 0, 0.37]},
  {"op": "material.add", "preset": "wood", "objects": "Table"},
  {"op": "object.add", "type": "sphere", "name": "Ball", "size": 0.24, "color": "#d8432f"},
  {"op": "place.on", "objects": "Ball", "target": "Table", "at": [0.3, 0]},
  {"op": "light.rig", "preset": "studio"},
  {"op": "camera.frame", "direction": "three_quarter"}
], "look": true}
```

## Axes, units, places
- Z is up, 1 unit is 1 metre, angles are degrees, frames count from 1.
- The front of things looks to -Y: the view "front" stands at -Y and looks to +Y; +X is on its right.
- `location` is the origin of an object. For the shapes that is their middle: a box 0.74 high stands on the floor at z = 0.37. Easier: add it anywhere, then `place.drop`.
- `size` is the finished size [x, y, z] in metres and what you want nearly always; `scale` multiplies.
- Let Genga do the arithmetic: `place.on` (a cup on a table, a picture on a wall), `place.drop`, `place.align`, `place.grid`, `place.ring`, `place.look_at`, `camera.frame`.

## Names
- Give every object a name when you make it, and use it later. A name that is taken gets a number: the answer tells the real one.
- `objects` takes a name, a list, or a pattern: `"Chair*"`. Without it an operator works on the selection, which is what was added last.
- `parent` ties things together: move the parent and the rest comes along.

## Making changes
- `object.transform` with `location`, `rotation`, `size` sets values; `move`, `rotate`, `resize` changes them from where they are.
- Anything without its own operator is a property: `prop.get` lists paths, `prop.set` sets one.
```json genga_run
{"ops": [
  {"op": "object.transform", "objects": "Ball", "move": [0, 0.1, 0]},
  {"op": "prop.set", "kind": "material", "name": "Wood", "path": "diffuse_color", "value": [0.5, 0.3, 0.2, 1]},
  {"op": "scene.set", "width": 1280, "height": 720}
]}
```
- Each `genga_run` is one undo step. `{"op": "edit.undo"}` takes the last one back.
- If a step fails nothing has changed. Send only the corrected steps: `{"fix": {"3": {...}}}`.

## Files
```json genga_run
{"ops": [{"op": "file.save", "path": "table.genga"}]}
```
`file.open` opens a document or a Blender file (.blend), `file.append` takes objects out of another one, `file.import` reads glb, gltf, vrm, fbx, bvh, blend, obj, stl, ply, svg, `file.export` writes models. Relative paths start at the folder the server was started in.

## A Genga window is open
Then you work in the user's document. Look at `genga_scene` first, do not clear or rename what you did not make, and leave the saving to the user unless asked. Their view follows what you add until they turn it themselves. Turn it for them when you want to show something:
```json genga_run
{"ops": [{"op": "view.show", "direction": "three_quarter", "shading": "material"}]}
```
