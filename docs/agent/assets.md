# Assets, clay, variants, versions

## Ready-made things
`recipe.list` shows parametric assets: furniture, trees, houses, vehicles, props. `recipe.info` gives the inputs of one with their ranges. Everything stands on the ground at `location` and looks to -Y.
```json genga_run
{"ops": [
  {"op": "scene.clear"},
  {"op": "recipe.run", "name": "Table", "width": 1.6, "location": [0, 0, 0]},
  {"op": "recipe.run", "name": "Chair", "location": [0, -0.8, 0], "rotation": [0, 0, 180]},
  {"op": "recipe.run", "name": "Mug", "location": [0.3, 0, 0]},
  {"op": "place.on", "objects": "Mug", "target": "Table", "at": [0.3, 0]}
], "look": true}
```
- Inputs stay open: `recipe.set {"objects": "Table", "width": 2}` rebuilds it where it stands. What you moved or recoloured by hand is kept.
- `recipe.unlink` makes plain objects of it, for changes that the inputs do not offer.
- Many equal things in a pattern: `recipe.do` with `$repeat` and expressions (angles in degrees, `rand(i)` for variety).
- Something you will need again: `recipe.save`. Look at `recipe.info {"name": "Stool", "steps": true}` of a small one for the way it is written.

## A finished game asset in one call
`asset.create {"picture": "goblin.png", "moves": ["idle", "walk", "attack"], "path": "out/goblin"}` gives a folder with `goblin.glb`, a ready `goblin.tscn` for Godot, `preview.png` (from all sides, and three moments of every move) and `report.json`. Without a picture: `"words": "a small goblin warrior with an iron helmet, cartoon style"`. It needs an NVIDIA card, `gen.setup {"for": "views"}` and `{"for": "draft"}`, and takes 4 to 8 minutes, figures on two legs 7 to 12.
- Say what it is when the file name does not: `"words": "a fox"` or `"kind"`: human (two legs and two arms, also goblins and robots), beast (four legs), bird, vehicle, openable (chest, door), machine, plant, other (snake, fish), object. The usual size comes with the word; `height` in metres overrides it.
- A figure may stand in any pose and hold something. It is drawn anew first: upright, empty hands, from three sides. What it held becomes an object of its own with its origin at the grip. `"held": "hammer"` when it was not found, `"held": false` when it shall stay part of the figure.
- Figures are dressed all the way round: clothes and armour go on at the back, and where hips are bare in the picture plain dark shorts are put under the clothes (`shorts` in `report.json`). The back view is looked at before the model is made and painted again when it is bare. Animals stay as they are.
- Look at `preview.png`, then at `check.wrong` in the answer. Every step keeps its files in `out/goblin/steps`: `front.png`, `side.png`, `back.png` (the neutral views), `held.png`, `raw.glb`, `clean.genga` ... The same call goes on where it stopped and makes only what changed. So: a view is wrong → `"redo": ["views"]` for another try, or correct the picture by hand and call again; the shape is wrong → `"redo": ["model"]`; too many faces → another `"faces"`, nothing is generated anew (the skeleton and a weapon add some, so ask for a tenth less when there is a hard limit).
- `"until": "views"` stops after the pictures (1 to 3 minutes): cheap to look at before the model is made.
- Something is wrong with one part of the model although the views are good (a limb missing, a piece in the air): `"redo": ["model"]`. The call itself throws a model away that is not like the pictures, in its outline or inside the head (a turned head, a nose in the wrong place), and tries up to three times, the second time from a view at an angle; `report.json` has the tries.
- A picture you put into `steps` yourself may still have its background; it is cut out. It must show the same pose from the same side.
- The best eyes and mouth are those of the picture you give: when its head looks at the viewer they are taken over as they are, so give a picture from the front when you can.
- Name a hat when there is one (`"words": "a farmer with a straw hat"`), else what is on the head counts as hair and bends with it.
- What it holds keeps its own mesh, material and textures on purpose, so that a game can take it out of the hand or give another one; that is one draw call more. The figure itself has one material.
- Helmet, breast plate, shoulder, forearm and shin guards are vertex groups `stiff.helmet`, `stiff.shoulder_left` ...: they must not bend. Each is one connected piece at the place its name says; what fits no place gets no group.
- The call is kept in the folder: `asset.create {"path": "out/goblin", "redo": ["views"]}` is enough for another try, with better `"words"` as well (they describe the same picture; name what was painted wrong: "long trousers, an apron down to the knees"), `{"path": "out/goblin"}` alone goes on where it stopped. `asset.list {"path": "out"}` shows what is there and how far each one is (with a picture of every step), `asset.open {"path": "out/goblin"}` brings one back into the scene.

