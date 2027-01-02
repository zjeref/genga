# How Genga works

```
 window (genga-gui)   MCP server (genga-agent)   command line (genga)   Python bpy (genga-py)
          └────────────────────┴──────────┬──────────────┴───────────────────┘
                                 Session.call("object.add", {...})          genga-ops
                                          │  changes, with undo
                                         Doc                                genga-core
                                          │  Evaluator.eval(doc, frame)     genga-eval (genga-geo, genga-sim)
                                      EvalScene
                                          │  Renderer.sync + render         genga-render (genga-kernel)
                                        Frame ── post effects ── picture ── Overlay + VideoWriter  genga-video
```

**Doc** is plain data. Every datablock sits in an `Arc`, so a clone costs microseconds. Undo keeps old clones. A render thread gets its own clone and nothing needs a lock.

**Operators** are the only way things change. An operator takes JSON, checks it, edits `session.doc`, and returns JSON. If it fails, the session puts the old document back.

**EvalScene** is the answer to "what does the scene look like at frame 12.5": world matrices, final meshes, lights, camera, animated materials. Things that did not change keep the same `Arc` as last time. The renderer and the viewport upload only what is new. `RenderMesh::topology` tells them when a mesh only moved its vertices, so acceleration structures are refitted, not rebuilt.

**The kernel** is written once and compiled three times. The integrator is generic over a `Tracer`: OptiX hardware rays, a CUDA software tree, or a CPU tree. All three give the same picture. Node trees are compiled to a small bytecode that `genga_kernel::svm` runs, so editing a material never recompiles GPU code.

**What makes it fast.** What a material asks about its surroundings (edge and corner masks) is nearly always known before its program runs, so those rays are traced first and the program runs once (`integrator::ahead`). After a diffuse bounce nobody sees bumps and masks any more: every material has a second, cheaper program for that (`MaterialData::far`). And with `RenderSettings::upscale` a picture is traced with half the width and height; OptiX denoises and doubles it in one step, with the help of the last frame (`device/denoise.rs`). Ink lines, depth and ids are still made in full size.

**Files** (`.genga`) are JSON with defaults left out and short forms for common things. They are meant to be read, diffed and written by hand or by an agent. Large arrays are packed.

## Things that are easy to get wrong
- Shape key values live on the *object*, not on the mesh.
- `Object::materials` overrides single slots; use `Object::material_slot`.
- A mesh with `primitive` set is stored as a recipe. After editing its geometry call `Mesh::touch` (or use `Doc::mesh_of_mut`).
- Bones point along +Y; bone rest matrices are in armature space.
- Lights and cameras look along their local -Z.
- `EvalObject::mesh` has polygons after modifiers; `render_mesh` has triangles for drawing.
