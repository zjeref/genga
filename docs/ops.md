# Operators

`Session.call(name, params)`. All parameters are JSON. `?` = optional. Angles in degrees, frames in frames, sizes in metres, colours `"#rrggbb"`, a name, or linear `[r, g, b]`. `objects` takes a name, a list or a pattern (`"Tree*"`) and defaults to the selection; `object` defaults to the active object. Unknown parameters are errors. `genga help <operator>` prints the exact schema.

This file is the plan the crates are built against. The live list is `genga help`.

## Files, scene, properties
- `file.new {empty?}` Start a new document: the start-up scene (cube, light, camera) or an empty one
- `file.open {path, copy?}` Open a .genga file, or a Blender file (.blend) with its scene, cameras, lights, materials, animation and render settings
- `file.save {path?}` Save the document
- `file.append {path, objects?}` Add objects of another .genga file to this document, with their materials, animation and data
- `file.import {path, collection?, scale?, toon?, location?}` Bring in a model, a motion or a drawing: glb/gltf, vrm (anime characters), fbx, bvh, blend, obj, stl, ply, svg
- `file.export {path, objects?, apply_modifiers?, animations?}` Write a model file (glb, gltf, fbx, blend, obj, stl, ply, bvh...); the format comes from the extension. .blend keeps the whole scene for Blender, .html is a page that shows the model
- `file.web_page {path, objects?, title?, background?, turn?, texture?, faces?, animations?, picture?}` A model as one web page that turns in every browser, with views for clay, wires, colour, roughness, metal, normals and UV
- `asset.export {object?, objects?, collection?, path, name?, kind?, engine?, formats?, moves?, collision?, loose?, shading?, preview?, keep?}` Finished asset as files for a game engine: glb with loops, Godot's bone names and collision, a ready .tscn scene; fbx and textures for Unity and Unreal; preview.png, report.json. Lamps stay lamps. `objects` or `collection`: several things that stand together, each kind once, and one scene that places all of them; `keep`: also the model itself, so that asset.open brings it back
- `file.purge {}` Remove data nothing uses any more (meshes, materials, images, actions...)
- `file.pack {}` Put all external pictures and sounds into the document, so that one file holds everything
- `asset.move {object?, moves?, style?, in_place?, fps?, weapon?, kind?}` Finished moves for games, by what a thing is: idle, walk, run, jump, attack, die.. of a person or a beast, flap, crawl, sway, open, drive; loops that close, marks for steps and hits, moves of your own written as keys
- `scene.info {objects?, detail?, limit?}` What is in the scene: objects with place, size and material, camera, frames, render settings, and hints about likely mistakes
- `scene.set {frame?, frame_start?, frame_end?, fps?, figures_every?, width?, height?, camera?, gravity?, name?, cursor?}` Scene settings: frame range, frame rate, current frame, camera, gravity
- `scene.clear {}` Delete all objects, timeline strips and markers
- `prop.get {kind?, name?, path?}` Read any property
- `prop.set {path, value, kind?, name?}` Set any property; see prop.get for paths
- `prop.set_many {items}` Set many properties in one go: a list of {kind?, name?, path, value}
- `data.list {kind?}` Names of all datablocks of a kind, or how many there are of each kind
- `data.rename {kind, name, new_name}` Rename a material, image, action or other datablock; everything that uses it follows
- `data.remove {kind, name}` Delete a material, image, action or other datablock and all references to it
- `edit.undo {steps?}` Undo the last changes
- `edit.redo {steps?}` Redo what was undone
- `edit.history {}` The steps that can be undone, latest first

## Objects and layout
- `object.add {type, name?, location?, rotation?, scale?, parent?, collection?, size?, params?, material?, color?, smooth?}` Add an object: a shape (cube, sphere, cylinder, cone, torus, plane, grid, circle, capsule, rounded_box, ico_sphere, monkey), an empty, a camera or a light (point, sun, spot, area)
- `object.delete {objects?, children?}` Delete objects; a finished asset takes its collision shapes and lights with it
- `object.duplicate {objects?, linked?, offset?, rotation?, count?, children?}` Copy objects (with everything parented to them)
- `object.rename {name, object?}` Rename an object
- `object.transform {objects?, location?, rotation?, scale?, size?, move?, rotate?, resize?, space?, pivot?}` Move, rotate, scale objects
- `object.apply {objects?, location?, rotation?, scale?}` Bake location, rotation and scale into the geometry, so that the object's own values become 0, 0 and 1
- `object.origin {to, objects?}` Move the origin (the point objects turn around) without moving the geometry
- `object.parent {objects, parent, bone?, keep?}` Attach objects to a parent, so that they move with it
- `object.unparent {objects?, keep?}` Detach objects from their parent
- `object.select {objects?, action?, type?, children?}` Choose what operators without `objects` work on
- `object.mode {mode, object?}` Switch between object mode and working on the inside of the active object
- `object.hide {objects?, hide?, where?}` Hide or show objects
- `object.shade {objects?, smooth?, angle?}` Smooth or flat shading of whole objects
- `object.info {objects?}` Everything about objects: transforms in world space, size, settings that differ from the defaults, modifiers, constraints, data, children
- `object.join {objects?, into?, name?}` Merge several objects into one mesh object
- `object.convert {objects?, to?, keep?}` Turn curves, text and modified objects into plain editable meshes
- `object.mirror {objects?, axis?, center?, copy?}` Mirror objects at a plane, as copies (default) or in place: the other shoe, the left arm
- `object.single_user {objects?}` Give objects their own copy of shared mesh, light or camera data
- `place.on {objects, target, side?, gap?, at?, surface?}` Put objects against another one so that they touch: a cup on a table, a picture on a wall
- `place.drop {objects?, onto?, group?}` Let objects fall until they touch what is below them (or the ground at z = 0)
- `place.align {objects, axis, to?, edge?}` Line objects up with another object or a point: same height, same left edge, same middle
- `place.distribute {objects, axis, gap?}` Space objects evenly along an axis
- `place.look_at {target, objects?, upright?, track?}` Turn objects towards a target
- `place.grid {objects?, count?, spacing?, center?}` Arrange objects in rows and columns, or fill a grid with copies of one object
- `place.ring {radius, objects?, count?, center?, face?, start?, arc?}` Arrange objects in a circle or arc, or fill it with copies of one object: chairs around a table, a clock face
- `place.measure {a, b?}` Sizes and distances: one object's box, or how far two objects (or points) are apart
- `place.raycast {from, to?, direction?, ignore?}` What a straight line hits first: is something in the way, what is under this point?
- `place.overlaps {objects?, tolerance?}` Find objects that run into each other: a check after laying out a scene
- `collection.add {name, objects?, parent?}` Make a collection, optionally with objects in it
- `collection.link {collection, objects?, also?}` Put objects into a collection (made if missing)
- `collection.unlink {collection, objects?}` Take objects out of a collection (they stay in the scene)
- `collection.instance {source, name?, location?, rotation?, scale?, parent?, collection?, hide_source?}` Place a copy of a whole collection: a tree, a street lamp, a house
- `collection.hide {collection, hide?}` Hide or show a collection with everything in it
- `collection.remove {collection, objects?}` Remove a collection

