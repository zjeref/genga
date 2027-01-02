# Materials

## Quick
`color` in `object.add` makes a plain material. `material.add` with a preset gives a finished surface; `color`, `roughness` and `scale` adapt it. `material.presets` lists all.
- metal: metal, gold, silver, copper, brass, bronze, chrome, brushed_metal, rust, car_paint
- clear: glass, frosted_glass, water, ice, diamond, mirror, soap_bubble
- built: wood, wood_floor, marble, concrete, brick, tiles, asphalt, stone
- soft: fabric, leather, velvet, rubber, skin, wax, plastic, glossy_plastic, matte, ceramic
- nature: grass, dirt, sand, snow, lava
- light: glow, hologram. Drawn: toon, toon_skin, toon_hair, toon_cloth, toon_metal, toon_leaves, toon_glow
```json genga_run
{"ops": [
  {"op": "scene.clear"},
  {"op": "object.add", "type": "plane", "name": "Floor", "size": 6},
  {"op": "object.add", "type": "sphere", "name": "A", "size": 1, "location": [-1.2, 0, 0.5]},
  {"op": "object.add", "type": "sphere", "name": "B", "size": 1, "location": [0, 0, 0.5]},
  {"op": "object.add", "type": "sphere", "name": "C", "size": 1, "location": [1.2, 0, 0.5]},
  {"op": "material.add", "preset": "wood_floor", "objects": "Floor"},
  {"op": "material.add", "name": "Red Lacquer", "preset": "glossy_plastic", "color": "#b3121d", "objects": "A"},
  {"op": "material.add", "preset": "gold", "roughness": 0.25, "objects": "B"},
  {"op": "material.add", "preset": "glass", "objects": "C"},
  {"op": "light.rig", "preset": "studio"},
  {"op": "camera.frame", "objects": ["A", "B", "C"], "direction": "front"}
], "look": true}
```

## What makes a surface believable
- Colours of real things are duller than you think: white paint is `#d8d8d4`, not `#ffffff`; black rubber `#1c1c1e`.
- `roughness` decides most: 0.05 polished, 0.3 satin, 0.5 plastic, 0.8 cloth and plaster. `metallic` is 0 or 1, never between.
- Metal and glass show their surroundings. In an empty grey world they look dull: use `light.rig studio`, a sky or an hdri.
- Glass needs thickness: closed shapes, not planes.
- `emission` with `emission_strength` 1 is a bright colour, 5 a lamp, 20 glaring.
- Repeating patterns get their size from `scale`; larger = finer.

## Several materials on one thing
Real things are layered: metal, paint over it, worn edges, dirt in the corners. `material.layers` puts them on top of each other, and each mask finds its places by itself. `material.wear` does paint, chips, rust and dirt in one call.
```json genga_run
{"ops": [
  {"op": "object.add", "type": "cube", "name": "Box", "size": [1, 0.6, 0.5], "location": [0, 1.4, 0.25]},
  {"op": "material.add", "name": "Box Paint", "preset": "paint", "color": "#2f6f8e", "objects": "Box"},
  {"op": "material.layers", "objects": "Box", "picture": false, "layers": [{"look": "iron", "mask": "edges", "height": -0.0005}, {"look": "dirt", "mask": ["corners", "ground"], "amount": 0.4}]}
]}
```

## Changing
```json genga_run
{"ops": [
  {"op": "material.set", "material": "Red Lacquer", "color": "#1f4e9e", "roughness": 0.15, "inputs": {"Coat Weight": 1, "Coat Roughness": 0.03}},
  {"op": "material.info", "material": "Red Lacquer"}
]}
```
Two parts of one object with different materials: `mesh.material` with `select`, after both are on the object (`material.assign` with `slot`).

## Pictures as textures
```json genga_run
{"ops": [
  {"op": "object.add", "type": "cube", "name": "Crate", "size": 0.8, "location": [0, 1.6, 0.4]},
  {"op": "material.add", "name": "Planks", "objects": "Crate"},
  {"op": "material.texture", "material": "Planks", "maps": {"color": "wood.jpg", "normal": "wood_normal.png"}, "projection": "box", "scale": 1.5}
]}
```
`projection: "box"` needs no UVs. For a picture that has to sit exactly (label, poster) use a plane or `mesh.uv_unwrap`.

## Node trees
`node.tree` writes a whole shader at once; `node.types {"search": "noise"}` shows sockets and options. Links are [from node, output, to node, input].
```json genga_run
{"ops": [
  {"op": "node.tree", "owner": "Worn Paint", "nodes": {
    "Noise": {"type": "ShaderNodeTexNoise", "inputs": {"Scale": 6, "Detail": 8}},
    "Edge": {"type": "ShaderNodeMapRange", "inputs": {"From Min": 0.52, "From Max": 0.56}},
    "Paint": {"type": "ShaderNodeBsdfPrincipled", "inputs": {"Base Color": "#2f6f5e", "Roughness": 0.4}},
    "Metal": {"type": "ShaderNodeBsdfPrincipled", "inputs": {"Base Color": "#9a9a9a", "Metallic": 1, "Roughness": 0.35}},
    "Mix": {"type": "ShaderNodeMixShader"},
    "Out": {"type": "ShaderNodeOutputMaterial"}},
   "links": [["Noise", "Fac", "Edge", "Value"], ["Edge", "Result", "Mix", "Fac"], ["Paint", "BSDF", "Mix", 1], ["Metal", "BSDF", "Mix", 2], ["Mix", "Shader", "Out", "Surface"]]},
  {"op": "material.assign", "material": "Worn Paint", "objects": "Crate"}
], "look": {"objects": "Crate"}}
```
