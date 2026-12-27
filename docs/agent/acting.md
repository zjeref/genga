# Acting

`act.*` moves any figure with a humanoid skeleton: `character.create`, .vrm, .fbx. Each movement is a clip on a layer of its own (Body, Arms, Look, Face, Lips...), so a wave goes on top of a walk. Calls follow each other: without `frame_start` a movement begins where the last one of this character ended. For a story use `film.plan`, guide `script`.

## Moving
```json genga_run
{"ops": [
  {"op": "scene.clear"},
  {"op": "object.add", "type": "plane", "name": "Ground", "size": 20, "color": "#9aa58c"},
  {"op": "character.create", "name": "Aiko", "preset": "girl"},
  {"op": "character.create", "name": "Ken", "preset": "boy", "location": [2.4, 0, 0]},
  {"op": "act.walk", "character": "Aiko", "to": "Ken"},
  {"op": "act.say", "character": "Aiko", "text": "Hello! I am so happy to see you.", "emotion": "happy"},
  {"op": "act.gesture", "character": "Ken", "gesture": "wave", "frame_start": 40},
  {"op": "act.look", "character": "Ken", "at": "Aiko", "frame_start": 1}
]}
```
Feet stand still on the ground, stairs and slopes are climbed, walls are not avoided: give `path` or several walks. `style`: normal, tired, happy, sad, sneaky, proud, old, child, march and more (an unknown word lists all).

`act.run` has jog, run, sprint, desperate (for one's life: far forward, arms thrown, air under every step), panic and others. `lean` says how far the trunk leans forward in degrees (jog 8, sprint 25), `effort` how high and how far everything swings (1 = as the style has it, 0.6 easy, 1.3 wild), `speed` metres per second. With figures on twos the steps fall on the drawings: a fast run shows three per step, landing, body over the foot, push into the air. A run for one's life needs the face too: `{"op": "character.expression", "expressions": {"terrified": 0.5, "browWorry": 0.9}}`.

## Poses and gestures of your own
`act.pose` and `act.gesture` know some hundred names; an unknown one lists them. New ones are written in the same words:
`".3> ra:70,20,60,100 rh:open ; [ .2~ rw:0,12 ; .2~ rw:0,-12 ]x3 ; .4~ ."`
- Keys are separated by `;`: seconds, how to get there (`~` soft, `>` snappy, `^` wind up first, `<` into a hit, `=` even), what changes. `.` lets go. `[ ... ]x3` repeats.
- `ra` `la` `aa` right arm, left, both, in degrees: raised, forward, twist, elbow, forearm. Or a place to touch: `ra>chin`, `ra>xhip+0,.1,0` (x = the other side; an offset in hand lengths: out, front, up).
- `rh` hand: relaxed, open, reach (thumb far out), flat, fist, point, peace, thumb, ok, pinch, hold, claw ... or six numbers, `rh:60,0,90,90,90,5`: how far thumb, index, middle, ring and little finger are bent in %, and how far they spread. `rw` wrist, `rs` shoulder.
- `sp` spine, `hd` head, `hi` hips: bend forward, lean, turn. `mv` moves the hips: left, front, up, in leg lengths.
- `rl` leg in degrees: forward, out, twist, knee. `rf` foot on the ground: out, front, toes out, heel up, height.

## From a drawing or a manga panel
Look at the picture and write down where things are, in pixels from the top left corner. `pose.match` finds the pose, and a camera that sees it like that:
```json genga_run
{"ops": [
  {"op": "scene.set", "frame_current": 200},
  {"op": "pose.match", "character": "Aiko", "size": [800, 1000], "from": "low", "hidden": ["wristL"], "hands": {"right": "open"},
   "marks": {"eyeL": [440, 180], "eyeR": [372, 176], "chin": [406, 238], "shoulderL": [480, 300], "shoulderR": [325, 296], "elbowR": [225, 250], "wristR": [236, 130], "middleR": [232, 62]}}
]}
```
With the file it is `"picture": "page3_panel5.png"` instead of `size`.
- **L and R are the character's own.** Somebody who looks at you has eyeL on the right side of the picture.
- Marks: eyeL eyeR nose mouth chin crown neck shoulder elbow wrist palm hip knee ankle heel toe, finger tips thumb index middle ring little. The middle of a joint, not the edge of the sleeve. Under clothes: where it must be. Leave out what you would only guess; `hidden` is for what is behind something.
- Two eyes, the chin and one hand are enough: the rest stands calmly. More marks, more of the drawing.
- Say what you see and marks cannot tell: `from` (low, below, high, above, top), `like` (`"sit_floor"`, `"lie_back"`: always when somebody lies or sits), `facing`, `air`, `hands`.
- Drawings cheat, and `pose.match` with them: a face from the front that is wider than any head, shoulders that are too wide, a hand near the lens as large as the head. What it used stands in `cheats` of the answer and is set on the character for that frame. `"cheat": false` keeps the true proportions.
- Several people: `"people": {"Aiko": {"marks": ...}, "Ken": {"marks": ...}}`. A camera that is there already (`camera`) stays, and the people move to where the picture has them.
- Open the picture in the answer. `off` is the distance of each mark in % of the width; `cannot` says why: a drawn arm is often longer or shorter than a built one. 1 % is good. If a hand must touch something, mark the `palm`.
- `pose` in the answer is an ordinary written pose: use it in `act.pose`, change numbers, put several into one movement.

## Speech
`act.say {"character": "Aiko", "text": "...", "audio": "line1.wav"}`: the text gives the sounds, the file their times. English and Hindi (also in Latin letters). Without a file the text alone; without text the file alone, less exact. Genga does not speak: record it, or use a text-to-speech program, one file for each line, mono is enough, and write exactly the words that are heard.

## Feelings
`act.emotion {"character": "Aiko", "expression": "sad"}` changes face and posture until the next one. Feelings: neutral, happy, smile, excited, laugh, sad, cry, worried, scared, angry, annoyed, serious, shout, surprised, shy, relaxed, tired, thinking, proud, disgust. Rather small and late than big and always.

## Things
`act.hold` picks up, `act.give` hands over, `act.release` puts down or drops. The thing is an object of its own with its origin where it is held.

## Drawn on twos
`scene.set {"figures_every": 2}`: in films, renders and playback figures with their hair, clothes and what they hold get a new drawing at every second frame, the camera and the place move in every one. Every cut has a new drawing. film.plan sets it for anime; 1 = off, 3 = calmer. Where the camera runs along with somebody, the held drawing goes along with it. Operators and `look` see the true motion.
`anim.hold {"objects": "Aiko", "step": 3}` slows the drawings of one figure alone.
