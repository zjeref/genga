# Film scripts

A whole short film is one call: `film.plan` with a cast, places and a script. The script is text; every line is one thing that happens, one after the other. Write it in one go, read it with `film.check`, look at it with `film.draft`, change lines, call `film.plan` again.

## A film
```json genga_run
{"ops": [
  {"op": "scene.clear"},
  {"op": "film.plan", "size": [1280, 720],
   "cast": {"Mira": {"preset": "sailor_girl"}, "Ken": {"preset": "blond_boy", "seed": 2}},
   "places": {"Platform": {
     "build": [
       {"op": "object.add", "type": "cube", "name": "Floor", "size": [24, 6, 0.4], "location": [0, 0, -0.2], "color": "#b9a99a"},
       {"op": "object.add", "type": "cube", "name": "Bench", "size": [1.6, 0.45, 0.45], "location": [-3, 1.4, 0.225], "color": "#8a5a3a"},
       {"op": "material.toon"},
       {"op": "light.rig", "preset": "anime_sunset"}],
     "marks": {"stairs": [6, 0.5]}}},
   "script": [
     "SCENE Platform",
     "Ken at [0.6, 0] facing Mira",
     "Mira at [-3, 0] facing Ken",
     "MUSIC sad",
     "FADE IN 0.5s",
     "SHOT wide of Mira and Ken, push in",
     "Mira walks to Ken",
     "SHOT medium close of Mira, over Ken",
     "Mira (worried, to Ken): Are you coming, or not?",
     "SHOT close up of Ken",
     "Ken looks away",
     "& Ken (sad): I can't.",
     "Ken walks off to stairs",
     "FADE OUT 1s"]}
]}
```
Cast: a name and what `character.create` takes, or `{"file": "ken.vrm"}`, or the name of a character that is in the document. Figures are drawn on twos, the camera moves on ones; `"figures_every": 3` is calmer, 1 is smooth.
Places: `build` is a list of operators; each place is built around [0, 0] and shows only in its scenes, with its own sky and light. `marks` are names for spots. A place can also be a collection that is there already. Characters are about 1.6 m high and look to -Y when nothing is said; put the open side of a room to -Y.
Weather and petals belong to the place: `{"op": "particles.add", "preset": "petals"}` last in its `build` (also snow, rain, dust).
`setup`: operators for the whole film after cast and places. A new film is drawn as anime; `"engine": "PATH"` makes it look photographed.

## Lines
| Line | What happens |
|---|---|
| `SCENE Platform` | a new scene there; the lines `Name at ...` behind it say where everybody stands when it begins |
| `Mira at [-0.6, 0] facing Ken` | also `at stairs`, `facing 90`, `sitting on Bench`, a pose: `at [0, 0], arms_crossed` |
| `Mira: Hello!` | speaks, with lips, small gestures and a subtitle; the next line waits for the end |
| `Mira (angry, to Ken): No! [no.wav]` | with a feeling, to somebody, with a sound file. Also `whispering`, `shouting`, `off` (heard, not seen) |
| `NARRATOR: Years later.` | a voice without a body |
| `Mira walks to Ken` | also `to [2, 1]`, `to stairs`, `off`; `runs`, `sneaks`; `walks (tired) to Ken` |
| `Mira turns to Ken` `looks at Ken` `looks up` | `turns around`; a look lasts about two seconds or `2s` |
| `Mira sits on Bench` `stands up` `jumps to [1, 0]` | |
| `Mira takes Cup` `gives Cup to Ken` `drops Cup` `puts Cup down` | things in hands; who gets one looks at it, then the arm goes back by itself (small things in the hanging fist, others close to the body) |
| `Mira waves` `nods` `points at Ken` `dances bollywood 4s` | every gesture of `act.gesture` |
| `Mira is sad` `Mira poses arms_crossed` `Mira idles 2s` | a face for as long as nothing else is said, a pose of `act.pose` |
| `SHOT close up of Ken, over Mira, push in` | a cut, until the next SHOT: size, whom, angle, side, moves in any order |
| `SHOT medium of Ken, box 0.1 0.2 0.5 1` | where he stands in the picture: left, top, right, bottom; 0 0 is the top left |
| `SHOT wide 3s` | at least this long |
| `WAIT 1.5` | nothing new for a while: films need it |
| `TITLE The Last Train` `CAPTION Osaka, 1987` | text over the picture; a title takes its time, a caption does not |
| `MUSIC sad` `MUSIC song.mp3` `MUSIC off` | goes on until the next; quieter when somebody speaks |
| `WIND breeze` `WIND fresh to [1, 0]` `WIND storm from Gate` `WIND 6` `WIND off` | blows through hair, skirts and cloth until the scene ends; the number is metres per second |
| `SOUND rain` `SOUND door.wav` | rain, wind and the like last until the scene ends; quieter when somebody speaks |
| `EFFECT flash` `EFFECT speed_lines 1s` `FADE OUT 1s` | also shake, impact_frame, zoom_blur, old_film, glitch, letterbox, FADE IN |
| `{"op": "act.say", "character": "Mira", ...}` | any operator; its frames come from its place in the script |

