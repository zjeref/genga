# Nature: trees, plants, rocks, ground

Everything here grows from a few numbers and is finished for Godot: light meshes with three steps of detail, one or two materials, wind, collision. The same `seed` always gives the same thing; another seed gives another one of the same kind. Metres, Z up; every thing stands at its `location` and reaches a little below the ground, so uneven land shows no gap.

Finished: trees and plants. **Not finished yet** (they run, but their looks and sizes will still change): rocks, ground and whole places.

## 1. A tree
```json genga_run
{"ops": [
  {"op": "scene.clear"},
  {"op": "nature.tree", "kind": "oak", "seed": 1, "texture": 256}
], "look": {"view": "three_quarter", "objects": "oak"}}
```
`kind`: oak, birch, pine, spruce, willow, palm, dead, sapling. What else you can ask for:
- `height` in metres. Do not scale a tree: a small oak is a young oak, so give `age` too (0 young, 0.5 grown up, 1 very old).
- `season`: spring, summer, autumn, winter. `snow: true` puts snow on leaves and branches.
- `crown`: wide, narrow, sparse. `bend`: 0 to 1, as the wind of many years leaves it.
- `color` of the leaves, for a tree that does not exist.
- `style: "low_poly"`: closed crowns in flat colours, no leaf cards, one small palette.

The answer tells `triangles` for near, middle and far. In the window you see the near step.

## 2. Plants
```json genga_run
{"ops": [
  {"op": "scene.clear"},
  {"op": "nature.plant", "kind": "fern", "texture": 128},
  {"op": "nature.plant", "kind": "poppy", "seed": 2, "location": [0.9, 0, 0], "texture": 128},
  {"op": "nature.plant", "kind": "mushroom", "location": [-0.8, 0, 0], "texture": 128}
], "look": {"view": "three_quarter"}}
```
bush, fern, grass, tall_grass, reeds, daisy, poppy, cornflower, ivy, mushroom, wheat, corn. Ivy climbs a wall that stands behind it (towards +Y). One walks through all of them; a bush above about 1.5 m should stop people: `"kind": "bush", "height": 1.8, "collision": true`. For a meadow do not place thousands of objects: `asset.export` writes `<name>_patch.tscn` beside the plant, 10 x 10 m of it in one MultiMesh. Put that several times into the level; a patch of flowers leaves room for grass, so lay it over a patch of grass.

## 3. Rocks and ground (not finished)
```json genga_run
{"ops": [
  {"op": "scene.clear"},
  {"op": "nature.ground", "kind": "forest_floor", "size": 6, "texture": 256},
  {"op": "nature.rock", "kind": "boulder", "size": 1.4, "moss": 0.7, "texture": 256}
], "look": {"view": "three_quarter"}}
```
Rocks: boulder, slab, pebbles, cliff, stalagmite, crystal. `size` is the widest side (the height of a stalagmite and a crystal). Four cliffs side by side, turned a little, make a wall of rock. They are finished assets: one texture, a convex shape to bump into, and the underside lies below the ground.
Ground: grass, forest_floor, dirt (a path), mud, sand, snow, gravel, cliff. It repeats without a seam; its material can go on any other surface with UVs. Snow and cliff are not finished: snow is almost pure white in daylight, cliff too light and flat.

## 4. A whole place (not finished)
```json genga_run
{"ops": [
  {"op": "scene.clear"},
  {"op": "nature.set", "theme": "desert", "seed": 3, "count": 4, "style": "low_poly"},
  {"op": "nature.export", "path": "game/oasis"}
], "look": {"view": "three_quarter"}}
```
Themes: forest, meadow, desert, swamp, snow. `count` things with room between them; `free: 5` leaves 5 m in the middle for a house. `nature.export` writes one scene for each kind of thing and one with everything where it stands, here `game/oasis/oasis.tscn`. It takes finished props of the same file along (`asset.export` with `objects` does the same for things you name).

## 5. In Godot
- Each thing is a `.tscn`. Trees are bodies with a cylinder around the trunk only; plants have no collision (`metadata/collision = "none"`), except a bush with `"collision": true`.
- Wind: the materials of the scene have `wind_strength`, `wind_direction`, `wind_speed`. The mesh alone (`*_mesh.tres`) has plain materials and stands still.
- The steps of detail are inside the mesh; Godot changes them by itself. From far away a tree is two crossed pictures of itself.
- Bark has `moss` and `snow`, leaves have `tint`: change them without writing new files.

## 6. Look before you say it is done
Look from the height of a person's eyes, not from above. Does each crown read as a few large clumps? Do trees of one kind differ (use other seeds and heights)? Three sizes belong together: something high, something at the knee, something on the ground.
