"""Genga from an ordinary Python, next to NumPy, SciPy, Pillow and whatever else is installed.

    import genga, bpy          # import genga first; bpy, bmesh and mathutils come with it
    genga.open("room.genga")    # or leave it out for a new document
    bpy.ops.mesh.primitive_cube_add(size=1)
    genga.ops.place.on(objects="Cube", target="Table")
    genga.save("room2.genga")

A `genga` runs in the background for it, without a window. To change what is open in the window,
send a script there: `genga.window.run("bpy.context.object.location.z = 1")`.

The program is found through $GENGA, the PATH, or ~/.local/bin. What `bpy` and `genga.ops` can do comes
from the program itself, so the two always fit together.
"""

from . import _link, window

_link.install()


def __getattr__(name):
    # the first use of ops, call, help... starts the program, which brings them along
    if name.startswith("__") or not _link.start(globals()):
        raise AttributeError(f"module 'genga' has no attribute {name!r}")
    try:
        return globals()[name]
    except KeyError:
        raise AttributeError(f"module 'genga' has no attribute {name!r}") from None