## Look
`owner` of a node tree: a material name (`"Wood"`), `"world"`, or `"group:Dirt"`; `"material:world"` for a material that is called "world".
- `material.add {name?, preset?, color?, metallic?, roughness?, alpha?, transmission?, emission?, emission_strength?, inputs?, scale?, objects?}` Make a material and optionally put it on objects
- `material.assign {objects?, material?, slot?}` Put a material on objects
- `material.set {material, color?, metallic?, roughness?, alpha?, transmission?, emission?, emission_strength?, inputs?}` Change a material: the common settings by name, everything else through `inputs`
- `material.toon {material?, objects?, color?, shade?, shift?, softness?, highlight?, highlight_size?, rim?, rim_width?, outline?, outline_color?}` Turn materials into anime cel shading: flat light colour, flat shadow colour, ink outline
- `material.texture {material, image?, maps?, scale?, projection?, strength?, pixelated?}` Use pictures as textures of a material: colour, roughness, normal map and so on, wired up correctly
- `material.info {material, nodes?}` What a material looks like: its shader's settings and what feeds them, and who uses it
- `material.presets {search?}` The material presets with their default colours
- `image.add {path, name?, colorspace?, pack?}` Load a picture (PNG, JPEG, WebP, TGA, HDR, EXR...) for use in materials, the world or video overlays
- `node.tree {owner, nodes?, links?}` Read or write a whole node tree at once: the quickest way to build a shader
- `node.group {name, inputs, outputs, nodes, links}` Make a reusable node group
- `node.add {owner, type, name?, inputs?, props?, to?, location?}` Add one node to a tree, optionally wired up right away
- `node.set {owner, node, inputs?, props?, name?, label?, mute?, location?}` Change a node: input values, options, name, mute
- `node.link {owner, from, to}` Connect nodes
- `node.unlink {owner, node, input}` Unplug an input of a node
- `node.remove {owner, nodes}` Remove nodes and their links
- `node.types {search?}` Node types with their inputs, outputs and options
- `light.add {type?, name?, location?, rotation?, scale?, parent?, collection?, target?, energy?, color?, temperature?, size?, angle?, spot_size?, blend?, round?}` Add a light
- `light.rig {preset, target?, strength?, keep?, world?}` Light the scene with a ready-made setup, placed around the target and turned to the active camera
- `camera.add {name?, location?, rotation?, scale?, parent?, collection?, target?, lens?, type?, ortho_scale?, active?}` Add a camera and look through it
- `camera.frame {objects?, direction?, margin?, camera?, lens?, offset?}` Move a camera so that objects fill the picture, from the direction you choose
- `camera.active {camera, frame?}` Choose the camera that renders
- `camera.focus {target?, distance?, fstop?, blades?, off?, camera?}` Blur what is nearer or farther than the subject (depth of field)
- `world.set {color?, gradient?, sky?, hdri?, rotation?, anime?, strength?, fog?}` What surrounds the scene: a colour, a real sky, a 360-degree picture or an anime sky; and fog
- `look.apply {preset, frame_start?, frame_end?, blend?, strength?, lights?, world?, lines?, grade?}` Give the whole picture a look in one call, for the scene or one shot: day, golden_hour, night, rain, neon_city, dream, flashback, horror, old_film, comic, pencil, watercolour, none
- `look.presets {}` The looks of look.apply and what they are like
- `look.character {objects?, shade?, border?, hair_lines?, through_hair?, face?, face_materials?, hair_materials?, eye_materials?}` Make a model character read like a drawing: cel shade, hair lines, brows through the fringe, even light on the face (done by file.import for .vrm)
- `look.style {style, objects?, materials?}` How the TOON engine draws materials that are not Anime Toon: painted, cel or traced

