"""Curves, armatures, poses, animation, materials, images, files, rendering, and the operators that
only concern Blender's window."""

import os
from math import pi

import _genga as K
import bmesh
from mathutils import Euler, Matrix, Quaternion, Vector

from . import _anim, _datas, _meshes, _nodes, _objects, _rna
from ._objects import unique
from ._op_object import ONE, ZERO, add_object, bake, done, in_object, nested, nested_call, scene, set_mode, where
from ._op_object import _constrained, _con, active
from ._rna import by_name, call, note, quote, unlinked, unsupported
from ._scene import context, data, selected_objects
from .ops import Refuse, _last, enum, has_active, op

# ---------------------------------------------------------------- curves


def _curve(name, type, points, cyclic, location, rotation, scale, radius, enter, order=4, endpoint=False):
    """points: (co, weight) or (handle, co, handle, handle type)"""
    editing = K.mode() == "EDIT" and active() is not None and active().type == "CURVE"
    if editing:
        ob = active()
        for s in ob.data.splines:
            _select_points(s, False)
        m = ob.matrix_world.inverted_safe() @ Matrix.LocRotScale(where(location), Euler(rotation), scale if any(scale) else ONE)
        c = ob.data
    else:
        c = data.curves.new(name, "CURVE")
        c.dimensions = "3D"
        m = Matrix()
        K.curve_picked(c._n)
    s = c.splines.new(type)
    if type == "BEZIER":
        s.bezier_points.add(len(points) - 1)
        for attr, i in (("handle_left", 0), ("co", 1), ("handle_right", 2)):
            s.bezier_points.foreach_set(attr, [x for p in points for x in m @ (Vector(p[i]) * radius)])
        for a in ("handle_left_type", "handle_right_type"):
            s.bezier_points.foreach_set(a, [p[3] for p in points])
    else:
        s.points.add(len(points) - 1)
        s.points.foreach_set("co", [x for p in points for x in (*(m @ (Vector(p[0]) * radius)), p[1])])
        s.order_u = order
        s.use_endpoint_u = endpoint
    s.use_cyclic_u = cyclic
    _select_points(s, True)
    if not editing:
        add_object(name, c, where(location), rotation, scale if any(scale) else ONE)
        if enter:
            set_mode("EDIT")


def _select_points(s, on):
    for p in s.bezier_points if s.type == "BEZIER" else s.points:
        if s.type == "BEZIER":
            p.select_control_point = p.select_left_handle = p.select_right_handle = on
        else:
            p.select = on


@op("curve.primitive_bezier_curve_add")
def primitive_bezier_curve_add(radius=1.0, enter_editmode=False, align="WORLD", location=None, rotation=ZERO, scale=ZERO):
    p = [((-1.5, -0.5, 0), (-1, 0, 0), (-0.5, 0.5, 0), "ALIGNED"), ((0, 0, 0), (1, 0, 0), (2, 0, 0), "ALIGNED")]
    _curve("BezierCurve", "BEZIER", p, False, location, rotation, scale, radius, enter_editmode)


@op("curve.primitive_bezier_circle_add")
def primitive_bezier_circle_add(radius=1.0, enter_editmode=False, align="WORLD", location=None, rotation=ZERO, scale=ZERO):
    k = 0.5521449
    p = [((-1, -k, 0), (-1, 0, 0), (-1, k, 0), "AUTO"), ((-k, 1, 0), (0, 1, 0), (k, 1, 0), "AUTO"), ((1, k, 0), (1, 0, 0), (1, -k, 0), "AUTO"), ((k, -1, 0), (0, -1, 0), (-k, -1, 0), "AUTO")]
    _curve("BezierCircle", "BEZIER", p, True, location, rotation, scale, radius, enter_editmode)


@op("curve.primitive_nurbs_curve_add")
def primitive_nurbs_curve_add(radius=1.0, enter_editmode=False, align="WORLD", location=None, rotation=ZERO, scale=ZERO):
    _curve("NurbsCurve", "NURBS", [((-1.5, 0, 0), 1), ((-1, 1, 0), 1), ((1, 1, 0), 1), ((1.5, 0, 0), 1)], False, location, rotation, scale, radius, enter_editmode)


@op("curve.primitive_nurbs_circle_add")
def primitive_nurbs_circle_add(radius=1.0, enter_editmode=False, align="WORLD", location=None, rotation=ZERO, scale=ZERO):
    w = 0.5**0.5
    p = [((0, -1, 0), 1), ((-1, -1, 0), w), ((-1, 0, 0), 1), ((-1, 1, 0), w), ((0, 1, 0), 1), ((1, 1, 0), w), ((1, 0, 0), 1), ((1, -1, 0), w)]
    _curve("NurbsCircle", "NURBS", p, True, location, rotation, scale, radius, enter_editmode, 3, True)


@op("curve.primitive_nurbs_path_add")
def primitive_nurbs_path_add(radius=1.0, enter_editmode=False, align="WORLD", location=None, rotation=ZERO, scale=ZERO):
    _curve("NurbsPath", "NURBS", [((x, 0, 0), 1) for x in (-2, -1, 0, 1, 2)], False, location, rotation, scale, radius, enter_editmode, 5, True)


def _edit_curve():
    a = active()
    if K.mode() != "EDIT" or a is None or a.type != "CURVE":
        return "it needs a curve in edit mode: bpy.ops.object.mode_set(mode='EDIT')"


def _points():
    """(spline, index, point) of the selected points"""
    for s in active().data.splines:
        z = s.type == "BEZIER"
        for i, p in enumerate(s.bezier_points if z else s.points):
            if p.select_control_point if z else p.select:
                yield s, i, p


@op("curve.select_all", _edit_curve)
def curve_select_all(action="TOGGLE"):
    if action == "TOGGLE":
        action = "DESELECT" if any(True for _ in _points()) else "SELECT"
    for s in active().data.splines:
        _select_points(s, action == "SELECT")


@op("curve.handle_type_set", _edit_curve)
def handle_type_set(type="AUTOMATIC"):
    t = enum("handle_type_set", "type", type, ("AUTOMATIC", "VECTOR", "ALIGNED", "FREE_ALIGN", "TOGGLE_FREE_ALIGN"))
    t = {"AUTOMATIC": "AUTO", "FREE_ALIGN": "FREE", "TOGGLE_FREE_ALIGN": "FREE"}.get(t, t)
    for s, i, p in list(_points()):
        if s.type == "BEZIER":
            p.handle_left_type = p.handle_right_type = t


@op("curve.spline_type_set", _edit_curve)
def spline_type_set(type="POLY", use_handles=False):
    enum("spline_type_set", "type", type, ("POLY", "BEZIER", "NURBS"))
    for s in active().data.splines:
        if any(p.select_control_point if s.type == "BEZIER" else p.select for p in (s.bezier_points if s.type == "BEZIER" else s.points)):
            s.type = type
            _select_points(s, True)


@op("curve.cyclic_toggle", _edit_curve)
def cyclic_toggle(direction="CYCLIC_U"):
    for s in {id(s): s for s, _, _ in _points()}.values():
        pass
    seen = set()
    for s, _, _ in _points():
        if s.index not in seen:
            seen.add(s.index)
            s.use_cyclic_u = not s.use_cyclic_u


@op("curve.switch_direction", _edit_curve)
def switch_direction():
    seen = set()
    for s, _, _ in list(_points()):
        if s.index not in seen:
            seen.add(s.index)
            l = s._get("points")[::-1]
            for p in l:
                p["handle_left"], p["handle_right"] = p["handle_right"], p["handle_left"]
                p["handle_left_type"], p["handle_right_type"] = p["handle_right_type"], p["handle_left_type"]
            s._set("points", l)


@op("curve.subdivide", _edit_curve)
def curve_subdivide(number_cuts=1):
    for s in active().data.splines:
        z = s.type == "BEZIER"
        sel = [p.select_control_point if z else p.select for p in (s.bezier_points if z else s.points)]
        l = s._get("points")
        n = len(l)
        out = []
        for i in range(n):
            a = l[i]
            out.append(a)
            j = (i + 1) % n
            if (j == 0 and not s.use_cyclic_u) or not (sel[i] and sel[j]):
                continue
            b = l[j]
            for c in range(number_cuts):
                t = 1 / (number_cuts + 1 - c)
                if z:
                    p = [Vector(x) for x in (a["co"], a["handle_right"], b["handle_left"], b["co"])]
                    q = [x.lerp(y, t) for x, y in zip(p, p[1:])]
                    r = [x.lerp(y, t) for x, y in zip(q, q[1:])]
                    m = r[0].lerp(r[1], t)
                    a["handle_right"], b["handle_left"] = list(q[0]), list(q[2])
                    for x, y in ((a, "handle_right_type"), (b, "handle_left_type")):
                        if x[y] in ("AUTO", "VECTOR"):
                            x[y] = "ALIGNED"
                    new = dict(a, co=list(m), handle_left=list(r[0]), handle_right=list(r[1]), handle_left_type="ALIGNED", handle_right_type="ALIGNED")
                else:
                    new = dict(a, co=list(Vector(a["co"]).lerp(Vector(b["co"]), t)))
                for k in ("tilt", "radius", "weight"):
                    if k in a:
                        new[k] = a[k] + (b[k] - a[k]) * t
                out.append(new)
                a = new
        s._set("points", out)
        _select_points(s, True)


