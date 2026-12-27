# Game assets: props and building kits

From an idea to files that a game engine opens: **model** it from simple pieces, **age** it, **finish** it (one mesh, one material, one set of textures, collision), **export** it. Metres, Z up, the front looks to -Y.

## 1. Is it there already?
`recipe.list {"search": "game"}` lists finished parametric props: chest, barrel, crate, sword, axe, shield, door, well, cart, lantern, bookshelf, sci-fi crate, and more. `recipe.info` tells the inputs; every one has `age` (0 new, 1 ruined), most have a `seed`.
```json genga_run
{"ops": [
  {"op": "scene.clear"},
  {"op": "recipe.run", "name": "Barrel", "as": "Old Barrel", "height": 0.8, "age": 0.7},
  {"op": "asset.finish", "objects": "Old Barrel", "name": "barrel", "texture": 512}
], "look": {"view": "three_quarter", "objects": "barrel"}}
```
Then `asset.export {"object": "barrel", "path": "game/barrel"}` writes the folder for Godot. The model stays in the file, hidden. Change it (`recipe.set {"objects": "Old Barrel", "age": 0.2}`), call `asset.finish` again with the same name, and the asset is replaced: it stays where it stands, and linked copies change with it.

## 2. Your own prop
Build it as a carpenter or smith would: one object for each board, hoop, stone. `mesh.loft` makes most of them, with exact sizes and few faces: outlines one after another along a path. `$repeat` and `=expressions` (see the guide "recipes") place many alike.
```json genga_run
{"ops": [
  {"op": "scene.clear"},
  {"op": "material.add", "name": "Oak", "preset": "timber", "color": "#8a5f3b"},
  {"op": "material.add", "name": "Iron", "preset": "iron"},
  {"op": "recipe.do", "steps": [
    {"$repeat": {"i": 12}, "op": "mesh.loft", "params": {"name": "Stave {i}", "material": "Oak", "grain": true, "hard": 30, "rotation": [0, 0, "=i*30"],
      "sections": [{"at": [0, -0.115, 0]}, {"at": [0, -0.15, "=0.3 + rand(i)*0.006"], "size": [1.3, 1]}],
      "outline": [[-0.03, 0], [0.03, 0], [0.026, 0.016], [-0.026, 0.016]]}},
    {"$repeat": {"i": 2}, "op": "mesh.loft", "params": {"name": "Hoop {i}", "material": "Iron", "closed": true, "location": [0, 0, "=0.05 + i*0.19"],
      "sections": [{"$repeat": {"j": 12}, "at": ["=cos(j*30 + 15)*(0.126 + i*0.0225)", "=sin(j*30 + 15)*(0.126 + i*0.0225)", 0]}],
      "outline": [[-0.003, -0.014], [0.003, -0.014], [0.006, 0.014], [0, 0.014]]}}
  ]},
  {"op": "mesh.loft", "name": "Bottom", "material": "Oak", "sides": 12, "sections": [[0.02, 0.22], [0.04, 0.225]]},
  {"op": "object.add", "type": "empty", "name": "Grip", "location": [0, 0, 0.28]},
  {"op": "recipe.do", "steps": [
    {"op": "mesh.loft", "params": {"name": "Handle", "parent": "Grip", "material": "Iron", "sides": 6, "location": [0, 0, 0.28], "sections": [{"$repeat": {"j": 9}, "at": ["=cos(j*22.5)*0.155", 0, "=sin(j*22.5)*0.17"], "size": 0.011}]}}
  ]},
  {"op": "asset.part", "objects": "Grip", "joint": "hinge", "axis": "x", "max": 80, "name": "handle"},
  {"op": "material.wear", "material": ["Oak", "Iron"], "amount": 0.45},
  {"op": "asset.finish", "name": "bucket", "texture": 512}
], "look": {"view": "three_quarter", "objects": "bucket"}}
```
What makes it look right:
- **Silhouette first.** It must be readable at 64 pixels. Make characteristic parts thicker than in reality: boards 2 to 4 cm, iron bands 6 to 10 mm.
- **Three sizes of detail**: the whole form, its boards and bands, then rivets and scratches. Small things cost nothing when they are painted on: `asset.part {"objects": "Rivet*", "painted": true}` puts them into the normal map.
- **Nothing is perfect**: vary lengths by a few millimetres and angles by a degree with `rand(i)`. Leave gaps of 3 to 6 mm between boards.
- **Things touch.** Let pieces go 2 to 5 mm into each other; faces that nobody sees are removed by `asset.finish`, and it warns of a piece that touches nothing. Two faces in the same plane flicker: keep 1 mm between them.
- **Grain runs along the board.** Boards are long in X and then turned, or lofts with `"grain": true`. Presets that tell what they are: `timber`, `iron`, `cut_stone`, `plaster`, `paint`, `leather`, `fabric`.
- **Triangles**: small prop 300 to 1,500, large one up to 5,000; without `faces` asset.finish takes at most 1,200 up to 0.3 m, 2,500 up to 1 m, 5,000 above, and more by itself when a thing of many pieces would lose its shape (the answer says so). Curves need 8 to 16 sides. No bevels needed: `round` in asset.finish makes hard edges look soft.
- **Moving parts** (lid, door, drawer, wheel): parent the pieces to an empty that stands on the hinge, then `asset.part` with `joint`, `axis`, `max`. They stay objects of their own that a game can turn.
- **Held things** (sword, torch): the grip is at 0, 0, 0 and the thing points up. Use `"pivot": "origin"`.

