"""Compares the open document with what Blender made of the same script: check.py folder name"""

import json
import re
import sys

folder, name = sys.argv[1:3]
sys.path.insert(0, folder)
import compare
import dump

want = json.load(open(folder + "/data/blender.json"))[name]
differs, needs = compare.expected(open(f"{folder}/scripts/{name}.py").read())
for d in compare.diff(want, dump.dump()):
    if not any(re.search(e, d) for e in differs):
        print(d)
