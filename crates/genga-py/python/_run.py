"""Runs scripts: output, tracebacks, and what happens before and after each one."""

import signal
import sys
import types

import _genga

SHIM = {"bpy", "bmesh", "mathutils", "bpy_extras", "gpu", "gpu_extras", "blf", "bl_math", "genga", "_run", "numpy", "importlib", "_genga", "contextlib"}


class Out:
    """sys.stdout and sys.stderr"""

    encoding = "utf-8"
    errors = "replace"
    closed = False
    line_buffering = True
    softspace = 0
    name = "<genga>"
    mode = "w"

    def write(self, s):
        if not isinstance(s, str):
            raise TypeError(f"write() argument must be str, not {type(s).__name__}")
        _genga.print(s)
        return len(s)

    def writelines(self, l):
        for s in l:
            self.write(s)

    def flush(self):
        pass

    def isatty(self):
        return False

    def writable(self):
        return True

    def readable(self):
        return False

    def reconfigure(self, **k):
        pass

    def fileno(self):
        raise OSError("output goes to Genga, it has no file number")

    def close(self):
        pass


class In:
    encoding = "utf-8"

    def readline(self, *a):
        raise EOFError("a script in Genga cannot ask for input; pass values as arguments (sys.argv) or write them into the script")

    read = readline

    def __iter__(self):
        return self

    def __next__(self):
        self.readline()

    def isatty(self):
        return False

    def fileno(self):
        raise OSError("there is no keyboard input in Genga")


class Args(list):
    """sys.argv. Blender scripts look for their arguments after "--"; there the search finds the start."""

    def index(self, v, *a):
        if v == "--" and not list.__contains__(self, v):
            return 0
        return list.index(self, v, *a)

    def __contains__(self, v):
        return v == "--" or list.__contains__(self, v)


ABSENT = {
    "bl_ui": "bl_ui is the interface of Blender itself; Genga has its own window. Leave the interface code out, the rest of the script works.",
    "bl_operators": "Genga's operators are in bpy.ops and in `import genga`.",
    "addon_utils": "Genga has no Blender add-ons; use bpy.ops and `import genga`.",
    "rna_prop_ui": "Custom properties work directly: ob[\"name\"] = value.",
    "scipy": "SciPy needs a separate Python: run the script with `python3` and `import genga`, which controls Genga from there.",
    "PIL": "Pillow needs a separate Python: use bpy.data.images (pixels, save) here, or run the script with `python3` and `import genga`.",
    "cv2": "OpenCV needs a separate Python: run the script with `python3` and `import genga`.",
    "pandas": "pandas needs a separate Python: use the csv module here, or run the script with `python3` and `import genga`.",
    "matplotlib": "matplotlib needs a separate Python: run the script with `python3` and `import genga`.",
    "requests": "Use urllib.request, or run the script with `python3` and `import genga`.",
    "OpenImageIO": "Use bpy.data.images.load(path).pixels.",
    "io_scene_gltf2": "Use bpy.ops.export_scene.gltf(filepath=...) and bpy.ops.import_scene.gltf(filepath=...).",
}


class Finder:
    """Asked last: a module that does not exist."""

    @staticmethod
    def find_spec(name, path=None, target=None):
        top = name.partition(".")[0]
        if top in ABSENT:
            raise ModuleNotFoundError(f"No module named '{name}' in Genga. {ABSENT[top]}", name=name)
        return None


_boot = None
_spaces = {}
_out = Out()


def boot():
    """Once per interpreter."""
    global _boot
    # initialises the signal table; without it a script cannot be stopped
    signal.signal(getattr(signal, "SIGURG", signal.SIGABRT), signal.SIG_DFL)
    sys.stdout = sys.stderr = sys.__stdout__ = sys.__stderr__ = _out
    sys.stdin = sys.__stdin__ = In()
    sys.meta_path.append(Finder)
    sys.setrecursionlimit(3000)
    _boot = set(sys.modules)


def run(code, file, args):
    if _boot is None:
        boot()
    path = file or "<script>"
    sys.argv = Args([file or ""] + list(args))
    if file:
        import os

        full = os.path.abspath(file)
        sys.path.insert(0, os.path.dirname(full))
        main = types.ModuleType("__main__")
        main.__file__ = file
        # modules next to an earlier script may have changed since
        for n, m in list(sys.modules.items()):
            f = getattr(m, "__file__", None)
            if n not in _boot and isinstance(f, str) and n.partition(".")[0] not in SHIM and os.path.isfile(f):
                del sys.modules[n]
    else:
        main = _spaces.get("console")
        if main is None:
            import bpy
            import genga

            # here they are known without an import, as in Blender's console
            main = _spaces["console"] = types.ModuleType("__main__")
            main.bpy, main.genga = bpy, genga
    sys.modules["__main__"] = main
    space = main.__dict__
    bpy = sys.modules.get("bpy")
    if bpy:
        bpy._begin()
    value = error = None
    try:
        value = eval(_genga.compile(code, path), space)
        value = None if value is None else repr(value)
        end(file)
    except SystemExit as e:
        if e.code in (None, 0):
            try:
                end(file)
            except BaseException as x:
                error = report(x, code, path, space)
        else:
            error = f"SystemExit: {e.code}" if isinstance(e.code, str) else f"SystemExit: the script ended itself with exit code {e.code}"
    except BaseException as e:
        try:
            error = report(e, code, path, space)
        except BaseException as x:
            error = f"{type(e).__name__}: {e}"
    if error is not None:
        bpy = sys.modules.get("bpy")
        if bpy:
            bpy._failed()
    if file:
        sys.path.pop(0)
    return value, error


