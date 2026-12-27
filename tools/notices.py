#!/usr/bin/env python3
"""Writes THIRD-PARTY.txt: every Rust package inside the Linux program, with its licence and the licence text.

Run in the root of the repository: python3 tools/notices.py > THIRD-PARTY.txt
"""
import json, subprocess
from collections import defaultdict
from pathlib import Path

data = json.loads(subprocess.run(
    ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", "x86_64-unknown-linux-gnu"],
    check=True, capture_output=True, text=True).stdout)
packages, nodes = {p["id"]: p for p in data["packages"]}, {n["id"]: n for n in data["resolve"]["nodes"]}
todo, inside = [next(i for i, p in packages.items() if p["name"] == "genga" and not p["source"])], set()
while todo:
    i = todo.pop()
    if i not in inside:
        inside.add(i)
        todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]

texts = defaultdict(list)
print("Genga contains these packages. Their source code: https://crates.io/crates/<name>/<version>")
print("Packages under the LGPL and the MPL are used unchanged; Genga's own source code is public, so it can be built again with")
print("another version of them. The font Inter is under the SIL Open Font License (crates/genga-fonts/fonts/OFL.txt).\n")
for p in sorted((packages[i] for i in inside if packages[i]["source"]), key=lambda p: (p["name"], p["version"])):
    name = f'{p["name"]} {p["version"]}'
    print(f'{name}: {p["license"] or "see its text below"}')
    folder = Path(p["manifest_path"]).parent
    named = {folder / p["license_file"]} if p["license_file"] else set()
    for f in sorted(named | set(folder.iterdir())):
        if f in named or f.is_file() and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE")):
            texts[f.read_text(errors="replace").strip()].append(name)
for text, names in sorted(texts.items(), key=lambda t: t[1][0]):
    print("\n" + "=" * 100 + "\n" + ", ".join(names) + "\n" + "-" * 100 + "\n" + text)
