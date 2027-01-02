---
name: genga
description: Build, animate and render 3D scenes with Genga through its MCP tools (genga_run, genga_look, genga_scene, genga_render, genga_film, genga_help, genga_python). Use when the user wants a 3D scene, model, product picture, animated logo, anime clip, turntable or film, wants to change a .genga, glb, obj or vrm file, or has the Genga window open.
---

# Genga

Genga is a 3D suite: modelling, materials, light, animation, physics, film editing, rendering. You drive it with a few tools; more than 300 operators run inside `genga_run`. If the Genga window is open you work in it and the user watches.

## Way of working

1. `genga_scene {}` first: what is there, whose document it is.
2. Plan in metres with real sizes (seat 0.45, table 0.74, door 2.0, storey 2.7, person 1.7). Write down the parts.
3. Look up operators you have not used: `genga_help {"operator": ["place.on", "light.rig"]}` or `genga_help {"query": "round the edges"}`. Do not guess parameters.
4. Build one part at a time: one `genga_run` with 5 to 30 steps and `"look": "sheet"`. All or nothing; an error names the step, repair it with `{"fix": {"3": {...}}}`.
5. Look with your own eyes after every part and compare with the plan. Read the notes under the picture.
6. Materials (`material.add` presets), then light (`light.rig`), then camera (`camera.frame`), then `genga_look {}`.
7. `genga_render {"path": "out.png"}`, `file.save`. Show the picture to the user.

```json genga_run
{"ops": [
  {"op": "scene.clear"},
  {"op": "object.add", "type": "rounded_box", "name": "Top", "size": [1.4, 0.8, 0.04], "location": [0, 0, 0.72]},
  {"op": "object.add", "type": "cylinder", "name": "Leg", "size": [0.05, 0.05, 0.7], "location": [0.62, 0.32, 0.35], "parent": "Top"},
  {"op": "object.mirror", "objects": "Leg", "axis": "x", "center": [0, 0, 0]},
  {"op": "object.mirror", "objects": "Leg*", "axis": "y", "center": [0, 0, 0]},
  {"op": "material.add", "preset": "wood", "objects": ["Top", "Leg*"]},
  {"op": "light.rig", "preset": "studio"},
  {"op": "camera.frame", "direction": "three_quarter"}
], "look": true}
```

## Facts

- Z is up, metres, degrees, frames from 1. The front of things faces -Y. `location` is the middle of a shape.
- `size` is the finished size. Use `place.on`, `place.drop`, `place.ring`, `place.grid`, `camera.frame` instead of arithmetic.
- Name everything; `objects` takes a name, a list or a pattern like `"Chair*"`.
- What has no operator is a property: `prop.get`, `prop.set`.
- `genga_python` for loops, random scatter and formulas.

## Quality

- A picture that is only correct is not finished: check proportions, contact with the ground, light with a direction, one clear subject, no large empty third.
- `rounded_box` or a BEVEL modifier for made things; perfectly sharp edges look false.
- Real colours are dull; keep one strong colour for the subject.
- Judge a film by `genga_look {"frames": 8}` before `genga_film`.

## Guides

`genga_help {"topic": "start"}` and: modeling, assets, materials, light-camera, animation, anime, story (a story or a manga becomes a film), film, python, recipes, troubleshooting, programs (you know ZBrush, Substance, Marmoset, Maya, Houdini, Nuke or Resolve: the call here). Read the one that fits the job before you begin; `"materials#Glass"` style gives one part.

Do not clear, rename or save over what the user made unless asked.
