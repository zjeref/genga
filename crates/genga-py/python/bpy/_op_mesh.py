"""Mesh and UV operators. All of them work on the BMesh that edit mode and `bmesh.from_edit_mesh`
share; it goes back into the mesh when edit mode ends."""

from math import atan2, cos, pi, radians, sin, sqrt

import _genga as K
import bmesh
import bmesh.ops as B
from bmesh.types import BMEdge, BMFace, BMVert
from bmesh.utils import edge_split, face_split
from mathutils import Euler, Matrix, Vector

from . import _datas, _meshes, _rna
from ._objects import unique
from ._op_object import ONE, ZERO, _touch, add_object, done, edit_bm, editing, nested, nested_call, scene, set_mode, where
from ._rna import by_name, call, note, unlinked, unsupported
from ._scene import context, data, selected_objects
from .ops import Refuse, active, enum, op

# ---------------------------------------------------------------- shapes

NAMES = {"plane": "Plane", "cube": "Cube", "circle": "Circle", "uv_sphere": "Sphere", "ico_sphere": "Icosphere", "cylinder": "Cylinder", "cone": "Cone", "torus": "Torus", "grid": "Grid", "monkey": "Suzanne"}


def _can_add():
    m = K.mode()
    return None if m == "OBJECT" or m == "EDIT" and active().type == "MESH" else "it works in object mode or while editing a mesh; call bpy.ops.object.mode_set(mode='OBJECT') first"


BAKED = ("cube", "uv_sphere", "ico_sphere", "cylinder", "cone")


def _add(shape, params, calc_uvs, enter, location, rotation, scale, matrix=None):
    """A new object, or more geometry for the mesh in edit mode."""
    scale = scale if any(scale) else ONE
    at = where(location)
    if K.mode() == "EDIT":
        ob = active()
        bm = bmesh._live(ob.data)
        for x in (bm.verts, bm.edges, bm.faces):
            for e in x:
                e.select_ = False
        w = Matrix.LocRotScale(at, Euler(rotation), scale)
        if matrix is not None:
            w = w @ matrix
        r = B._shape(bm, shape, params, ob.matrix_world.inverted_safe() @ w, calc_uvs)
        for v in r["verts"]:
            v.select_ = True
        for v in r["verts"]:
            for e in v._e:
                e.select_ = True
                for l in e._l:
                    l.face.select_ = True
        _touch(bm)
        return
    me = data.meshes.new(NAMES[shape])
    K.mesh_shape(me._n, shape, params)
    if not calc_uvs:
        for n in K.layers(me._n, "uv"):
            K.layer_remove(me._n, "uv", n)
    if shape in BAKED and scale != ONE:
        # like Blender: the object keeps a scale of 1
        matrix = Matrix.LocRotScale(None, None, scale)
        scale = ONE
    if matrix is not None:
        me.transform(matrix)
    add_object(NAMES[shape], me, at, rotation, scale)
    if enter:
        set_mode("EDIT")


@op("mesh.primitive_plane_add", _can_add)
def primitive_plane_add(size=2.0, calc_uvs=True, enter_editmode=False, align="WORLD", location=None, rotation=ZERO, scale=ZERO):
    _add("plane", dict(size=size), calc_uvs, enter_editmode, location, rotation, scale)


@op("mesh.primitive_cube_add", _can_add)
def primitive_cube_add(size=2.0, calc_uvs=True, enter_editmode=False, align="WORLD", location=None, rotation=ZERO, scale=ZERO):
    _add("cube", dict(size=size), calc_uvs, enter_editmode, location, rotation, scale)


@op("mesh.primitive_cube_add_gizmo", _can_add)
def primitive_cube_add_gizmo(calc_uvs=True, enter_editmode=False, align="WORLD", location=None, rotation=ZERO, scale=ZERO, matrix=None):
    _add("cube", dict(size=2.0), calc_uvs, enter_editmode, location, rotation, scale)


@op("mesh.primitive_circle_add", _can_add)
def primitive_circle_add(vertices=32, radius=1.0, fill_type="NOTHING", calc_uvs=True, enter_editmode=False, align="WORLD", location=None, rotation=ZERO, scale=ZERO):
    enum("primitive_circle_add", "fill_type", fill_type, ("NOTHING", "NGON", "TRIFAN"))
    _add("circle", dict(vertices=max(vertices, 3), radius=radius, fill_type=fill_type), calc_uvs, enter_editmode, location, rotation, scale)


@op("mesh.primitive_uv_sphere_add", _can_add)
def primitive_uv_sphere_add(segments=32, ring_count=16, radius=1.0, calc_uvs=True, enter_editmode=False, align="WORLD", location=None, rotation=ZERO, scale=ZERO):
    _add("uv_sphere", dict(segments=max(segments, 3), ring_count=max(ring_count, 3), radius=radius), calc_uvs, enter_editmode, location, rotation, scale)


@op("mesh.primitive_ico_sphere_add", _can_add)
def primitive_ico_sphere_add(subdivisions=2, radius=1.0, calc_uvs=True, enter_editmode=False, align="WORLD", location=None, rotation=ZERO, scale=ZERO):
    _add("ico_sphere", dict(subdivisions=min(max(subdivisions, 1), 10), radius=radius), calc_uvs, enter_editmode, location, rotation, scale)


@op("mesh.primitive_cylinder_add", _can_add)
def primitive_cylinder_add(vertices=32, radius=1.0, depth=2.0, end_fill_type="NGON", calc_uvs=True, enter_editmode=False, align="WORLD", location=None, rotation=ZERO, scale=ZERO):
    enum("primitive_cylinder_add", "end_fill_type", end_fill_type, ("NOTHING", "NGON", "TRIFAN"))
    _add("cylinder", dict(vertices=max(vertices, 3), radius=radius, depth=depth, end_fill_type=end_fill_type), calc_uvs, enter_editmode, location, rotation, scale)


@op("mesh.primitive_cone_add", _can_add)
def primitive_cone_add(vertices=32, radius1=1.0, radius2=0.0, depth=2.0, end_fill_type="NGON", calc_uvs=True, enter_editmode=False, align="WORLD", location=None, rotation=ZERO, scale=ZERO):
    enum("primitive_cone_add", "end_fill_type", end_fill_type, ("NOTHING", "NGON", "TRIFAN"))
    _add("cone", dict(vertices=max(vertices, 3), radius1=radius1, radius2=radius2, depth=depth, end_fill_type=end_fill_type), calc_uvs, enter_editmode, location, rotation, scale)


@op("mesh.primitive_torus_add", _can_add)
def primitive_torus_add(align="WORLD", location=None, rotation=ZERO, major_segments=48, minor_segments=12, mode="MAJOR_MINOR", major_radius=1.0, minor_radius=0.25, abso_major_rad=1.25, abso_minor_rad=0.75,
                        generate_uvs=True, enter_editmode=False):
    if mode == "EXT_INT":
        minor_radius = (abso_major_rad - abso_minor_rad) / 2
        major_radius = abso_minor_rad + minor_radius
    _add("torus", dict(major_segments=max(major_segments, 3), minor_segments=max(minor_segments, 3), major_radius=major_radius, minor_radius=minor_radius), generate_uvs, enter_editmode, location, rotation, ONE)


@op("mesh.primitive_grid_add", _can_add)
def primitive_grid_add(x_subdivisions=10, y_subdivisions=10, size=2.0, calc_uvs=True, enter_editmode=False, align="WORLD", location=None, rotation=ZERO, scale=ZERO):
    _add("grid", dict(x_subdivisions=max(x_subdivisions, 1), y_subdivisions=max(y_subdivisions, 1), size=size), calc_uvs, enter_editmode, location, rotation, scale)


@op("mesh.primitive_monkey_add", _can_add)
def primitive_monkey_add(size=2.0, calc_uvs=True, enter_editmode=False, align="WORLD", location=None, rotation=ZERO, scale=ZERO):
    _add("monkey", {}, calc_uvs, enter_editmode, location, rotation, scale, None if size == 2.0 else Matrix.Scale(size / 2, 4))


# ---------------------------------------------------------------- the frame around edit operators


def _edit_mesh():
    if K.mode() != "EDIT":
        return "it works in edit mode; call bpy.ops.object.mode_set(mode='EDIT') first"
    a = active()
    if a is None or a.type != "MESH":
        return "the object in edit mode is not a mesh"


def edit(names, change=True):
    """An operator that runs on every mesh in edit mode: f(bm, ...) -> False when it did nothing."""

    def add(f):
        def run(**k):
            r = False
            for n in list(editing) or [active()._n]:
                ob = by_name("objects", n)
                bm = bmesh._live(ob.data)
                bm._ob = ob
                x = f(bm, **k)
                if change and x is not False:
                    _touch(bm)
                r = r or x is not False
            return done(r)

        from .ops import HANDLERS, _types

        for n in names.split():
            HANDLERS[n] = (_Like(run, f), _edit_mesh, {})
        return f

    return add


class _Like:
    """Called like `run`, but with the argument list of `f` (without the mesh)."""

    def __init__(self, run, f):
        c = f.__code__
        self.run = run
        self.__defaults__ = f.__defaults__
        self.__kwdefaults__ = f.__kwdefaults__
        self.__name__ = f.__name__

        class Code:
            co_varnames = c.co_varnames[1:]
            co_argcount = c.co_argcount - 1
            co_kwonlyargcount = c.co_kwonlyargcount
            co_flags = c.co_flags

        self.__code__ = Code

    def __call__(self, **k):
        return self.run(**k)