Figures on two legs get a second run for the head, because a face that is small in the picture comes out coarse; then the eyes blink, the mouth opens and long hair swings. It takes about three minutes more; `"head": false` leaves it out, for a crowd that is only seen from far away. Where that head is worse than the one of the whole figure (less like the picture, no eyes found), the call keeps the one of the whole figure by itself: `head.used` is false and `head.why` says the reason. The same steps by hand, for any model from a picture:
- `asset.join {"body": "Mia", "head": "Mia Head"}` puts a head that was made alone (from a picture of head and neck) on the body, cuts the old one off under the chin and closes the collar, sets hands with five fingers and finger bones into long sleeves, and leaves one mesh with one material. The same operator with only `"body"` does the hands alone.
- `asset.face {"object": "Mia"}` gives a stiff face eyeballs, lids, a mouth with teeth and 17 shape keys with VRM names (`blink`, `aa`, `happy` ...). It finds eyes and mouth by their colours: the face must look to -Y and show skin, both eyes open and the mouth closed. When it is not sure, the face stays as it was: `changed` is false and `why` says the reason. Before `asset.rig`, so that the eyes get bones. It also takes small marks off the skin that pictures bring along (`marks_cleaned`).
- `asset.hair {"object": "Mia"}` after `asset.rig`: a pony tail, plaits or long strands get bones under the head and swing, also in Godot. Helmets, hats, short locks and hair that has grown together with the clothes stay as they are (`chains: []`).
- `asset.drape {"object": "Mia"}` after `asset.rig`: an apron, a long coat, a robe or a skirt that is one piece with the model hangs from the belt. A lifted leg pushes it, behind a leg that goes away it stays hanging. It finds the cloth by itself (`edge` in the answer: heights of the lower edge); `changed: false` = trousers or bare legs, nothing to do. `asset.create` does it for people. For one that is held higher or lower than the hips: `"from": 0.9` (metres). Its bones start with `Cloth`; `asset.export` writes them into every move, so nothing is simulated in the game.

### Fine surfaces: `asset.detail`
Models from pictures and simple modelled things are smooth up close. `asset.detail {"object": "goblin"}` gives any finished, textured model leather grain, stitched seams, scratches, dents and pores: up to 18 close-ups are drawn again by the picture model and come back as colour, relief and roughness. Shape, UV map and the colour of larger areas stay, eyes and mouth too. Four to six minutes, `gen.setup {"for": "views"}`; the texture grows to 4096 where the model needs it, so use it for what is seen from near and not for a crowd.
- Ask first, it takes seconds: `asset.detail {"object": "goblin", "plan": true}` tells what it takes everything for (`materials`: part, colour, material, share). Say what is wrong or missing: `"materials": {"helmet": "iron", "belt": "brown leather", "red parts": "wool"}` or a sentence. A part (helmet, belt, shoulder plates, boots, trousers) or a colour says where; a wrong material is worse than none, so leave out what you do not know.
- Look at `picture`: before above, after below. Too much or too little: undo and the same call with `"amount": 0.4` or `1`; the drawings are kept, so that takes seconds. Something odd was drawn in one place: undo and another `"seed"`.
- In one go: `asset.create {"picture": "goblin.png", "path": "out/goblin", "detail": true}`; for a folder that is finished already `{"path": "out/goblin", "detail": true}` draws only this, then makes skeleton, moves and files once more.
- What a figure of `asset.create` holds comes along. A model of several materials or with a repeating texture goes through `asset.finish` first. Toon figures get none.
```json genga_run
{"ops": [
  {"op": "object.add", "type": "rounded_box", "name": "Trunk", "size": [0.8, 0.5, 0.5], "location": [6, 0, 0.25], "color": "#7a4a28"},
  {"op": "asset.finish", "objects": "Trunk", "name": "trunk", "texture": 256},
  {"op": "asset.detail", "object": "trunk", "materials": {"brown parts": "old wood"}, "plan": true}
]}
```

