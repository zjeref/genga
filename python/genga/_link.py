"""Starts Genga in the background and hands `bpy` and friends through to it: one JSON object per line."""

import atexit
import importlib.abc
import importlib.util
import json
import os
import shutil
import subprocess
import sys
import types

_process = None
_sources = {}
_program = None
NOT_FOUND = "the program `genga` was not found; put it into the PATH or set the environment variable GENGA to it"
HERE = {"bpy", "bmesh", "mathutils", "bpy_extras", "gpu", "gpu_extras", "blf", "bl_math"}


def find():
    p = os.environ.get("GENGA") or shutil.which("genga") or os.path.expanduser("~/.local/bin/genga")
    if not os.path.isfile(p):
        raise RuntimeError(NOT_FOUND)
    return p


def start(package=None):
    """Start the program once; `package` gets the names of its `genga` module."""
    global _process
    if _process is None:
        _process = subprocess.Popen([find(), "pipe"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding="utf-8", bufsize=1 << 16)
        try:
            _sources.update(ask({"sources": True}))
        except (RuntimeError, ValueError):
            stop()
            raise RuntimeError(f"{find()} is another program or too old: it does not know `genga pipe`") from None
        sys.modules["_genga"] = _Genga("_genga")
        atexit.register(stop)
    package = package if package is not None else sys.modules["genga"].__dict__
    if "ops" not in package:
        exec(compile(_sources["genga/__init__.py"], "<genga>/genga/__init__.py", "exec"), package)
    return True


def stop():
    global _process
    p, _process = _process, None
    if p is not None:
        p.stdin.close()
        p.wait(10)


def ask(request):
    p = _process
    if p is None or p.poll() is not None:
        raise RuntimeError("Genga has ended; what was not saved is gone")
    p.stdin.write(json.dumps(request, separators=(",", ":"), default=plain) + "\n")
    p.stdin.flush()
    line = p.stdout.readline()
    if not line:
        raise RuntimeError("Genga ended while it worked on this")
    a = json.loads(line)
    if "out" in a:
        sys.stdout.write(a["out"])
    if "error" in a:
        raise RuntimeError(a["error"])
    return a["ok"]


def plain(o):
    """What a value looks like from the outside: vectors give their numbers, objects their name."""
    for n in ("_v", "_m", "_n"):
        v = getattr(o, n, None)
        if v is not None:
            return v
    if hasattr(o, "tolist"):  # NumPy
        return o.tolist()
    if hasattr(o, "__iter__"):
        return list(o)
    raise TypeError(f"cannot use a {type(o).__name__} here")


def flat(v, out, sizes=None):
    """All numbers in nested sequences; `sizes` gets the length of every inner one."""
    if hasattr(v, "tolist"):
        v = v.tolist()
    for x in v:
        if isinstance(x, (int, float)):
            out.append(x)
            continue
        if not isinstance(x, (list, tuple)):
            x = plain(x)
        n = len(out)
        flat(x, out)
        if sizes is not None:
            sizes.append(len(out) - n)
    return out


class _Genga(types.ModuleType):
    """The module `_genga` that the shim is written against."""

    local = False

    def print(self, s):
        sys.stdout.write(s)

    def mesh_pydata(self, name, verts, edges, faces):
        sizes = []
        faces = flat(faces, [], sizes)
        return ask({"fn": "mesh_pydata", "args": [name, flat(verts, []), flat(edges, []), faces, sizes]})

    def bvh_new(self, verts, polygons):
        sizes = []
        polygons = flat(polygons, [], sizes)
        return ask({"fn": "bvh_new", "args": [flat(verts, []), polygons, sizes]})

    def mesh_normals(self, verts, polygons):
        sizes = []
        polygons = flat(polygons, [], sizes)
        return ask({"fn": "mesh_normals", "args": [flat(verts, []), polygons, sizes]})

    def __getattr__(self, name):
        if name.startswith("__"):
            raise AttributeError(name)

        def f(*args):
            return ask({"fn": name, "args": args})

        f.__name__ = name
        setattr(self, name, f)
        return f


class _Finder(importlib.abc.MetaPathFinder, importlib.abc.InspectLoader):
    """Imports bpy, bmesh, mathutils... from the texts that the program sent."""

    def find_spec(self, name, path=None, target=None):
        if name.partition(".")[0] not in HERE:
            return None
        start()
        base = name.replace(".", "/")
        for f in (base + "/__init__.py", base + ".py"):
            if f in _sources:
                return importlib.util.spec_from_loader(name, self, origin=f"<genga>/{f}", is_package=f.endswith("__init__.py"))
        return None

    def is_package(self, name):
        return name.replace(".", "/") + "/__init__.py" in _sources

    def get_source(self, name):
        base = name.replace(".", "/")
        return _sources.get(base + "/__init__.py") or _sources[base + ".py"]

    def get_code(self, name):
        return compile(self.get_source(name), sys.modules[name].__spec__.origin if name in sys.modules else name, "exec")

    def create_module(self, spec):
        return None

    def exec_module(self, module):
        exec(compile(self.get_source(module.__name__), module.__spec__.origin, "exec"), module.__dict__)


def install():
    if not any(isinstance(f, _Finder) for f in sys.meta_path):
        sys.meta_path.insert(0, _Finder())