def sel_v(bm):
    return [v for v in bm.verts if v.select_ and not v.hide]


def sel_e(bm):
    return [e for e in bm.edges if e.select_ and not e.hide]


def sel_f(bm):
    return [f for f in bm.faces if f.select_ and not f.hide]


def only(bm, geom, history=None):
    """Select exactly these, with everything they consist of."""
    for x in (bm.verts, bm.edges, bm.faces):
        for e in x:
            e.select_ = False
    for g in geom:
        if g._bm is not None:
            g.select_set(True)
    bm.select_history.clear()
    flush(bm)


def flush(bm):
    """Whatever has all its parts selected is selected too (in vertex mode), and so on."""
    if "VERT" in bm._mode:
        for e in bm.edges:
            e.select_ = e._v[0].select_ and e._v[1].select_
        for f in bm.faces:
            f.select_ = all(l.vert.select_ for l in f._loops)
    elif "EDGE" in bm._mode:
        for f in bm.faces:
            f.select_ = all(l.edge.select_ for l in f._loops)


# ---------------------------------------------------------------- selecting


@edit("mesh.select_all", False)
def select_all(bm, action="TOGGLE"):
    enum("select_all", "action", action, ("TOGGLE", "SELECT", "DESELECT", "INVERT"))
    bm._dirty = True
    if action == "TOGGLE":
        action = "DESELECT" if any(v.select_ for v in bm.verts) else "SELECT"
    if action == "INVERT":
        if "VERT" in bm._mode:
            for v in bm.verts:
                v.select_ = not v.select_ and not v.hide
            flush(bm)
        elif "EDGE" in bm._mode:
            only(bm, [e for e in bm.edges if not e.select_ and not e.hide])
        else:
            only(bm, [f for f in bm.faces if not f.select_ and not f.hide])
        return
    on = action == "SELECT"
    for x in (bm.verts._s, bm.edges._s, bm.faces._s):
        for e in x:
            e.select_ = on and not e.hide
    bm.select_history.clear()


@op("mesh.select_mode", _edit_mesh)
def select_mode(use_extend=False, use_expand=False, type="VERT", action="TOGGLE"):
    enum("select_mode", "type", type, ("VERT", "EDGE", "FACE"))
    t = scene().tool_settings
    i = ("VERT", "EDGE", "FACE").index(type)
    m = list(t.mesh_select_mode)
    if use_extend:
        m[i] = action != "DISABLE" and (action == "ENABLE" or not m[i])
        if not any(m):
            m[i] = True
    else:
        m = [j == i for j in range(3)]
    t.mesh_select_mode = m
    for n in editing:
        bm = bmesh._live(by_name("objects", n).data)
        if use_expand:
            if type == "FACE":
                for f in list(bm.faces):
                    if any(l.vert.select_ for l in f._loops):
                        f.select_set(True)
            elif type == "EDGE":
                for e in list(bm.edges):
                    if e._v[0].select_ or e._v[1].select_:
                        e.select_set(True)
        bm.select_mode = {n for n, on in zip(("VERT", "EDGE", "FACE"), m) if on}
        bm.select_flush_mode()
        bm._dirty = True


@edit("mesh.select_more")
def select_more(bm, use_face_step=True):
    v = set(sel_v(bm))
    if use_face_step:
        new = {l.vert for x in v for f in x.link_faces for l in f._loops}
    else:
        new = {w for x in v for e in x._e for w in e._v}
    if "VERT" in bm._mode or "EDGE" in bm._mode:
        only(bm, v | new)
    else:
        only(bm, {f for x in v for f in x.link_faces})


@edit("mesh.select_less")
def select_less(bm, use_face_step=True):
    v = set(sel_v(bm))
    if "FACE" in bm._mode and "VERT" not in bm._mode:
        only(bm, [f for f in sel_f(bm) if all(g.select_ for l in f._loops for g in l.vert.link_faces)])
    else:
        only(bm, [x for x in v if all(e.other_vert(x) in v for e in x._e) and not x.is_boundary])


def _islands(start, delimit=()):
    seen = set(start)
    todo = list(start)
    for v in todo:
        for e in v._e:
            if "SEAM" in delimit and e.seam or "SHARP" in delimit and not e.smooth:
                continue
            w = e.other_vert(v)
            if w not in seen and not w.hide:
                seen.add(w)
                todo.append(w)
    return seen


@edit("mesh.select_linked mesh.select_linked_pick")
def select_linked(bm, delimit=set()):
    if delimit:
        fs = {f: None for f in sel_f(bm)}
        todo = list(fs)
        for f in todo:
            for l in f._loops:
                e = l.edge
                if "SEAM" in delimit and e.seam or "SHARP" in delimit and not e.smooth:
                    continue
                for r in e._l:
                    if r.face not in fs and not ("MATERIAL" in delimit and r.face.material_index != f.material_index):
                        fs[r.face] = None
                        todo.append(r.face)
        only(bm, fs)
    else:
        for v in _islands(sel_v(bm)):
            v.select_ = True
        for e in bm.edges:
            e.select_ = e._v[0].select_ and e._v[1].select_
        for f in bm.faces:
            f.select_ = all(l.vert.select_ for l in f._loops)


@edit("mesh.select_random")
def select_random(bm, ratio=0.5, seed=0, action="SELECT"):
    import random

    r = random.Random(seed)
    on = action == "SELECT"
    s = bm.verts if "VERT" in bm._mode else bm.edges if "EDGE" in bm._mode else bm.faces
    for x in [x for x in s if r.random() < ratio and not x.hide]:
        x.select_set(on)
    flush(bm)


@edit("mesh.select_non_manifold")
def select_non_manifold(bm, extend=True, use_wire=True, use_boundary=True, use_multi_face=True, use_non_contiguous=True, use_verts=True):
    if "FACE" in bm._mode and len(bm._mode) == 1:
        raise Refuse("Does not work in face selection mode; bpy.ops.mesh.select_mode(type='VERT') first")
    out = [
        e for e in bm.edges
        if not e.hide and (use_wire and not e._l or use_boundary and len(e._l) == 1 or use_multi_face and len(e._l) > 2 or use_non_contiguous and len(e._l) == 2 and not e.is_contiguous)
    ]
    if use_verts:
        out += [v for v in bm.verts if not v._e]
    only(bm, out + (sel_v(bm) if extend else []))


@edit("mesh.select_loose")
def select_loose(bm, extend=False):
    out = [v for v in bm.verts if not v._e] + [e for e in bm.edges if not e._l]
    if "FACE" in bm._mode and "VERT" not in bm._mode:
        out = [f for f in bm.faces if all(len(l.edge._l) == 1 for l in f._loops)]
    only(bm, out + (sel_v(bm) if extend else []))


@edit("mesh.select_interior_faces")
def select_interior_faces(bm):
    only(bm, [f for f in bm.faces if all(len(l.edge._l) > 2 for l in f._loops)])


@edit("mesh.select_face_by_sides")
def select_face_by_sides(bm, number=4, type="EQUAL", extend=True):
    t = {"LESS": lambda n: n < number, "EQUAL": lambda n: n == number, "GREATER": lambda n: n > number, "NOTEQUAL": lambda n: n != number}
    enum("select_face_by_sides", "type", type, tuple(t))
    fs = [f for f in bm.faces if t[type](len(f._loops)) and not f.hide]
    if "VERT" in bm._mode or "EDGE" in bm._mode:
        for f in fs + (sel_f(bm) if extend else []):
            pass
    keep = sel_f(bm) if extend else []
    for x in (bm.verts, bm.edges, bm.faces):
        for e in x:
            e.select_ = False
    for f in fs + keep:
        f.select_set(True)


@edit("mesh.select_axis")
def select_axis(bm, orientation="LOCAL", sign="POS", axis="X", threshold=0.0001):
    a = bm.select_history.active or next((v for v in bm.verts if v.select_), None)
    if a is None:
        raise Refuse("This operator requires an active vertex (last selected)")
    i = "XYZ".index(axis)
    m = bm._ob.matrix_world.to_3x3() if orientation == "GLOBAL" else Matrix.Identity(3)
    r = (m @ a._co)[i]
    for v in bm.verts:
        x = (m @ v._co)[i]
        if sign == "ALIGN" and abs(x - r) <= threshold or sign == "POS" and x >= r - threshold or sign == "NEG" and x <= r + threshold:
            v.select_ = True
    flush(bm)


@edit("mesh.faces_select_linked_flat")
def faces_select_linked_flat(bm, sharpness=0.0174533):
    s = dict.fromkeys(sel_f(bm))
    for f in list(s):
        todo = [f]
        for g in todo:
            for l in g._loops:
                for r in l.edge._l:
                    if r.face not in s and r.face.normal.angle(g.normal, 0.0) < sharpness:
                        s[r.face] = None
                        todo.append(r.face)
    for f in s:
        f.select_set(True)


@edit("mesh.edges_select_sharp")
def edges_select_sharp(bm, sharpness=0.523599):
    out = [e for e in bm.edges if len(e._l) == 1 or len(e._l) == 2 and e._l[0].face.normal.angle(e._l[1].face.normal, 0.0) > sharpness - 1e-6]
    for e in out:
        e.select_set(True)


