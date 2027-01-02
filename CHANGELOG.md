# Next version

For people who know ZBrush, Substance Painter, Marmoset, Maya, Houdini, Nuke or DaVinci Resolve: `genga help` with the guide `programs` says which call does the same here.

- **Faster rendering:** films in PATH are 10 to 20 times faster on an NVIDIA RTX card, films in FAST about twice. A quarter of the pixels is traced and the AI draws the full size; `"upscale": false` in `film.render` traces every pixel as before. For single pictures it is `render.settings` with `"upscale": "ON"`. Materials with edge and corner masks also cost about a third less than before.
- **Sculpting:** patterns (scratches, dents, pores, scales, knurls or a picture) for brushes and for whole surfaces, stamps, levels from coarse to fine, layers that can be turned up and down, face groups with names.
- **Machine parts:** welds, hoses, chains, crawler tracks, belts and bolts along a line (`mesh.along`), and ten ready-made parts such as a diesel engine, a hydraulic cylinder, gears and a crawler track.
- **Machines that move:** hinges, pistons, gears, wheels, ropes and tracks in one call each (`rig.mechanism`). `scene.check_parts` looks at every frame and finds parts that float, come loose or run into each other.
- **Materials in layers:** `material.layers` puts materials on top of each other with masks that follow the shape: edges, corners, streaks, scratches, stripes, pictures.
- **Clean textures:** `mesh.uv_parts` gives every part of a model the same number of pixels per metre and reports overlaps. New materials: cast iron, machined steel, weld, wire rope, hose rubber, paint.
- **Fine surfaces:** `asset.detail` draws leather grain, seams, scratches and pores on a finished model. Needs an NVIDIA card.
- **Breaking:** `sim.shatter` breaks things into pieces that fit, in the moment they are hit. Bricks and wood grain stay as they were.
- **Colours of the picture:** looks, colour wheels, curves, `.cube` tables, matching another picture, and scopes that say in words what is wrong (`grade.*`).
- **Layers of the picture:** green screen (`comp.key`), things cut out by name (`comp.cutout`), laid over each other (`comp.merge`). `.exr` files have Cryptomatte.
- **Show it:** `file.web_page` writes one page that everybody can turn and inspect in a browser.
- **Blender files:** `file.export` with `.blend` keeps modifiers, node materials, skeletons, movement, lights and cameras.

# Genga 0.1.0

The first public version.

- **Ready-made things:** furniture, props, vehicles, trees, plants, rocks, and building kits for a dungeon and a village. They need no graphics card and no download.
- **From a picture or words:** characters, animals and objects, with skeleton and movements. Needs an NVIDIA card with about 6 GB free and a download of about 20 GB, which Genga asks about first.
- **For Godot 4:** a `.glb` and a finished `.tscn` scene with collision. Files for Unity and Unreal are written too, but nobody has opened them in those programs yet.
- **For AI agents:** the same commands through MCP, the command line and Python.

**Start:**
```
curl -L https://github.com/zjeref/genga/releases/latest/download/genga-linux-x86_64.tar.gz | tar xz
cd genga && ./genga doctor && ./genga
```

Linux only (on Windows inside WSL 2). What does not work well yet is in `docs/limits.md`; the licences of the downloaded models are in `docs/licences.md`.
