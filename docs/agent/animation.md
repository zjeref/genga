# Animation

Frames count from 1; `scene.set` gives range and speed. 24 frames per second is film, 12 drawn pictures per second ("on twos") anime.

## Keys
`anim.keys` writes many keys of one property at once: [frame, value]. `anim.key` sets one. Paths: `location`, `rotation` (degrees), `scale`, `location.z` for one axis, or any property that `prop.get` shows.
```json genga_run
{"ops": [
  {"op": "scene.clear"},
  {"op": "scene.set", "fps": 24, "frame_start": 1, "frame_end": 72},
  {"op": "object.add", "type": "plane", "name": "Floor", "size": 8, "color": "#c8c2b5"},
  {"op": "object.add", "type": "sphere", "name": "Ball", "size": 0.5, "location": [-2, 0, 2], "color": "#e0482e"},
  {"op": "anim.keys", "object": "Ball", "path": "location.x", "keys": [[1, -2], [72, 2]], "interpolation": "LINEAR"},
  {"op": "anim.keys", "object": "Ball", "path": "location.z", "keys": [[1, 2], [18, 0.25], [34, 1.4], [48, 0.25], [60, 0.8], [72, 0.25]]},
  {"op": "camera.frame", "direction": "front"},
  {"op": "light.rig", "preset": "studio"}
]}
```
Then look at the motion, not at one frame:
```json genga_look
{"frames": 8}
```

## Timing
- Movement needs weight: slow start, fast middle, slow end (the default BEZIER does it). LINEAR only for machines and passing by.
- Before a big movement a small one in the other direction (3 to 6 frames); after it a little overshoot and settling.
- Things that move together start 2 to 4 frames apart. A strong pose holds for 8 frames or more.
- A step takes 12 frames, a blink 4, a fall of 1 m 11 frames (0.45 s).

## Going on for ever
```json genga_run
{"ops": [
  {"op": "object.add", "type": "cube", "name": "Fan", "size": [1.2, 0.1, 0.05], "location": [2, 1, 2]},
  {"op": "anim.keys", "object": "Fan", "path": "rotation.z", "keys": [[1, 0], [25, 360]], "interpolation": "LINEAR"},
  {"op": "anim.cycle", "objects": "Fan"}
]}
```
`anim.turntable` turns an object or the camera once around, `anim.noise` lets things tremble or sway.

## Along a path
```json genga_run
{"ops": [
  {"op": "curve.add", "name": "Track", "points": [[-3, -1, 0.1], [0, 1, 0.1], [3, -1, 0.1]], "kind": "bezier"},
  {"op": "object.add", "type": "cube", "name": "Car", "size": [0.4, 0.2, 0.15]},
  {"op": "anim.path", "objects": "Car", "curve": "Track", "frame_start": 1, "frame_end": 72, "follow": true}
]}
```

## Parents and constraints
A parent carries its children. An orbit: an empty in the middle, the planet parented to it at a distance, then turn the empty; a moon hangs on a second empty at the planet. A door: an empty at the hinge. `constraint.add` TRACK_TO keeps a camera on its subject, COPY_LOCATION and LIMIT_ROTATION do the rest; `constraint.types` lists all.

## Physics
```json genga_run
{"ops": [
  {"op": "rigidbody.add", "objects": "Floor", "type": "passive"},
  {"op": "object.add", "type": "cube", "name": "Box", "size": 0.3, "location": [0, 1, 2], "rotation": [20, 30, 0]},
  {"op": "rigidbody.add", "objects": "Box", "type": "active", "mass": 1},
  {"op": "sim.bake"}
]}
```
Bake before you render or jump between frames.

## Check
`genga_look {"frames": 8}` says under the strip what moves and how far. Look for: feet that slide, things that leave the picture, everything starting at the same frame.