@edit("mesh.select_similar")
def select_similar(bm, type="VERT_NORMAL", compare="EQUAL", threshold=0.0):
    F = {
        "FACE_MATERIAL": lambda f: f.material_index, "FACE_AREA": lambda f: f.calc_area(), "FACE_SIDES": lambda f: len(f._loops), "FACE_PERIMETER": lambda f: f.calc_perimeter(),
        "FACE_NORMAL": lambda f: f.normal, "FACE_SMOOTH": lambda f: f.smooth, "FACE_COPLANAR": lambda f: Vector((*f.normal, f.normal.dot(f.verts[0].co))),
        "EDGE_LENGTH": lambda e: e.calc_length(), "EDGE_FACES": lambda e: len(e._l), "EDGE_FACE_ANGLE": lambda e: e.calc_face_angle(0.0), "EDGE_SEAM": lambda e: e.seam, "EDGE_SHARP": lambda e: not e.smooth,
        "EDGE_DIR": lambda e: (e._v[1]._co - e._v[0]._co).normalized(), "VERT_NORMAL": lambda v: v.normal, "VERT_FACES": lambda v: len(v.link_faces), "VERT_EDGES": lambda v: len(v._e),
    }
    old = {"MATERIAL": "FACE_MATERIAL", "AREA": "FACE_AREA", "SIDES": "FACE_SIDES", "PERIMETER": "FACE_PERIMETER", "NORMAL": "VERT_NORMAL" if "VERT" in bm._mode else "FACE_NORMAL", "COPLANAR": "FACE_COPLANAR",
           "LENGTH": "EDGE_LENGTH", "DIR": "EDGE_DIR", "FACE": "EDGE_FACES", "SMOOTH": "FACE_SMOOTH", "FACE_ANGLE": "EDGE_FACE_ANGLE", "SEAM": "EDGE_SEAM", "SHARP": "EDGE_SHARP"}
    t = old.get(type, type)
    enum("select_similar", "type", t, tuple(F))
    f = F[t]
    s = bm.verts if t.startswith("VERT") else bm.edges if t.startswith("EDGE") else bm.faces
    ref = [f(x) for x in s if x.select_]
    if not ref:
        return False

    def close(a, b):
        if hasattr(a, "length"):
            if t == "EDGE_DIR":
                return 1 - abs(a.dot(b)) <= threshold + 1e-5
            return (a - b).length <= threshold + 1e-4 if t == "FACE_COPLANAR" else a.angle(b, 0.0) <= max(threshold * pi, 1e-3)
        if compare == "GREATER":
            return a >= b - threshold
        if compare == "LESS":
            return a <= b + threshold
        return abs(a - b) <= threshold + 1e-4 if isinstance(a, float) else a == b

    for x in [x for x in s if not x.select_ and any(close(f(x), r) for r in ref)]:
        x.select_set(True)


@edit("mesh.select_nth")
def select_nth(bm, skip=1, nth=1, offset=0):
    # `skip` deselected, `nth` selected, and so on
    s = sel_f(bm) if "FACE" in bm._mode and len(bm._mode) == 1 else sel_e(bm) if "EDGE" in bm._mode else sel_v(bm)
    if "EDGE" in bm._mode or "VERT" in bm._mode:
        e = sel_e(bm)
        rows = B._chains(e)
        if len(rows) == 1 and len(rows[0][0]) >= len(s) - 1:
            r, closed = rows[0]
            s = r if "VERT" in bm._mode else [bm.edges.get((a, b)) for a, b in zip(r, r[1:] + (r[:1] if closed else []))]
            s = [x for x in s if x is not None]
    n = nth + skip
    only(bm, [x for i, x in enumerate(s) if (i + offset) % n < nth])


@edit("mesh.select_ungrouped")
def select_ungrouped(bm, extend=False):
    d = bm.verts.layers.deform.active
    for v in bm.verts:
        if d is None or not v[d]:
            v.select_ = True
        elif not extend:
            v.select_ = False
    flush(bm)


@edit("mesh.select_mirror")
def select_mirror(bm, axis={"X"}, extend=False):
    from mathutils.kdtree import KDTree

    vs = list(bm.verts)
    t = KDTree(len(vs))
    for i, v in enumerate(vs):
        t.insert(v._co, i)
    t.balance()
    out = []
    for v in sel_v(bm):
        p = v._co.copy()
        for a in axis:
            p["XYZ".index(a)] *= -1
        _, i, d = t.find(p)
        if d < 1e-4:
            out.append(vs[i])
    only(bm, out + (sel_v(bm) if extend else []))


def _ring(e, both=True):
    """The parallel edges through quads."""
    out = [e]
    seen = {e}
    for l in list(e._l)[:2]:
        side = []
        while l is not None and len(l.face._loops) == 4:
            o = l.link_loop_next.link_loop_next
            if o.edge in seen:
                break
            seen.add(o.edge)
            side.append(o.edge)
            r = [x for x in o.edge._l if x is not o]
            l = r[0] if len(r) == 1 else None
        out = side[::-1] + out if l is not None and len(out) == 1 and side and out[0] is e and False else (out + side if out[0] is e and len(out) == 1 else side[::-1] + out)
    return out


def _loop(e):
    """The edges that go on straight: through vertices with four edges, or along a border."""
    out = {e: None}
    for v in e._v:
        x = e
        while True:
            if len(x._l) == 1:
                n = [y for y in v._e if y is not x and len(y._l) == 1]
            elif len(v._e) == 4:
                near = {l.face for l in x._l}
                n = [y for y in v._e if y is not x and not near & {l.face for l in y._l}]
            else:
                n = []
            if len(n) != 1 or n[0] in out:
                break
            x = n[0]
            out[x] = None
            v = x.other_vert(v)
    return list(out)


@edit("mesh.loop_multi_select")
def loop_multi_select(bm, ring=False):
    for e in sel_e(bm):
        for x in _ring(e) if ring else _loop(e):
            x.select_set(True)


@edit("mesh.region_to_loop")
def region_to_loop(bm):
    fs = set(sel_f(bm))
    out = [e for e in bm.edges if sum(l.face in fs for l in e._l) == 1]
    scene().tool_settings.mesh_select_mode = (False, True, False)
    bm.select_mode = {"EDGE"}
    only(bm, out)


@edit("mesh.loop_to_region")
def loop_to_region(bm, select_bigger=False):
    s = set(sel_e(bm))
    parts = []
    seen = set()
    for f in bm.faces:
        if f in seen:
            continue
        seen.add(f)
        g = [f]
        for x in g:
            for l in x._loops:
                if l.edge not in s:
                    for r in l.edge._l:
                        if r.face not in seen:
                            seen.add(r.face)
                            g.append(r.face)
        parts.append(g)
    parts.sort(key=len, reverse=select_bigger)
    if len(parts) > 1:
        only(bm, [f for g in parts[:-1] for f in g] if not select_bigger else parts[0])


@edit("mesh.shortest_path_select")
def shortest_path_select(bm, edge_mode="SELECT", use_face_step=False, use_topology_distance=False, use_fill=False, skip=0, nth=1, offset=0):
    import heapq

    s = sel_v(bm)
    if len(s) != 2:
        raise Refuse("Path selection requires two matching elements to be selected")
    a, b = s
    d = {a: 0.0}
    back = {}
    q = [(0.0, 0, a)]
    n = 0
    while q:
        l, _, v = heapq.heappop(q)
        if v is b:
            break
        if l > d[v]:
            continue
        for e in v._e:
            w = e.other_vert(v)
            x = l + (1.0 if use_topology_distance else e.calc_length())
            if x < d.get(w, 1e30):
                d[w] = x
                back[w] = v
                n += 1
                heapq.heappush(q, (x, n, w))
    while b in back:
        b = back[b]
        b.select_ = True
    flush(bm)


@edit("mesh.hide")
def hide(bm, unselected=False):
    for f in bm.faces:
        if f.select_ != unselected:
            f.hide = True
    for e in bm.edges:
        if e.select_ != unselected or e._l and all(l.face.hide for l in e._l):
            e.hide = True
    for v in bm.verts:
        if v.select_ != unselected and (unselected or not v.link_faces or all(f.hide for f in v.link_faces)):
            v.hide = True
    for x in (bm.verts, bm.edges, bm.faces):
        for e in x:
            if e.hide:
                e.select_ = False


@edit("mesh.reveal")
def reveal(bm, select=True):
    for x in (bm.verts, bm.edges, bm.faces):
        for e in x:
            if e.hide:
                e.hide = False
                e.select_ = select


# ---------------------------------------------------------------- deleting and joining


@edit("mesh.delete")
def delete(bm, type="VERT"):
    enum("delete", "type", type, ("VERT", "EDGE", "FACE", "EDGE_FACE", "ONLY_FACE"))
    if type == "VERT":
        g = sel_v(bm)
        B.delete(bm, geom=g, context="VERTS")
    elif type == "EDGE":
        g = sel_e(bm)
        B.delete(bm, geom=g, context="EDGES")
    elif type == "FACE":
        g = sel_f(bm)
        B.delete(bm, geom=g, context="FACES")
    elif type == "EDGE_FACE":
        g = sel_e(bm) + sel_f(bm)
        B.delete(bm, geom=g, context="EDGES_FACES")
    else:
        g = sel_f(bm)
        B.delete(bm, geom=g, context="FACES_ONLY")
    return bool(g)