`asset.check {"object": "goblin"}` measures any model, also imported ones, against what a game needs, in every frame of every move. Each entry of `wrong` has a `fix` that can be called as it is, or null when no call helps. `asset.repair {"object": "goblin"}` does them all, measures after each and keeps only what helps.
```json genga_run
{"ops": [
  {"op": "object.add", "type": "rounded_box", "name": "Crate", "size": [0.6, 0.6, 0.5], "location": [4, 0, 0.25], "color": "#a06030"},
  {"op": "asset.check", "object": "Crate"}
]}
```

## People for a game
`faces` on `character.create` makes the light figure: at most that many triangles, 12000 to 15000 is usual, 5000 for a crowd.
```json genga_run
{"ops": [
  {"op": "scene.clear"},
  {"op": "character.create", "name": "Aiko", "age": 16, "hair": "bob", "outfit": "school_blazer", "faces": 15000}
], "look": true}
```
- Two meshes on one skeleton, `Aiko Body` and `Aiko Face`, share one material with one 1024 or 2048 picture; a second picture has the shadow colours for toon shaders. The face has 17 expressions (VRM names: `happy`, `aa`, `blink`...).
- Bones are named and turned as in Godot's human skeleton (`Root`, `Hips`, `LeftUpperArm`...), at most 4 per vertex, at rest with the arms 40 degrees down. Hair, skirt, scarf and cape have a few bones more (`Hair1_1`, `Skirt3_2`) that a game can swing; without that they go along with head and thighs.
- `character.set {"faces": 8000}` makes it lighter later, `{"faces": 0}` gives the full figure for pictures back. Lighter copies for the distance: `mesh.lod`, Godot makes its own at import.
- Glasses and other see-through things are left out, comic signs and the loud expressions too.

## Movement for a game
`asset.move` gives a finished model its clips, by what it is: a person, a beast, a bird, a snake, fish or spider, a plant, a chest, a car, a machine. It needs the bones or the moving parts that `asset.rig` makes; any other skeleton with usual bone names will do.
```json genga_run
{"ops": [
  {"op": "scene.clear"},
  {"op": "character.create", "name": "Grub", "age": 40, "heads": 3.5},
  {"op": "asset.move", "object": "Grub", "moves": ["idle", "walk", "run", "attack", "die"], "style": "goblin"}
]}
```
The answer, and the property `moves` of the skeleton, say for each clip whether it loops, how fast it goes (`speed`, metres a second: move the body in the game that fast and the feet do not slide), and at which second a foot comes down or a blow lands (`marks`). Without `moves` it makes the usual set.
- **People**: idle walk run sprint walk_back sidestep turn crouch crouch_walk jump attack_light attack_heavy block hit die die_forward wave talk pick_up sit cheer dance. `style`: neutral goblin heavy sneaky proud tired funny happy sad old zombie robot child graceful; without it the name decides ("Goblin king", "stone golem"). A face with expressions blinks, shouts and shuts its eyes with them.
- What hangs on a hand bone (`object.parent {"objects": "Hammer", "parent": "Grub", "bone": "RightHand"}`) is carried, swung and hits the ground; a long one hangs beside the hip and is struck with both hands. `"weapon": "one_hand"`, `"two_hands"` or `"none"` says it.
- **Beasts**: idle walk trot run sneak jump sit lie eat roar attack hit die; with wings also take_off flap glide land. **Birds**: idle hop walk run flap glide take_off land eat perch attack hit die. **Snakes, fish, spiders**: idle crawl or swim attack hit die. **Plants**: sway gust hit. **Chests, doors**: open close locked. **Cars**: idle drive drive_left drive_right reverse steer_left steer_right brake. **Machines**: start turn stop.
- Every clip stays on its place. `walk_root` is the walk that carries itself along on its root bone, for root motion; `"in_place": false` makes one for every move that goes somewhere.
- A longer or slower one: `{"move": "walk", "name": "stroll", "seconds": 1.4, "style": "tired"}`.

