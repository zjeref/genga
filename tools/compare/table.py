"""Cut a folder recorded by nodes.py or surface.py down to a few points per case, for the unit tests.

    python table.py <recorded folder> <crates/genga-render/tests/blender/...>
"""
import array, json, os, shutil, sys

src, dst = sys.argv[1:3]
os.makedirs(dst, exist_ok=True)


def floats(name):
    a = array.array("f")
    a.frombytes(open(os.path.join(src, name), "rb").read())
    return a


def pick(v, points, n):
    """The parts of `v` that belong to some of its `n` points."""
    w = len(v) // n
    return [float(f"{x:.9g}") for p in points for x in v[p * w:(p + 1) * w]]


def write(name, doc, values):
    json.dump(doc, open(os.path.join(dst, name + ".json"), "w"), separators=(",", ":"))
    array.array("f", values).tofile(open(os.path.join(dst, ("values" if name == "cases" else name) + ".f32"), "wb"))


if os.path.exists(os.path.join(src, "cases.json")):
    doc = json.load(open(os.path.join(src, "cases.json")))
    v = floats("values.f32")
    n = len(doc["points"]["u"])
    # Alpha after Color of the same node stays: Blender treats the pair as one
    points = [37, 260, 611, 902]
    keep, values, files = [], [], set()
    seen = {}
    for i, c in enumerate(doc["cases"]):
        # noise far from the origin and repeated settings add nothing here
        k = (c["type"], c["output"], json.dumps(c["props"], sort_keys=True))
        seen[k] = seen.get(k, 0) + 1
        if seen[k] > 2:
            continue
        keep.append(c)
        values += pick(v[i * n * 3:(i + 1) * n * 3], points, n)
        if "image" in c["props"]:
            files.add(c["props"]["image"]["file"])
    for f in files:
        shutil.copy(os.path.join(src, f), dst)
    write("cases", {"points": {k: pick(x, points, n) for k, x in doc["points"].items()}, "cases": keep}, values)
    print(len(keep), "cases")
else:
    doc = json.load(open(os.path.join(src, "surface.json")))
    v = floats("surface.f32")
    at, values = 0, []

    def known(c):
        """Not comparable: see the notes in surface.py."""
        t = json.dumps(c)
        return c["out"] == "Ray Length" or '"axis": "X"' in t or '"axis": "Y"' in t or "Bump" in t and ("@C.Window" in t or "@C.Normal" in t)

    for s in doc["shapes"]:
        n = s["count"]
        points = [n // 5, n // 2 + 7, n * 4 // 5]
        for c in doc["cases"]:
            if not known(c):
                values += pick(v[at:at + n * 3], points, n)
            at += n * 3
        s["fields"] = {k: pick(x, points, n) for k, x in s["fields"].items()}
        s["count"] = len(points)
    doc["cases"] = [c for c in doc["cases"] if not known(c)]
    shutil.copy(os.path.join(src, "dots.exr"), dst)
    write("surface", doc, values)
    print(len(doc["cases"]) * 3, "cases")