@edit("mesh.delete_loose")
def delete_loose(bm, use_verts=True, use_edges=True, use_faces=False):
    if use_faces:
        B.delete(bm, geom=[f for f in sel_f(bm) if all(len(l.edge._l) == 1 for l in f._loops)], context="FACES")
    if use_edges:
        for e in [e for e in sel_e(bm) if not e._l]:
            bm.edges.remove(e)
    if use_verts:
        for v in [v for v in sel_v(bm) if not v._e]:
            bm.verts.remove(v)


@edit("mesh.dissolve_verts")
def dissolve_verts(bm, use_face_split=False, use_boundary_tear=False):
    B.dissolve_verts(bm, verts=sel_v(bm))


@edit("mesh.dissolve_edges mesh.delete_edgeloop")
def dissolve_edges(bm, use_verts=True, use_face_split=False, angle_threshold=pi):
    s = sel_e(bm)
    if not s:
        return False
    B.dissolve_edges(bm, edges=s, use_verts=use_verts)


@edit("mesh.dissolve_faces")
def dissolve_faces(bm, use_verts=False):
    r = B.dissolve_faces(bm, faces=sel_f(bm), use_verts=use_verts)
    only(bm, r["region"])


@edit("mesh.dissolve_mode")
def dissolve_mode(bm, use_verts=False, use_face_split=False, use_boundary_tear=False):
    if "VERT" in bm._mode:
        dissolve_verts(bm)
    elif "EDGE" in bm._mode:
        return dissolve_edges(bm)
    else:
        dissolve_faces(bm)


@edit("mesh.dissolve_limited")
def dissolve_limited(bm, angle_limit=0.0872665, use_dissolve_boundaries=False, delimit={"NORMAL"}):
    B.dissolve_limit(bm, angle_limit=angle_limit, use_dissolve_boundaries=use_dissolve_boundaries, verts=sel_v(bm), edges=sel_e(bm), delimit=set(delimit))


@edit("mesh.dissolve_degenerate")
def dissolve_degenerate(bm, threshold=0.0001):
    B.dissolve_degenerate(bm, dist=threshold, edges=sel_e(bm))


@edit("mesh.remove_doubles")
def remove_doubles(bm, threshold=0.0001, use_centroid=False, use_unselected=False, use_sharp_edge_from_normals=False):
    n = len(bm.verts)
    s = sel_v(bm)
    if use_unselected:
        t = B._near(s + [v for v in bm.verts if not v.select_], threshold)
        B._weld(bm, t)
    else:
        B.remove_doubles(bm, verts=s, dist=threshold)
    n -= len(bm.verts)
    print(f"Info: Removed {n} vertice(s)")
    flush(bm)


@edit("mesh.merge")
def merge(bm, type="CENTER", uvs=False):
    enum("merge", "type", type, ("CENTER", "CURSOR", "COLLAPSE", "FIRST", "LAST"))
    s = sel_v(bm)
    if not s:
        return False
    if type == "COLLAPSE":
        for g in B._connected(sel_e(bm)):
            _to_point(bm, g, sum((v._co for v in g), Vector(ZERO)) / len(g))
        return None
    if type == "CURSOR":
        p = bm._ob.matrix_world.inverted_safe() @ scene().cursor.location
    elif type == "CENTER":
        p = sum((v._co for v in s), Vector(ZERO)) / len(s)
    else:
        h = [x for x in bm.select_history if isinstance(x, BMVert) and x._bm]
        if not h:
            raise Refuse(f"merge(type='{type}') needs the order in which vertices were selected; use type='CENTER'")
        p = h[0 if type == "FIRST" else -1]._co.copy()
    _to_point(bm, s, p)


def _to_point(bm, vs, p):
    vs[0]._co = p.copy()
    B._weld(bm, {v: vs[0] for v in vs[1:]})


@edit("mesh.split")
def split(bm):
    f = sel_f(bm)
    if f:
        # faces take their border vertices along as copies
        edge = [e for e in {l.edge for x in f for l in x._loops} if any(not l.face.select_ for l in e._l)]
        g = B.duplicate(bm, geom=f)["geom"]
        B.delete(bm, geom=f, context="FACES")
        only(bm, g)
    else:
        return False


def _one_material(me, bm):
    """Only the slot that these faces use stays."""
    fs = list(bm.faces)
    ms = list(me.materials)
    if fs and len(ms) > 1:
        K.set("meshes", me._n, "materials", [ms[min(fs[0].material_index, len(ms) - 1)]._n if ms[min(fs[0].material_index, len(ms) - 1)] else None])
        for f in fs:
            f.material_index = 0


@op("mesh.separate", _edit_mesh)
def separate(type="SELECTED"):
    enum("separate", "type", type, ("SELECTED", "MATERIAL", "LOOSE"))
    ob = active()
    bm = bmesh._live(ob.data)
    if type == "SELECTED":
        f = sel_f(bm)
        g = sel_v(bm) if not f else None
        if not f and not g:
            raise Refuse("Nothing selected")
        parts = [(f, [e for e in sel_e(bm) if not e._l] if f else sel_e(bm), g or [])]
    elif type == "MATERIAL":
        by = {}
        for x in bm.faces:
            by.setdefault(x.material_index, []).append(x)
        parts = [(l, [], []) for l in list(by.values())[1:]]
    else:
        seen = set()
        parts = []
        for v in bm.verts:
            if v not in seen:
                i = _islands([v])
                seen |= i
                parts.append((list(dict.fromkeys(f for x in i for f in x.link_faces)), [e for e in dict.fromkeys(e for x in i for e in x._e) if not e._l], [x for x in i if not x._e]))
        parts = parts[1:]
    if not parts:
        return {"CANCELLED"}
    new = []
    for f, e, v in parts:
        g = {**dict.fromkeys(f), **dict.fromkeys(e), **dict.fromkeys(v)}
        r = B.duplicate(bm, geom=list(g))
        part = [x for x in r["geom"]]
        o = ob.copy()
        o.data = ob.data.copy()
        ob.users_collection[0].objects.link(o)
        n = bmesh.new()
        _move(bm, n, part)
        if type == "MATERIAL":
            _one_material(o.data, n)
        n._write(o.data._n)
        new.append(o)
        if f:
            B.delete(bm, geom=f, context="FACES")
        for x in e:
            if x._bm:
                bm.edges.remove(x)
        ends = {y for x in e for y in x._v}
        for x in [*ends, *v]:
            if x._bm and not x._e:
                bm.verts.remove(x)
    if type == "MATERIAL":
        _one_material(ob.data, bm)
    for o in new:
        K.select(o._n, True)
    _touch(bm)


def _move(a, b, geom):
    """Take elements out of one BMesh into an empty one."""
    b._share(a)
    for x in geom:
        q = a.verts if isinstance(x, BMVert) else a.edges if isinstance(x, BMEdge) else a.faces
        t = b.verts if isinstance(x, BMVert) else b.edges if isinstance(x, BMEdge) else b.faces
        q._drop(x)
        t._add(x)
        x._bm = b


@edit("mesh.edge_split mesh.rip mesh.rip_move")
def edge_split_op(bm, type="EDGE"):
    r = B.split_edges(bm, edges=sel_e(bm))


# ---------------------------------------------------------------- adding geometry


@edit("mesh.extrude_region mesh.extrude_context")
def extrude_region(bm, use_normal_flip=False, use_dissolve_ortho_edges=False):
    g = sel_f(bm) + sel_e(bm) + sel_v(bm)
    if not g:
        return False
    v, e, f, s = B._extrude(bm, g, False, use_normal_flip)
    only(bm, f or [x for x in e] or v)


def _then_move(first, d, t, normal=False):
    r = nested_call(first, d) if d is not None else _run(first)
    if t:
        nested_call("transform.translate", t)
    return r


def _run(name, **k):
    from .ops import HANDLERS

    return HANDLERS[name][0](**k)


@op("mesh.extrude_region_move mesh.extrude_context_move", _edit_mesh)
def extrude_region_move(MESH_OT_extrude_region=None, TRANSFORM_OT_translate=None, MESH_OT_extrude_context=None):
    return _then_move("mesh.extrude_region", MESH_OT_extrude_region or {}, TRANSFORM_OT_translate)


@op("mesh.extrude_region_shrink_fatten view3d.edit_mesh_extrude_move_shrink_fatten", _edit_mesh)
def extrude_region_shrink_fatten(MESH_OT_extrude_region=None, TRANSFORM_OT_shrink_fatten=None):
    r = _then_move("mesh.extrude_region", MESH_OT_extrude_region or {}, None)
    nested_call("transform.shrink_fatten", TRANSFORM_OT_shrink_fatten or {})
    return r


@op("view3d.edit_mesh_extrude_move_normal", _edit_mesh)
def edit_mesh_extrude_move_normal(dissolve_and_intersect=False):
    return _run("mesh.extrude_region")


@edit("mesh.extrude_faces_indiv")
def extrude_faces_indiv(bm):
    f = sel_f(bm)
    if not f:
        return False
    only(bm, B.extrude_discrete_faces(bm, faces=f)["faces"])


