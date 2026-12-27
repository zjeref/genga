"""Genga's own operators, with angles in degrees:

    import genga
    genga.ops.object.add(type="sphere", name="Ball", location=(0, 0, 1))
    genga.ops.place.on(objects="Cup", target="Table")
    genga.help("bevel")          # what there is for it
    genga.look("/tmp/look.png")  # a quick picture
"""

import _genga as K


class Result(dict):
    """The answer of an operator; its fields work as attributes too."""

    def __getattr__(self, n):
        try:
            return self[n]
        except KeyError:
            raise AttributeError(f"the result has no \"{n}\"; it has: {', '.join(self) or 'nothing'}") from None


def _plain(v):
    if hasattr(v, "_n") and hasattr(v, "_k"):
        return v.name
    if isinstance(v, dict):
        return {k: _plain(x) for k, x in v.items()}
    if hasattr(v, "__fspath__"):
        return v.__fspath__()
    if hasattr(v, "__iter__") and not isinstance(v, str):
        return [_plain(x) for x in v]
    return v


def call(name, params=None, **more):
    """Run an operator: genga.call("object.add", type="cube") or genga.call("object.add", {"type": "cube"})."""
    import sys

    p = {k: _plain(v) for k, v in {**(params or {}), **more}.items()}
    b = sys.modules.get("bpy")
    if b:
        b._meshes.flush()
    r = K.call(name, p)
    if b:
        b._rna.sync()
    for w in r["warnings"]:
        print("Warning:", w)
    v = r["result"]
    return Result(v) if isinstance(v, dict) else v


class _Operator:
    def __init__(self, name):
        self._name = name

    def __call__(self, *args, **params):
        if args:
            raise TypeError(f"genga.ops.{self._name}() takes named arguments; genga.help(\"{self._name}\") lists them")
        return call(self._name, params)

    def __repr__(self):
        return help_text(self._name)

    @property
    def __doc__(self):
        return help_text(self._name)


class _Group:
    def __init__(self, name):
        self._g = name

    def __getattr__(self, n):
        if n.startswith("__"):
            raise AttributeError(n)
        full = f"{self._g}.{n}"
        names = K.ops()
        if full not in names:
            import difflib

            m = difflib.get_close_matches(full, names, 3, 0.5)
            raise AttributeError(f"Genga has no operator {full}" + (f"; did you mean {', '.join(m)}?" if m else f". {self._g} has: {', '.join(x.split('.')[1] for x in names if x.startswith(self._g + '.'))}"))
        return _Operator(full)

    def __dir__(self):
        return [x.split(".")[1] for x in K.ops() if x.startswith(self._g + ".")]


class _Ops:
    def __getattr__(self, n):
        if n.startswith("__"):
            raise AttributeError(n)
        g = {x.split(".")[0] for x in K.ops()}
        if n not in g:
            raise AttributeError(f"genga.ops has no group '{n}'; there are: {', '.join(sorted(g))}")
        return _Group(n)

    def __dir__(self):
        return sorted({x.split(".")[0] for x in K.ops()})


ops = _Ops()


def open(path):
    """Open a document: `.genga`, or whatever file.open reads."""
    return call("file.open", path=path)


def new():
    """Start over with an empty scene, a camera and a light."""
    return call("file.new")


def save(path=None):
    """Save the document, with everything the script did so far."""
    import sys

    b = sys.modules.get("bpy")
    if b:
        b._finish(False)
    return call("file.save", {"path": path} if path else {})


def help_text(what=None):
    names = K.ops()
    if not what:
        return "Operators (genga.help(name) shows one):\n" + "\n".join("  " + n for n in names)
    if what not in names:
        l = K.op_search(what)
        if not l:
            return f"no operator fits \"{what}\"; genga.help() lists all"
        return "\n".join(f"  {n:28} {s}" for n, s in l)
    d = K.op_help(what)
    s = d["schema"]
    need = s.get("required", [])
    out = [f"genga.ops.{what}(" + ", ".join(k if k in need else k + "=" for k in s.get("properties", {})) + ")", d["doc"].strip()]
    for k, v in s.get("properties", {}).items():
        t = v.get("type") or (v.get("$ref") or "").rpartition("/")[2] or "/".join(str(x.get("type") or (x.get("$ref") or "").rpartition("/")[2]) for x in v.get("anyOf", v.get("oneOf", ())))
        t = "/".join(x for x in t if x != "null") if isinstance(t, list) else t.replace("/null", "")
        out.append(f"  {k}: {t}" + ("" if k in need else " (optional)") + (f"  {v['description']}" if v.get("description") else ""))
    return "\n".join(out)


def help(what=None):
    """Print what an operator does and takes, or which operators fit some words."""
    print(help_text(what))


def look(path=None, width=960, height=540, **more):
    """A quick picture of the scene through its camera; gives the path of the PNG."""
    if path is None:
        import os
        import tempfile

        path = os.path.join(tempfile.gettempdir(), "genga-look.png")
    call("render.image", path=path, width=width, height=height, **more)
    return path
