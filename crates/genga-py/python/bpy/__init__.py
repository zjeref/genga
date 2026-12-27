"""bpy: Blender's Python API on top of Genga. The same names, defaults and units (radians)."""

import sys as _sys

import _genga as _K
import bmesh as _bmesh

from . import _anim, _datas, _meshes, _nodes, _objects, _rna, _scene
from . import app, msgbus, path, props, types, utils  # noqa: F401
from . import ops
from ._scene import context, data

_hidden = set()  # what Genga hides because it is in no scene
_ours = {}


def _hide_unlinked():
    """Objects and collections that were never linked do not show up in Blender; Genga shows
    everything in the document, so they are hidden until they are linked."""
    now = {("collections", n[1:]) if n[:1] == "\0" else ("objects", n) for n in _rna.unlinked}
    for k, n in list(_hidden):
        if (k, n) not in now:
            _hidden.discard((k, n))
            if _K.has(k, n):
                for p, v in _ours.pop((k, n), {}).items():
                    _K.set(k, n, p, v)
    for k, n in now - _hidden:
        if _K.has(k, n):
            _ours[(k, n)] = {p: _K.get(k, n, p) for p in ("hide_viewport", "hide_render")}
            _K.set(k, n, "hide_viewport", True)
            _K.set(k, n, "hide_render", True)
            _hidden.add((k, n))


def _begin():
    """Before a script."""
    _rna.sync()
    _rna._notes.clear()


def _finish(is_file):
    """After a script: write what was collected, clean up what Blender would drop too."""
    from ._op_object import editing

    _meshes.flush()
    _datas.flush_pixels()
    for m, bm in list(_bmesh._edit.items()):
        if m._n is not None and _K.has("meshes", m._n) and getattr(bm, "_dirty", False):
            bm._write(m._n)
    if is_file and _K.mode() == "EDIT":
        ops._op_object.set_mode("OBJECT")
    if _K.mode() != "EDIT":
        _bmesh._edit.clear()
        for n in _K.names("armatures"):
            _datas.drop_empty_bones(n)
    _anim.finish()
    _K.refresh()
    _nodes.viewport_to_nodes()
    _hide_unlinked()
    if is_file:
        h = app.handlers
        if h.frame_change_pre or h.frame_change_post or h.depsgraph_update_post:
            _rna.note("handlers after the script", "they ran for scene.frame_set() inside it; set keyframes in a loop to keep the motion")
        h._clear()
        app.timers._functions.clear()
    _notes()


def _notes():
    for what, instead in _rna._notes.items():
        print(f"genga: {what} has no effect" + (f"; {instead}" if instead else ""))
    _rna._notes.clear()


def _failed():
    """After an error the document is as it was before the script."""
    _bmesh._edit.clear()
    ops._op_object.editing.clear()
    _meshes._build.clear()
    _meshes._temps.clear()
    _datas._buffers.clear()
    _anim._late.clear()
    _rna._notes.clear()
    _rna.sync()
    app.handlers._clear()


GONE = {
    ("BlendData", "lamps"): "bpy.data.lights",
    ("BlendData", "groups"): "bpy.data.collections",
    ("BlendData", "scenes"): "",
    ("Scene", "cursor_location"): "scene.cursor.location",
    ("Scene", "cursor_rotation"): "scene.cursor.rotation_euler",
    ("Scene", "objects_active"): "bpy.context.view_layer.objects.active",
    ("Scene", "layers"): "collections: bpy.data.collections[...].hide_viewport",
    ("Scene", "update"): "bpy.context.view_layer.update()",
    ("SceneObjects", "link"): "bpy.context.collection.objects.link(ob)",
    ("SceneObjects", "unlink"): "bpy.context.collection.objects.unlink(ob)",
    ("SceneObjects", "active"): "bpy.context.view_layer.objects.active",
    ("Object", "select"): "ob.select_set(True)",
    ("Object", "hide"): "ob.hide_set(True) or ob.hide_viewport",
    ("Object", "layers"): "collections: bpy.data.collections[...].objects.link(ob)",
    ("Object", "draw_type"): "ob.display_type",
    ("Object", "empty_draw_size"): "ob.empty_display_size",
    ("Object", "empty_draw_type"): "ob.empty_display_type",
    ("Object", "dupli_type"): "ob.instance_type",
    ("Object", "dupli_group"): "ob.instance_collection",
    ("Object", "proxy"): "",
    ("Mesh", "use_auto_smooth"): "mesh.shade_smooth() and mesh.set_sharp_from_angle(angle=...), or bpy.ops.object.shade_auto_smooth()",
    ("Mesh", "auto_smooth_angle"): "mesh.set_sharp_from_angle(angle=...)",
    ("Mesh", "calc_normals"): "nothing: normals are always up to date",
    ("Mesh", "uv_textures"): "mesh.uv_layers",
    ("Mesh", "tessfaces"): "mesh.loop_triangles",
    ("Mesh", "faces"): "mesh.polygons",
    ("Mesh", "create_normals_split"): "nothing: normals are always up to date",
    ("Mesh", "calc_normals_split"): "mesh.corner_normals",
    ("Context", "scene_objects"): "bpy.context.scene.objects",
    ("Context", "user_preferences"): "bpy.context.preferences",
    ("RenderSettings", "tile_x"): "",
    ("ViewLayer", "update_depsgraph"): "bpy.context.view_layer.update()",
}


def _advice(what, name):
    """What a removed attribute is called today."""
    r = GONE.get((what, name))
    return f"use {r}" if r else None


for _n in ("app", "ops", "path", "props", "types", "utils"):
    _sys.modules.setdefault("bpy." + _n, globals()[_n])