@op("mesh.extrude_faces_move", _edit_mesh)
def extrude_faces_move(MESH_OT_extrude_faces_indiv=None, TRANSFORM_OT_shrink_fatten=None):
    r = _then_move("mesh.extrude_faces_indiv", MESH_OT_extrude_faces_indiv or {}, None)
    nested_call("transform.shrink_fatten", TRANSFORM_OT_shrink_fatten or {})
    return r


@op("view3d.edit_mesh_extrude_individual_move", _edit_mesh)
def edit_mesh_extrude_individual_move():
    return _run("mesh.extrude_faces_indiv")


@edit("mesh.extrude_edges_indiv")
def extrude_edges_indiv(bm, use_normal_flip=False):
    e = sel_e(bm)
    if not e:
        return False
    r = B.extrude_edge_only(bm, edges=e, use_normal_flip=use_normal_flip)["geom"]
    only(bm, [x for x in r if isinstance(x, BMEdge)])


@op("mesh.extrude_edges_move", _edit_mesh)
def extrude_edges_move(MESH_OT_extrude_edges_indiv=None, TRANSFORM_OT_translate=None):
    return _then_move("mesh.extrude_edges_indiv", MESH_OT_extrude_edges_indiv or {}, TRANSFORM_OT_translate)


@edit("mesh.extrude_verts_indiv")
def extrude_verts_indiv(bm):
    v = sel_v(bm)
    if not v:
        return False
    only(bm, B.extrude_vert_indiv(bm, verts=v)["verts"])


@op("mesh.extrude_vertices_move", _edit_mesh)
def extrude_vertices_move(MESH_OT_extrude_verts_indiv=None, TRANSFORM_OT_translate=None):
    return _then_move("mesh.extrude_verts_indiv", MESH_OT_extrude_verts_indiv or {}, TRANSFORM_OT_translate)


@edit("mesh.extrude_repeat")
def extrude_repeat(bm, steps=10, offset=(0.0, 0.0, 0.0), scale_offset=1.0):
    d = bm._ob.matrix_world.to_3x3().inverted_safe() @ Vector(offset) * scale_offset
    for _ in range(steps):
        extrude_region(bm)
        for v in sel_v(bm):
            v._co = v._co + d


@edit("mesh.duplicate")
def duplicate(bm, mode=1):
    g = sel_f(bm) + sel_e(bm) + sel_v(bm)
    if not g:
        return False
    only(bm, B.duplicate(bm, geom=g)["geom"])


@op("mesh.duplicate_move", _edit_mesh)
def duplicate_move(MESH_OT_duplicate=None, TRANSFORM_OT_translate=None):
    return _then_move("mesh.duplicate", MESH_OT_duplicate or {}, TRANSFORM_OT_translate)


@edit("mesh.inset")
def inset(bm, use_boundary=True, use_even_offset=True, use_relative_offset=False, use_edge_rail=False, thickness=0.0, depth=0.0, use_outset=False, use_select_inset=False, use_individual=False,
          use_interpolate=True):
    f = sel_f(bm)
    if not f:
        return False
    if use_individual:
        r = B.inset_individual(bm, faces=f, thickness=thickness, depth=depth, use_even_offset=use_even_offset, use_interpolate=use_interpolate, use_relative_offset=use_relative_offset)
    else:
        r = B.inset_region(bm, faces=f, use_boundary=use_boundary, use_even_offset=use_even_offset, use_interpolate=use_interpolate, use_relative_offset=use_relative_offset, use_edge_rail=use_edge_rail,
                           thickness=thickness, depth=depth, use_outset=use_outset)
    only(bm, r["faces"] if use_select_inset else f)


@edit("mesh.bevel")
def bevel(bm, offset_type="OFFSET", offset=0.0, profile_type="SUPERELLIPSE", offset_pct=0.0, segments=1, profile=0.5, affect="EDGES", clamp_overlap=False, loop_slide=True, mark_seam=False,
          mark_sharp=False, material=-1, harden_normals=False, face_strength_mode="NONE", miter_outer="SHARP", miter_inner="SHARP", spread=0.1, vmesh_method="ADJ"):
    g = sel_v(bm) if affect == "VERTICES" else sel_e(bm)
    if not g:
        return False
    if offset_type == "PERCENT":
        offset = offset_pct / 100 * min(e.calc_length() for x in g for e in ([x] if isinstance(x, BMEdge) else x._e))
    elif offset_type == "WIDTH":
        offset /= sqrt(2)
    r = B.bevel(bm, geom=g, offset=offset, segments=segments, profile=profile, affect=affect, clamp_overlap=clamp_overlap, harden_normals=harden_normals, material=material)
    if mark_seam or mark_sharp:
        for e in r["edges"]:
            e.seam = e.seam or mark_seam
            e.smooth = e.smooth and not mark_sharp
    only(bm, r["faces"])


def _pick_edge(bm, i):
    es = list(bm.edges)
    if not 0 <= i < len(es):
        raise Refuse(f"edge_index={i}: the mesh has {len(es)} edges")
    return es[i]


@op("mesh.loopcut", _edit_mesh)
def loopcut(number_cuts=1, smoothness=0.0, falloff="INVERSE_SQUARE", object_index=-1, edge_index=-1, mesh_select_mode_init=(True, False, False)):
    if edge_index < 0:
        s = sel_e(edit_bm())
        if not s:
            raise Refuse("loopcut: give edge_index, one of the edges the cut goes through")
    ob = by_name("objects", editing[object_index]) if 0 <= object_index < len(editing) else active()
    bm = bmesh._live(ob.data)
    e = _pick_edge(bm, edge_index) if edge_index >= 0 else s[0]
    ring = _ring(e)
    r = B.subdivide_edges(bm, edges=ring, cuts=number_cuts, use_only_quads=True)
    new = [x for x in r["geom_split"] if isinstance(x, BMVert)]
    s = set(new)
    es = [x for x in dict.fromkeys(x for v in new for x in v._e) if x._v[0] in s and x._v[1] in s]
    if number_cuts > 1:
        # not the pieces of the edges that were cut
        near = {frozenset(x._v) for x in es}
        es = [x for x in es if len(x._l) != 2 or all(len(l.face._loops) == 4 for l in x._l)]
        es = [x for x in es if not _along(x, e, ring, s)]
    only(bm, es or new)
    _touch(bm)


def _along(x, e, ring, new):
    """Whether a new edge is a piece of a cut edge: then its line goes on at both ends."""
    a, b = x._v
    d = (b._co - a._co).normalized()
    for v, sign in ((a, -1), (b, 1)):
        for y in v._e:
            if y is not x:
                w = (y.other_vert(v)._co - v._co).normalized()
                if w.dot(d) * sign > 0.9999 and not any(l.face in {m.face for m in x._l} for l in y._l) and y.other_vert(v) not in new:
                    return True
    return False


@op("mesh.loopcut_slide", _edit_mesh)
def loopcut_slide(MESH_OT_loopcut=None, TRANSFORM_OT_edge_slide=None):
    r = nested_call("mesh.loopcut", MESH_OT_loopcut or {})
    if TRANSFORM_OT_edge_slide:
        nested_call("transform.edge_slide", TRANSFORM_OT_edge_slide)
    return r


def slide(bm, value, even=False, flipped=False):
    """Move the selected loop along the edges beside it: 1 = all the way to the one side."""
    s = set(sel_v(bm))
    if not s or not value:
        return
    rows = B._chains([e for e in sel_e(bm)])
    move = {}
    for row, closed in rows:
        k = len(row)
        left = None
        for i, v in enumerate(row):
            out = [e.other_vert(v) for e in v._e if e.other_vert(v) not in s]
            if not out:
                continue
            a = row[(i + 1) % k] if closed or i + 1 < k else None
            b = row[i - 1] if closed or i else None
            t = ((a._co if a else v._co) - (b._co if b else v._co)).normalized()
            side = v.normal.cross(t)
            pos = [w for w in out if (w._co - v._co).dot(side) > 1e-9]
            neg = [w for w in out if (w._co - v._co).dot(side) < -1e-9]
            w = pos if value > 0 else neg
            if w:
                move[v] = v._co.lerp(w[0]._co, abs(value))
    for v, c in move.items():
        v._co = c
    _touch(bm)


@edit("mesh.subdivide")
def subdivide(bm, number_cuts=1, smoothness=0.0, ngon=True, quadcorner="STRAIGHT_CUT", fractal=0.0, fractal_along_normal=0.0, seed=0):
    e = sel_e(bm)
    if not e:
        return False
    if "FACE" in bm._mode and "EDGE" not in bm._mode and "VERT" not in bm._mode:
        e = list({l.edge: None for f in sel_f(bm) for l in f._loops})
    if not ngon and quadcorner == "STRAIGHT_CUT":
        quadcorner = "INNER_VERT"  # the straight cut leaves a face with five corners
    r = B.subdivide_edges(bm, edges=e, use_single_edge=not ngon, smooth=smoothness, cuts=number_cuts, use_grid_fill=True, fractal=fractal, along_normal=fractal_along_normal, seed=seed, quad_corner_type=quadcorner)
    for x in r["geom"]:
        if isinstance(x, BMVert):
            x.select_ = True
    bm.select_flush(True)


