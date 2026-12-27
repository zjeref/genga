"""gpu_extras: see gpu."""

import sys as _sys

import gpu as _gpu

for _n in ("batch", "presets"):
    globals()[_n] = _sys.modules["gpu_extras." + _n] = _gpu._Module("gpu_extras." + _n)