## Mesh editing (`genga_geo::select::Select` picks elements; default = what is selected in the mesh)
Selectors: `"all"`, `"none"`, `"selected"`, `"boundary"`, or one of `{"faces": [..]}`, `{"edges": [..]}`, `{"verts": [..]}`, `{"facing": "top", "angle"?}`, `{"normal": [x,y,z], "angle"?}`, `{"side": "top", "tolerance"?}`, `{"box": {"min", "max"}}`, `{"material": "Red"}`, `{"group": "Arm", "min"?}`, `{"sharp": 30}`, `{"linked": [face..]}`, `{"loop": edge}`, `{"ring": edge}`, `{"nearest": [x,y,z], "count"?}`, `{"largest": n}`, `{"sides": 4}`, `{"random": 0.3, "seed"?}`, and `{"and": [..]}`, `{"or": [..]}`, `{"not": ..}`, `{"grow": n, "of": ..}`, `{"shrink": n, "of": ..}`.
Every operator leaves the new or changed elements selected and returns counts.
- `mesh.info {object, detail?}` · `mesh.create {name, vertices, faces, edges?, smooth?, material?, location?}` · `mesh.data {object, select?, limit?}` · `mesh.select {select, domain?, mode?}`
- `mesh.extrude {select?, distance?, offset?, mode?, steps?, scale?}` · `mesh.inset {thickness, depth?, individual?}` · `mesh.bevel {width, segments?, profile?, affect?}` · `mesh.loop_cut {edge, cuts?, slide?}` · `mesh.subdivide {cuts?, smooth?}` · `mesh.bisect {point, normal, clear?, fill?}` · `mesh.bridge {segments?, twist?}` · `mesh.fill` · `mesh.spin {angle, steps, axis, center}` · `mesh.duplicate` · `mesh.symmetrize {axis, direction}`
- `mesh.delete {what}` · `mesh.dissolve {what?, angle?}` · `mesh.merge {distance?, to?}` · `mesh.split` · `mesh.separate {by?}` · `mesh.cleanup {...}` · `mesh.triangulate` · `mesh.quads`
- `mesh.transform {move?, rotate?, scale?, pivot?, proportional?, shape_key?}` · `mesh.smooth {factor?, iterations?}` · `mesh.deform {kind, amount}` · `mesh.sculpt {brush, points, radius, strength, symmetry?}`
- `mesh.normals {action}` · `mesh.shade {smooth, angle?}` · `mesh.mark {what, value?}` · `mesh.material {material}` · `mesh.color {color, name?}`
- `mesh.uv_unwrap {method, angle?, margin?}` · `mesh.uv_pack` · `mesh.uv_transform` · `mesh.group {name, weight?, action?}` · `mesh.shape_key {name, action?, value?}`
- `mesh.slide {object?, select?, factor?, even?, distance?, towards?}` Slide loops of edges over the surface (edge slide), or single vertices along one of their edges (vertex slide)
- `mesh.knife {object?, select?, points, direction, closed?, through?, space?}` Cut along a line, as if drawn on the surface with a knife
- `mesh.rip {object?, select?, offset?}` Rip the mesh open along edges or at a vertex and move one side away: a hole or slit appears
- `mesh.poke {object?, select?, offset?}` Put a vertex into the middle of faces and join it to their corners
- `mesh.shrink_fatten {object?, select?, distance, even?, proportional?, shape_key?}` Shrink or fatten: move vertices along their normals, outwards for a positive `distance`
- `mesh.crease {object?, select?, value, add?}` Set how sharp edges stay under a subdivision surface: crease 0 = round, 1 = sharp
- `mesh.mask {object?, action?, select?, value?}` The sculpting mask: what is masked is protected from brushes
- `mesh.uv_relax {object?, select?, iterations?, name?}` Relax a layout: lengths inside each island get closer to those on the mesh, islands keep their place, direction and size
- `mesh.uv_pin {object?, select?, clear?, name?}` Hold UV points: unwrap and relax fit the rest of the island around them, pack leaves the island alone
- `mesh.uv_info {object?, select?, name?, limit?}` Measure a UV layout: islands, how much of the square is filled, stretch (1 = none), overlap and mirrored faces, and how many metres the texture covers
- `mesh.uv_layout {object?, path, select?, size?, name?}` Draw a UV layout to a PNG file, to look at it or to paint on: each island in its own colour, mirrored faces red
- `mesh.uv_map {object?, name, action?, to?}` Add, remove, rename or activate UV maps
- `mesh.hide {object?, select?, others?, show?}` Hide parts while a mesh is edited, or show everything again
- `mesh.retopo {object?, faces?, quads?, keep_sharp?, symmetry?, adapt?, bake?, texture?, keep?}` Even quads that follow the shape of a dense or messy mesh; colours and details go into new textures, bone weights come along
- `mesh.bake {to?, from?, maps?, size?, distance?, ao_distance?, ao_samples?, material?}` The look of one object (or of its own procedural materials) into pictures on another: color, roughness, metallic, normal, emission, ao
- `mesh.repair {object?, holes?, crumbs?, spikes?, hidden?, join?}` Close holes, take apart impossible edges, turn faces out, remove crumbs, needles and pieces locked inside, join parts that float; says what was wrong
- `mesh.lod {object?, levels?, ratios?, show?}` Lighter copies for the distance
- `mesh.parts {object?, most?, least?, apart?, colors?, separate?, cap?}` Split into named parts: wheels, legs, a lid
- `mesh.loft {sections, outline?, sides?, closed?, caps?, level?, hard?, grain?, material?, name?, location?, rotation?}` A light solid from cross-sections one after another: bottle, barrel stave, blade, handle, column, ring
- `mesh.emboss {pattern, objects?, size?, depth?, select?, detail?, edges?, angle?, roll?, layer?}` Press a pattern into the whole surface or a part: cast, hammered, scratches, leather, scales, knurl or a picture
- `mesh.levels {object?, action?, count?, level?, smooth?}` Sculpt from rough to fine: levels with four times as many faces each; details follow changes of the rough shape
- `mesh.face_groups {object?, by?, select?, angle?, names?, picture?}` Parts of the surface with numbers and names, for brushes and every `select`; the picture shows the numbers
- `mesh.along {kind, points?, curve?, between?, object?, select?, wheels?, axis?, size?, width?, closed?, bend?, sag?, ends?, spacing?, on?, facing?, separate?, material?, name?, parent?, collection?, seed?}` Lay weld, hose, pipe, rope, chain, belt, crawler track or bolts along points, a curve, edges or the seam of two objects
- `mesh.uv_parts {objects?, share?, size?, pixels?, gap?, keep?, longest?, name?}` Clean UVs at the same scale for many objects at once, and a report of everything that is not perfect

## Game assets and kits
- `material.wear {material? | objects?, amount?, like?, under?, edges?, chips?, dirt?, ground?, dust?, rain?, rust?, moss?, width?, seed?, colors?}` Age a material where the shape would age: rubbed edges, dirt in corners, chipped paint, rust, rain streaks. 0 takes it off again
- `material.layers {material?, objects?, layers?, action?, layer?, to?, picture?}` Materials on top of each other, each with a mask that follows the shape: edges, corners, top, ground, patches, streaks, scratches, stripes, checks, painted, picture
- `asset.part {objects, joint?, axis?, max?, radius?, steer?, name?, painted?, collision?, sharp?, cell?}` Say what a piece is for before asset.finish: a lid that turns, a wheel, rivets that are only painted on, a shape to bump into
- `asset.finish {objects?, name?, faces?, texture?, texel_density?, wear?, detail?, round?, pivot?, collision?, each?, share?, apart?, keep?}` Modelled objects become one light game asset: one material, one set of textures, moving parts, simple collision, its lamps; glass stays see-through as a second material. The models stay and can be changed; with the same `name` again it takes the place of the older version, in linked copies too
- `kit.make {recipe?, name?, pieces?, texture?, keep?, ...inputs}` A building kit: walls, doors, corners, floors, stairs that fit together and share one texture
- `kit.build {plan, kit?, name?, location?, storey?, ceiling?, roof?}` A room or house from a small map of letters, of the kit named with `kit` when there are several; roof = a saddle roof with a ceiling. Says its triangles near and far
- `kit.export {path, kit?, rooms?}` A kit for Godot: MeshLibrary for GridMap with collision, lighter versions for the distance, materials, textures, and the rooms as scenes
- `nature.tree {kind?, seed?, height?, age?, season?, crown?, bend?, style?, snow?, color?, texture?, name?, location?, rotation?}` A tree for games: oak, birch, pine, spruce, willow, palm, dead, sapling. Closed trunk, leaves from one picture, three steps of detail, wind; `style: "low_poly"`
- `nature.plant {kind?, seed?, height?, color?, collision?, texture?, name?, location?, rotation?}` Bush, fern, grass, tall_grass, reeds, daisy, poppy, cornflower, ivy, mushroom, wheat, corn. asset.export adds a patch of 10 x 10 m as one MultiMesh
- `nature.rock {kind?, seed?, size?, moss?, snow?, color?, glow?, faces?, texture?, name?, location?, rotation?}` Boulder, slab, pebbles, cliff, stalagmite, crystal; one finished asset that stands a little in the ground
- `nature.ground {kind?, seed?, size?, texture?, color?, name?, location?, rotation?}` Ground that repeats without a seam: grass, forest_floor, dirt, mud, sand, snow, gravel, cliff
- `nature.set {theme, seed?, count?, location?, free?, style?}` A handful that belongs together: forest, meadow, desert, swamp, snow
- `nature.export {path, objects?}` All of it for Godot, as asset.export with `objects` does: a scene for each kind of thing, and one with everything where it stands

