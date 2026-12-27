"""Runs the scripts in the real Blender and stores what they make in data/blender.json:
refblender reference.py [names...]"""

import json
import os
import sys
import traceback

import bpy

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import dump

OUT = os.path.join(HERE, "data", "blender.json")
names = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else [a for a in sys.argv[1:] if not a.startswith("-")]
have = json.load(open(OUT)) if os.path.exists(OUT) else {}
scripts = sorted(f[:-3] for f in os.listdir(HERE + "/scripts") if f.endswith(".py"))
for n in names or scripts:
    f = f"{HERE}/scripts/{n}.py"
    bpy.ops.wm.read_factory_settings(use_empty=False)
    for h in (bpy.app.handlers.frame_change_pre, bpy.app.handlers.frame_change_post):
        h.clear()
    try:
        exec(compile(open(f).read(), f, "exec"), {"__name__": "__main__", "__file__": f})
        have[n] = dump.dump()
    except BaseException:
        print("FAILED", n, traceback.format_exc()[-600:], flush=True)
        have.pop(n, None)
with open(OUT, "w") as o:
    o.write("{\n" + ",\n".join(f'"{n}": ' + json.dumps(have[n], separators=(",", ":")) for n in scripts if n in have) + "\n}\n")
print(len(have), "scripts stored")
