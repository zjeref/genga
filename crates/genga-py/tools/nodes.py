"""Makes python/bpy/_nodedefs.py: names, sockets and defaults of Blender's shader nodes, from what
Blender's own API reports (nodes.json, nodeprops.json: see the report of builder P1)."""

import json
import os
import sys

ref = sys.argv[1]
nodes = json.load(open(os.path.join(ref, "nodes.json")))
props = json.load(open(os.path.join(ref, "nodeprops.json")))


def num(v):
    if isinstance(v, float):
        return float(f"{v:.6g}")
    return [num(x) for x in v] if isinstance(v, list) else v


out = ['"""Made by tools/nodes.py; do not edit. Blender\'s shader nodes: type, label, inputs and outputs', "(name, identifier, type, default, shown), settings with their defaults.\"\"\"", "", "NODES = {"]
for k, d in nodes.items():
    p = props[k]
    if "err" in p:
        continue

    def socks(l):
        return "(" + "".join(f"({n!r}, {i!r}, {t!r}, {num(v)!r}, {e})," for n, i, t, v, e in l) + ")"

    s = {n: num(v) for n, (t, v) in p["props"].items() if n not in ("texture_mapping", "color_mapping", "image_user", "color_ramp", "mapping", "image", "node_tree")}
    out.append(f"    {k!r}: ({p['type']!r}, {p['label']!r}, {socks(d['in'])}, {socks(d['out'])}, {s!r}),")
out.append("}")
open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "../python/bpy/_nodedefs.py"), "w").write("\n".join(out) + "\n")
