"""A small stand-in for NumPy: arrays with views, broadcasting and the functions that scripts for
Blender use. Everything is plain Python, so it is meant for thousands of numbers, not millions."""

from . import _core, random  # noqa: F401
from ._core import *  # noqa: F403
from ._core import __version__, _all_, _any_, _max, _min, _sum  # noqa: F401
from ._core import abs, bool_, round_  # noqa: A004

sum = _sum
min = amin = _min
max = amax = _max
any = _any_
all = _all_
round = round_
del min_, max_, abs_  # noqa: F821


def __getattr__(n):
    if n.startswith("__"):
        raise AttributeError(n)
    raise AttributeError(f"module 'numpy' has no attribute '{n}' in Genga, which brings a small NumPy of its own; write this step with lists or mathutils")
