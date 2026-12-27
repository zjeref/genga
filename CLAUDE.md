# Genga

A Blender-like 3D suite in Rust: modeling, materials, animation, characters, simulation, very fast ray-traced and anime-style rendering, video export. People use the window; agents use the same operators through MCP, the command line or Python (`bpy`).

## Map
| Crate | What it holds |
|---|---|
| `genga-core` | The data model: `Doc` (one open file), meshes, objects, materials, nodes, animation, `.genga` files, property paths. **Read `src/lib.rs` first.** |
| `genga-geo` | Geometry algorithms: selection, mesh editing, UVs, sculpting, modifiers, curves, text |
| `genga-sim` | Rigid bodies, cloth, particles, spring bones |
| `genga-eval` | `Doc` + frame → `EvalScene` (animation, constraints, skinning, modifiers, physics, instances) |
| `genga-kernel` | Render kernel: one `no_std` Rust source for RTX cores (OptiX), CUDA and CPU |
| `genga-render` | Devices, scene upload, shader compiler, denoising, post effects |
| `genga-video` | Video files, sound mixing, subtitles and overlays |
| `genga-io` | Import and export |
| `genga-ops` | **Every action** as an operator with JSON parameters; `Session` = document + undo |
| `genga-py`, `genga-agent`, `genga-gui`, `genga` | Python API, MCP server, window, command line: thin layers over `genga-ops` |

`docs/architecture.md` explains how the parts talk; `docs/ops.md` lists the operators.

## Rules
- Conventions are in `genga-core/src/lib.rs`: Z up, metres, radians in the data model, linear colours, Blender's names for properties and types. Operator parameters use **degrees**.
- A new feature is an operator first (`genga-ops/src/domains/`). GUI, Python and MCP get it from there. No logic in the GUI that an agent could not reach.
- Datablocks live in `Arc`s; change them through `Doc::*_mut`. Caches compare `Arc::ptr_eq`, so do not touch what you did not change.
- Errors must say how to fix the call. Use `Error::not_found` for names (it suggests the closest one).
- Same input, same output: no system randomness, no wall clock in results. Use `genga_core::Rng` with a seed.
- Never copy Blender's source code or its assets: it is GPL. Knowing its behaviour, names and defaults is fine.
- Never run rayon code while a lock is held or inside a `OnceLock` initialiser: a waiting thread steals work that needs the same lock and everything freezes. Build first, store afterwards.
- Code style: short, plain Rust. Few comments, only where the reason is not obvious. `///` on public items. No new layer or trait without a second user.
- Tests check behaviour that matters (numbers, topology, round trips), not that code runs. Mesh tests end with `mesh.validate()`.
- Pictures are checked by looking at them.

## Building
```
source ~/.cargo/env
cargo test -p genga-geo              # one crate at a time; the full workspace is big
cargo run --release -p genga -- help
tools/build-kernel.sh               # after changing genga-kernel: rebuilds the GPU code (needs nightly)
```

## Checking against the real Blender
On the maintainer's computer `~/.local/share/genga-dev/refblender script.py [args]` runs Blender 5.3.1 without a window; elsewhere `blender -b -P script.py` does the same. Use it as a black box: feed the same input, compare numbers or pictures. Do not open its files to read how something is done.