### Moves of your own
Write what the body does as keys: how long it takes to get there, how (`~` soft, `<` faster and faster, `>` slowing down, `=` even or hold), the pose, and `!word` for a moment the game must know. `;` goes to the next key, `.` alone is the way it stands.
```json genga_run
{"ops": [
  {"op": "asset.move", "object": "Grub", "moves": [
    {"name": "smash", "words": "jumps up and smashes the hammer on the ground",
     "keys": ".25~ mv:0,-.05,-.27 hi:30,0,0 sp:14,0,0 hd:-24,0,0 aa:20,-40,0,30 ; .18> air mv:0,.1,.45 hi:-8,0,0 sp:-14,0,0 al:20,8,0,60 aa:158,20,10,60 ah:hold go:0,.6,0 tip:0,-.5,.8 !takeoff ; .14< mv:0,.1,-.34 hi:32,0,0 sp:28,0,0 hd:-28,0,0 af:.12,0,18,0 aa:14,62,-10,8 go:0,1.2,0 tip:0,1,-.3 !hit ; .3= ; .45~ ."},
    {"name": "taunt", "loop": true, "words": "beats its chest, first left, then right",
     "keys": "[ .16< ra>chest+.3,.4,0@uui/b/do ah:fist la:40,30,0,80 sp:-4,0,6 hd:-10,0,-6 ; .16< la>chest+.3,.4,0@uui/b/do ra:40,30,0,80 sp:-4,0,-6 hd:-10,0,6 ]x1"}
  ]}
]}
```
- For people the words are those of `act.pose` (guide "acting"): `mv` hips left, front, up in leg lengths, `hi` `sp` `hd` hips, spine, head: bend, lean, turn in degrees, `ra la aa` arms: out, forward, twist, elbow, `rf lf af` feet on the ground: out, front, toes out, heel up, `rl ll al` legs in the `air`, `ah:fist`. The name of a pose of the library may stand there too: `sword_high`. New here: `go:` the way of the whole body: left, front in leg lengths, turn in degrees; `tip:` where the weapon points: left, front, up.
- What a key does not mention stays as it was. Feet that do not move stand still, whatever the hips do.
- Beasts and birds have words of their own: `mv hi sp nk hd` (neck, head), `jw` jaw, `tl` tail up, side, curl, `er` ears back, out, the feet `bl br fl fr`, `bb` both hind, `ff` both front, `al` all: out, front, up, pitch, and `wg` wings of birds.
```json genga_run
{"ops": [
  {"op": "scene.clear"},
  {"op": "armature.add", "name": "Dog", "bones": [
    {"name": "root", "head": [0, 0, 0], "tail": [0, 0, 0.06]},
    {"name": "hips", "head": [0, 0.28, 0.5], "tail": [0, 0.1, 0.52], "parent": "root"}, {"name": "spine", "head": [0, 0.1, 0.52], "tail": [0, -0.08, 0.52], "parent": "hips"}, {"name": "chest", "head": [0, -0.08, 0.52], "tail": [0, -0.28, 0.52], "parent": "spine"},
    {"name": "neck", "head": [0, -0.28, 0.54], "tail": [0, -0.38, 0.68], "parent": "chest"}, {"name": "head", "head": [0, -0.38, 0.68], "tail": [0, -0.58, 0.66], "parent": "neck"}, {"name": "tail", "head": [0, 0.3, 0.52], "tail": [0, 0.46, 0.6], "parent": "hips"},
    {"name": "upperarm.L", "head": [0.08, -0.24, 0.42], "tail": [0.08, -0.2, 0.25], "parent": "chest"}, {"name": "forearm.L", "head": [0.08, -0.2, 0.25], "tail": [0.08, -0.24, 0.05], "parent": "upperarm.L"}, {"name": "hand.L", "head": [0.08, -0.24, 0.05], "tail": [0.08, -0.3, 0.01], "parent": "forearm.L"},
    {"name": "thigh.L", "head": [0.08, 0.26, 0.46], "tail": [0.08, 0.2, 0.27], "parent": "hips"}, {"name": "shin.L", "head": [0.08, 0.2, 0.27], "tail": [0.08, 0.32, 0.1], "parent": "thigh.L"}, {"name": "foot.L", "head": [0.08, 0.32, 0.1], "tail": [0.08, 0.27, 0.01], "parent": "shin.L"},
    {"name": "upperarm.R", "head": [-0.08, -0.24, 0.42], "tail": [-0.08, -0.2, 0.25], "parent": "chest"}, {"name": "forearm.R", "head": [-0.08, -0.2, 0.25], "tail": [-0.08, -0.24, 0.05], "parent": "upperarm.R"}, {"name": "hand.R", "head": [-0.08, -0.24, 0.05], "tail": [-0.08, -0.3, 0.01], "parent": "forearm.R"},
    {"name": "thigh.R", "head": [-0.08, 0.26, 0.46], "tail": [-0.08, 0.2, 0.27], "parent": "hips"}, {"name": "shin.R", "head": [-0.08, 0.2, 0.27], "tail": [-0.08, 0.32, 0.1], "parent": "thigh.R"}, {"name": "foot.R", "head": [-0.08, 0.32, 0.1], "tail": [-0.08, 0.27, 0.01], "parent": "shin.R"}
  ]},
  {"op": "asset.move", "object": "Dog", "moves": ["walk", "run", {"name": "beg", "words": "sits up and lifts a paw",
    "keys": ".4~ mv:0,-.1,-.4 hi:-34,0,0 bb:.06,.4,0,-20 hd:16,0,0 ; .25~ fr:0,.5,.6,-20 hd:12,8,0 !paw ; [ .15~ fr:0,.5,.5,-20 ; .15~ fr:0,.5,.6,-20 ]x3 ; .5~ ."}]}
]}
```
Clips lie muted beside each other and wait for the export. To see one in the scene: `nla.add {"object": "Dog", "action": "Dog beg"}` (the answer names the action), and `nla.remove` afterwards.

