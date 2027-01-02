# Light and camera

Light first, then judge materials. The order that works: `light.rig`, `camera.frame`, `genga_look`, small corrections.

## Ready-made light
`light.rig` presets: three_point (anything), studio (big soft panels), product (bright and clean), portrait, dramatic (one hard light), rim (glowing edges), day, sunset, night, overcast; anime_day, anime_sunset, anime_night. It replaces the lights that are there and sets the world too. `strength` 1 is as designed.
```json genga_run
{"ops": [
  {"op": "scene.clear"},
  {"op": "object.add", "type": "plane", "name": "Ground", "size": 20, "color": "#8f8a80"},
  {"op": "object.add", "type": "monkey", "name": "Bust", "size": 1.2, "location": [0, 0, 0.7], "color": "#c98f6b"},
  {"op": "camera.frame", "objects": "Bust", "direction": "three_quarter", "lens": 85},
  {"op": "light.rig", "preset": "portrait", "target": "Bust"}
], "look": true}
```

## Own lights
Leave `energy` out: the light becomes as bright as needed for its `target`. Then change it by looking.
```json genga_run
{"ops": [
  {"op": "light.add", "type": "AREA", "name": "Window", "location": [-3, -1, 2.5], "target": "Bust", "size": [1.5, 2], "temperature": 6500},
  {"op": "light.add", "type": "SPOT", "name": "Edge", "location": [2, 3, 3], "target": "Bust", "spot_size": 40, "color": "#ff9a50"}
]}
```
- Big light = soft shadows, small light = hard shadows.
- Warm against cool looks rich: 3000 K lamp inside, 9000 K sky outside.
- Sun: `energy` 3 is daylight, `angle` 0.5 real, 5 soft. Its `rotation` counts, not its place.
- A lamp inside a shade, a bulb or a glowing ball is dark outside, because the shell throws a shadow: `prop.set {"kind": "object", "name": "Shade", "path": "visible_shadow", "value": false}`.
- Indoors: a closed room is dark. Put an AREA light just inside each window, facing in, and keep the ceiling lamp warm.

## World
```json genga_run
{"ops": [
  {"op": "world.set", "sky": {"elevation": 12, "rotation": 40}, "fog": {"start": 10, "depth": 80, "color": "#c9b9a8"}}
]}
```
`color` plain, `gradient` [horizon, top], `sky` real sky with sun, `hdri` panorama picture, `anime` painted sky.

## Camera
- `camera.frame` stands the camera so that `objects` fill the picture. `direction`: front, left, three_quarter, low (heroic), high, or a vector [x, y, z] from the object to the camera.
- `lens`: 24 wide (rooms), 35 to 50 natural, 85 portraits and products, 135 flat and calm.
- `offset` [-0.33, 0] puts the subject on the left third: calmer than the middle. `margin` leaves air.
- Portrait format for phones: `scene.set` width 1080, height 1920, then frame again.
```json genga_run
{"ops": [
  {"op": "scene.set", "width": 1600, "height": 900},
  {"op": "camera.frame", "objects": "Bust", "direction": [1, -2, 0.4], "lens": 70, "offset": [-0.25, 0], "margin": 0.3},
  {"op": "camera.focus", "target": "Bust", "fstop": 2}
], "look": true}
```
Inside a room place the camera yourself: `camera.add` with `location` at eye height 1.5, `target`, `lens` 24.

## Composition check
Is the subject the brightest or most coloured thing? Does something grow out of its edge? Is a third of the picture empty for no reason? Is the horizon at an odd height? Move one thing, look again.

## Final quality
```json genga_run
{"ops": [{"op": "render.settings", "engine": "PATH", "samples": 256, "denoise": true}]}
```
64 samples are a draft, 128 to 512 good, more only for glass and dark rooms. `genga_render` takes the same values for one picture.

`"upscale": true` for one picture, or `"upscale": "ON"` in `render.settings`, is 10 to 20 times faster in PATH on an NVIDIA RTX card (FAST: about twice): a quarter of the pixels is traced, in PATH with an eighth of the samples, and the AI draws the full size. Films do that by themselves. Thin ropes, small print and fine grain get a little softer, so leave it off (`AUTO`) for the one picture that counts.
