"""bmesh: edit meshes as connected vertices, edges and faces."""

import _genga as K

from . import geometry, ops, types, utils
from .types import BMesh

_edit = {}  # mesh -> the BMesh of edit mode


def new(use_operators=True):
    return BMesh()


def from_edit_mesh(mesh):
    """The mesh being edited. Changes show after `bmesh.update_edit_mesh(mesh)`."""
    if not hasattr(mesh, "_name"):
        raise TypeError(f"from_edit_mesh(mesh): expected a Mesh (ob.data), not {type(mesh).__name__}")
    if not mesh.is_editmode:
        raise ValueError("The mesh must be in editmode: bpy.ops.object.mode_set(mode='EDIT') first, or use bm = bmesh.new(); bm.from_mesh(mesh)")
    return _live(mesh)


def _live(mesh):
    """The one BMesh that edit mode and the operators share."""
    bm = _edit.get(mesh)
    if bm is None:
        bm = _edit[mesh] = BMesh()
        bm._read(mesh._name(), "position")
        bm.is_wrapped = True
        if K.find("meshes", mesh._n, "primitive") and not any(K.mesh_read(mesh._n, "vert_select")):
            # an untouched shape from Genga's own operators: all selected, like after adding it
            for s in (bm.verts._s, bm.edges._s, bm.faces._s):
                for e in s:
                    e.select_ = True
        m = K.get("scene", "Scene", "tool.mesh_select_mode")
        bm._mode = {n for n, on in zip(("VERT", "EDGE", "FACE"), m) if on} or {"VERT"}
        _settle(bm)
    return bm


def _settle(bm):
    """Selection flags that a script set one by one, made consistent like Blender does when edit
    mode starts: what belongs to a selected face or edge is selected too."""
    if "FACE" not in bm._mode or len(bm._mode) > 1:
        for f in bm.faces._s:
            if f.select_:
                for l in f._loops:
                    l.vert.select_ = l.edge.select_ = True
        if "VERT" in bm._mode:
            for e in bm.edges._s:
                if e.select_:
                    e._v[0].select_ = e._v[1].select_ = True
    bm.select_flush_mode()


def update_edit_mesh(mesh, loop_triangles=True, destructive=True):
    bm = _edit.get(mesh)
    if bm is not None:
        bm._write(mesh._name())


def _leave():
    """Edit mode ends: everything goes into the meshes."""
    for m, bm in list(_edit.items()):
        if m._n is not None and K.has("meshes", m._n):
            bm._write(m._n)
        bm.is_wrapped = False
    _edit.clear()