@op("curve.delete", _edit_curve)
def curve_delete(type="VERT"):
    c = active().data
    by = {}
    for s, i, _ in _points():
        by.setdefault(s.index, set()).add(i)
    for k in sorted(by, reverse=True):
        s = c.splines[k]
        l = [p for i, p in enumerate(s._get("points")) if i not in by[k]]
        if l:
            s._set("points", l)
        else:
            K.list_remove(c._k, c._n, "splines", k)


def _open_end(s, i):
    n = s.point_count_u
    return not s.use_cyclic_u and i in (0, n - 1)


@op("curve.extrude", _edit_curve)
def curve_extrude(mode="TRANSLATION"):
    c = active().data
    ends = [(s.index, i) for s, i, _ in _points() if _open_end(s, i)]
    if not ends:
        raise Refuse("curve.extrude: select the first or the last point of an open spline")
    for k, i in ends:
        s = c.splines[k]
        l = s._get("points")
        p = dict(l[i])
        first = i == 0 and len(l) > 1
        l = [p] + l if first else l + [p]
        _select_points(s, False)
        s._set("points", l)
        q = (s.bezier_points if s.type == "BEZIER" else s.points)[0 if first else len(l) - 1]
        if s.type == "BEZIER":
            q.select_control_point = q.select_left_handle = q.select_right_handle = True
        else:
            q.select = True


@op("curve.extrude_move", _edit_curve)
def curve_extrude_move(CURVE_OT_extrude=None, TRANSFORM_OT_translate=None):
    curve_extrude()
    if TRANSFORM_OT_translate:
        nested_call("transform.translate", TRANSFORM_OT_translate)


@op("curve.vertex_add", _edit_curve)
def curve_vertex_add(location=ZERO):
    a = active()
    p = a.matrix_world.inverted_safe() @ Vector(location)
    s = a.data.splines.active
    if s is None:
        s = a.data.splines.new("BEZIER")
    else:
        (s.bezier_points if s.type == "BEZIER" else s.points).add(1)
    n = s.point_count_u
    q = (s.bezier_points if s.type == "BEZIER" else s.points)[n - 1]
    if s.type == "BEZIER":
        q.co = q.handle_left = q.handle_right = p
        q.handle_left_type = q.handle_right_type = "AUTO"
    else:
        q.co = (*p, 1)
    _select_points(s, False)
    setattr(q, "select_control_point" if s.type == "BEZIER" else "select", True)


@op("curve.make_segment", _edit_curve)
def make_segment():
    c = active().data
    ends = [(s.index, i) for s, i, _ in _points() if _open_end(s, i)]
    if len(ends) < 2:
        raise Refuse("Select two end points")
    (a, i), (b, j) = ends[:2]
    if a == b:
        c.splines[a].use_cyclic_u = True
        return
    la, lb = c.splines[a]._get("points"), c.splines[b]._get("points")
    if i == 0:
        la.reverse()
    if j != 0:
        lb.reverse()
    c.splines[a]._set("points", la + lb)
    K.list_remove(c._k, c._n, "splines", b)


@op("curve.duplicate", _edit_curve)
def curve_duplicate():
    c = active().data
    for k in dict.fromkeys(s.index for s, _, _ in _points()):
        K.list_insert(c._k, c._n, "splines", None, K.get(c._k, c._n, f"splines[{k}]"))


@op("curve.radius_set", _edit_curve)
def radius_set(radius=1.0):
    for _, _, p in list(_points()):
        p.radius = radius


@op("curve.tilt_clear", _edit_curve)
def tilt_clear():
    for _, _, p in list(_points()):
        p.tilt = 0.0


@op("curve.smooth", _edit_curve)
def curve_smooth():
    for s in active().data.splines:
        z = s.type == "BEZIER"
        l = s._get("points")
        n = len(l)
        sel = [p.select_control_point if z else p.select for p in (s.bezier_points if z else s.points)]
        old = [Vector(p["co"]) for p in l]
        for i in range(n):
            if sel[i] and (s.use_cyclic_u or 0 < i < n - 1):
                c = old[i].lerp((old[i - 1] + old[(i + 1) % n]) / 2, 1 / 3)
                d = c - old[i]
                l[i]["co"] = list(c)
                if z:
                    for h in ("handle_left", "handle_right"):
                        l[i][h] = list(Vector(l[i][h]) + d)
        s._set("points", l)


@op("curve.shade_smooth curve.shade_flat curve.normals_make_consistent curve.select_linked curve.select_more curve.select_less curve.hide curve.reveal curve.de_select_first curve.de_select_last curve.smooth_radius "
    "curve.smooth_tilt curve.smooth_weight curve.spline_weight_set curve.split curve.separate curve.dissolve_verts curve.decimate curve.match_texture_space")
def curve_other(**k):
    note("this curve operator", "splines can be changed directly: curve.splines[0].bezier_points[i]")


# ---------------------------------------------------------------- text


def _edit_text():
    a = active()
    if K.mode() != "EDIT" or a is None or a.type != "FONT":
        return "it needs a text object in edit mode; easier: bpy.context.object.data.body = \"...\""


@op("font.text_insert", _edit_text)
def text_insert(text="", accent=False):
    a = active().data
    a.body = a.body + text


@op("font.delete", _edit_text)
def font_delete(type="PREVIOUS_CHARACTER"):
    a = active().data
    if type == "SELECTION" or _last.pop("text", None):
        a.body = ""
    else:
        a.body = a.body[:-1]


@op("font.select_all", _edit_text)
def font_select_all():
    _last["text"] = True


@op("font.line_break", _edit_text)
def line_break():
    active().data.body = active().data.body + "\n"


@op("font.case_set", _edit_text)
def case_set(case="LOWER"):
    active().data.body = active().data.body.lower() if case == "LOWER" else active().data.body.upper()


@op("font.move font.style_set font.style_toggle font.select_word")
def font_other(**k):
    note("this text operator", "ob.data.body holds the text")


@op("font.open", has_active)
def font_open(filepath="", relative_path=False):
    f = data.fonts.load(filepath)
    if active().type == "FONT":
        active().data.font = f


# ---------------------------------------------------------------- armatures


def _edit_bones():
    a = active()
    if K.mode() != "EDIT" or a is None or a.type != "ARMATURE":
        return "it needs an armature in edit mode: bpy.ops.object.mode_set(mode='EDIT')"


def _pose_mode():
    a = active()
    if K.mode() != "POSE" or a is None or a.type != "ARMATURE":
        return "it needs an armature in pose mode: bpy.ops.object.mode_set(mode='POSE')"


def _bsel(b, on, head=None, tail=None):
    b.select = on
    b.select_head = on if head is None else head
    b.select_tail = on if tail is None else tail


def _bones():
    return active().data.edit_bones


def _only_bones(names):
    for b in _bones():
        _bsel(b, b.name in names)
    if names:
        K.select_bones(list(names), names[-1] if isinstance(names, list) else next(iter(names)))


@op("armature.select_all", _edit_bones)
def armature_select_all(action="TOGGLE"):
    if action == "TOGGLE":
        action = "DESELECT" if any(b.select or b.select_tail for b in _bones()) else "SELECT"
    for b in _bones():
        _bsel(b, not b.select if action == "INVERT" else action == "SELECT")


@op("armature.bone_primitive_add", _edit_bones)
def bone_primitive_add(name="Bone"):
    b = _bones().new(name)
    b.head = active().matrix_world.inverted_safe() @ scene().cursor.location
    b.tail = b.head + Vector((0, 0, 1))
    _only_bones([b.name])


@op("armature.extrude", _edit_bones)
def armature_extrude(forked=False):
    new = []
    for b in list(_bones()):
        if b.select or b.select_tail:
            n = _bones().new(unique(b.name, list(_bones().keys())))
            n.head = n.tail = b.tail
            n.parent = b
            n.use_connect = True
            new.append(n)
        elif b.select_head and not b.use_connect:
            n = _bones().new(unique(b.name, list(_bones().keys())))
            n.head = n.tail = b.head
            if b.parent is not None:
                n.parent = b.parent
            new.append(n)
    if not new:
        raise Refuse("armature.extrude: select the tail of a bone: edit_bones['Bone'].select_tail = True")
    for b in _bones():
        _bsel(b, False)
    for n in new:
        _bsel(n, False, False, True)
    K.select_bones([n.name for n in new], new[-1].name)


