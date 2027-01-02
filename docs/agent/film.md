# Films

## Plan shots first
Write a list: number, seconds, what happens, camera. 2 to 4 seconds a shot; wide first, then close. One idea per shot.

## Cuts
Each shot gets its own camera. `camera.active` with `frame` cuts to it at that frame.
```json genga_run
{"ops": [
  {"op": "scene.clear"},
  {"op": "scene.set", "fps": 24, "frame_start": 1, "frame_end": 96, "width": 1280, "height": 720},
  {"op": "object.add", "type": "plane", "name": "Ground", "size": 30, "color": "#77706a"},
  {"op": "object.add", "type": "monkey", "name": "Hero", "size": 1, "location": [0, 0, 0.6], "color": "#d08a4e"},
  {"op": "light.rig", "preset": "sunset"},
  {"op": "camera.add", "name": "Wide", "location": [4, -8, 2], "target": "Hero", "lens": 35},
  {"op": "camera.add", "name": "Close", "location": [0.8, -2.2, 0.9], "target": "Hero", "lens": 85},
  {"op": "camera.active", "camera": "Wide", "frame": 1},
  {"op": "camera.active", "camera": "Close", "frame": 49}
]}
```
Keep the direction of movement and the side of the camera across a cut. Move a camera slowly or not at all: 0.3 m in 3 seconds is a lot.

## Check before rendering
```json genga_look
{"frames": [1, 24, 48, 49, 72, 96]}
```

## Sound
`sound.info` finds loudness and beats of a file: cut and move on beats.
```json genga_run
{"ops": [
  {"op": "sound.add", "path": "music.wav", "frame": 1, "volume": 0.5, "fade_out": 24, "duck": true},
  {"op": "sound.add", "path": "line1.wav", "frame": 20, "speech": true}
]}
```
Speech needs air: start it 8 frames after a cut.

## Subtitles, titles, effects
```json genga_run
{"ops": [
  {"op": "subtitle.add", "text": "Where is everybody?", "frame_start": 20, "frame_end": 60, "speaker": "Hero"},
  {"op": "effect.add", "effect": "fade_in", "frame_start": 1, "frame_end": 12},
  {"op": "effect.add", "effect": "letterbox", "frame_start": 1, "frame_end": 96}
]}
```
Two lines at most, 15 letters a second. `subtitle.load` reads .srt.

## Render
```json genga_film
{"path": "film.mp4", "samples": 64}
```
Try `"width": 640` first and watch the contact sheet that comes back. A long film goes on in the background: `genga_job` waits for it. Render parts with `frame_start`, `frame_end`; a sequence `"shot_####.png"` can be continued after a break.

On an NVIDIA RTX card a PATH or FAST film is upscaled: a quarter of the pixels is traced and the AI draws the full size, which is 10 to 20 times faster in PATH and about twice as fast in FAST. `film.render` with `"upscale": false` traces every pixel; take it for the last version when thin lines or small print look soft.