## Out to a game engine
`asset.export {"object": "goblin", "path": "out/goblin"}` writes the finished folder. Godot 4 is the default: copy the folder into the project and drag the `.tscn` into a level, there is nothing to set.
```json genga_run
{"ops": [
  {"op": "scene.clear"},
  {"op": "object.add", "type": "rounded_box", "name": "Crate", "size": 0.6, "location": [0, 0, 0.3], "color": "#a87840"},
  {"op": "asset.export", "object": "Crate", "path": "out/crate", "loose": true, "preview": false}
]}
```
- `crate.glb` has the model with skeleton, faces and all moves. It stands on the ground at the origin and looks to +Z, moves that go round are loops, bones have the names and the T-pose of Godot's human skeleton, so that moves of other figures fit.
- `crate.tscn` is ready to use: people and animals are a CharacterBody3D with a capsule that starts with `idle`, hair and skirts swing (SpringBoneSimulator3D); things have solids around each part; `"loose": true` can be pushed and falls; chests and doors have `open()`, `close()` and `toggle()`; a car with wheels drives with the arrow keys. In the metadata `moves` of the top node are the speed of each walk in metres a second, the steps and the hits.
- Several things that stand together (a table with mugs and a lantern): `asset.export {"objects": ["table", "mug", "mug.001", "lantern"], "path": "game/corner"}`, or `"collection": "Corner"`. Each kind of thing is written once, copies share it, and `corner.tscn` places all of them with their lights: that is the one to drag into the level. `object.duplicate` with `"linked": true` makes the second mug. `place.on` stands a thing on the real boards, without a gap.
- Glass: faces whose material lets light through (`"preset": "glass"`, `transmission`, or `alpha` below 0.9) become a second material, `<name> glass`; everything else stays one material. What is behind it is kept: candle, liquid, dial. In Genga it is real glass, for Godot, Unity and Unreal a thin coloured film (the darker the colour, the less one sees through), for the web real glass again. In Godot use the .tscn: there the glass throws no shadow and keeps its full reflections, while the bare .glb gives it a solid shadow. Model a pane as a thin box, and a full bottle as clear glass with a solid liquid in it: that looks best in a game.
- Lamps: what glows keeps its strength. Godot shows a strength of 1 to 3 in its colour and burns out to white above. A point, spot or area light that is parented to the thing or to a part of it comes along through asset.finish and asset.export, as OmniLight3D or SpotLight3D in the `.tscn`; the answer lists `lights`. It throws no shadow until you tick that in Godot. The recipes Lantern, Torch, Street Lamp and Floor Lamp bring their light; `"light": false` leaves it out.
- Shape for bumping into: found by itself, and the answer says what it was. Small things get simple convex solids; what stands still and is over 3 m (house, arch, bridge; not a pole) gets every triangle, so that one can walk through its door. A figure of Godot climbs slopes up to 45 degrees but no steps: Stairs, House and the stairs of both kits bring a hidden ramp, and `recipe.run` says when it is too steep. For steps of your own model one from the ground along the front edges, `asset.part {"objects": "Ramp", "collision": true}`, and give the other shapes to bump into the same way, because then none is found by itself. `"collision": "exact"` or `"auto"` decides it by hand. Better ones of your own: hidden objects called `<name>_collision`.
- Moves are what `asset.move` or muted NLA tracks hold; `"moves": ["idle", "walk"]` takes only some.
- Hair and skirts swing in the scene, so the clips leave them alone: use the `.tscn`, not the bare `.glb`, for people. A skirt opens at most as far as its chains allow (`limit`, 35 degrees for the clothes of `character.create`) and does not feel how fast the figure is moved.
- `README.txt` beside it says for the person who gets the folder: how to put it into a level, the names of the moves, how to play one, where the collision shape is. Plants have only `report.json`.
- Light: every material takes the lamps of the level. `"shading": "toon"` gives figures of `character.create` two steps of light and a line around them instead, by a small `.gdshader` beside the scene.
- Unity and Unreal: `"engine": "unity"` or `"unreal"` writes `<name>.fbx` and `textures/`; hair and skirts swing inside the clips there. The report says which picture has to be put into the material by hand, because FBX cannot say it: `_MetallicSmoothness` for Unity, `_ORM` for Unreal. Which clips go round is in `moves` of report.json; tick Loop for those. `"engine": "web"` writes a plain `.glb`.
- Lighter copies: hidden objects `<name>_LOD1`, `_LOD2`... (`mesh.lod`) come along in the `.fbx`, Unity makes a LOD group of them; Godot makes its own at import.