@op("armature.extrude_move armature.extrude_forked", _edit_bones)
def armature_extrude_move(ARMATURE_OT_extrude=None, TRANSFORM_OT_translate=None):
    armature_extrude()
    if TRANSFORM_OT_translate:
        nested_call("transform.translate", TRANSFORM_OT_translate)
        for b in _bones():
            if b.select_tail and b.length:
                _bsel(b, True, not b.use_connect, True)


@op("armature.subdivide", _edit_bones)
def armature_subdivide(number_cuts=1):
    for b in [b for b in _bones() if b.select]:
        h, t = b.head.copy(), b.tail.copy()
        kids = [(c, c.use_connect) for c in b.children]
        b.tail = h.lerp(t, 1 / (number_cuts + 1))
        last = b
        for i in range(number_cuts):
            n = _bones().new(unique(b.name, list(_bones().keys())))
            n.head = h.lerp(t, (i + 1) / (number_cuts + 1))
            n.tail = h.lerp(t, (i + 2) / (number_cuts + 1))
            n.roll = b.roll
            n.parent = last
            n.use_connect = True
            _bsel(n, True)
            last = n
        for c, con in kids:
            c.parent = last
            c.use_connect = con


@op("armature.delete armature.dissolve", _edit_bones)
def armature_delete(confirm=True):
    for b in [b for b in _bones() if b.select]:
        _bones().remove(b)


@op("armature.duplicate", _edit_bones)
def armature_duplicate(do_flip_names=False):
    _dup([b for b in _bones() if b.select])


def _dup(bones, rename=None):
    new = {}
    for b in bones:
        n = _bones().new(unique(rename(b.name) if rename else b.name, list(_bones().keys())))
        K.map_set("armatures", active().data._n, "bones", n.name, dict(K.get("armatures", active().data._n, f"bones{quote(b.name)}")))
        new[b.name] = n
    for b in bones:
        p = b.parent
        n = new[b.name]
        if p is not None:
            n._set("parent", new[p.name].name if p.name in new else p.name)
    _only_bones([n.name for n in new.values()])
    return new


@op("armature.duplicate_move", _edit_bones)
def armature_duplicate_move(ARMATURE_OT_duplicate=None, TRANSFORM_OT_translate=None):
    armature_duplicate()
    nested_call("transform.translate", TRANSFORM_OT_translate)


def flip_name(n):
    """arm.L <-> arm.R"""
    import re

    pairs = {"l": "r", "r": "l", "L": "R", "R": "L"}
    num = re.search(r"\.\d{3}$", n)
    tail = num.group(0) if num else ""
    b = n[: len(n) - len(tail)] if tail else n
    m = re.search(r"([._ -])([lrLR])$", b)
    if m:
        return b[: m.start(2)] + pairs[m.group(2)] + tail
    m = re.match(r"([lrLR])([._ -])", b)
    if m:
        return pairs[m.group(1)] + b[1:] + tail
    for x, y in (("Left", "Right"), ("left", "right"), ("LEFT", "RIGHT")):
        for p, q in ((x, y), (y, x)):
            if b.startswith(p) or b.endswith(p):
                return (q + b[len(p):] if b.startswith(p) else b[: -len(p)] + q) + tail
    return n


@op("armature.symmetrize", _edit_bones)
def armature_symmetrize(direction="NEGATIVE_X", copy_bone_colors=False):
    sel = [b for b in _bones() if b.select and flip_name(b.name) != b.name]
    for b in list(sel):
        o = flip_name(b.name)
        if o in _bones():
            if _bones()[o] in sel and ((b.head.x + b.tail.x) > 0) == (direction == "NEGATIVE_X"):
                sel.remove(b)
    names = {b.name: flip_name(b.name) for b in sel}
    for b in sel:
        o = names[b.name]
        n = _bones().get(o) or _bones().new(o)
        K.map_set("armatures", active().data._n, "bones", n.name, dict(K.get("armatures", active().data._n, f"bones{quote(b.name)}")))
        n = _bones()[n.name]
        h, t = b.head.copy(), b.tail.copy()
        n._set("head", [-h.x, h.y, h.z])
        n._set("tail", [-t.x, t.y, t.z])
        n._set("roll", -b.roll)
        p = b.parent
        n._set("parent", None if p is None else flip_name(p.name) if p.name in names or flip_name(p.name) in _bones() else p.name)
    # constraints go along
    ob = active()
    for a, b in names.items():
        cs = K.find("objects", ob._n, f"pose.bones{quote(a)}.constraints")
        if cs:
            for c in cs:
                for k in ("subtarget", "pole_subtarget"):
                    if c.get(k):
                        c[k] = flip_name(c[k])
            K.set("objects", ob._n, f"pose.bones{quote(b)}.constraints", cs)


@op("armature.flip_names pose.flip_names", has_active)
def flip_names(do_strip_numbers=False):
    a = active()
    l = [b for b in (a.data.edit_bones if K.mode() == "EDIT" else a.data.bones) if b.select]
    for b in l:
        b.name = flip_name(b.name)


@op("armature.autoside_names pose.autoside_names", has_active)
def autoside_names(type="XAXIS", axis="XAXIS"):
    a = active()
    i = {"XAXIS": 0, "YAXIS": 1, "ZAXIS": 2}[axis if axis != "XAXIS" else type]
    for b in [b for b in (a.data.edit_bones if K.mode() == "EDIT" else a.data.bones) if b.select]:
        h = b._get("head")[i] + b._get("tail")[i]
        if abs(h) > 1e-5 and flip_name(b.name) == b.name:
            b.name = b.name + ((".L", ".R"), (".Bk", ".Fr"), (".Top", ".Bot"))[i][0 if h > 0 else 1]


@op("armature.parent_set", _edit_bones)
def armature_parent_set(type="CONNECTED"):
    enum("parent_set", "type", type, ("CONNECTED", "OFFSET"))
    act = context.active_bone or _bones().active
    if act is None:
        raise Refuse("armature.parent_set: set the parent first: edit_bones.active = edit_bones['Name']")
    for b in _bones():
        if b.select and b.name != act.name:
            b.parent = act
            if type == "CONNECTED":
                b.use_connect = True


@op("armature.parent_clear", _edit_bones)
def armature_parent_clear(type="CLEAR"):
    for b in _bones():
        if b.select:
            if type == "CLEAR":
                b.parent = None
            b.use_connect = False


@op("armature.switch_direction", _edit_bones)
def armature_switch_direction():
    for b in [b for b in _bones() if b.select]:
        h, t = b._get("head"), b._get("tail")
        b._set("use_connect", False)
        b._set("head", t)
        b._set("tail", h)


@op("armature.roll_clear", _edit_bones)
def roll_clear(roll=0.0):
    for b in _bones():
        if b.select:
            b.roll = roll


@op("armature.calculate_roll", _edit_bones)
def calculate_roll(type="POS_X", axis_flip=False, axis_only=False):
    names = ("POS_X", "POS_Z", "GLOBAL_POS_X", "GLOBAL_POS_Y", "GLOBAL_POS_Z", "NEG_X", "NEG_Z", "GLOBAL_NEG_X", "GLOBAL_NEG_Y", "GLOBAL_NEG_Z", "ACTIVE", "VIEW", "CURSOR")
    enum("calculate_roll", "type", type, names)
    inv = active().matrix_world.to_3x3().inverted_safe()
    for b in _bones():
        if not b.select:
            continue
        if type.startswith("GLOBAL"):
            v = Vector([float(x == type[-1]) for x in "XYZ"]) * (-1 if "NEG" in type else 1)
            v = inv @ v
        elif type == "CURSOR":
            v = active().matrix_world.inverted_safe() @ scene().cursor.location - b.head
        elif type == "ACTIVE" and _bones().active:
            v = _bones().active.z_axis
        elif type == "VIEW":
            v = Vector((0, -1, 0))
        else:
            # local tangents: lean towards the parent's bend
            v = b.x_axis if type.endswith("X") else b.z_axis
            v = v * (-1 if "NEG" in type else 1)
        b.align_roll(-v if axis_flip else v)


@op("armature.fill", _edit_bones)
def armature_fill():
    p = []
    for b in _bones():
        if b.select_tail:
            p.append((b.tail.copy(), b))
        if b.select_head:
            p.append((b.head.copy(), None))
    if len(p) < 2:
        raise Refuse("armature.fill: select two joints")
    n = _bones().new("Bone")
    n.head, n.tail = p[0][0], p[1][0]
    if p[0][1] is not None:
        n.parent = p[0][1]


@op("armature.select_hierarchy", _edit_bones)
def armature_select_hierarchy(direction="PARENT", extend=False):
    b = _bones().active
    t = b.parent if b is not None and direction == "PARENT" else (b.children or [None])[0] if b is not None else None
    if t is None:
        return {"CANCELLED"}
    _only_bones([t.name])