## Modifiers, curves, text
Settings of modifiers have Blender's names; `modifier.types {type}` lists them with their defaults. `modifier` is a name, a number from the top or a type. Shapes for `curve.add`: line, circle, ellipse, ring, arc, pie, rectangle, polygon, star, gear, heart, arrow, spiral, helix, wave; a closed line is filled unless it gets a `radius`, which makes it a pipe.
- `modifier.add {type, objects?, name?, settings?, index?, apply?}` Add a modifier: a change of shape that stays adjustable and can be removed again
- `modifier.set {object?, modifier?, settings?, name?, show_viewport?, show_render?}` Change the settings of a modifier, its name, or whether it is switched on
- `modifier.info {object?}` The modifiers of an object from top to bottom, with all their settings
- `modifier.remove {objects?, modifier?}` Remove a modifier; the shape goes back to what it was without it
- `modifier.move {modifier, to, object?}` Change the order of the modifiers
- `modifier.apply {objects?, modifier?, drop_shape_keys?}` Bake modifiers into the mesh
- `modifier.types {type?}` All modifier types and what they are for; with `type`: its settings with defaults and choices
- `mesh.boolean {with, object?, operation?, keep?}` Cut, join or intersect solids at once: a window in a wall, a hole through a block, letters carved into a plate
- `curve.add {points?, shape?, params?, svg?, size?, kind?, closed?, radius?, fill?, extrude?, bevel?, offset?, resolution?, roundness?, profile?, taper?, start?, end?, caps?, name?, location?, rotation?, scale?, parent?, collection?, material?, color?}` Add a
- `curve.edit {object?, spline?, points?, add?, remove?, kind?, closed?, radius?, fill?, extrude?, bevel?, offset?, resolution?, roundness?, profile?, taper?, start?, end?, caps?}` Change a curve: its points, thickness, filling and other settings
- `curve.info {object?, samples?}` Length, points and settings of a curve; with `samples` also evenly spaced places along it in the world, to put things there
- `text.add {text, font?, bold?, italic?, size?, extrude?, bevel?, roundness?, align?, vertical?, width?, letter_spacing?, word_spacing?, line_spacing?, shear?, offset?, upright?, name?, location?, rotation?, scale?, parent?, collection?, material?, color?}` A
- `text.set {objects?, text?, font?, bold?, italic?, size?, extrude?, bevel?, roundness?, align?, vertical?, width?, letter_spacing?, word_spacing?, line_spacing?, shear?, offset?}` Change the words or the look of text objects
- `text.fonts {search?}` Font families on this computer