@edit("mesh.subdivide_edgering")
def subdivide_edgering(bm, number_cuts=10, interpolation="PATH", smoothness=1.0, profile_shape_factor=0.0, profile_shape="SMOOTH"):
    B.subdivide_edges(bm, edges=sel_e(bm), cuts=number_cuts)


@edit("mesh.unsubdivide")
def unsubdivide(bm, iterations=2):
    B.unsubdivide(bm, verts=sel_v(bm), iterations=iterations)


@edit("mesh.bisect")
def bisect(bm, plane_co=ZERO, plane_no=ZERO, use_fill=False, clear_inner=False, clear_outer=False, threshold=0.0001, xstart=0, xend=0, ystart=0, yend=0, flip=False):
    if not any(plane_no):
        raise Refuse("bisect: give plane_no, the direction the cutting plane faces, and plane_co, a point on it")
    w = bm._ob.matrix_world
    co = w.inverted_safe() @ Vector(plane_co)
    no = w.to_3x3().transposed() @ Vector(plane_no)
    g = sel_f(bm) + sel_e(bm) + sel_v(bm)
    if not g:
        raise Refuse("Selected edges/faces required")
    r = B.bisect_plane(bm, geom=g, dist=threshold, plane_co=co, plane_no=no, clear_inner=clear_inner, clear_outer=clear_outer)
    cut = [x for x in r["geom_cut"] if x._bm]
    if use_fill:
        f = B.edgenet_fill(bm, edges=[x for x in cut if isinstance(x, BMEdge) and len(x._l) < 2] if clear_inner or clear_outer else [x for x in cut if isinstance(x, BMEdge)])["faces"]
        no = no.normalized()
        for x in f:
            if clear_outer and x.normal.dot(no) < 0 or clear_inner and x.normal.dot(no) > 0:
                x.normal_flip()
        cut += f
    only(bm, cut)


@edit("mesh.bridge_edge_loops")
def bridge_edge_loops(bm, type="SINGLE", use_merge=False, merge_factor=0.5, twist_offset=0, number_cuts=0, interpolation="PATH", smoothness=1.0, profile_shape_factor=0.0, profile_shape="SMOOTH"):
    f = sel_f(bm)
    if f:
        # selected faces give way to the tunnel
        parts = []
        s = set(f)
        e = [x for x in {l.edge: None for y in f for l in y._loops} if sum(l.face in s for l in x._l) == 1]
        B.delete(bm, geom=f, context="FACES_ONLY")
        for x in [x for x in {l for l in bm.edges if not l._l and l.select_ and l not in e}]:
            bm.edges.remove(x)
    else:
        e = [x for x in sel_e(bm) if len(x._l) < 2]
    r = B.bridge_loops(bm, edges=e, use_pairs=type == "PAIRS", use_cyclic=type == "CLOSED", use_merge=use_merge, merge_factor=merge_factor, twist_offset=twist_offset)
    fs = r["faces"]
    if number_cuts and fs:
        old = set(e)
        cross = [x for x in r["edges"] if x not in old]
        r = B.subdivide_edges(bm, edges=cross, cuts=number_cuts)
        fs = r.faces
    only(bm, fs)


@edit("mesh.edge_face_add")
def edge_face_add(bm):
    n = len(bm.faces) + len(bm.edges)
    r = B.contextual_create(bm, geom=sel_v(bm) + sel_e(bm))
    if n == len(bm.faces) + len(bm.edges):
        return False
    only(bm, r["faces"] or r["edges"])


@edit("mesh.fill")
def fill(bm, use_beauty=True):
    r = B.triangle_fill(bm, edges=[e for e in sel_e(bm) if len(e._l) < 2], use_beauty=use_beauty)
    f = [x for x in r["geom"] if isinstance(x, BMFace)]
    if not f:
        raise Refuse("Cannot fill edges with no faces; select a closed loop of edges")
    for x in f:
        x.select_set(True)


@edit("mesh.fill_holes")
def fill_holes(bm, sides=4):
    for f in B.holes_fill(bm, edges=sel_e(bm), sides=sides)["faces"]:
        f.select_set(True)


