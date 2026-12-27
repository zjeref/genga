"""gpu: drawing into Blender's window. A script in Genga has no window, so only the names exist."""

import sys as _sys
import types as _types


def _no(*a, **k):
    raise SystemError("gpu drawing needs a window, there is none in a script; render with bpy.ops.render.render(write_still=True), or write pictures with bpy.data.images.new(...).pixels")


class _Module(_types.ModuleType):
    def __getattr__(self, n):
        if n.startswith("__"):
            raise AttributeError(n)
        return _no


for _n in ("types", "shader", "state", "matrix", "texture", "platform", "capabilities", "select"):
    globals()[_n] = _sys.modules["gpu." + _n] = _Module("gpu." + _n)


def init():
    _no()