## Clay: figures and soft forms
`clay.add` melts simple solids into one closed surface. No topology to think about, and every shape stays editable.
```json genga_run
{"ops": [
  {"op": "clay.add", "name": "Duck", "location": [0, -2, 0], "shapes": [
    {"name": "Body", "shape": "sphere", "size": [0.09, 0.13, 0.075], "location": [0, 0.01, 0.036], "color": "#f2c230"},
    {"name": "Tail", "shape": "capsule", "from": [0, 0.055, 0.045], "to": [0, 0.085, 0.07], "radius": 0.02, "end": 0.004, "blend": 0.03, "color": "#f2c230"},
    {"name": "Head", "shape": "sphere", "radius": 0.032, "location": [0, -0.04, 0.095], "blend": 0.025, "color": "#f2c230"},
    {"name": "Beak", "shape": "sphere", "size": [0.03, 0.035, 0.012], "location": [0, -0.075, 0.09], "blend": 0.004, "color": "#e8741e"},
    {"name": "Eye", "shape": "sphere", "radius": 0.0045, "location": [0.017, -0.064, 0.106], "mirror": "x", "color": "#111111"}
  ]}
], "look": {"view": "three_quarter", "objects": "Duck"}}
```
- Shapes work from first to last: big masses, then limbs, then cuts, then details. A cut only affects what comes before it, so eyes and buttons come after the cuts.
- `blend` in metres: 0 is a sharp edge, a third of the smaller part's radius is a soft joint. Too much makes details vanish.
- `mirror: "x"` makes the pair (ears, eyes, arms); `count` with `turn` makes a ring (petals, wheel spokes); `op: "paint"` only colours (stripes, cheeks).
- Limbs: `tube` with a radius per point. Turned things (bottle, vase): `revolve`. Flat things with an outline (hair, leaves): `extrude`.
- Correct single shapes, do not start again: `clay.set {"object": "Duck", "shapes": {"name": "Head", "radius": 0.036}}`.
- `clay.to_mesh` when you want to sculpt it, or to export few faces.

