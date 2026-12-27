# Anime look

Three things make it: flat colours with one hard shadow, ink lines, and a painted sky. Do not use realistic materials next to it.

## Turn a scene into anime
```json genga_run
{"ops": [
  {"op": "scene.clear"},
  {"op": "object.add", "type": "plane", "name": "Meadow", "size": 60, "color": "#7fb64a"},
  {"op": "object.add", "type": "sphere", "name": "Head", "size": [0.42, 0.44, 0.5], "location": [0, 0, 1.45], "color": "#ffe3d3"},
  {"op": "object.add", "type": "cone", "name": "Dress", "size": [0.7, 0.7, 1.1], "location": [0, 0, 0.7], "color": "#d9435e"},
  {"op": "light.rig", "preset": "anime_day"},
  {"op": "material.toon"},
  {"op": "material.toon", "objects": "Head", "color": "#ffe3d3", "shade": "#eba58f", "outline": 1},
  {"op": "camera.frame", "objects": ["Head", "Dress"], "direction": "low", "lens": 50, "offset": [-0.2, 0]}
], "look": true}
```
- `shade` is the colour in shadow. Never grey: skin goes to warm pink, white cloth to pale blue-violet, green to blue-green.
- `softness` 0 is a hard edge (cloth, metal), 0.1 to 0.2 for skin. `shift` moves the border.
- `highlight` for hair and eyes, `rim` for light from behind at sunset.
- `outline` 1 for figures, 0.5 for props, 0 for the distance.

## Sky and light
`light.rig` anime_day, anime_sunset, anime_night bring sun and sky. `world.set` paints it as you like:
```json genga_run
{"ops": [{"op": "world.set", "anime": {"time": "sunset", "clouds": 0.6}}]}
```
One strong sun from the side; its shadow line across the face is the drawing. No soft panels.

## Render
```json genga_run
{"ops": [{"op": "render.settings", "engine": "TOON", "samples": 32}]}
```

## Characters
`character.create` makes a figure from a few words: `{"name": "Aiko", "age": 16, "hair": "bob", "outfit": "school_blazer"}`, or `"preset": "office_man"`; another `seed` is another person. `character.presets` lists all words. `character.expression {"expressions": {"happy": 1}, "frame": 12}` acts with the face: quiet moods `worried`, `relieved`, `tearful`, `braveSmile`, `gentle`, `stunned`, loud ones that read in a quarter of a second `callOut` (a desperate call), `terrified`, `furious`, `overjoyed`, `sobbing`, and the signs of a comic `sweatDrop`, `angerMark`, `tears`, `gloom`, `heartEyes` (all in `character.info`); `pose.set` moves the body; a new character already stands at ease with its arms down. Skirts lie on the thighs of who sits, brows show over the fringe (`"eyes": {"through_hair": false}` turns that off). Lashes, iris, brows and mouth carry thin ink lines, so a large face is not empty in a line guide (`"eyes": {"lines": 0}` turns them off).

What draughtsmen cheat for one shot is keyed the same way, 0 = normal: `character.expression {"expressions": {"wideShoulders": 0.6, "bigRightHand": 0.8}, "frame": 12}`. There are `wideShoulders` (arms and clothes go along; 1 = half as wide again), `longNeck`, `bigHead`, `bigLeftHand`, `bigRightHand` (a hand that reaches for the lens). They stay until you name them again, whatever the face does; use them for the shot that needs them and key them back to 0.

`file.import` reads .vrm figures with bones, face shapes and swinging hair, and makes toon materials of theirs; `"toon": true` converts other models. `pose.info` lists the bones, `pose.set` turns them, `mesh.shape_key` moves the face.

## Motion
- `scene.set {"figures_every": 2}` draws figures on twos and leaves camera and backgrounds on ones; film.plan does it by itself.
- Strong poses, few in-betweens, long holds; hair and cloth follow 3 frames later.
- Effects in the cut: `effect.add` speed_lines, impact, flash, shake. See the guide film.

## Framing
Low camera and wide lens for power, high camera and long lens for loneliness, tilt for unrest. The figure on a third, big sky, foreground out of focus.