@op("armature.bone_layers armature.collection_add armature.collection_remove armature.collection_assign armature.collection_create_and_assign armature.assign_to_collection armature.move_to_collection "
    "armature.collection_select armature.select_linked armature.select_more armature.select_less armature.select_similar armature.align armature.merge armature.split armature.separate armature.reveal armature.hide "
    "pose.bone_layers pose.group_add pose.group_assign pose.hide pose.reveal pose.select_linked pose.select_grouped pose.paths_calculate pose.paths_clear pose.propagate pose.breakdown pose.push pose.relax pose.quaternions_flip")
def armature_other(**k):
    note("this bone operator", "bones can be changed directly: armature.edit_bones in edit mode, ob.pose.bones in any mode")


# ---------------------------------------------------------------- poses


def _posed(only_selected=True):
    a = active()
    s = set(K.selection()["bones"])
    return [b for b in a.pose.bones if b.name in s]


@op("pose.select_all", _pose_mode)
def pose_select_all(action="TOGGLE"):
    a = active()
    n = K.keys("armatures", a.data._n, "bones")
    s = K.selection()
    old = set(s["bones"])
    if action == "TOGGLE":
        action = "DESELECT" if old else "SELECT"
    new = n if action == "SELECT" else [] if action == "DESELECT" else [x for x in n if x not in old]
    K.select_bones(new, s["bone"])


def _rest_rot(b):
    if b.rotation_mode == "QUATERNION":
        b.rotation_quaternion = (1, 0, 0, 0)
    elif b.rotation_mode == "AXIS_ANGLE":
        b.rotation_axis_angle = (0, 0, 1, 0)
    else:
        b.rotation_euler = ZERO


@op("pose.loc_clear", _pose_mode)
def pose_loc_clear():
    for b in _posed():
        b.location = ZERO


@op("pose.rot_clear", _pose_mode)
def pose_rot_clear():
    for b in _posed():
        _rest_rot(b)


@op("pose.scale_clear", _pose_mode)
def pose_scale_clear():
    for b in _posed():
        b.scale = ONE


@op("pose.transforms_clear pose.user_transforms_clear", _pose_mode)
def pose_transforms_clear(only_selected=True):
    for b in _posed():
        b.location = ZERO
        b.scale = ONE
        _rest_rot(b)


@op("pose.rotation_mode_set", _pose_mode)
def rotation_mode_set(type="QUATERNION"):
    for b in _posed():
        b.rotation_mode = type


@op("pose.armature_apply", _pose_mode)
def armature_apply(selected=False):
    ob = active()
    m = {k: v.copy() for k, v in _datas._eval_bones(ob).items()}
    a = ob.data
    new = {}
    for b in ob.pose.bones:
        x = m[b.name]
        h = x.translation
        n = b.bone.length
        y = x.to_3x3().col[1].normalized()
        new[b.name] = (h.copy(), h + y * n * x.to_3x3().col[1].length, x)
    for n, (h, t, x) in new.items():
        p = f"bones{quote(n)}."
        K.set("armatures", a._n, p + "head", list(h))
        K.set("armatures", a._n, p + "tail", list(t))
        K.set("armatures", a._n, p + "roll", _datas.roll_of(h, t, x))
    for b in ob.pose.bones:
        b.location = ZERO
        b.scale = ONE
        _rest_rot(b)


@op("pose.visual_transform_apply", _pose_mode)
def pose_visual_transform_apply():
    ob = active()
    m = {k: v.copy() for k, v in _datas._eval_bones(ob).items()}
    for b in ob.pose.bones:
        if b.name in K.selection()["bones"]:
            for c in b.constraints:
                c.mute = True
            b.matrix = m[b.name]


_clip = {}


@op("pose.copy", _pose_mode)
def pose_copy():
    _clip["pose"] = {b.name: (list(b.location), list(b._quat()), list(b.scale)) for b in _posed()}


@op("pose.paste", _pose_mode)
def pose_paste(flipped=False, selected_mask=False):
    p = _clip.get("pose")
    if not p:
        raise Refuse("Copy buffer is empty: bpy.ops.pose.copy() first")
    ob = active()
    for n, (l, q, s) in p.items():
        if flipped:
            n = flip_name(n)
            l = [-l[0], l[1], l[2]]
            q = [q[0], q[1], -q[2], -q[3]]
        b = ob.pose.bones.get(n)
        if b is None:
            continue
        b.location, b.scale = l, s
        if b.rotation_mode == "QUATERNION":
            b.rotation_quaternion = q
        elif b.rotation_mode == "AXIS_ANGLE":
            r = Quaternion(q)
            b.rotation_axis_angle = (r.angle, *r.axis)
        else:
            b.rotation_euler = Quaternion(q).to_euler(b.rotation_mode)


@op("pose.constraint_add", _pose_mode)
def pose_constraint_add(type=""):
    b = context.active_pose_bone
    if b is None:
        raise Refuse("no active bone: arm.data.bones.active = arm.data.bones['Name']")
    b.constraints.new(type)


@op("pose.constraint_add_with_targets", _pose_mode)
def pose_constraint_add_with_targets(type=""):
    pose_constraint_add(type)
    b = context.active_pose_bone
    c = b.constraints[-1]
    o = [x for x in _posed() if x.name != b.name]
    if o:
        c.target = active()
        c.subtarget = o[0].name


@op("pose.constraints_clear", _pose_mode)
def pose_constraints_clear():
    for b in _posed():
        b.constraints.clear()


@op("pose.ik_add", _pose_mode)
def ik_add(with_targets=True):
    pose_constraint_add("IK")
    b = context.active_pose_bone
    c = b.constraints[-1]
    o = [x for x in _posed() if x.name != b.name]
    others = [x for x in selected_objects() if x is not active()]
    if with_targets and others:
        c.target = others[0]
    elif with_targets and o:
        c.target = active()
        c.subtarget = o[0].name


@op("pose.ik_clear", _pose_mode)
def ik_clear():
    for b in _posed():
        for c in [c for c in b.constraints if c.type == "IK"]:
            b.constraints.remove(c)


# ---------------------------------------------------------------- animation

SETS = {
    "LOCATION": ("location",), "ROTATION": ("rotation",), "SCALING": ("scale",), "LOCROT": ("location", "rotation"), "LOCSCALE": ("location", "scale"), "LOCROTSCALE": ("location", "rotation", "scale"),
    "ROTSCALE": ("rotation", "scale"), "AVAILABLE": None, "BUILTIN_KSI_VISUALLOC": ("location",), "BUILTIN_KSI_VISUALROT": ("rotation",), "BUILTIN_KSI_VISUALLOCROT": ("location", "rotation"),
    "BUILTIN_KSI_VISUALLOCROTSCALE": ("location", "rotation", "scale"), "WHOLECHARACTER": ("location", "rotation", "scale"), "BUILTIN_KSI_LOCROT": ("location", "rotation"),
}


def _set(name):
    k = str(name).upper().replace(" ", "").replace("&", "").replace(",", "").replace("_", "") if not str(name).startswith("BUILTIN") else name
    k = {"LOCATIONROTATION": "LOCROT", "LOCATIONROTATIONSCALE": "LOCROTSCALE", "SCALE": "SCALING", "LOCATIONSCALE": "LOCSCALE", "DEFAULT": "LOCROTSCALE"}.get(k, k)
    if k not in SETS:
        enum("keyframe_insert", "type", name, ("Available", "Location", "Rotation", "Scaling", "LocRot", "LocRotScale", "LocScale", "RotScale", "WholeCharacter"))
    return SETS[k]


def _animated():
    if K.mode() == "POSE":
        return _posed()
    return selected_objects()


def _rot(o):
    return {"QUATERNION": "rotation_quaternion", "AXIS_ANGLE": "rotation_axis_angle"}.get(o.rotation_mode, "rotation_euler")


def _keys(type, f):
    props = _set(type)
    l = _animated()
    if not l:
        raise Refuse("nothing is selected to key; use ob.keyframe_insert(data_path=\"location\", frame=1)")
    for o in l:
        if props is None:
            a = o._id.animation_data
            for c in list(a.action.fcurves) if a and a.action else []:
                f(o._id, c.data_path, c.array_index)
        else:
            for p in props:
                f(o, _rot(o) if p == "rotation" else p, -1)


@op("anim.keyframe_insert anim.keyframe_insert_by_name anim.keyframe_insert_menu")
def keyframe_insert(type="DEFAULT", confirm_success=False, always_prompt=False):
    if type == "DEFAULT":
        type = _last.get("keying", "LocRotScale")
    _keys(type, lambda o, p, i: _anim.insert(o, p, i))


@op("anim.keyframe_delete anim.keyframe_delete_by_name anim.keyframe_delete_v3d")
def keyframe_delete(type="DEFAULT", confirm=True, confirm_success=False):
    for o in _animated():
        a = o._id.animation_data
        for c in list(a.action.fcurves) if a and a.action else []:
            if type == "DEFAULT" or type.upper() == "AVAILABLE" or any((c.data_path.rpartition(".")[2] or c.data_path).startswith(p) for p in _set(type) or ()):
                _anim.delete(o._id, c.data_path, c.array_index)