## From a picture to a model
When there is a picture of the thing, or it is easier to describe than to build (an animal, a figure, a shoe, a plant), `gen.model` makes it on this computer: 2 to 5 minutes, needs an NVIDIA card. `gen.status` says whether it is ready; `gen.setup {}` lists what would be downloaded and under which licence. Ask the user before you call it with `confirm: true`: it is several gigabytes.
- Give one thing, wholly visible, large in the frame. Two or three sides are far better than one: `"images": [{"path": "front.png", "angle": "front"}, {"path": "back.png", "angle": "back"}]`. With one picture the back is invented. `"mirror": true` beside an angle uses the picture for the other side as well (animals, cars).
- Say how tall it is (`"height": 1.7`): a picture has no size. `faces` 2000 for a small prop, 8000 for a hero.
- Look at the sheet it returns: input, same view, front, side, back. `likeness.silhouette_overlap` under 0.85 means that something is missing or bent: another `seed`, `gen.variants`, or a better picture.
- Faces, letters and small symbols come out soft: `gen.refine` paints them from the picture. Thin things (wires, twigs, hair strands), glass and mirrors fail: build those by hand.
- A figure to animate should stand with its arms away from the body; what touches grows together.
- No picture? `gen.image` makes one from words. A blockout of boxes in the right proportions? `gen.from_scene` turns it into a detailed model.

Cleaning works for every mesh, also imported ones: `mesh.repair` first, then `mesh.retopo {"faces": 4000}` for even quads with new textures, `mesh.lod` for lighter copies, `mesh.parts` to get wheels, legs or a lid as objects of their own, `mesh.bake` to turn procedural materials into pictures for a game engine.

## Make it move: `asset.rig`
One call for every model, also for those from `gen.model` or a file. It finds out what the thing is, or you say it in `kind`.
```json genga_run
{"ops": [
  {"op": "object.add", "type": "cube", "name": "Chest", "size": 0.6, "location": [0, 0, 0.3]},
  {"op": "asset.rig", "object": "Chest", "kind": "openable", "points": {"gap": [0, -0.3, 0.42]}},
  {"op": "object.transform", "objects": "lid", "rotation": [-60, 0, 0]}
]}
```
| kind | what it becomes |
|---|---|
| human | a skeleton with the bone names and rest directions of Godot's humanoid profile; armour, helmets and buckles do not bend |
| beast | hips, spine, neck, head, ears, tail and four legs: `upperarm.L forearm.L hand.L fingers.L`, `thigh.L shin.L foot.L toes.L` |
| bird, plant, other | wings and legs; a stem with branches; a chain from head to tail, or a body with many legs |
| openable | `lid`, `door_L`, `door_R` or `drawer` as objects of their own, body and lid hollow |
| vehicle | `wheel_FL`, `wheel_FR`, `wheel_BL`, `wheel_BR`; the front ones have `steer` |
| machine | `rotor` |
| object | nothing moves |

