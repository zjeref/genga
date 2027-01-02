# Genga

**One picture in, a game character out: with skeleton, movements and textures, ready for Godot.** It runs on your own computer. You use the window, or let Claude Code or another agent do it: both use the same commands.

![A samurai cat, made from one picture, walks, runs and strikes in the Genga window](docs/images/samurai-moves.gif)

*A cat from one picture. Genga drew the other sides, built the model, put in the skeleton and made the ten moves.*

| You want | You need |
|---|---|
| Props, buildings, trees, modelling | Linux, or Windows with WSL 2. No graphics card, no download |
| Characters and objects from a picture or words | Also an NVIDIA card with 8 GB, and about 20 GB of models. Genga asks before it downloads them |

> **Version 0.1.0, made by one person.** The way from a picture or a recipe to Godot is what is tested most. The other pages of the window (sculpting, animation, rendering, film) work, but treat them as experimental. What does not work well is written down in [docs/limits.md](docs/limits.md).

## Start
```
curl -L https://github.com/zjeref/genga/releases/latest/download/genga-linux-x86_64.tar.gz | tar xz
cd genga
./genga doctor        # checks graphics card, display and folders
./genga               # opens the window
```

**Your first asset, without a graphics card.** An old barrel, finished for Godot:
```
./genga call empty recipe.run '{"name": "Barrel", "as": "Old Barrel", "age": 0.7}' \
  asset.finish '{"objects": "Old Barrel", "name": "barrel"}' \
  asset.export '{"object": "barrel", "path": "game/barrel"}'
```
Copy the folder `game/barrel` into your Godot 4 project and drag `barrel.tscn` into a level. Collision is in it.

![The page with ready-made things: kits, trees, plants, rocks, furniture and vehicles](docs/images/ready-made.jpg)

## Three ways to an asset
**In the window.** Page *Assets* → *New* → choose a picture → *Make*. Afterwards look at the movements, press *Fix* where Genga found something, and *Export*.

**With an agent.** `./genga connect` shows the one line for Claude Code, Claude Desktop, Cursor and others. Then just say it:
> Make a game character from pictures/samurai.png with idle, walk, run and attack, and put it into my Godot project.

**On the command line.**
```
./genga call empty asset.create '{"picture": "samurai.png", "moves": ["idle", "walk", "attack"], "path": "out/samurai"}'
```

You get a folder with `samurai.glb`, a ready scene `samurai.tscn`, `preview.png` and `report.json`.

![A knight made from words: the picture, the model from the side, walking, running](docs/images/knight-from-words.jpg)

*Made from the words "a stout knight in full plate armour with a closed steel helmet with a red plume". Left the picture that Genga painted first, then the model, walking and running.*

![A village house in Godot, from outside and inside](docs/images/village-in-godot.jpg)

*The village kit in Godot: pieces that fit together, a door that opens, furniture from the ready-made page.*

## How long it takes
Measured on a laptop with an RTX 5060 (8 GB) and 20 processor threads, with nothing else running:

| What | Time |
|---|---|
| Character from a picture, with skeleton and ten movements | 7 to 12 minutes |
| Object from a picture | 2 to 5 minutes |
| Ready-made prop with textures | 5 to 7 seconds |
| Building kit of 19 pieces | 7 to 21 seconds, about 35 without the graphics card |

## Good pictures
One subject, whole in the picture, plain background, seen from the front or slightly from the side, with one thing in the hands at most: a sword and a shield together go wrong. Stylised figures work best; realistic people come out softer than the picture. When a result is not right, repeat only the weak step: `"redo": ["views"]` paints the side views again, `"redo": ["model"]` makes the model again.

## Can I sell a game made with it?
Ready-made things, kits and your own models: yes, no network is involved. For things from pictures, the licences of the downloaded models allow commercial use or do not exclude it, but some of those models were trained partly on data for non-commercial use. [docs/licences.md](docs/licences.md) lists every model with its terms. This is not legal advice.

## Which tool for what
- You know Blender and want everything it can do: stay with Blender; an agent can drive it through [blender-mcp](https://github.com/ahujasid/blender-mcp).
- You need exact solid parts, for example for 3D printing: [Sculta](https://github.com/wrong-nebula/sculta).
- You need characters and props that move in Godot, and you do not model: Genga.

## If you know other programs
The guide [docs/agent/programs.md](docs/agent/programs.md) says which call does what you know from ZBrush, Substance Painter, Marmoset Toolbag, Maya, Houdini, Nuke, DaVinci Resolve and Blender. An agent finds them by those words too: "smart mask", "Cryptomatte", "shot match". Work that needs the real program goes over as `.blend`, `.glb`, `.fbx`, `.exr` or `.cube`.

## Questions
**Did an AI write this?** Most of the code was written by AI coding agents, under the direction of one person who decided what to build and looked at the results. More than 800 automatic tests run on GitHub for every change; those for the window and the renderer need a graphics card and run at home.

**Windows, macOS, AMD?** Not yet. On Windows it runs inside WSL 2; for full speed there, run `python3 tools/get-optix.py` once.

**Unity, Unreal?** Genga writes files for them, but nobody has opened them in those programs yet. Tell me how it goes.

## Build it yourself
```
sudo apt install build-essential libffi-dev      # and Rust from https://rustup.rs
git clone https://github.com/zjeref/genga && cd genga
cargo build --release -p genga
```

## Learn more
- `./genga help` lists all commands; `./genga help assets` is the guide for assets.
- [docs/ops.md](docs/ops.md): every operator in one line. [docs/architecture.md](docs/architecture.md): how the program is built.
- [CONTRIBUTING.md](CONTRIBUTING.md): how to report a fault or change something.

## Licence
MIT or Apache-2.0, as you choose. The packages inside the program have their own licences: `THIRD-PARTY.txt` in the download. The font is Inter (SIL Open Font License).

Built with DINOv3.