@op("anim.keyframe_clear_v3d anim.keyframe_clear_vse")
def keyframe_clear(confirm=True):
    for o in selected_objects():
        o.animation_data_clear()


@op("anim.keying_set_active_set anim.keying_set_add")
def keying_set_active_set(type="DEFAULT"):
    _last["keying"] = type


@op("anim.change_frame")
def change_frame(frame=0.0, snap=False, seq_solo_preview=False, pass_through_on_strip_handles=False):
    scene().frame_set(int(frame))


@op("anim.previewrange_set")
def previewrange_set():
    pass


def _selected_keys():
    for o in selected_objects():
        for i in (o, o.data):
            a = getattr(i, "animation_data", None) if i is not None else None
            if a and a.action:
                for c in a.action.fcurves:
                    yield c


@op("graph.interpolation_type action.interpolation_type")
def interpolation_type(type="CONSTANT"):
    for c in _selected_keys():
        for k in c.keyframe_points:
            k.interpolation = type


@op("graph.handle_type action.handle_type")
def handle_type(type="FREE"):
    for c in _selected_keys():
        for k in c.keyframe_points:
            k.handle_left_type = k.handle_right_type = type


@op("graph.extrapolation_type action.extrapolation_type")
def extrapolation_type(type="CONSTANT"):
    for c in _selected_keys():
        if type == "MAKE_CYCLIC":
            if not any(m.type == "CYCLES" for m in c.modifiers):
                c.modifiers.new("CYCLES")
        elif type == "CLEAR_CYCLIC":
            for m in [m for m in c.modifiers if m.type == "CYCLES"]:
                c.modifiers.remove(m)
        else:
            c.extrapolation = type


@op("graph.easing_type action.easing_type")
def easing_type(type="AUTO"):
    for c in _selected_keys():
        for k in c.keyframe_points:
            k.easing = type


@op("graph.fmodifier_add")
def fmodifier_add(type="NULL", only_active=False):
    for c in _selected_keys():
        c.modifiers.new(type)


@op("graph.select_all action.select_all graph.clean action.clean graph.smooth graph.decimate graph.view_all graph.view_selected graph.frame_jump graph.snap action.snap graph.sample action.push_down action.stash action.new action.unlink "
    "action.view_all action.view_selected graph.previewrange_set anim.channels_expand anim.channels_select_all anim.channels_fcurves_enable anim.channels_editable_toggle anim.channels_setting_enable anim.channels_setting_disable anim.start_frame_set anim.end_frame_set")
def graph_other(**k):
    note("this animation editor operator", "keyframes can be changed directly: action.fcurves[i].keyframe_points[j]")


@op("nla.bake")
def nla_bake(frame_start=1, frame_end=250, step=1, only_selected=True, visual_keying=False, clear_constraints=False, clear_parents=False, use_current_action=False, clean_curves=False, bake_types={"POSE"},
             channel_types={"LOCATION", "ROTATION", "SCALE", "BBONE", "PROPS"}):
    l = selected_objects()
    if not l and active() is not None:
        l = [active()]
    names = set(K.selection()["bones"]) if only_selected and K.mode() == "POSE" else None
    bake(l, frame_start, frame_end, step, set(bake_types), visual_keying, clear_constraints, clear_parents, names)


@op("nla.tracks_add nla.select_all nla.actionclip_add nla.action_pushdown nla.view_all nla.tweakmode_enter nla.tweakmode_exit")
def nla_other(**k):
    note("this NLA operator", "use ob.animation_data.nla_tracks.new().strips.new(name, start, action)")


# ---------------------------------------------------------------- materials, images, worlds


@op("material.new")
def material_new():
    a = active()
    m = data.materials.new("Material")
    m.use_nodes = True
    if a is not None and a.type in ("MESH", "CURVE", "FONT"):
        a.active_material = m


@op("material.copy material.paste")
def material_copy():
    note("copying materials with operators", "use new = material.copy()")


@op("world.new")
def world_new():
    data.worlds.new("World")


@op("texture.new")
def texture_new():
    data.textures.new("Texture", "CLOUDS")


@op("image.new")
def image_new(name="Untitled", width=1024, height=1024, color=(0.0, 0.0, 0.0, 1.0), alpha=True, generated_type="BLANK", float=False, use_stereo_3d=False, tiled=False):
    i = data.images.new(name, width, height, alpha=alpha, float_buffer=float)
    i.generated_type = generated_type
    if generated_type == "BLANK":
        i.generated_color = color


@op("image.open")
def image_open(filepath="", directory="", files=(), use_sequence_detection=True, use_udim_detecting=True):
    l = [os.path.join(directory, f["name"]) for f in files] if files else [filepath]
    for f in l:
        data.images.load(f, check_existing=True)


@op("image.pack image.unpack image.reload image.save image.save_all_modified image.save_as image.save_sequence")
def image_other(**k):
    raise Refuse("this operator needs an image editor; use the image itself: image.pack(), image.save(), image.save_render(filepath), image.reload()")