## 3. Age
`material.wear {"objects": "Cart", "amount": 0.5}` rubs edges, darkens corners, adds dust on top, rust to iron, flakes to paint, moss to stone. 0.2 is used, 0.5 old, 0.8 neglected, and 0 takes it off. Give single values to steer it: `{"material": "Hull", "amount": 0.4, "like": "paint", "under": "metal", "chips": 0.8, "rust": 0.6, "moss": 0}`. Call it after everything stands in its place, because it looks at sizes.

## 4. Rooms from a kit
`kit.make` builds wall pieces that fit together and share their textures; `kit.build` places them from a map, one letter for 2 x 2 m: `#` rock, `.` floor, `D` door, `A` arch, `W` window, `P` pillar, `> < ^ v` stairs, `_` hole with a railing.
```json genga_run
{"ops": [
  {"op": "scene.clear"},
  {"op": "kit.make", "texture": 512, "stone": "#9a8a72", "age": 0.5},
  {"op": "kit.build", "name": "Crypt", "plan": ["########", "#...#..#", "#.P.D..#", "#...##W#", "########"]},
  {"op": "kit.export", "path": "game/crypt"}
], "look": {"view": "three_quarter", "objects": "Crypt"}}
```
For a real game use `"texture": 2048` (the default). `kit.export` writes a MeshLibrary for Godot's GridMap, the room as a scene, and doors with `open()`, `close()` and `toggle()`. A second floor: `"storey": 1`. Another look: other inputs (`stone`, `wood`, `age`, `height`) and another `name`.

A house to walk into: `kit.make {"recipe": "Village Kit"}` (plaster, timbers, tiles; same grid), then `kit.build {"kit": "village", "plan": ["##W###", "#....W", "#....#", "##D#W#"], "roof": true}`. `D` at the rim of the map is the way out; a roof brings its ceiling and needs an even number of floor cells on one side. Its tiles are painted on and real only at the edges; `"roof": "full"` in kit.make models every one.
The answer tells `triangles` and `triangles_far`: `kit.export` adds lighter versions, and Godot shows them by itself when what they leave out is smaller than a pixel (from about 60 and 140 m).
Your own kit is a recipe with a choice input `piece`; copy "Village Kit" (`recipe.info`) and keep the ends of all pieces alike.

## 5. Look before you say it is done
- Read the answer of `asset.finish`: `triangles`, `pixels_per_metre` (250 to 500 for things a player walks past; more for things in the hand), `texture_used` above 0.6, `solids`.
- `genga_look` from the front, from behind and small. Ask: does something float, cut through, or look like cardboard?
- Several props for one place: give all the same `texel_density` so that they are equally sharp, or finish them with `"each": true` to share one texture.