## Painted film: key pictures and drawn movement
Rendered figures that are moved look like moved cut-outs. For acting that looks drawn, use the scene only for the key poses and let two models on this computer paint and draw (NVIDIA card; `gen.status` says what is installed, `gen.setup {"for": "guided"}` and `{"for": "motion"}` what would be downloaded: ask the user first).
1. Pose the scene and set the camera for each key. Two keys of one shot differ in ONE thing: the pose, the look or the hands.
2. `gen.repaint` paints what the camera sees. Words in this order: the film ("Frame from a high budget Japanese anime film, clean cel shading with soft gradients, fine ink lines, sunset light, warm rim light on hair."), the person, what they do, the place. Name eyes and mouth in every key ("eyes lowered, lips closed"), otherwise the painter chooses. Use the same words and seed for the person in all keys of a shot.
   - Paint the place first, without people. Then the people over it, with `mask: {"objects": "Mira", "grow": 8}`: everything outside stays the same pixels, so the background stands still between the keys.
   - `strength` 0.55 keeps what is wrong in the start, 0.6 to 0.65 cleans it. Take `tries: 3` and look at every one at full size: a missing hand or two different eyes come once in two or three pictures.
   - Nothing that falls or flies (petals, birds, smoke) may be in a key: it hangs still in the air. Add it afterwards as particles.
3. Whoever walks, runs, turns or hands something over is drawn along the movement of the scene:
   - `film.guides {"shot": "run", "path": "guides/run", "width": 1664, "fps": 24}`. Read `camera` and `feet` in its answer and mend jerks and sliding feet first: the model copies every mistake.
   - Paint the key pictures in `guides/run/keys` with `gen.repaint {"image": ...}`, uncropped: one at the start, one at the end, and between them where the pose changes most, at most 16 pictures apart. The model draws up to 8 drawings (16 pictures) in one run when both ends are painted, and that keeps face, hair and clothes far better than two runs. Between keys further apart it draws 6 at a time and each run goes on from the last drawing of the one before: colours are held, but hair, clothes and small things may change.
   - Paint the place too: `guides/run/place/0001.png`, which has no people and no shadows of them (shadows are added by calculation). When the camera only turns, one or two paintings are enough for the whole shot, `"place": {"1": "place1.png"}`: they slide by with the camera and never flicker. The answer says which other picture to paint when the camera sees more. When the camera travels, `place` is a folder with one painting for every picture, numbered as in the guide.
   - `gen.motion {"guide": "guides/run", "keys": {"1": "runs.png", "17": "brakes.png"}, "place": {"1": "place1.png"}, "prompt": "a teenage girl with long black hair in a white sailor uniform runs along a platform and brakes with one foot in front, arms flung out"}`. Every drawing is held for 2 pictures while the place moves in each, as in hand drawn films. One run takes 4 to 11 minutes, on a laptop that saves power twice that; then the lines of each drawing are made thin and clean (`crisp`, a few seconds each): with `"parts": 1` it draws one part, gives the clip up to there, and the same call goes on with the next. Finished parts are kept, also after a stop, and after a new key only what hangs on it is drawn again. It needs 6.3 GB of free graphics memory and 3.3 GB of free main memory, better 8 GB: it waits up to 5 minutes for them, tries a part twice, and then says how much is missing.
   - `soft` in the answer names smeared drawings. Look at hands where an arm lies before the body: a second one appears sometimes. Give the bad ones in the same call with `"redo": [15, 17]`: they are drawn again between their finished neighbours, everything else stays. Not better? Other seeds, `"redo": {"15": 9, "17": 9}`, or a painted key there. Keep `redo` in the call as long as you want these versions.
   - The paintings give the look and are not shown: when all is drawn, the model draws these pictures too, between their finished neighbours, because a painting flashes up among them (other light, other lines). That is one more run for three keys. `"keep_keys": true` shows the paintings as they are.
   - Hold every painting beside the picture of the guide before you give it: every finger, the thumb, the feet and the head must lie as in 3D, or the drawings after it follow the painting and the film jumps, also when the painting itself is not shown. `jumps` in the answer names such a key, and `redo` in the answer all drawings that are worth another try (the smeared ones and those at such places): give it back as it is. Both come when the last part is drawn.
   - A painted place that is another one than in 3D: make the guide with the sets `figure_depth` and `figure_lines` instead of `depth` and `lines`, so that nothing of the 3D place gets into the drawings.
4. Whoever stays where they are (a blink, a glance, words, wind) needs no guide: `gen.motion {"from": ...}` draws up to 2 seconds. Say who, then what happens in order, then what the camera does. Keys that differ clearly (running, bent over) give real movement. For small acting (a blink, a glance) give only `from`: "He blinks slowly, swallows, then raises his eyes. The wind moves his hair. The camera does not move."
5. Look at the sheet. `still_start` drawings stand at the start (`trim_start: true` drops them); when most of the clip stands and the end jumps, it is a fade: other keys or other words. Then `strip.add {"type": "movie", ...}` puts the pieces on the time line; let the next piece start with the picture the last one ended with.