@op("image.import_as_mesh_planes import_image.to_plane", in_object)
def import_as_mesh_planes(filepath="", files=(), directory="", height=1.0, align_axis="+Z", location=None, rotation=ZERO, scale=ONE, shader="PRINCIPLED", emit_strength=1.0, size_mode="ABSOLUTE", offset=True,
                          offset_axis="+X", offset_amount=0.1, force_reload=False, use_transparency=True, relative=True, interpolation="Linear", extension="CLIP", **k):
    l = [os.path.join(directory, f["name"]) for f in files] if files else [filepath]
    if not l or not l[0]:
        raise Refuse("import_as_mesh_planes: give files=[{\"name\": \"a.png\"}] and directory=\"/path\"")
    x = 0.0
    new = []
    for f in l:
        img = data.images.load(f, check_existing=True)
        w, h = img.size
        a = (w / h if h else 1.0) * height / 2
        b = height / 2
        name = os.path.splitext(os.path.basename(f))[0]
        me = data.meshes.new(name)
        me.from_pydata([(-a, -b, 0), (a, -b, 0), (a, b, 0), (-a, b, 0)], [], [(0, 1, 2, 3)])
        me.uv_layers.new(name="UVMap").data.foreach_set("uv", [0, 0, 1, 0, 1, 1, 0, 1])
        m = data.materials.new(name)
        m.use_nodes = True
        t = m.node_tree.nodes.new("ShaderNodeTexImage")
        t.image = img
        t.extension = extension
        p = next(n for n in m.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
        if shader == "PRINCIPLED":
            m.node_tree.links.new(t.outputs["Color"], p.inputs["Base Color"])
        else:
            p.inputs["Base Color"].default_value = (0, 0, 0, 1)
            m.node_tree.links.new(t.outputs["Color"], p.inputs["Emission Color"])
            p.inputs["Emission Strength"].default_value = emit_strength
        if use_transparency:
            m.node_tree.links.new(t.outputs["Alpha"], p.inputs["Alpha"])
        me.materials.append(m)
        at = Vector(where(location)) + Vector((x, 0, 0))
        r = {"+Z": ZERO, "-Z": (pi, 0, 0), "+X": (pi / 2, 0, pi / 2), "-X": (pi / 2, 0, -pi / 2), "+Y": (pi / 2, 0, pi), "-Y": (pi / 2, 0, 0)}.get(align_axis, rotation)
        new.append(add_object(name, me, at, rotation if any(rotation) else r, scale))
        x += 2 * a + offset_amount
    K.select_set([o._n for o in new])


@op("outliner.orphans_purge")
def orphans_purge(num_deleted=0, do_local_ids=True, do_linked_ids=True, do_recursive=True):
    n = data.orphans_purge()
    print(f"Info: Deleted {n} data-block(s)" if n else "Info: No orphaned data-blocks to purge")


@op("outliner.collection_new")
def outliner_collection_new(nested=True):
    scene().collection.children.link(data.collections.new("Collection"))


# ---------------------------------------------------------------- files


def _path(p, must=True):
    if not p:
        raise Refuse("No filepath given: pass filepath=\"/path/to/file\"")
    f = K.path(os.fspath(p), True)
    if must and not os.path.exists(f):
        raise Refuse(f"Cannot read file \"{p}\": No such file or directory")
    return f


def _fresh(op, **k):
    """Another document replaces this one."""
    from .app import handlers

    handlers._run("load_pre", None)
    bmesh._edit.clear()
    _op_editing().clear()
    r = K.call(op, k)
    _rna.reset()
    _meshes._build.clear()
    _meshes._temps.clear()
    handlers._run("load_post", None)
    return r


def _op_editing():
    from ._op_object import editing

    return editing


@op("wm.read_homefile wm.read_factory_settings")
def read_homefile(use_empty=False, use_factory_startup=False, use_factory_startup_app_template_only=False, app_template="", load_ui=True, use_splash=False):
    _fresh("file.new", empty=use_empty)
    if use_empty:
        K.set("scene", "Scene", "world", None)


@op("wm.read_factory_userpref wm.read_userpref wm.save_userpref wm.save_homefile wm.read_history")
def userpref(**k):
    pass


@op("wm.open_mainfile wm.revert_mainfile wm.recover_last_session")
def open_mainfile(filepath="", load_ui=True, use_scripts=True):
    f = _path(filepath or K.file() or "")
    if f.lower().endswith(".blend"):
        raise unsupported("reader for .blend files", "Export from Blender as .glb and use bpy.ops.import_scene.gltf(filepath=...), or open a .genga file.")
    _fresh("file.open", path=f)


@op("wm.save_mainfile wm.save_as_mainfile")
def save_as_mainfile(filepath="", copy=False, exit=False, incremental=False):
    p = filepath or K.file()
    if not p:
        raise Refuse("Unable to save an unsaved file with an empty filepath: pass filepath=\"/path/file.genga\"")
    p = K.path(os.fspath(p), True)
    if p.lower().endswith(".blend"):
        note("the .blend format", "the scene was saved as a .genga file with the same name")
        p = p[:-6] + ".genga"
    elif not p.lower().endswith(".genga"):
        p += ".genga"
    os.makedirs(os.path.dirname(p) or ".", exist_ok=True)
    from .app import handlers

    if K.mode() == "EDIT":
        bmesh._leave()
    handlers._run("save_pre", None)
    before = K.file()
    _nodes.viewport_to_nodes()
    call("file.save", path=p)
    if copy:
        K.file(before or "")
    handlers._run("save_post", None)


def _names_in(directory, filename, files):
    """(file, kind, names) of wm.append"""
    p = directory.replace("\\", "/").rstrip("/")
    for ext in (".genga", ".blend"):
        i = p.lower().find(ext)
        if i >= 0:
            f = p[: i + len(ext)]
            kind = p[i + len(ext) :].strip("/")
            break
    else:
        raise Refuse('wm.append: directory is the file plus the kind of data, like "/path/file.genga/Object/"')
    n = [x["name"] if isinstance(x, dict) else getattr(x, "name", x) for x in files] or [filename]
    if not kind and "/" in filename:
        kind, n = filename.split("/")[0], [filename.split("/", 1)[1]]
    return f, kind, n


@op("wm.append wm.link")
def append(filepath="", directory="", filename="", files=(), link=False, autoselect=True, active_collection=True, instance_collections=False, instance_object_data=False, set_fake=False, use_recursive=True, **k):
    if not directory and filepath:
        directory, _, filename = filepath.replace("\\", "/").rstrip("/").rpartition("/") if not filename else (filepath, "", filename)
    f, kind, names = _names_in(directory, filename, files)
    f = _path(f)
    if f.lower().endswith(".blend"):
        raise unsupported("reader for .blend files", "Export the objects from Blender as .glb and use bpy.ops.import_scene.gltf(filepath=...).")
    if kind and kind != "Object":
        with data.libraries.load(f) as (src, dst):
            a = {"Collection": "collections", "Material": "materials", "Mesh": "meshes", "NodeTree": "node_groups", "Action": "actions", "World": "worlds"}.get(kind)
            if a is None:
                raise unsupported(f"append of {kind}", "Object, Collection, Material, NodeTree, Action and World work.")
            setattr(dst, a, [n for n in getattr(src, a) if n in names])
        return
    call("file.append", path=f, objects=names)


def _import(name, exts, filepath, directory="", files=(), scale=None, **k):
    l = [os.path.join(directory, x["name"] if isinstance(x, dict) else x.name) for x in files] if files else [filepath]
    old = K.mode()
    if old != "OBJECT":
        set_mode("OBJECT")
    new = []
    for f in l:
        if not f:
            raise Refuse("Please select a file: pass filepath=\"/path/to/file\"")
        p = K.path(os.fspath(f), True)
        if not os.path.exists(p):
            raise Refuse(f"{name} Import: Cannot open file '{f}'")
        before = set(K.names("objects"))
        a = {"path": p}
        if scale and scale != 1.0:
            a["scale"] = scale
        call("file.import", **a)
        names = [n for n in K.names("objects") if n not in before]
        new += names
        c = context.collection
        for n in names:
            if not K.collections_of(n) and getattr(c, "_k", None) == "collections" and K.has("collections", c._n):
                K.link(c._n, n)
    K.select_set(new)
    if new:
        K.set_active(new[0])
    return new


def _axis(new, forward, up, default):
    """Files keep their own directions; turn them when a script asks for something else."""
    if (forward, up) != default and forward and up:
        note("other axes for import and export", "turn the objects: bpy.ops.transform.rotate(value=..., orient_axis='X')")


@op("import_scene.gltf")
def import_gltf(filepath="", files=(), directory="", import_pack_images=True, merge_vertices=False, import_shading="NORMALS", bone_heuristic="BLENDER", guess_original_bind_pose=True, export_import_convert_lighting_mode="SPEC",
                loglevel=0):
    _import("glTF", (), filepath, directory, files)


@op("import_scene.vrm")
def import_vrm(filepath="", files=(), directory=""):
    _import("VRM", (), filepath, directory, files)


@op("import_scene.fbx wm.fbx_import")
def import_fbx(filepath="", files=(), directory="", global_scale=1.0, **k):
    _import("FBX", (), filepath, directory, files, global_scale)


@op("wm.obj_import import_scene.obj")
def import_obj(filepath="", files=(), directory="", global_scale=1.0, clamp_size=0.0, forward_axis="NEGATIVE_Z", up_axis="Y", axis_forward="-Z", axis_up="Y", use_split_objects=True, use_split_groups=False,
               import_vertex_groups=False, validate_meshes=True, collection_separator="", close_spline_loops=True, mtl_name_collision_mode="MAKE_UNIQUE"):
    n = _import("OBJ", (), filepath, directory, files, global_scale)
    _axis(n, forward_axis, up_axis, ("NEGATIVE_Z", "Y"))


@op("wm.stl_import import_mesh.stl")
def import_stl(filepath="", files=(), directory="", global_scale=1.0, use_scene_unit=False, use_facet_normal=False, forward_axis="Y", up_axis="Z", axis_forward="Y", axis_up="Z", use_mesh_validate=True):
    n = _import("STL", (), filepath, directory, files, global_scale)
    _axis(n, forward_axis, up_axis, ("Y", "Z"))


@op("wm.ply_import import_mesh.ply")
def import_ply(filepath="", files=(), directory="", global_scale=1.0, use_scene_unit=False, forward_axis="Y", up_axis="Z", merge_verts=False, import_colors="SRGB", import_attributes=True):
    n = _import("PLY", (), filepath, directory, files, global_scale)
    _axis(n, forward_axis, up_axis, ("Y", "Z"))


@op("wm.usd_import wm.alembic_import wm.collada_import import_scene.x3d import_curve.svg wm.grease_pencil_import_svg import_anim.bvh")
def import_other(filepath="", files=(), directory="", **k):
    _import("File", (), filepath, directory, files)


def _export(filepath, ext, selected, modifiers=True, animations=True):
    p = K.path(os.fspath(filepath), True) if filepath else None
    if not p:
        raise Refuse("No filepath given: pass filepath=\"/path/to/file" + ext + "\"")
    if os.path.splitext(p)[1].lower() != ext:
        p += ext
    if K.mode() == "EDIT":
        bmesh._leave()
    _nodes.viewport_to_nodes()
    a = {"path": p, "apply_modifiers": modifiers, "animations": animations}
    if selected:
        s = [o._n for o in selected_objects()]
        if not s:
            raise Refuse("nothing is selected to export; select objects or leave use_selection out")
        a["objects"] = s
    call("file.export", **a)


@op("export_scene.gltf")
def export_gltf(filepath="", check_existing=True, export_format="", use_selection=False, use_visible=False, use_renderable=False, use_active_collection=False, export_apply=False, export_animations=True,
                export_materials="EXPORT", export_yup=True, export_cameras=False, export_lights=False, export_extras=False, export_tangents=False, export_normals=True, export_texcoords=True, export_skins=True,
                export_morph=True, export_frame_range=False, export_force_sampling=True, export_frame_step=1, export_nla_strips=True, export_def_bones=False, export_current_frame=False, export_rest_position_armature=True,
                export_image_format="AUTO", export_texture_dir="", export_copyright="", export_draco_mesh_compression_enable=False, **k):
    f = export_format or ("GLTF_SEPARATE" if str(filepath).lower().endswith(".gltf") else "GLB")
    if export_draco_mesh_compression_enable:
        note("Draco compression", "the file is written without it")
    _export(filepath, ".glb" if f == "GLB" else ".gltf", use_selection, export_apply, export_animations)


@op("wm.obj_export export_scene.obj")
def export_obj(filepath="", check_existing=True, export_selected_objects=False, use_selection=False, apply_modifiers=True, use_mesh_modifiers=True, export_animation=False, forward_axis="NEGATIVE_Z", up_axis="Y",
               global_scale=1.0, export_uv=True, export_normals=True, export_materials=True, export_triangulated_mesh=False, export_smooth_groups=False, path_mode="AUTO", **k):
    _export(filepath, ".obj", export_selected_objects or use_selection, apply_modifiers and use_mesh_modifiers, False)


@op("wm.stl_export export_mesh.stl")
def export_stl(filepath="", check_existing=True, export_selected_objects=False, use_selection=False, apply_modifiers=True, use_mesh_modifiers=True, ascii_format=False, ascii=False, global_scale=1.0, use_scene_unit=False,
               use_batch=False, batch_mode="OFF", forward_axis="Y", up_axis="Z", **k):
    if use_batch or batch_mode != "OFF":
        for o in selected_objects() if export_selected_objects or use_selection else [o for o in data.objects if o.type == "MESH"]:
            call("file.export", path=os.path.splitext(K.path(filepath, True))[0] + o.name + ".stl", objects=[o._n], apply_modifiers=apply_modifiers)
        return
    _export(filepath, ".stl", export_selected_objects or use_selection, apply_modifiers and use_mesh_modifiers, False)


@op("wm.ply_export export_mesh.ply")
def export_ply(filepath="", check_existing=True, export_selected_objects=False, use_selection=False, apply_modifiers=True, use_mesh_modifiers=True, ascii_format=False, use_ascii=False, global_scale=1.0, **k):
    _export(filepath, ".ply", export_selected_objects or use_selection, apply_modifiers and use_mesh_modifiers, False)


@op("export_scene.fbx")
def export_fbx(filepath="", **k):
    raise unsupported("FBX export", "Use bpy.ops.export_scene.gltf(filepath=\"....glb\"): Unity, Unreal, Godot and Blender read it.")


# ---------------------------------------------------------------- rendering


def frame_file(render, frame):
    """The file of one frame: "####" in the path becomes the number."""
    import re

    p = K.path(render.filepath or "/tmp/", True)
    ext = render.file_extension if render.use_file_extension else ""
    s = f"{frame:04d}"
    m = list(re.finditer("#+", os.path.basename(p)))
    if m:
        m = m[-1]
        b = os.path.basename(p)
        p = os.path.join(os.path.dirname(p), b[: m.start()] + str(frame).zfill(len(m.group())) + b[m.end() :])
    else:
        if p.endswith(("/", "\\")) or os.path.isdir(p):
            p = os.path.join(p, "")
        p += s
    return _with_ext(p, ext)


def _with_ext(p, ext):
    return p if not ext or p.lower().endswith(ext) or ext == ".jpg" and p.lower().endswith(".jpeg") else p + ext


def _ready():
    s = scene()
    if s.camera is None:
        raise Refuse(f'No camera found in scene "{s.name}": add one with bpy.ops.object.camera_add(...) and set bpy.context.scene.camera = ob')
    if K.mode() == "EDIT":
        for m, bm in list(bmesh._edit.items()):
            if m._n:
                bm._write(m._n)
    _nodes.viewport_to_nodes()
    _anim.finish()
    _datas.flush_pixels()
    for f in ("hide_loose",):
        hide_loose()
    return s


def hide_loose():
    """What is in no scene must not show up in the picture."""
    import bpy

    bpy._hide_unlinked()


def _size(r):
    k = r.resolution_percentage / 100
    return max(1, int(r.resolution_x * k)), max(1, int(r.resolution_y * k))


@op("render.render")
def render(animation=False, write_still=False, use_viewport=False, layer="", scene="", use_sequencer_scene=False, frame_start=0, frame_end=0, **k):
    _render(animation, write_still)


def _render(animation, write_still, preview=False):
    from .app import handlers

    s = _ready()
    r = s.render
    w, h = _size(r)
    old = r.engine
    if preview:
        r.engine = "BLENDER_EEVEE"
    try:
        handlers._run("render_init", s)
        if animation:
            _render_animation(s, r, w, h)
            return
        handlers._run("render_pre", s)
        p = _with_ext(K.path(r.filepath, True), r.file_extension if r.use_file_extension and not r.is_movie_format else ".png") if write_still else None
        if write_still:
            if not r.filepath or r.filepath.endswith(("/", "\\")):
                p = _with_ext(os.path.join(K.path(r.filepath or "/tmp/", True), f"{s.frame_current:04d}" if not r.filepath else ""), r.file_extension if not r.is_movie_format else ".png")
        else:
            import tempfile

            p = os.path.join(tempfile.gettempdir(), f"genga-render-{os.getpid()}.png")
        os.makedirs(os.path.dirname(p) or ".", exist_ok=True)
        call("render.image", path=p, width=w, height=h)
        _last["path"] = p
        handlers._run("render_post", s)
        if write_still:
            handlers._run("render_write", s)
            print(f"Saved: '{p}'")
        handlers._run("render_complete", s)
    finally:
        if preview:
            r.engine = old


def _render_animation(s, r, w, h):
    from .app import handlers

    a, b, step = s.frame_start, s.frame_end, s.frame_step
    custom = any(getattr(handlers, n) for n in ("frame_change_pre", "frame_change_post", "render_pre", "render_post"))
    if r.is_movie_format or (step == 1 and not custom and _has_film()):
        if r.is_movie_format:
            p = K.path(r.filepath or "/tmp/", True)
            ext = {"MPEG4": ".mp4", "QUICKTIME": ".mov", "MKV": ".mkv", "WEBM": ".webm", "AVI": ".avi"}.get(r.ffmpeg.format, ".mp4")
            if not os.path.splitext(p)[1] or p.endswith("/"):
                p += f"{a:04d}-{b:04d}{ext}"
        else:
            p = frame_file(r, 0)
            i = p.rfind("0000")
            p = p[:i] + "####" + p[i + 4 :]
        os.makedirs(os.path.dirname(p) or ".", exist_ok=True)
        try:
            call("film.render", path=p, frame_start=a, frame_end=b, width=w, height=h)
        except RuntimeError as e:
            if "film.render" in str(e) and "operator" in str(e):
                raise Refuse("this build of Genga cannot write videos (film.render is missing); set scene.render.image_settings.file_format = 'PNG' for a picture sequence") from None
            raise
        _last["path"] = p
        handlers._run("render_complete", s)
        print(f"Saved: '{p}'")
        return
    now = s.frame_current
    for f in range(a, b + 1, max(step, 1)):
        s.frame_set(f)
        handlers._run("render_pre", s)
        p = frame_file(r, f)
        os.makedirs(os.path.dirname(p) or ".", exist_ok=True)
        call("render.image", path=p, width=w, height=h)
        _last["path"] = p
        handlers._run("render_post", s)
        handlers._run("render_write", s)
        print(f"Saved: '{p}'")
    s.frame_set(now)
    handlers._run("render_complete", s)


def _has_film():
    return "film.render" in K.ops()


@op("render.opengl")
def opengl(animation=False, render_keyed_only=False, sequencer=False, write_still=False, view_context=True):
    _render(animation, write_still, True)


@op("render.play_rendered_anim render.view_show render.view_cancel render.shutter_curve_preset render.cycles_integrator_preset_add render.preset_add render.color_management_white_balance_preset_add")
def render_other(**k):
    pass


# ---------------------------------------------------------------- timeline


@op("screen.frame_jump")
def frame_jump(end=False):
    s = scene()
    s.frame_set(s.frame_end if end else s.frame_start)


@op("screen.frame_offset")
def frame_offset(delta=0):
    s = scene()
    s.frame_set(s.frame_current + delta)


@op("marker.add")
def marker_add():
    s = scene()
    s.timeline_markers.new(f"F_{s.frame_current:02d}", frame=s.frame_current)


@op("marker.delete")
def marker_delete(confirm=True):
    scene().timeline_markers.clear()


@op("marker.select_all marker.move marker.duplicate marker.select marker.rename marker.camera_bind marker.make_links_scene")
def marker_other(**k):
    note("this marker operator", "use scene.timeline_markers.new(name, frame=...) and marker.camera = ob")


def _strips():
    return scene().sequence_editor_create().strips


@op("sequencer.sound_strip_add")
def sound_strip_add(filepath="", directory="", files=(), frame_start=0, channel=1, replace_sel=True, cache=False, mono=False, **k):
    for f in _files(filepath, directory, files):
        _strips().new_sound(os.path.basename(f), f, channel, frame_start)


@op("sequencer.movie_strip_add")
def movie_strip_add(filepath="", directory="", files=(), frame_start=0, channel=1, replace_sel=True, sound=True, **k):
    for f in _files(filepath, directory, files):
        _strips().new_movie(os.path.basename(f), f, channel, frame_start)


@op("sequencer.image_strip_add")
def image_strip_add(filepath="", directory="", files=(), frame_start=0, frame_end=0, length=0, channel=1, replace_sel=True, fit_method="FIT", **k):
    l = _files(filepath, directory, files)
    n = length or (frame_end - frame_start if frame_end > frame_start else 25)
    for i, f in enumerate(l):
        s = _strips().new_image(os.path.basename(f), f, channel, frame_start + (i * n if len(l) > 1 else 0))
        s.frame_final_duration = n


def _files(filepath, directory, files):
    l = [os.path.join(directory, f["name"] if isinstance(f, dict) else f.name) for f in files] if files else [filepath]
    if not l or not l[0]:
        raise Refuse("No filepath given: pass filepath=\"/path/to/file\"")
    return l


@op("sequencer.effect_strip_add")
def effect_strip_add(type="CROSS", frame_start=0, frame_end=0, length=0, channel=1, color=(0.0, 0.0, 0.0), replace_sel=True, **k):
    s = _strips().new_effect(type.title(), type, channel, frame_start, frame_end=frame_end or frame_start + (length or 25))
    if type == "COLOR":
        s.color = color


@op("sequencer.delete")
def sequencer_delete(delete_data=False):
    s = _strips()
    for x in list(s)[::-1]:
        s.remove(x)


@op("sequencer.select_all sequencer.refresh_all sequencer.view_all sequencer.split sequencer.snap sequencer.set_range_to_strips sequencer.mute sequencer.select sequencer.reload sequencer.change_effect_type")
def sequencer_other(**k):
    note("this sequencer operator", "strips can be changed directly: scene.sequence_editor.strips[i].frame_start")


# ---------------------------------------------------------------- cursor and view


@op("view3d.snap_cursor_to_center")
def snap_cursor_to_center():
    scene().cursor.location = ZERO


@op("view3d.snap_cursor_to_selected")
def snap_cursor_to_selected():
    from ._op_object import Points

    if K.mode() == "EDIT":
        p = Points(False, 1.0, "SMOOTH")
        if p.sel:
            scene().cursor.location = p.center()
        return done(p.sel)
    s = selected_objects()
    if not s:
        return {"CANCELLED"}
    scene().cursor.location = sum((o.matrix_world.translation for o in s), Vector(ZERO)) / len(s)


@op("view3d.snap_cursor_to_active", has_active)
def snap_cursor_to_active():
    scene().cursor.location = active().matrix_world.translation


@op("view3d.snap_selected_to_cursor")
def snap_selected_to_cursor(use_offset=True, use_rotation=False):
    c = scene().cursor.location
    s = selected_objects()
    if K.mode() == "EDIT":
        from ._op_object import Points

        p = Points(False, 1.0, "SMOOTH")
        d = c - p.center()
        return done(p.map((lambda x, k: x + d) if use_offset else (lambda x, k: c)))
    m = sum((o.matrix_world.translation for o in s), Vector(ZERO)) / max(len(s), 1)
    for o in s:
        w = o.matrix_world.copy()
        w.translation = w.translation + c - m if use_offset else c
        o.matrix_world = w


@op("view3d.snap_selected_to_grid view3d.snap_cursor_to_grid")
def snap_to_grid():
    if K.mode() == "OBJECT":
        for o in selected_objects():
            o.location = [float(round(x)) for x in o.location]


@op("view3d.camera_to_view_selected")
def camera_to_view_selected():
    s = scene()
    if s.camera is None:
        raise Refuse("No active camera")
    call("camera.frame", objects=[o._n for o in selected_objects()], camera=s.camera._n)


@op("view3d.object_as_camera", has_active)
def object_as_camera():
    scene().camera = active()


@op("view3d.camera_to_view")
def camera_to_view():
    note("bpy.ops.view3d.camera_to_view", "there is no view in a script: place the camera with matrix_world or genga.ops.camera.frame(objects=...)")


@op("view3d.copybuffer object.copy")
def copybuffer():
    _clip["objects"] = [o._n for o in selected_objects()]


@op("view3d.pastebuffer")
def pastebuffer(autoselect=True, active_collection=True):
    from ._op_object import _copy

    l = [by_name("objects", n) for n in _clip.get("objects", ()) if K.has("objects", n)]
    if not l:
        return {"CANCELLED"}
    K.select_set([o._n for o in _copy(l, False)])


# ---------------------------------------------------------------- the program itself


@op("wm.quit_blender wm.window_close")
def quit_blender():
    raise SystemExit(0)


@op("ed.undo ed.redo ed.undo_history")
def undo(**k):
    raise unsupported("undo inside a script", "The whole script is one undo step; change values back yourself.")


@op("preferences.addon_enable wm.addon_enable preferences.addon_disable")
def addon_enable(module=""):
    known = {"io_scene_gltf2", "io_scene_obj", "io_mesh_stl", "io_mesh_ply", "io_import_images_as_planes", "io_scene_fbx", "cycles", "node_wrangler", "mesh_looptools", "mesh_f2", "object_boolean_tools", "rigify"}
    if module not in known:
        note(f"the add-on {module!r}", "Genga has no add-ons")
    elif module in ("mesh_looptools", "rigify", "object_boolean_tools", "io_scene_fbx"):
        note(f"the add-on {module!r}", "its operators do not exist here")


QUIET = """
ed.undo_push ed.flush_edits screen.animation_play screen.animation_cancel screen.keyframe_jump screen.area_split screen.area_join screen.area_close screen.screen_full_area screen.region_quadview
screen.space_type_set_or_cycle screen.redo_last screen.userpref_show screen.back_to_previous
view3d.view_all view3d.view_selected view3d.view_camera view3d.view_axis view3d.view_orbit view3d.view_persportho view3d.localview view3d.toggle_shading view3d.toggle_xray view3d.zoom view3d.view_roll
view3d.view_center_camera view3d.view_center_cursor view3d.view_center_lock view3d.view_lock_to_active view3d.view_lock_clear view3d.fly view3d.walk view3d.cursor3d view3d.select view3d.select_box view3d.background_image_add
view3d.view_pan view3d.object_mode_pie_or_toggle view3d.toggle_matcap_flip
wm.redraw_timer wm.splash wm.call_menu wm.call_panel wm.tool_set_by_id wm.tool_set_by_index wm.context_set_enum wm.context_toggle wm.console_toggle wm.window_new wm.window_fullscreen_toggle wm.save_userpref wm.properties_edit
wm.memory_statistics wm.debug_menu wm.operator_defaults wm.sysinfo wm.owner_enable
workspace.append_activate workspace.duplicate workspace.delete
outliner.show_active outliner.show_hierarchy outliner.expanded_toggle outliner.show_one_level outliner.item_activate outliner.select_all outliner.hide
preferences.theme_install preferences.addon_refresh preferences.addon_install preferences.reset_default_theme preferences.copy_prev
file.pack_all file.unpack_all file.make_paths_absolute file.make_paths_relative file.report_missing_files file.autopack_toggle file.find_missing_files
node.view_all node.view_selected node.select_all node.nw_add_texture
buttons.file_browse buttons.context_menu console.clear info.select_all script.reload text.run_script
paint.texture_paint_toggle paint.vertex_paint_toggle paint.weight_paint_toggle sculpt.sculptmode_toggle
scene.freestyle_lineset_add scene.view_layer_add scene.view_layer_remove scene.view_layer_add_aov
cloth.preset_add particle.edited_clear particle.particle_edit_toggle
"""


def _nothing(name):
    """Only the window would change."""

    def f(**k):
        return None

    return f


for _n in QUIET.split():
    op(_n)(_nothing(_n))


@op("wm.url_open wm.path_open wm.url_open_preset")
def url_open(url="", filepath="", **k):
    raise unsupported("way to open web pages or other programs from a script", "Print the address instead.")


@op("wm.call_menu_pie")
def call_menu_pie(name=""):
    pass


@op("paint.vertex_color_set", has_active)
def vertex_color_set(use_alpha=True):
    note("bpy.ops.paint.vertex_color_set", "colours can be written directly: mesh.color_attributes.active_color.data[i].color")


@op("paint.weight_set paint.weight_from_bones paint.weight_gradient", has_active)
def weight_set(type="AUTOMATIC", **k):
    if type in ("AUTOMATIC", "ENVELOPES") and any(m.type == "ARMATURE" for m in active().modifiers):
        from ._op_object import _bind

        arm = next(m.object for m in active().modifiers if m.type == "ARMATURE" and m.object)
        _bind(arm, [active()._n], "auto")
        return
    note("this weight operator", "use vertex_group.add([index], weight, 'REPLACE')")


@op("particle.new")
def particle_new():
    data.particles.new("ParticleSettings")


@op("geometry.color_attribute_remove geometry.attribute_remove", has_active)
def attribute_remove():
    a = active().data.attributes.active
    if a is not None:
        active().data.attributes.remove(a)


@op("scene.delete", None)
def scene_delete():
    raise Refuse("Genga keeps one scene per file; it cannot be deleted. bpy.ops.wm.read_homefile(use_empty=True) starts empty.")
