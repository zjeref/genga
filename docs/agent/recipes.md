# Recipes

Complete jobs. Adapt sizes and colours.

## Product picture
```json genga_run
{"ops": [
  {"op": "file.new", "empty": true},
  {"op": "object.add", "type": "rounded_box", "name": "Bottle", "size": [0.07, 0.035, 0.1], "location": [0, 0, 0.05]},
  {"op": "material.add", "name": "Bottle Glass", "preset": "glass", "color": "#f2d7a8", "objects": "Bottle"},
  {"op": "object.add", "type": "cylinder", "name": "Cap", "size": [0.026, 0.026, 0.03]},
  {"op": "place.on", "objects": "Cap", "target": "Bottle"},
  {"op": "material.add", "preset": "gold", "roughness": 0.2, "objects": "Cap"},
  {"op": "object.add", "type": "plane", "name": "Ground", "size": 2, "color": "#e6e1da"},
  {"op": "camera.frame", "objects": ["Bottle", "Cap"], "direction": [0.5, -1, 0.25], "lens": 85, "margin": 0.35},
  {"op": "light.rig", "preset": "product", "target": "Bottle"},
  {"op": "camera.focus", "target": "Bottle", "fstop": 5.6},
  {"op": "scene.set", "width": 1200, "height": 1500}
], "look": true}
```

## Room
Floor, two walls, then furniture from boxes, then an AREA light in the window.
```json genga_run
{"ops": [
  {"op": "file.new", "empty": true},
  {"op": "object.add", "type": "cube", "name": "Floor", "size": [5, 4, 0.1], "location": [0, 0, -0.05]},
  {"op": "material.add", "preset": "wood_floor", "objects": "Floor"},
  {"op": "object.add", "type": "cube", "name": "Wall Back", "size": [5, 0.1, 2.7], "location": [0, 2.05, 1.35], "color": "#d9d3c7"},
  {"op": "object.add", "type": "cube", "name": "Wall Left", "size": [0.1, 4, 2.7], "location": [-2.55, 0, 1.35], "color": "#d9d3c7"},
  {"op": "object.add", "type": "rounded_box", "name": "Sofa", "size": [2, 0.85, 0.42], "location": [0, 1.5, 0.21]},
  {"op": "object.add", "type": "rounded_box", "name": "Sofa Back", "size": [2, 0.25, 0.45], "location": [0, 1.83, 0.6], "parent": "Sofa"},
  {"op": "material.add", "preset": "fabric", "color": "#4f6a5c", "objects": "Sofa*"},
  {"op": "object.add", "type": "cylinder", "name": "Table", "size": [0.9, 0.9, 0.38], "location": [0, 0.2, 0.19]},
  {"op": "material.add", "preset": "wood", "objects": "Table"},
  {"op": "light.add", "type": "AREA", "name": "Window Light", "location": [2.4, -0.5, 1.6], "target": [0, 0.8, 0.5], "size": [1.6, 1.8], "temperature": 6000},
  {"op": "world.set", "color": "#b8c4d4", "strength": 0.4},
  {"op": "camera.add", "name": "Eye", "location": [1.9, -3.4, 1.5], "target": [-0.3, 1, 0.6], "lens": 26}
], "look": true}
```

## Trees on a hill
```json genga_run
{"ops": [
  {"op": "file.new", "empty": true},
  {"op": "object.add", "type": "sphere", "name": "Hill", "size": [30, 30, 5]},
  {"op": "material.add", "preset": "grass", "objects": "Hill"},
  {"op": "object.add", "type": "cylinder", "name": "Tree", "size": [0.3, 0.3, 1.6], "location": [0, 0, 6], "color": "#6b4a2f"},
  {"op": "object.add", "type": "ico_sphere", "name": "Crown", "size": [2, 2, 2.4], "location": [0, 0, 7.6], "parent": "Tree", "color": "#4c7d33"},
  {"op": "place.grid", "objects": "Tree", "count": [4, 3], "spacing": 4, "center": [0, 0, 6]},
  {"op": "place.drop", "objects": "Tree*", "onto": "Hill"},
  {"op": "light.rig", "preset": "day"},
  {"op": "camera.frame", "objects": "Tree*", "direction": "low"}
], "look": true}
```

## Turntable of a model
```json genga_run
{"ops": [
  {"op": "file.new", "empty": true},
  {"op": "file.import", "path": "model.glb"},
  {"op": "scene.set", "fps": 24, "frame_start": 1, "frame_end": 96},
  {"op": "light.rig", "preset": "studio"},
  {"op": "camera.frame", "direction": "front", "margin": 0.25},
  {"op": "anim.turntable", "frames": 96}
]}
```

## Letters that fall into place
```json genga_run
{"ops": [
  {"op": "file.new", "empty": true},
  {"op": "scene.set", "fps": 24, "frame_start": 1, "frame_end": 72},
  {"op": "text.add", "name": "Logo", "text": "GENGA", "size": 1, "extrude": 0.12, "bevel": 0.02, "align": "center"},
  {"op": "object.transform", "objects": "Logo", "rotation": [90, 0, 0]},
  {"op": "material.add", "preset": "gold", "objects": "Logo"},
  {"op": "anim.keys", "object": "Logo", "path": "location.z", "keys": [[1, 4], [16, 0], [22, 0.35], [28, 0]]},
  {"op": "light.rig", "preset": "dramatic"},
  {"op": "camera.frame", "objects": "Logo", "direction": "front", "margin": 0.4}
]}
```