- `&` in front: begins together with the line before. `&0.5` half a second later.
- `{...}` at the end of a line: more parameters for the operator behind it: `Mira waves {"hand": "left"}`.
- `{"ref": "page 3 panel 5"}` on any line comes back in the answers of film.check, film.plan and shot.list.
- `#` begins a comment.

Sizes: extreme_wide, wide, medium_wide, medium, medium_close, close_up, extreme_close_up. Angles: low, high, top, worm, dutch, `over Ken`, `through Ken's eyes`. Sides: front, profile, back, with `left` or `right`. Moves: push_in, pull_out, pan, truck, orbit, crane, follow, handheld, whip_pan, dolly_zoom, crash_zoom.

## What you need not write
Where people look: at whoever speaks, a moment later. Breath, blinks, shifting weight. The side of the camera, so that two people who talk never jump. Cameras of a scene without any SHOT line. A pause after a cut and between speakers.

## Sound
`voice.say` speaks the lines of a story when a voice is installed (guide: story). A line without a file lasts as long as its text needs, with moving lips and a subtitle; so the film can be judged silent. Then write `[file.wav]` behind the lines, or put files under the names that are written there already, and call `film.plan {}`: lips follow the sound, everything behind it moves.
`film.check` lists `lines_without_sound` and `missing_files`.

## Checking and changing
```json genga_run
{"ops": [{"op": "film.check"}, {"op": "shot.list"}]}
```
- `film.check` changes nothing: scenes, lines and shots with start and seconds, or all mistakes with their lines.
- Skirts hang from the hips and lie over lifted legs. When a hem still comes above the middle of the thigh, a warning names the shot and the frame, and a low camera goes up to eye height by itself: choose another pose, a calmer wind or trousers.
- Whoever speaks should be seen speaking. Lines tell `face_seen` (0 to 1, how much of the line shows on the lips) and `unseen_because`, shots `speaker_face`: false when it is less than half; both film.check and film.plan warn with the line. Leave out the side of a SHOT and the camera goes where the face looks, also with somebody who runs away and shouts back. A voice that is meant to come from elsewhere is `Mira (off): ...`.
- `film.plan` with a changed `script` makes only the changed scenes again; the others stay as they are, also what you corrected there by hand (`shot.set`, a moved clip), and move along in time. Scenes hang together, and are made together, when somebody stays in the place without a new `at`, or carries a thing on. Another cast or `setup` makes everything anew where it matters.
- `film.draft {"scene": 2}` renders fast and small, every third picture (`every`). `shot.sheet` shows the beginning, middle and end of each shot.
- Then `film.render`.

## Pictures for a painter or a video model
When the film is painted over by an image or video model, Genga gives it the acting, the camera and the space, shot by shot:
```json genga_run
{"ops": [{"op": "film.guides", "shot": "Shot 02", "fps": 16, "width": 832, "pictures": 5}]}
```
- Folders with 0001.png, 0002.png ...: `plain` (the drawn picture), `place` (the same without people, moving things and their shadows: paint the empty place once from it), `depth` (near is white), `lines` (white ink on black, with eyes, brows and mouth; inside of hair only the big locks are strong), `figure_depth` and `figure_lines` (the same two without the place), `pose` (OpenPose with hands), `mask` and `shadow` (white; one folder per person or thing when there are several, `mask_Mira`). `keys` holds the key pictures, 1664 wide. camera.json, joints.json and frames.json tell the numbers. `sets` leaves out what you do not need. Figures hold their drawings as in the film (`figures_every`); frames.json says which picture shows which drawing.
- There are always 4n+1 pictures; without `pictures` it is the whole shot. `keys` are frames of the film, with names if you like: `"keys": {"runs": 1, "turns": 49}`. Things that need a mask of their own: `"things": ["Watch"]`.
- For a video model that takes one guide, depth * (1 - lines) works best: the lines drawn dark into the depth. When the painted place is another one than the place in 3D, use `figure_depth` and `figure_lines`: whatever of the 3D place is in the guide will be painted.
- One run over the whole movement, with a painted key picture at its first AND its last drawing (and at the strongest ones between them, up to about 13 drawings), keeps a person the same much better than two short runs that begin in the middle. So take the first and the last picture of a guide as `keys`; that is the default.
- Give `width` 1664 when the model gets only a window of the picture.
- Read `camera` and `feet` in the answer before anything is painted: a camera that jerks and a foot that slides stay visible in every painted version. Correct the shot, call it again.

## From a manga
`manga.open` finds the panels and their order, `manga.script` makes one shot of each (guide: story). By hand: read the page yourself, who, what is said, how the panels follow each other, and write that as a script. For the panels whose drawing matters, `pose.match` gives the pose and the camera of the drawing (guide: acting).

## What makes it good
- First where we are (wide), then who (medium), then what they feel (close). Close-ups are for the lines that matter: one in four.
- A shot is 2 to 5 seconds. Cut on the line or on the movement, not into silence; after something important hold for a second.
- Give the listener a shot too, after the first words: `&1.5 SHOT close up of Ken` behind Mira's line cuts to Ken a second and a half into it.
- Let people do something while they talk: `& Mira gives Watch to Ken`.
- What matters must not lie under the subtitle: hand something over in a `medium wide`, not in a `medium`. In a shot over somebody's shoulder that somebody should keep the hands down.
- People who talk stand 1.0 to 1.4 m apart and face each other.
