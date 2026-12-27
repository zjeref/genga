"""bpy.app: which program this is, handlers and timers."""

import sys

from .._rna import note
from . import handlers, icons, timers, translations

version = (5, 0, 0)
version_file = (5, 0, 0)
version_string = "5.0.0"
version_cycle = "release"
version_char = ""
background = True
factory_startup = True
binary_path = sys.executable or "genga"
binary_path_python = sys.executable or ""
build_date = build_time = build_commit_date = b""
build_hash = build_branch = b"genga"
build_platform = b"Linux" if sys.platform.startswith("linux") else b"Windows" if sys.platform == "win32" else b"Darwin"
build_type = b"Release"
debug = debug_python = debug_events = debug_wm = debug_depsgraph = debug_handlers = False
debug_value = 0
render_icon_size = 32
render_preview_size = 256
use_event_simulate = use_userpref_skip_save_on_exit = False
online_access = False
module = False
autoexec_fail = False
autoexec_fail_message = ""
genga = True


class _Namespace(dict):
    def __setitem__(self, k, v):
        if callable(v):
            note("Python functions in drivers", "write the expression out (sin, cos, min, max, frame, noise work), or set keyframes in a loop")
        dict.__setitem__(self, k, v)

    def update(self, *a, **k):
        for x, y in dict(*a, **k).items():
            self[x] = y


import math as _math

driver_namespace = _Namespace()
dict.update(driver_namespace, {n: getattr(_math, n) for n in ("sin", "cos", "tan", "sqrt", "floor", "ceil", "pi", "fmod")})


class _Options(dict):
    def __getattr__(self, n):
        return dict.get(self, n, False)


build_options = _Options(cycles=True, bullet=True, codec_ffmpeg=True, image_openexr=True, image_hdr=True, usd=False, alembic=False, opencolorio=True, cycles_osl=False)


class _Lib:
    supported = True
    version = (0, 0, 0)
    version_string = "0.0.0"


ffmpeg = alembic = ocio = oiio = openvdb = sdl = usd = opensubdiv = _Lib()


def is_job_running(job):
    return False


def memory_usage_undo():
    return 0


def help_text(all=False):
    return "Genga: run scripts with `genga run script.py`, see `genga help`."