def end(file):
    bpy = sys.modules.get("bpy")
    if bpy:
        bpy._finish(bool(file))


# ---------------------------------------------------------------- errors


def ours(frame):
    return frame.f_globals.get("__name__", "").partition(".")[0] in SHIM


def report(e, code, path, space):
    """The traceback, without Genga's own frames."""
    if isinstance(e, SyntaxError) and e.filename == path:
        return syntax(e, code)
    out = []
    cause = e.__cause__ or (e.__context__ if not e.__suppress_context__ else None)
    if cause is not None and cause is not e and not isinstance(cause, StopIteration):
        t = cause.__traceback__
        while t is not None and ours(t.tb_frame):
            t = t.tb_next
        if t is not None or e.__cause__ is not None:
            out.append(report(cause, code, path, space))
            out.append("\nThe above exception was the direct cause of the following exception:\n" if e.__cause__ else "\nDuring handling of the above exception, another exception occurred:\n")
    rows = []
    t = e.__traceback__
    last = None
    while t is not None:
        f = t.tb_frame
        if not ours(f):
            rows.append((f.f_code.co_filename, t.tb_lineno, f.f_code.co_name))
            last = f
        t = t.tb_next
    out.append("Traceback (most recent call last):")
    lines = code.split("\n")
    if len(rows) > 14:
        rows[7:-7] = [(None, len(rows) - 14, None)]
    for name, no, where in rows:
        if name is None:
            out.append(f"  ... {no} more calls ...")
            continue
        out.append(f'  File "{name}", line {no}, in {where}')
        s = lines[no - 1] if name == path and 0 < no <= len(lines) else line_of(name, no)
        if s.strip():
            out.append("    " + s.strip())
    text = str(e)
    if isinstance(e, KeyError) and len(e.args) == 1 and isinstance(e.args[0], str):
        text = e.args[0] if " " in e.args[0] else repr(e.args[0])
    out.append(f"{type(e).__name__}: {text}{advice(e, text, last)}" if text else type(e).__name__)
    return "\n".join(out)


def line_of(name, no):
    try:
        with open(name, encoding="utf-8") as f:
            for i, l in enumerate(f, 1):
                if i == no:
                    return l
    except (OSError, UnicodeDecodeError):
        pass
    return ""


def syntax(e, code):
    lines = code.split("\n")
    out = [f'  File "{e.filename}", line {e.lineno}']
    if e.lineno and e.lineno <= len(lines):
        s = lines[e.lineno - 1]
        out.append("    " + s.strip())
        if e.offset:
            out.append("    " + " " * max(e.offset - 1 - (len(s) - len(s.lstrip())), 0) + "^")
    out.append(f"{type(e).__name__}: {e.msg}")
    return "\n".join(out)


COMMON = {
    "math": "import math", "random": "import random", "os": "import os", "bmesh": "import bmesh", "bpy": "import bpy", "Vector": "from mathutils import Vector", "Matrix": "from mathutils import Matrix",
    "Euler": "from mathutils import Euler", "Quaternion": "from mathutils import Quaternion", "Color": "from mathutils import Color", "mathutils": "import mathutils", "radians": "from math import radians",
    "degrees": "from math import degrees", "pi": "from math import pi", "sin": "from math import sin", "cos": "from math import cos", "sqrt": "from math import sqrt", "genga": "import genga",
    "np": "import numpy as np", "time": "import time", "json": "import json", "sys": "import sys",
}


def advice(e, text, frame):
    """What the author probably meant."""
    if "did you mean" in text or "Did you mean" in text:
        return ""
    import re

    if isinstance(e, AttributeError):
        m = re.search(r"'([\w.]+)' (?:object )?has no attribute '(\w+)'", text)
        if not m:
            return ""
        what, name = m.groups()
        bpy = sys.modules.get("bpy")
        if bpy:
            s = bpy._advice(what, name)
            if s:
                return s
        o = getattr(e, "obj", None)
        if o is None and bpy:
            o = getattr(bpy.types, what, None) or sys.modules.get(what)
        if o is None:
            return ""
        return near(name, [n for n in dir(o) if not n.startswith("_")])
    if isinstance(e, NameError):
        m = re.search(r"name '(\w+)' is not defined", text)
        if m and frame is not None:
            n = m.group(1)
            if n in COMMON:
                return f"; add `{COMMON[n]}` at the top"
            import builtins

            return near(n, list(frame.f_locals) + list(frame.f_globals) + dir(builtins))
    if isinstance(e, ModuleNotFoundError):
        m = re.search(r"No module named '(\w+)'$", text)
        if m:
            return ". Scripts in Genga have the standard library, bpy, bmesh, mathutils and genga; for installed packages run the script with `python3` and `import genga`"
    if isinstance(e, ImportError):
        m = re.search(r"cannot import name '(\w+)' from '([\w.]+)'", text)
        if m and m.group(2) in sys.modules:
            return near(m.group(1), dir(sys.modules[m.group(2)]))
    return ""


def near(name, names):
    import difflib

    low = {}
    for n in names:
        low.setdefault(n.lower(), n)
    if name.lower() in low and low[name.lower()] != name:
        return f"; did you mean {low[name.lower()]!r}?"
    m = difflib.get_close_matches(name.lower(), list(low), 1, 0.6)
    return f"; did you mean {low[m[0]]!r}?" if m and low[m[0]] != name else ""