@edit("mesh.fill_grid")
def fill_grid(bm, span=1, offset=0, use_interp_simple=False):
    e = [x for x in sel_e(bm) if len(x._l) < 2]
    c = B._chains(e)
    if len(c) == 1 and c[0][1]:
        r = c[0][0]
        k = len(r)
        if k % 2 or k < 4:
            raise Refuse("Select an even number of vertices around the hole")
        r = r[offset % k :] + r[: offset % k]
        span = max(1, min(span if span > 1 or k == 4 else k // 4, k // 2 - 1))
        other = k // 2 - span
        # four sides: span, other, span, other
        a = r[: span + 1]
        b = r[span : span + other + 1]
        cc = r[span + other : 2 * span + other + 1][::-1]
        d = (r[2 * span + other :] + r[:1])[::-1]
        rows = [a]
        for t in range(1, other):
            row = [d[t]]
            v = t / other
            for s in range(1, span):
                u = s / span
                p = a[s]._co * (1 - v) + cc[s]._co * v + d[t]._co * (1 - u) + b[t]._co * u - (a[0]._co * (1 - u) * (1 - v) + a[-1]._co * u * (1 - v) + cc[-1]._co * u * v + cc[0]._co * (1 - u) * v)
                n = bm.verts.new(p)
                n._co = p
                row.append(n)
            row.append(b[t])
            rows.append(row)
        rows.append(cc)
        fs = [bm.faces._make([rows[t][s], rows[t][s + 1], rows[t + 1][s + 1], rows[t + 1][s]]) for t in range(other) for s in range(span)]
        same = sum(1 for l in fs[0]._loops for m in l.edge._l if m is not l and m.vert is l.vert)
        if same:
            for f in fs:
                f.normal_flip()
    else:
        fs = B.grid_fill(bm, edges=e)["faces"]
    only(bm, fs)


@edit("mesh.spin")
def spin(bm, steps=12, dupli=False, angle=1.5707963705062866, use_auto_merge=True, use_normal_flip=False, center=ZERO, axis=ZERO):
    if not any(axis):
        raise Refuse("spin: give axis, like axis=(0, 0, 1), and center")
    w = bm._ob.matrix_world
    g = sel_f(bm) + sel_e(bm) + sel_v(bm)
    if not g:
        return False
    inv = w.inverted_safe()
    B.spin(bm, geom=g, cent=inv @ Vector(center), axis=(inv.to_3x3() @ Vector(axis)).normalized(), angle=angle, steps=steps, use_duplicate=dupli, use_merge=use_auto_merge, use_normal_flip=use_normal_flip)
    last = [x for x in sel_v(bm)]
    flush(bm)


@edit("mesh.screw")
def screw(bm, steps=9, turns=1, center=ZERO, axis=ZERO):
    ax = Vector(axis if any(axis) else (0, 0, 1)).normalized()
    v = sel_v(bm)
    rows = B._chains(sel_e(bm))
    if len(rows) != 1 or rows[0][1]:
        raise Refuse("You have to select a string of connected vertices too")
    r = rows[0][0]
    d = ax * (r[-1]._co - r[0]._co).dot(ax)
    B.spin(bm, geom=v + sel_e(bm), cent=center, axis=ax, dvec=d / steps, angle=2 * pi * turns, steps=steps * turns)


@edit("mesh.symmetrize")
def symmetrize(bm, direction="NEGATIVE_X", threshold=0.0001):
    enum("symmetrize", "direction", direction, ("NEGATIVE_X", "POSITIVE_X", "NEGATIVE_Y", "POSITIVE_Y", "NEGATIVE_Z", "POSITIVE_Z"))
    # NEGATIVE_X here means: from -X to +X
    r = B.symmetrize(bm, input=sel_f(bm) + sel_e(bm) + sel_v(bm), direction=("-" if direction[0] == "N" else "") + direction[-1], dist=threshold)


@edit("mesh.symmetry_snap")
def symmetry_snap(bm, direction="NEGATIVE_X", threshold=0.05, factor=0.5, use_center=True):
    note("bpy.ops.mesh.symmetry_snap", "bpy.ops.mesh.symmetrize makes both sides equal")


@edit("mesh.solidify")
def solidify(bm, thickness=0.01):
    r = B.solidify(bm, geom=sel_f(bm), thickness=thickness)
    only(bm, r["geom"])


@edit("mesh.wireframe")
def wireframe(bm, use_boundary=True, use_even_offset=True, use_relative_offset=False, use_replace=True, thickness=0.01, offset=0.01, use_crease=False, crease_weight=0.01):
    raise unsupported("bpy.ops.mesh.wireframe", "Use the WIREFRAME modifier: ob.modifiers.new('Wireframe', 'WIREFRAME').")


@edit("mesh.convex_hull")
def convex_hull(bm, delete_unused=True, use_existing_faces=True, make_holes=False, join_triangles=True, face_threshold=0.698132, shape_threshold=0.698132, topology_influence=0.0, uvs=False, vcols=False,
                seam=False, sharp=False, materials=False):
    v = sel_v(bm)
    old = [f for f in bm.faces if all(l.vert.select_ for l in f._loops)]
    B.delete(bm, geom=old, context="FACES_ONLY")
    r = B.convex_hull(bm, input=v)
    fs = [x for x in r["geom"] if isinstance(x, BMFace)]
    if not fs:
        raise Refuse("convex_hull: the points need to span a volume")
    if delete_unused:
        keep = {l.edge for f in fs for l in f._loops}
        for e in [e for e in bm.edges if e not in keep and e.select_ and not e._l]:
            bm.edges.remove(e)
        for x in r["geom_unused"]:
            if x._bm:
                bm.verts.remove(x)
    if join_triangles:
        out = B.join_triangles(bm, faces=fs, angle_face_threshold=min(face_threshold, 0.01), angle_shape_threshold=shape_threshold)["faces"]
        fs = [f for f in fs if f._bm] + out
    only(bm, fs)


@edit("mesh.poke")
def poke(bm, offset=0.0, use_relative_offset=False, center_mode="MEDIAN_WEIGHTED"):
    r = B.poke(bm, faces=sel_f(bm), offset=offset, use_relative_offset=use_relative_offset, center_mode={"MEDIAN_WEIGHTED": "MEAN_WEIGHTED", "MEDIAN": "MEAN"}.get(center_mode, "BOUNDS"))
    only(bm, r["faces"])


@edit("mesh.quads_convert_to_tris")
def quads_convert_to_tris(bm, quad_method="BEAUTY", ngon_method="BEAUTY"):
    quad = {"SHORTEST_DIAGONAL": "SHORT_EDGE", "LONGEST_DIAGONAL": "LONG_EDGE", "FIXED_ALTERNATE": "ALTERNATE"}.get(quad_method, quad_method)
    B.triangulate(bm, faces=sel_f(bm), quad_method=quad, ngon_method=ngon_method)


@edit("mesh.tris_convert_to_quads")
def tris_convert_to_quads(bm, face_threshold=0.698132, shape_threshold=0.698132, topology_influence=0.0, uvs=False, vcols=False, seam=False, sharp=False, materials=False, deselect_joined=False,
                          merge_limit=0, neighbor_debug=0):
    for f in B.join_triangles(bm, faces=sel_f(bm), angle_face_threshold=face_threshold, angle_shape_threshold=shape_threshold, cmp_seam=seam, cmp_sharp=sharp, cmp_materials=materials)["faces"]:
        f.select_set(True)


@edit("mesh.beautify_fill mesh.average_normals mesh.smooth_normals mesh.merge_normals mesh.split_normals mesh.point_normals mesh.sort_elements mesh.normals_tools mesh.set_normals_from_faces "
      "mesh.mod_weighted_strength mesh.colors_rotate mesh.colors_reverse mesh.blend_from_shape mesh.shape_propagate_to_all mesh.attribute_set", False)
def nothing(bm, **k):
    note("this mesh operator")


@edit("mesh.face_make_planar")
def face_make_planar(bm, factor=1.0, repeat=1):
    B.planar_faces(bm, faces=sel_f(bm), iterations=repeat, factor=factor)


@edit("mesh.vert_connect mesh.vert_connect_path")
def vert_connect(bm):
    s = sel_v(bm)
    r = B.connect_vert_pair(bm, verts=s)["edges"] if len(s) == 2 else B.connect_verts(bm, verts=s)["edges"]
    if not r:
        raise Refuse("Could not connect vertices")
    for e in r:
        e.select_set(True)


@edit("mesh.vert_connect_nonplanar mesh.vert_connect_concave", False)
def vert_connect_other(bm, angle_limit=0.0872665):
    note("this mesh operator")


@edit("mesh.edge_rotate")
def edge_rotate(bm, use_ccw=False):
    only(bm, B.rotate_edges(bm, edges=sel_e(bm), use_ccw=use_ccw)["edges"])


@edit("mesh.offset_edge_loops")
def offset_edge_loops(bm, use_cap_endpoint=False):
    only(bm, B.offset_edgeloops(bm, edges=sel_e(bm))["edges"])


@op("mesh.offset_edge_loops_slide", _edit_mesh)
def offset_edge_loops_slide(MESH_OT_offset_edge_loops=None, TRANSFORM_OT_edge_slide=None):
    raise unsupported("bpy.ops.mesh.offset_edge_loops_slide", "Use bpy.ops.mesh.loopcut_slide twice, or a BEVEL with two segments.")


@edit("mesh.vertices_smooth")
def vertices_smooth(bm, factor=0.0, repeat=1, xaxis=True, yaxis=True, zaxis=True, wait_for_input=True):
    for _ in range(max(repeat, 1)):
        B.smooth_vert(bm, verts=sel_v(bm), factor=factor, use_axis_x=xaxis, use_axis_y=yaxis, use_axis_z=zaxis)


@edit("mesh.vertices_smooth_laplacian")
def vertices_smooth_laplacian(bm, repeat=1, lambda_factor=1.0, lambda_border=5e-05, use_x=True, use_y=True, use_z=True, preserve_volume=True):
    for _ in range(max(repeat, 1)):
        B.smooth_laplacian_vert(bm, verts=sel_v(bm), lambda_factor=lambda_factor, lambda_border=lambda_border, use_x=use_x, use_y=use_y, use_z=use_z, preserve_volume=preserve_volume)


@edit("mesh.noise")
def noise(bm, factor=0.1):
    from mathutils import noise as N

    for v in sel_v(bm):
        v._co = v._co + Vector((0, 0, factor * N.noise(v._co)))


@edit("mesh.intersect_boolean mesh.intersect mesh.face_split_by_edges")
def intersect(bm, operation="DIFFERENCE", use_swap=False, use_self=False, threshold=1e-06, solver="EXACT", mode="SELECT_UNSELECT", separate_mode="CUT"):
    raise unsupported("booleans inside edit mode", "Separate the parts into objects and use a BOOLEAN modifier.")


@op("mesh.decimate", _edit_mesh)
def decimate(ratio=1.0, use_vertex_group=False, vertex_group_factor=1.0, invert_vertex_group=False, use_symmetry=False, symmetry_axis="Y"):
    raise unsupported("decimate in edit mode", "Use the DECIMATE modifier: ob.modifiers.new('Decimate', 'DECIMATE').ratio = 0.5, then modifier_apply.")


# ---------------------------------------------------------------- normals, marks, data


@edit("mesh.normals_make_consistent")
def normals_make_consistent(bm, inside=False):
    f = sel_f(bm)
    if not f:
        return False
    B.recalc_face_normals(bm, faces=f)
    if inside:
        B.reverse_faces(bm, faces=f)


@edit("mesh.flip_normals")
def flip_normals(bm, only_clnors=False):
    B.reverse_faces(bm, faces=sel_f(bm))


@edit("mesh.mark_sharp")
def mark_sharp(bm, clear=False, use_verts=False):
    v = set(sel_v(bm))
    for e in [e for e in bm.edges if e._v[0] in v or e._v[1] in v] if use_verts else sel_e(bm):
        e.smooth = clear


@edit("mesh.mark_seam")
def mark_seam(bm, clear=False):
    for e in sel_e(bm):
        e.seam = not clear


@edit("mesh.set_sharpness_by_angle")
def set_sharpness_by_angle(bm, angle=0.523599, extend=False):
    for e in sel_e(bm):
        if len(e._l) == 2:
            s = e._l[0].face.normal.angle(e._l[1].face.normal, 0.0) > angle
            e.smooth = not s and (e.smooth or not extend)


@edit("mesh.faces_shade_smooth")
def faces_shade_smooth(bm):
    for f in sel_f(bm):
        f.smooth = True


@edit("mesh.faces_shade_flat")
def faces_shade_flat(bm):
    for f in sel_f(bm):
        f.smooth = False


def _mesh_active():
    a = active()
    return None if a is not None and a.type == "MESH" else "the active object must be a mesh"


@op("mesh.mark_freestyle_edge mesh.mark_freestyle_face mesh.customdata_custom_splitnormals_add mesh.customdata_custom_splitnormals_clear mesh.customdata_mask_clear mesh.customdata_skin_add mesh.customdata_skin_clear "
    "mesh.reorder_vertices_spatial", _mesh_active)
def customdata(**k):
    note("this kind of mesh data", "smooth shading and sharp edges decide the normals")


@op("mesh.uv_texture_add", _mesh_active)
def uv_texture_add():
    m = active().data
    if K.mode() == "EDIT":
        bmesh._live(m).loops.layers.uv.new()
    else:
        m.uv_layers.new()


@op("mesh.uv_texture_remove", _mesh_active)
def uv_texture_remove():
    m = active().data
    if K.mode() == "EDIT":
        l = bmesh._live(m).loops.layers.uv
        l.remove(l.active)
    else:
        m.uv_layers.remove(m.uv_layers.active)


@op("mesh.vertex_color_add geometry.color_attribute_add geometry.attribute_add", _mesh_active)
def vertex_color_add(name="Attribute", domain="POINT", data_type="FLOAT_COLOR", color=(0.0, 0.0, 0.0, 1.0)):
    if K.mode() == "EDIT":
        raise Refuse("add attributes in object mode: bpy.ops.object.mode_set(mode='OBJECT')")
    m = active().data
    l = m.attributes.new(name, data_type, domain)
    if data_type.endswith("COLOR"):
        n = len(l.data)
        l.data.foreach_set("color", list(color) * n)


# ---------------------------------------------------------------- UVs


def _uv(bm, make=True):
    l = bm.loops.layers.uv
    return l.active or (l.new("UVMap") if make else None)


def _native_uv(bm, op_name, **k):
    """Run one of Genga's own UV operators on the selected faces."""
    _uv(bm)
    n = bm._ob.data._n
    bm._write(n)
    call(op_name, object=bm._ob._n, **k)
    bm._reload(n)


def _to_bounds(bm, fs, l, scale, clip):
    if scale:
        u = [x[l].uv for f in fs for x in f._loops]
        lo = [min(p[i] for p in u) for i in (0, 1)]
        hi = [max(p[i] for p in u) for i in (0, 1)]
        for p in u:
            for i in (0, 1):
                p[i] = (p[i] - lo[i]) / max(hi[i] - lo[i], 1e-9)
    elif clip:
        for f in fs:
            for x in f._loops:
                p = x[l].uv
                p.x, p.y = min(max(p.x, 0.0), 1.0), min(max(p.y, 0.0), 1.0)


def _faces(bm):
    f = sel_f(bm)
    if not f:
        print("Warning: no faces are selected; bpy.ops.mesh.select_all(action='SELECT') first")
    return f


@edit("uv.cube_project")
def cube_project(bm, cube_size=1.0, correct_aspect=True, clip_to_bounds=False, scale_to_bounds=False):
    fs = _faces(bm)
    if not fs:
        return False
    l = _uv(bm)
    vs = {x.vert for f in fs for x in f._loops}
    c = Vector([(min(v._co[i] for v in vs) + max(v._co[i] for v in vs)) / 2 for i in range(3)])
    for f in fs:
        n = [abs(x) for x in f.normal]
        i = 2 if n[2] >= n[0] and n[2] >= n[1] else 1 if n[1] >= n[0] and n[1] >= n[2] else 0
        a, b = ((1, 2), (0, 2), (0, 1))[i]
        for x in f._loops:
            p = x.vert._co - c
            x[l].uv = (0.5 + p[a] / cube_size, 0.5 + p[b] / cube_size)
    _to_bounds(bm, fs, l, scale_to_bounds, clip_to_bounds)


def _around(bm, fs, l, sphere, direction):
    """Angles around an axis: Z of the object, or what the view from above makes of it."""
    enum("sphere_project" if sphere else "cylinder_project", "direction", direction, ("VIEW_ON_EQUATOR", "VIEW_ON_POLES", "ALIGN_TO_OBJECT"))
    equator = direction == "VIEW_ON_EQUATOR"
    turn = 0.25 if direction == "VIEW_ON_POLES" else 0.0
    vs = {x.vert for f in fs for x in f._loops}
    c = Vector([(min(v._co[i] for v in vs) + max(v._co[i] for v in vs)) / 2 for i in range(3)])
    for f in fs:
        u = []
        for x in f._loops:
            p = x.vert._co - c
            r = p.length
            a, b, h = (p.x, p.z, p.y) if equator else (-p.x, p.y, p.z)
            pole = abs(a) < 1e-6 and abs(b) < 1e-6
            t = 0.5 + turn + (0.0 if pole else atan2(a, b) / (2 * pi))
            u.append([t - 1 if t > 1.0 else t, (1 - _acos(h / r) / pi if r else 0.0) if sphere else (h + 1) / 2, pole])
        # a point on the seam belongs to the side of the others
        near = [q[0] for q in u if not q[2] and 1e-6 < q[0] < 1 - 1e-6]
        if near:
            for q in u:
                if not q[2] and not 1e-6 < q[0] < 1 - 1e-6:
                    q[0] = 0.0 if sum(near) / len(near) < 0.5 else 1.0
        known = [q[0] for q in u if not q[2]]
        wrap = known and max(known) - min(known) > 0.5
        for x, q in zip(f._loops, u):
            x[l].uv = (q[0] + 1 if wrap and not q[2] and q[0] < 0.5 else q[0], q[1])


def _acos(x):
    from math import acos

    return acos(max(-1.0, min(1.0, x)))


@edit("uv.sphere_project")
def sphere_project(bm, direction="VIEW_ON_EQUATOR", align="POLAR_ZX", pole="PINCH", seam=False, correct_aspect=True, clip_to_bounds=False, scale_to_bounds=False):
    fs = _faces(bm)
    if not fs:
        return False
    l = _uv(bm)
    _around(bm, fs, l, True, direction)
    _to_bounds(bm, fs, l, scale_to_bounds, clip_to_bounds)


@edit("uv.cylinder_project")
def cylinder_project(bm, direction="VIEW_ON_EQUATOR", align="POLAR_ZX", pole="PINCH", seam=False, radius=1.0, correct_aspect=True, clip_to_bounds=False, scale_to_bounds=False):
    fs = _faces(bm)
    if not fs:
        return False
    l = _uv(bm)
    _around(bm, fs, l, False, direction)
    _to_bounds(bm, fs, l, scale_to_bounds, clip_to_bounds)


@edit("uv.reset")
def uv_reset(bm):
    l = _uv(bm)
    for f in sel_f(bm):
        n = len(f._loops)
        for i, x in enumerate(f._loops):
            if n == 4:
                x[l].uv = ((0, 0), (1, 0), (1, 1), (0, 1))[i]
            elif n == 3:
                x[l].uv = ((0, 0), (1, 0), (1, 1))[i]
            else:
                a = 2 * pi * i / n
                x[l].uv = (0.5 + 0.5 * sin(a), 0.5 + 0.5 * cos(a))


@edit("uv.project_from_view")
def project_from_view(bm, orthographic=False, camera_bounds=True, correct_aspect=True, clip_to_bounds=False, scale_to_bounds=False):
    # there is no view in a script: from the camera, or from above
    cam = scene().camera
    fs = _faces(bm)
    if not fs:
        return False
    l = _uv(bm)
    w = bm._ob.matrix_world
    if cam is not None and camera_bounds:
        from bpy_extras.object_utils import world_to_camera_view

        for f in fs:
            for x in f._loops:
                x[l].uv = world_to_camera_view(scene(), cam, w @ x.vert._co)[:2]
    else:
        for f in fs:
            for x in f._loops:
                p = w @ x.vert._co
                x[l].uv = (p.x, p.y)
    _to_bounds(bm, fs, l, scale_to_bounds, clip_to_bounds)


@edit("uv.unwrap")
def unwrap(bm, method="ANGLE_BASED", fill_holes=False, correct_aspect=True, use_subsurf_data=False, margin_method="SCALED", margin=0.001, no_flip=False, iterations=10, use_weights=False, weight_group="uv_importance",
           weight_factor=1.0):
    if not _faces(bm):
        return False
    _native_uv(bm, "mesh.uv_unwrap", method="unwrap", margin=max(margin, 0.0))


@edit("uv.smart_project")
def smart_project(bm, angle_limit=1.15192, margin_method="SCALED", rotate_method="AXIS_ALIGNED_Y", island_margin=0.0, area_weight=0.0, correct_aspect=True, scale_to_bounds=False):
    if not _faces(bm):
        return False
    # the limit was in degrees once
    a = angle_limit * 180 / pi if angle_limit <= pi / 2 + 1e-4 else angle_limit
    _native_uv(bm, "mesh.uv_unwrap", method="smart", angle=a, margin=island_margin)


@edit("uv.lightmap_pack")
def lightmap_pack(bm, PREF_CONTEXT="SEL_FACES", PREF_PACK_IN_ONE=True, PREF_NEW_UVLAYER=False, PREF_BOX_DIV=12, PREF_MARGIN_DIV=0.1):
    if PREF_NEW_UVLAYER:
        bm.loops.layers.uv.new()
    _native_uv(bm, "mesh.uv_unwrap", method="lightmap")


@edit("uv.pack_islands")
def pack_islands(bm, udim_source="CLOSEST_UDIM", rotate=True, rotate_method="ANY", scale=True, merge_overlap=False, margin_method="SCALED", margin=0.001, pin=False, pin_method="LOCKED", shape_method="CONCAVE"):
    _native_uv(bm, "mesh.uv_pack", margin=margin)


@edit("uv.average_islands_scale uv.minimize_stretch uv.select_all uv.select_linked uv.select_more uv.select_less uv.pin uv.stitch uv.weld uv.remove_doubles uv.align uv.align_rotation uv.snap_selected uv.snap_cursor "
      "uv.hide uv.reveal uv.select_split uv.select_overlap uv.select_similar uv.select_mode uv.cursor_set uv.seams_from_islands uv.export_layout uv.follow_active_quads uv.rip uv.copy uv.paste", False)
def uv_other(bm, **k):
    if any(v not in ("SELECT", "DESELECT") for v in k.values()):
        note("this UV operator", "uv layers can be changed directly: mesh.uv_layers.active.data[i].uv")


@edit("uv.mark_seam")
def uv_mark_seam(bm, clear=False):
    mark_seam(bm, clear)


@edit("mesh.uvs_rotate")
def uvs_rotate(bm, use_ccw=False):
    if _uv(bm, False):
        B.rotate_uvs(bm, faces=sel_f(bm), use_ccw=use_ccw)


@edit("mesh.uvs_reverse")
def uvs_reverse(bm):
    if _uv(bm, False):
        B.reverse_uvs(bm, faces=sel_f(bm))
