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