- The model stands upright and looks to -Y. Figures: arms away from the body and empty hands; what they hold is an object of its own with its origin at the grip and its long axis along Z: `"held": "Hammer"`.
- Look at the picture in the answer. Is a joint wrong, call it again with only that joint: `"points": {"leftKnee": [0.1, -0.02, 0.4]}`. The answer lists the names.
- Lids, doors and wheels are children of the body with their origin on the hinge or axle, not bones: in a game engine they are nodes that can be turned. Their custom properties say how: `joint` (hinge, slide, wheel, rotor), `axis` (a positive turn opens it or rolls it forward), `max`, `radius`, `steer`.
- Hard parts are found by themselves. Better: mark them as vertex groups named `stiff.helmet`, `stiff.belt`; each connected piece then follows one bone whole. A mark that reaches over a joint, or a `shoulder` at the foot, is taken off the mesh again; a warning names it.
- A lid or a door that is not found, or found in the wrong place: mark it as `stiff.lid` or `stiff.door` (one door). If a cut would cost more than 1 % of the visible surface, or a "door" would be a whole wall, nothing is cut: the answer has `"kind": "object"`, no `parts` and a warning. Buildings are `"kind": "object"` unless their door is marked.
- The joints of animals and everything else come from the shape alone. People are looked at by neural networks; those were trained on pictures with non-commercial terms, check before you sell (`docs/licences.md`); `vision.setup {}` lists them, ask the user before `confirm: true`. `"joints": "shape"` works without them for a figure with its arms away from the body and its legs apart; `points` gives single joints.
- A robe or long coat hides the legs: with `"joints": "shape"` they are guessed then, the answer says `"legs": "guessed"`. A hand that is one closed lump gets no finger bones.
- A mesh that brings its own weights keeps them: vertex groups with bone names of Godot's profile, and a custom property `joints` on the mesh object that says where those bones are: `{"LeftEye": {"head": [x, y, z], "tail": [x, y, z]}}`, in the space of the object. `asset.rig` adds the rest.
- `skin.torn_edges` and `skin.astray` in the answer count for each bone what would tear or follow the wrong bone when it turns by 60 degrees. `torn_per_1000` (for each 1000 edges) and `torn_cm` (their length together) compare models of different size: good figures from pictures have about 15 to 25 per 1000, a clean mesh 0. `triangles` is [before, after]; people and animals grow by 10 % at most, more gives a warning.

## Variants: let the eye choose
```json genga_run
{"ops": [
  {"op": "version.vary", "recipe": "Rock", "count": 4, "seed": 2},
  {"op": "version.pick", "number": 3, "location": [2, 0, 0]}
]}
```
The answer to `version.vary` has the path of a numbered picture: look at it before you pick. `version.breed {"parents": [2, 5]}` mixes two into the next round. It works for whole scenes too, with `operators` and open values: `{"$range": [10, 80]}`, `{"$pick": ["red", "teal"]}`.

## Versions: try without fear
```json genga_run
{"ops": [
  {"op": "version.save", "name": "Quiet"},
  {"op": "object.transform", "objects": "Crate", "rotation": [0, 0, 150]},
  {"op": "version.compare", "a": "Quiet", "picture": false}
]}
```
`version.open` goes back (unsaved work is kept as a version first), `version.take` brings single objects over. Versions live inside the .genga file and cost little.

## Changing what was done earlier
Do not build again because an early size was wrong. `recipe.steps` lists what was done, `recipe.change` alters one step and does the rest again:
```json genga_run
{"ops": [{"op": "recipe.steps", "last": 5}]}
```
`recipe.change {"step": 3, "params": {"size": [2, 1, 0.1]}}`. Steps that no longer work are named with the reason, nothing else is lost.

## Check before you show it
```json genga_run
{"ops": [{"op": "scene.check"}]}
```
Every finding has a `fix` that you can run as it is. Read the text first: a lamp may hang and a sword may stick in a stone. `ignore` leaves out what is meant to be so.