## Animation
Paths of `anim.*`: `location`, `rotation` (degrees), `scale`, one axis (`location.z`), any Blender data path, material inputs (`Base Color`), shape keys, `expression.happy`, `lens`, `energy`. Pose angles: `pose.set` explains the words (`raise`, `forward`, `bend`...), the same on every character.
- `anim.key {path, objects?, frame?, value?, interpolation?, kind?, name?}` Set a keyframe: the property has this value at this frame, and moves smoothly between keys
- `anim.keys {path, keys, object?, interpolation?, replace?, kind?, name?}` Animate one property with a whole list of keys: `[[frame, value...], ...]`
- `anim.unkey {objects?, path?, frame?, frame_start?, frame_end?, kind?, name?}` Remove keyframes: those at `frame`, or from `frame_start` to `frame_end`, of the given `path` or of everything
- `anim.clear {objects?, path?, kind?, name?}` Remove animation: all keys of `path`, or without `path` everything that animates the objects (keys, NLA strips, drivers, on-twos)
- `anim.info {objects?, path?, limit?, kind?, name?}` What is animated, in short: range, keys per property as `[frame, value...]` rows (ready for anim.keys), strips, drivers, on-twos
- `anim.interpolation {objects?, path?, interpolation?, frame_start?, frame_end?, handles?, handle_left?, handle_right?, mute?, extrapolation?, kind?, name?}` Change how values move between existing keys: `smooth`, `linear`, `hold`, `ease_in`, `ease_out`, `ove
- `anim.retime {objects?, path?, offset?, scale?, pivot?, to?, frame_start?, frame_end?, copy?, kind?, name?}` Move or stretch animation in time: first `scale` around `pivot` (default: the first key), then `offset` frames later
- `anim.cycle {objects?, path?, mode?, times?, before?, kind?, name?}` Repeat the keyed animation before and after its keys: a loop from a few keys
- `anim.hold {objects?, step?, children?}` Animated on twos: hold every pose for `step` frames, the look of drawn animation, while the camera and everything else stay smooth
- `anim.noise {objects?, path?, strength?, speed?, seed?, frame_start?, frame_end?, fade?, kind?, name?}` Handheld shake or any other restless movement: smooth noise on top of the keys, the same every time for the same `seed`
- `anim.turntable {objects?, frames?, frame_start?, frame_end?, turns?, axis?, camera?}` Turn objects once around, evenly, for showing them off; or with `camera: true` let the camera circle around them
- `anim.path {curve, objects?, frame_start?, frame_end?, follow?, forward?, up?, gap?, from?, to?, interpolation?, repeat?}` Send objects along a curve from `frame_start` to `frame_end` (default: the scene's range) with a Follow Path constraint
- `anim.copy {from, to, path?, offset?}` Give other objects the animation of `from`: a copy they own, so that later changes stay separate
- `anim.mirror {objects?, object?}` Swap left and right in an animation: a step with the left foot becomes one with the right
- `anim.bake {objects?, frame_start?, frame_end?, step?, bones?, springs?}` Turn everything that moves objects (constraints, parents' pulls, drivers, IK, physics) into plain keys, one per `step` frames
- `marker.add {frame?, name?, camera?}` Name a frame, or cut to another camera: from a marker with `camera` on, that camera renders
- `marker.remove {name?, frame?, all?}` Remove markers by `name`, by `frame`, or `all` of them
- `nla.add {object?, action?, frame_start?, frame_end?, action_range?, name?, track?, blend?, influence?, repeat?, scale?, reverse?, blend_in?, blend_out?, hold?, bones?}` Play an action as a clip on a layer: a walk that repeats, a wave of the hand on top of i
- `nla.set {strip, object?, action?, frame_start?, frame_end?, action_range?, name?, blend?, influence?, repeat?, scale?, reverse?, blend_in?, blend_out?, hold?, bones?, mute?}` Change a clip: any of the settings of nla.add, `mute`, or a new place in time
- `nla.remove {object?, strip?, track?}` Remove a clip (`strip`) or a whole layer (`track`); without either, all layers of the object
- `driver.add {path, expression, objects?, variables?, kind?, name?}` Compute a property from others, every frame: a wheel that turns as far as the car drives, a lamp that is brighter when someone is near
- `rig.mechanism {kind, objects?, at?, axis?, min?, max?, on?, cylinder?, rod?, from?, to?, teeth?, radius?, vehicle?, curve?, link?, count?, picture?}` One joint of a machine: hinge, slide, piston, gears, wheel, rope, track; says which number to animate
- `driver.remove {objects?, path?, kind?, name?}` Take away drivers: those of `path`, or all of the objects
- `constraint.add {type, object?, target?, bone?, target_bone?, name?, influence?, owner_space?, target_space?, settings?}` Tie an object or bone to another one: look at it, copy it, follow it, reach for it with a hand
- `constraint.set {constraint, object?, bone?, target?, target_bone?, influence?, mute?, owner_space?, target_space?, name?, index?, settings?}` Change a constraint: `influence`, `mute`, `target` and any of its settings (degrees)
- `constraint.remove {object?, bone?, constraint?, keep?}` Remove a constraint, or all of them
- `constraint.types {type?}` What constraints there are, or with `type` everything about one: settings, defaults, choices
- `armature.add {name?, preset?, bones?, location?, height?, heads?, arms_down?, fingers?, count?, length?, direction?, points?}` Add a skeleton: a `preset`, or your own `bones`
- `armature.edit {object?, add?, move?, rename?, remove?, mirror?, humanoid?}` Change a skeleton at rest: `add` bones, `move` them, `rename` or `remove` them
- `armature.bind {objects, armature?, method?, bones?, max_influences?, parent?, preserve_volume?}` Make a skeleton move meshes: weights for every vertex, the armature modifier, and the armature as parent
- `pose.set {bones, armature?, frame?, interpolation?, mirror?, reset?}` Pose a skeleton: turn bones by angles that mean the same on every character
- `pose.reach {bone, target, armature?, chain?, pole?, touch?, keep_rotation?, frame?, interpolation?}` Bend an arm, leg, tail or neck so that it reaches a point: put the hand on the door handle, the foot on the step
- `pose.reset {armature?, bones?, frame?}` Back to the rest pose: all bones or some
- `pose.info {armature?, bones?, frame?}` Where the bones are: head and tail in the world, the angles pose.set uses, and lengths
- `pose.copy {from?, to?, bones?, frame?, to_frame?}` Copy a pose to another armature or another frame
- `pose.mirror {armature?, bones?, frame?}` Swap the left and right side of a pose
- `anim.smooth {objects?, kind?, name?, path?, strength?, times?}` Smooth jittery animation curves: keys move towards their neighbours, their number stays
- `anim.clean {objects?, kind?, name?, path?, threshold?}` Remove keys that change nothing because the value stays the same around them
- `anim.decimate {objects?, kind?, name?, path?, error?, keep?}` Thin out dense (captured or baked) keys: fewer keys with fitted handles, nearly the same curve
- `anim.bake_curves {objects?, kind?, name?, path?, frame_start?, frame_end?, step?}` Write curves with their modifiers (cycles, noise, steps) out as plain keys

- `character.create {name?, preset?, style?, gender?, age?, height?, heads?, build?, muscle?, skin?, face?, eyes?, hair?, outfit?, accessories?, seed?, faces?, location?, facing?}` Make a character: a full figure with skeleton, face shapes, hair and clothes, ready for pose.set and acting. `faces: 15000` makes the light figure for games: at most so many triangles, two meshes, one material with one picture, bones as in Godot's human skeleton
- `character.set {character?, style?, age?, face?, eyes?, hair?, outfit?...}` Change a character: only what is given changes; pose, place and animation stay
- `character.outfit {character?, outfit?, top?, bottom?, over?, shoes?, socks?, accessories?}` Dress a character: a finished set by name, single pieces, or both
- `character.hair {character?, style?, fringe?, color?, color2?, mix?, length?, volume?, ahoge?}` Give a character another haircut
- `character.expression {expressions, character?, keep?, frame?}` Set the face: how strongly each expression shows; also what drawings cheat for a shot (wideShoulders, longNeck, bigHead, bigLeftHand, bigRightHand)
- `character.info {character?}` What a character is made of: description, meshes, bones, expressions, swinging parts
- `character.presets {of?}` Everything there is to choose from: characters, outfits, words for hair, clothes, eyes

- `act.walk {to?, path?, character?, speed?, style?, stop?, face?, frame_start?, frame_end?}` · `act.run {..., lean?, effort?}` Walk or run to a person, a thing, a place or along a curve; feet stand still on the ground and climb stairs
- `act.turn {to, character?, style?, frame_start?, frame_end?}` Turn on the spot with steps · `act.jump {to?, character?, height?, frame_start?}`
- `act.sit {on, character?, style?, face?, side?, at_once?, frame_start?}` Walk to a seat and sit down · `act.stand {character?, frame_start?}`
- `act.pose {pose, character?, ease?, mirror?, upper?, seconds?, frame_start?, frame_end?}` One of a hundred poses, or a written one
- `pose.match {character, marks, picture? | size?, hidden?, like?, facing?, from?, air?, hands?, people?, camera?, fit_camera?, cheat?, frame?, seconds?, apply?, path?}` A drawing or manga panel read backwards: from the places of eyes, hands and feet in the picture to the pose, the place and the camera
- `act.gesture {gesture, character?, at?, hand?, times?, speed?, strength?, bpm?, hold?, upper?, frame_start?, frame_end?}` Wave, nod, point, bow, punch, dances... or a written movement
- `act.look {at, character?, eyes_only?, strength?, frame_start?, frame_end?}` Eyes, head and chest turn to something and follow it
- `act.reach {at, character?, hand?, shape?, seconds?, frame_start?, frame_end?}` Touch something with a hand
- `act.hold {prop, character?, hand?, carry?, rotation?, at_once?, frame_start?, frame_end?}` · `act.give {to, prop?, character?, frame_start?}` · `act.release {prop?, on?, character?, frame_start?}` Take a thing, hand it over, put it down or drop it
- `act.say {text?, audio?, character?, language?, emotion?, gestures?, mouth?, subtitle?, limited?, speed?, volume?, frame_start?}` Speak: lips, small gestures, sound and subtitle, English and Hindi
- `act.emotion {expression, character?, strength?, posture?, frame_start?, frame_end?}` A feeling in face and posture · `act.idle {character?, seed?, strength?, frame_start?, frame_end?}` Alive while nothing happens
- `act.mocap {file? | from?, character?, clip?, from_second?, to_second?, speed?, frame_start?}` Move like a recording (.bvh, .fbx, .glb) or like another character

- `shot.add {subject?, size?, angle?, side?, with?, move?, box?, to_size?, elevation?, roll?, lens?, amount?, blur?, exact?, ref?, name?, seconds?, frame_start?, frame_end?}` A camera placed by what it shows, with its move and its cut
- `shot.sequence {shots, defaults?, frame_start?}` Several shots one after another
- `shot.set {shots?, ...}` Change shots, or work them out again after the acting has changed · `shot.remove {shots?}`
- `shot.list {}` The cut of the film, and what an editor would complain about
- `shot.sheet {path?, shots?, each?, groups?, width?, samples?, engine?}` Beginning, middle and end of every shot on one picture
- `film.plan {script?, path?, cast?, places?, setup?, fps?, figures_every?, size?, engine?, subtitles?, music_volume?}` A whole short film from a script in one call; called again it makes only the changed scenes anew
- `film.check {script?, ...}` The script as data without making anything: scenes, lines, shots with start and length, lines without sound, speakers whose face is not seen, all mistakes with their line
- `film.draft {path?, scene?, width?, every?, samples?, engine?}` A fast rough cut with sound
- `film.guides {shot? | frame_start?, frame_end?, path?, width?, height?, fps?, pictures?, keys?, key_width?, people?, things?, scenery?, sets?, near?, far?, engine?, samples?}` Everything a video model or a painter needs of one shot, as numbered pictures: plain, place, depth, lines, figure_depth, figure_lines, pose, mask, shadow, key pictures, camera and joints; and it says where the camera jerks and where a foot slides

## Stories and manga (`story.*`, `manga.*`; guide "story")
- `story.new {title, text?, language?, size?, fps?, seconds?, pictures?, auto?, again?}` Begin a film from what the user told and their pictures; kept in the document and as story.json + script.txt in the story's folder
- `story.set {title?, text?, cast?, places?, scenes?, script?, order?, pictures?, setup?, film?, seconds?, size?, fps?, language?, auto?}` Change any part, merged by name; `null` takes away
- `story.info {scene?, panels?}` The story as it is, or the script of one scene
- `story.check {}` One list of what is open, the most important first, each with what to do; and how long the film becomes
- `story.sheet {scenes?, path?, engine?}` One picture to approve: cast beside their pictures, places, every shot (beside its panel) with what is said
- `manga.open {files, direction?, double?, pages?, add?, again?, title?}` Pages (pictures, folder, .cbz, .pdf) become panels in reading order with their bubbles, shown with numbers
- `manga.page {page? | pages?, plain?}` Pages with numbers, one picture each · `manga.panel {panel? | page?, plain?}` Panels in full size, bubbles numbered
- `manga.fix {page, order?, merge?, split?, add?, remove?, panels?, double?}` Correct what was found
- `manga.read {panels}` Write down who is in a panel, what is said word for word, what happens · `manga.script {pages?, again?}` One shot per panel, framed like the drawing, in the printed order
- `character.like {name, image? | panel?, box?, look?, points?, measure?, side?, angle?, size?, role?, voice?}` Build a member of the cast after a picture: you choose the words, the colours are measured; shows both side by side
- `place.like {name, image? | panel?, box?, build?, marks?, horizon?, distance?, eye?, time?, camera?}` A place after a picture: built from operators, or (without `build`) the picture itself as painted surroundings
- `place.painted {image, horizon?, distance?, eye?, angle?, name?}` The picture as ground and backdrop around [0, 0]
- `voice.setup {confirm?, from?}` Install the program that speaks: lists size, source and licences first · `voice.list {}` Voices of the story, languages, what is installed
- `voice.cast {voices?, takes?}` Give people their voices, described in words, and hear one sentence of each
- `voice.say {text?, voice?, how?, speed?, language?, path?, scenes?, take?, again?}` Speak all lines of the story that have no sound yet, or one text into a file
- `story.film {quality?, scenes?, look?, go?, minutes?, again?, speak?, path?}` The film in four steps: animatic, keys, preview, final; kept shot by shot, only changed shots are made again

## Parametric assets, history
- `recipe.list {search?}` The library of parametric assets: chairs, trees, houses, vehicles... and your own
- `recipe.info {name? | object?, steps?}` Inputs of a recipe with their ranges, or of an asset in the scene with its present values
- `recipe.run {name, called?, location?, rotation?, scale?, parent?, collection?, inputs?...}` Place an asset; its inputs can also stand next to `name`
- `recipe.set {objects?, inputs?...}` Change inputs of placed assets; what was changed by hand is kept
- `recipe.unlink {objects?}` Turn assets into plain objects
- `recipe.do {steps, vars?}` Several steps as one, with expressions, `$repeat`, `$if`
- `recipe.save {name, steps, inputs?, vars?, notes?, about?, tags?, overwrite?}` Save steps as an asset in the user's library · `recipe.delete {name}`
- `recipe.steps {last?, search?}` What was done to this document, step by step
- `recipe.change {step, params, replace?}` Change an earlier step and do everything after it again
- `recipe.insert {before, op, params?}` · `recipe.remove {steps}` · `recipe.move {step, to}` · `recipe.disable {steps, disable?}` · `recipe.fold {keep?}`
- `data.patch {data, select?}` Change any data by JSON; hand edits are kept in the history in this form

## Versions and variants
- `version.save {name?, note?, overwrite?}` Keep the document as it is now, inside the same file
- `version.list {picture?, path?}` · `version.open {name}` · `version.rename {name, to?, note?}` · `version.remove {versions}`
- `version.compare {a, b?, picture?, path?}` What is different, in words, numbers and side by side in a picture
- `version.take {from, objects, copy?}` Bring single objects over from a version
- `version.vary {recipe? | object? | operators?, count?, seed?, spread?, inputs?, path?}` Many variants in one numbered picture
- `version.pick {number, location?, name?}` Take one of them · `version.breed {parents, count?, seed?, spread?, path?}` Mix two into new ones

## Models from pictures and words (`gen.*`; run on this computer, need an NVIDIA card with 6 GB free and a download)
- `asset.create {picture | words, path?, name?, kind?, height?, moves?, faces?, texture?, quality?, style?, engine?, held?, head?, detail?, joints?, redo?, until?, seed?, location?}` A finished game asset from a picture or a few words: neutral pose drawn first, clean light model, what it holds as an object of its own, skeleton, movements, files, preview.png and report.json. Keeps every step in the folder and goes on where it stopped
- `asset.check {object?, kind?, faces?, texture?, height?, engine?}` Is it ready for a game? Holes, loose and hidden pieces, material, textures, size, ground, pivot, weights, stiff armour, loops, sliding feet, limbs through the body; each finding with a call that repairs it
- `asset.join {body, head?, hands?, faces?, size?}` Put a finer head, made alone, on a generated body, and hands with five fingers into its sleeves: one mesh, one material
- `asset.face {object?, from?, faces?}` Give a stiff head eyeballs, lids, a mouth that opens and 17 expressions (VRM names)
- `asset.detail {object?, words?, materials?, amount?, texture?, views?, seed?, plan?}` Fine surfaces for any finished, textured model: leather grain, stitched seams, scratches, dents, pores as colour, relief and roughness. Close-ups from all sides are drawn again by the picture model; shape, UV map and the colours of larger areas stay. `plan: true` tells in seconds what it takes everything for; `asset.create {"detail": true}` does it as a step. Eyes and toon figures stay as they are
- `asset.hair {object?, bones?, stiffness?}` Pony tails, plaits and long strands of a figure with a skeleton get bones and swing
- `asset.drape {object?, from?}` Aprons, coats, robes and skirts that are one piece with the model hang from the belt and lie on the legs instead of bending with them; trousers stay as they are (`changed: false`)
- `asset.repair {object?, checks?, kind?, faces?, texture?, height?, engine?}` Do what asset.check proposes, one call after another, and measure after each: only what removes a fault and makes nothing else worse stays. An empty `repaired` means that nothing changed; `stays` says what is still wrong and why
- `asset.list {path}` Assets of a folder, newest first, with picture, size, triangles; the folder of one asset gives every step with seconds and pictures, what runs now and what failed
- `asset.open {path, location?}` An asset made before back into the scene, with skeleton, parts and moves; the moves keep their seconds, whatever pictures a second the scene has
- `gen.status` · `gen.setup {for?, confirm?, from?}` What would be downloaded, from where, how big, which licence; loads only with `confirm: true`; `for`: draft, good, views, words, motion, guided, asset (all that asset.create needs, with the networks that find joints), all
- `gen.model {image | images: [{path, angle}], name?, quality?, faces?, texture?, height?, seed?, location?, style?, symmetric?, quads?, keep_raw?, raw?, sheet?}` A finished object from a picture of one thing: on the ground, facing -Y, closed, even quads or (for detailed shapes) triangles, one material; with a sheet to judge by and how alike it is
- `gen.variants {image, count?, ...}` Several, keeps the one that is most alike · `gen.scene {image, most?, regions?, ...}` 2 to 6 separate things of one picture, each where it stands
- `gen.texture {object?, image, quality?, texture?, seed?}` New colours for a shape that exists · `gen.refine {object?, image | images, texture?}` Paint what pictures show (a face, letters, the back) into its textures
- `gen.from_scene {collection | objects, prompt?, strength?, angle?, ...}` A blockout of boxes becomes a detailed model · `gen.image {prompt, for_model?, path?, width?, height?, seed?, image?, strength?}` A picture from words
- `gen.repaint {prompt, image?, strength?, mask?, tries?, seed?, width?, height?, path?, compare?}` The render (or a picture) painted over in the look of the words; `mask` is a file or `{"objects": "Mira", "grow": 8}`
- `gen.motion {guide, keys: {"1": "runs.png", "17": "brakes.png"}, prompt, place?, parts?, redo?, keep_keys?, crisp?, hold?, repeat?, first?, last?, seed?, path?, width?}` The movement of a shot (folder of `film.guides`) as drawn film: the model only draws the figures between the painted keys, on the painted place; 12 drawings a second, 6 to 8 of them in 4 to 11 minutes, then with crisp lines; finished parts are kept; `soft` names smeared drawings, the pictures of the keys are drawn by the model too in the end (`keep_keys: true` shows the paintings); `redo: [15, 17]` draws bad ones again, `jumps` names keys that do not fit
- `gen.motion {from, to?, prompt, seconds?, seed?, path?, trim_start?, width?}` Without a scene: a clip of up to 2 seconds out of one painted picture, or between two, with a sheet and with how long it stands still

## Models that move, and seeing (`vision.setup` downloads the networks, they run on the processor)
- `asset.rig {object?, kind?, joints?, points?, stiff?, held?, name?, fingers?, replace?, picture?}` Whatever it is gets what makes it move: people, animals, birds and plants a skeleton with weights, chests, cars and windmills parts of their own that turn around their hinge or axle
- `character.rig {object?, joints?, points?, fingers?, name?, replace?, picture?}` The same for people only
- `motion.from_video {video, character?, person?, start?, end?, frame_start?, ...}` The movement of a person in a film as an action · `camera.match {image, lines?, points?, height?, lens?, ...}` The camera and light of a photo · `image.depth {image, kind?, range?, output?}` How far away everything in a picture is
- `vision.setup {models?, confirm?}` Which networks there are, from where, how big, which licence; loads only with `confirm: true`. Needed for rigging people with their default `joints`; terms: `docs/licences.md`

## Clay
- `clay.add {shapes, object?, before?, name?, location?..., material?, roughness?, detail?}` Model with solids that melt into each other; always one closed surface
- `clay.set {object?, shapes?, detail?, render_detail?, adaptive?}` Change shapes: only the fields given
- `clay.remove {object?, shapes}` · `clay.order {object?, shape, before?}` · `clay.info {object?}`
- `clay.to_mesh {objects?, faces?, keep?}` Make it an ordinary mesh with about this many faces

## Check
- `scene.check {only?, skip?, fix?, ignore?}` Floating, sunken, intersecting, wrong size for the name, camera, light, contrast, z-fighting, textures, normals, expression; each finding with a call that repairs it
- `scene.check_parts {objects?, frame_start?, frame_end?, every?, touch?, depth?, ignore?, fix?, picture?}` Look at every frame for parts that float, come loose or run into each other; `fix` closes gaps

## Window
- `view.show {objects?, direction?, camera?, shading?, workspace?}` Turn the open window to something, so that the person sees it. A window that shows an agent's work follows it until the person turns the view

## Physics
- `rigidbody.add {objects, type?, material?, mass?, shape?, friction?, bounce?, velocity?, spin?...}` · `rigidbody.set` · `rigidbody.remove`
- `cloth.add {object, preset?, pin?, wind?, detail?, settings?}` (cotton, silk, leather, denim, rubber, flag, cape, skirt, balloon) · `cloth.remove` · `collision.add {objects, thickness?, friction?}` · `collision.remove`
- `particles.add {preset?, object?, location?, amount?, size?, color?, settings?}` (snow, rain, sparks, smoke, petals, confetti, dust, bubbles, fireworks, magic) · `particles.set` · `particles.remove`
- `force.add {type, strength?, location?...}` · `force.remove` · `spring.add {bones?, preset?...}` (hair, ribbon, skirt, tail, ears) · `spring.remove`
- `sim.bake {objects?, frame_start?, frame_end?}` · `sim.info` → what moves by physics, and warnings
- `sim.shatter {objects?, pieces?, pattern?, hit_by?, frame?, at?, force?, material?, inside?, rough?, physics?, seed?, picture?}` Break things into pieces that fit, in the moment they are hit, and let physics scatter them

## Sound, film, render
- `sound.add {path?, sound?, frame?, frame_end?, volume?, offset?, fade_in?, fade_out?, repeat?, speech?, duck?, pan?, pitch?, link?, channel?, name?}` Put a sound file on the time line: WAV, MP3, OGG, FLAC, M4A, Opus or the sound of a video
- `sound.info {sound, fps?, band?, frame_start?, frame_end?}` What is in a sound: length, loudness, tempo, beats, hits, silence, speech
- `sound.make {kind, frame?, until?, frame_end?, seconds?, pitch?, seed?, volume?, pan?, fade_in?, fade_out?, duck?, channel?, name?, path?}` Make a sound effect without any file
- `sound.music {mood, bpm?, seconds?, seed?, frame?, volume?, drums?, melody?, repeat?, frame_end?, fade_in?, fade_out?, duck?, channel?, name?, path?}` Make music for a mood: chords, bass, drums and a tune, with a proper end
- `sound.animate {sound, path, low, high, kind?, name?, band?, release?, frame_start?, frame_end?}` Let something move with a sound
- `subtitle.add {text, frame_start, frame_end?, style?, font?, size?, color?, outline?, outline_color?, background?, speaker?, location?, typewriter?, fade_in?, fade_out?, channel?, name?}` Add text over the picture
- `subtitle.load {path?, text?, frame?, replace?, style?, font?, size?, color?, outline?, outline_color?, background?}` Load subtitles from an .srt or .vtt file, or from text in one of these formats
- `subtitle.save {path, all?}` Save the subtitles as .srt or .vtt, for YouTube and players, or for translation
- `effect.add {effect, frame_start, frame_end?, strength?, color?, center?, target?, seed?, step?, fade_in?, fade_out?, channel?, name?}` Add a screen effect, drawn as in anime
- `strip.add {type, frame_start?, frame_end?, path?, image?, scene_frame_start?, offset?, color?, location?, scale?, opacity?, fade_in?, fade_out?, channel?, name?}` Put another scene, a film, a picture or a colour card on the time line
- `strip.set {strips, frame?, frame_start?, frame_end?, channel?, mute?, fade_in?, fade_out?, name?, settings?}` Change strips: move, cut, fade, mute, rename
- `strip.split {strip, frame}` Cut a strip in two at a frame
- `strip.remove {strips}` Take strips off the time line
- `strip.list {frame?, type?}` Everything on the time line in order of time, with what is wrong with it
- `film.render {path?, frame_start?, frame_end?, frame_step?, engine?, samples?, width?, height?, scale?, motion_blur?, sound?, loudness?, codec?, quality?, resume?}` Render the animation to a film with sound, or to pictures
- `film.contact_sheet {path?, frames?, count?, frame_start?, frame_end?, columns?, width?, movie?, engine?, samples?}` Frames of the film side by side on one picture, with their numbers
- `render.image {path?, camera?, frame?, engine?, samples?, width?, height?, transparent?}` · `render.settings {...}` · `render.devices {}`
- `grade.set {strip?, look?, look_strength?, shadows?, midtones?, highlights?, exposure?, contrast?, saturation?, temperature?, tint?, curve?, red?, green?, blue?, lut?, lut_strength?, reset?, picture?}` Colours of the picture or of one strip: looks, three wheels, curves, .cube tables; shows before and after
- `grade.match {reference, strip?, strength?, only_color?}` Give the scene or a strip the colours of another picture
- `grade.scopes {image?, strip?}` Waveform, RGB parade, vectorscope, histogram, and in words what is wrong
- `grade.lut {path, strip?, size?}` Write the colour changes as a .cube table
- `comp.key {path?, strip?, color?, range?, soft?, spill?, frame_start?, scale?, location?, off?}` Take a green or blue screen away and lay the film over the scene
- `comp.cutout {layers, folder?, frame?, width?, height?, samples?, whole?, mattes?}` Render the scene in layers cut out by object names, as transparent PNGs
- `comp.merge {layers, path?, grade?}` Lay pictures over each other: blend modes, mattes, blur, colours for each
