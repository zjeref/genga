"""Cameras, lights, curves, text, armatures and poses, images, sounds, fonts and textures."""

import os
from math import atan, atan2, pi, tan

import _genga as K
from mathutils import Color, Euler, Matrix, Quaternion, Vector, _live

from ._meshes import IDMaterials, Three
from ._objects import Constraints, Mat, flat, make, rows
from ._rna import (
    ID, Arr, Array, Const, Enum, Flag, Ghost, IDs, Num, Prop, Read, Ref, Sub, Text, Vec, _ghost, _key, bpy_prop_collection, bpy_struct, by_name, closest, enum_error, fill, ghosts, gone,
    hint, note, quote, register, unsupported,
)

# ---------------------------------------------------------------- cameras

CameraDOFSettings = make("CameraDOFSettings", bpy_struct, dict(
    use_dof=Flag(), focus_object=Ref("focus_object", "objects"), focus_distance=Num(), aperture_fstop=Num(), aperture_blades=Num(), aperture_rotation=Num(), aperture_ratio=Num()))


class Camera(ID):
    """bpy.types.Camera"""

    __slots__ = ()
    type = Enum()
    lens = Num()
    sensor_width = Num()
    sensor_height = Num()
    sensor_fit = Enum()
    ortho_scale = Num()
    clip_start = Num()
    clip_end = Num()
    shift_x = Num()
    shift_y = Num()
    dof = Sub("dof.", CameraDOFSettings)

    def _sensor(self):
        return self.sensor_height if self.sensor_fit == "VERTICAL" else self.sensor_width

    @property
    def angle(self):
        return 2 * atan(self._sensor() / 2 / self.lens)

    @angle.setter
    def angle(self, v):
        self.lens = self._sensor() / 2 / tan(v / 2)

    @property
    def angle_x(self):
        return 2 * atan(self.sensor_width / 2 / self.lens)

    @angle_x.setter
    def angle_x(self, v):
        self.lens = self.sensor_width / 2 / tan(v / 2)

    @property
    def angle_y(self):
        return 2 * atan(self.sensor_height / 2 / self.lens)

    @angle_y.setter
    def angle_y(self, v):
        self.lens = self.sensor_height / 2 / tan(v / 2)

    def _half(self, w, h):
        """Half the width and height of the picture at distance 1, and its centre."""
        size = self.ortho_scale if self.type == "ORTHO" else self._sensor() / self.lens
        fit = self.sensor_fit
        if fit == "HORIZONTAL" or (fit == "AUTO" and w >= h):
            x, y = size / 2, size / 2 * h / w
        else:
            x, y = size / 2 * w / h, size / 2
        return x, y, self.shift_x * size, self.shift_y * size

    def view_frame(self, scene=None):
        w = h = 1
        if scene is not None:
            w, h = scene.render.resolution_x * scene.render.pixel_aspect_x, scene.render.resolution_y * scene.render.pixel_aspect_y
        x, y, sx, sy = self._half(w, h)
        k = 1.0 if self.type == "ORTHO" else 1.0 / (2 * max(x, y))
        z = -1.0 if self.type == "ORTHO" else -k
        return tuple(Vector(((a * x + sx) * k, (b * y + sy) * k, z)) for a, b in ((1, 1), (1, -1), (-1, -1), (-1, 1)))

    def _projection(self, w, h):
        x, y, sx, sy = self._half(w, h)
        n, f = self.clip_start, self.clip_end
        if self.type == "ORTHO":
            return Matrix(((1 / x, 0, 0, -sx / x), (0, 1 / y, 0, -sy / y), (0, 0, -2 / (f - n), -(f + n) / (f - n)), (0, 0, 0, 1)))
        return Matrix(((1 / x, 0, sx / x, 0), (0, 1 / y, sy / y, 0), (0, 0, -(f + n) / (f - n), -2 * f * n / (f - n)), (0, 0, -1, 0)))

    @property
    def background_images(self):
        return Nothing("camera background images")


ghosts(Camera, "Camera")
register("cameras", Camera)


class Nothing(list):
    """A list of things Genga does without."""

    def __init__(self, what):
        self._what = what

    def new(self, *a, **k):
        raise unsupported(self._what, "Leave it out.")


# ---------------------------------------------------------------- lights


class _LightSocket:
    def __init__(self, light, name):
        self._l = light
        self.name = self.identifier = name
        self.is_linked = False

    @property
    def default_value(self):
        if self.name == "Color":
            c = self._l._get("color")
            return Arr(lambda: self._l._get("color") + [1.0], lambda v: self._l._set("color", v[:3]))
        return _ghost.get(_key(self._l), {}).get("strength", 1.0)

    @default_value.setter
    def default_value(self, v):
        if self.name == "Color":
            self._l.color = list(v)[:3]
        else:
            g = _ghost.setdefault(_key(self._l), {})
            old = g.get("strength", 1.0)
            self._l.energy *= v / old if old else 1.0
            g["strength"] = v


class _LightNode:
    """The Emission node of a light: its colour and strength are the light's."""

    type = "EMISSION"
    bl_idname = "ShaderNodeEmission"
    name = label = "Emission"

    def __init__(self, light):
        a = _LightSocket(light, "Color"), _LightSocket(light, "Strength")
        self.inputs = _Named(a)
        self.outputs = _Named((_LightSocket(light, "Emission"),))


class _Named(list):
    def __getitem__(self, k):
        if isinstance(k, str):
            for x in self:
                if x.name == k:
                    return x
            raise KeyError(f'bpy_prop_collection[key]: key "{k}" not found{hint(k, [x.name for x in self])}')
        return list.__getitem__(self, k)

    def get(self, k, default=None):
        return next((x for x in self if x.name == k), default)

    def new(self, *a, **k):
        raise unsupported("node trees on lights", "Set light.color and light.energy; for patterns use an emissive plane with a material.")

    def remove(self, x):
        list.remove(self, x)

    def clear(self):
        pass


class _LightTree:
    type = "SHADER"

    def __init__(self, light):
        self.nodes = _Named((_LightNode(light),))
        self.links = _Named(())


class Light(ID):
    """bpy.types.Light, of all four types"""

    __slots__ = ()
    type = Enum()
    color = Vec(base=Color)
    energy = Num()
    use_temperature = Flag()
    temperature = Num()
    shadow_soft_size = Num()
    angle = Num()
    spot_size = Num()
    spot_blend = Num()
    shape = Enum()
    size = Num()
    size_y = Num()
    use_shadow = Flag()
    diffuse_factor = Num()
    specular_factor = Num()

    @property
    def node_tree(self):
        return _LightTree(self) if _ghost.get(_key(self), {}).get("use_nodes") else None

    @property
    def cycles(self):
        return _LightCycles(self, "")


class _LightCycles(bpy_struct):
    """`light.cycles`"""

    cast_shadow = Flag("use_shadow")
    use_multiple_importance_sampling = Ghost("use_multiple_importance_sampling", True)
    max_bounces = Ghost("max_bounces", 1024)
    is_portal = Ghost("is_portal", False)
    is_caustics_light = Ghost("is_caustics_light", False)


ghosts(Light, "Light", "PointLight", "SunLight", "SpotLight", "AreaLight")
register("lights", Light)


class Lights(IDs):
    __slots__ = ()

    def new(self, name, type):
        names = ("POINT", "SUN", "SPOT", "AREA")
        if type not in names:
            raise TypeError(f'BlendDataLights.new(): error with argument 2, "type" -  enum "{type}" not found in {names}{hint(type, names)}')
        return self._new("lights", name, dict(type=type, shadow_soft_size=0.0) if type != "AREA" else dict(type=type))


# ---------------------------------------------------------------- curves


class _Point(bpy_struct):
    __slots__ = ("index",)
    tilt = Num()
    radius = Num()
    hide = Ghost("hide", False)
    weight_softbody = Ghost("weight_softbody", 0.01)


def _co4(o):
    return [*o._get("co"), o._get("weight")]


def _put4(o, v):
    o._set("co", v[:3])
    if len(v) > 3:
        o._set("weight", v[3])


class SplinePoint(_Point):
    __slots__ = ()
    _co = _live(Vector, _co4, _put4)
    select = Ghost("select", False)
    weight = Ghost("weight", 1.0)

    @property
    def co(self):
        return self._co(self)

    @co.setter
    def co(self, v):
        v = [float(x) for x in v]
        if len(v) != 4:
            raise ValueError(f"bpy_struct: item.attr = val: sequences of dimension 0 should contain 4 items, not {len(v)} (SplinePoint.co is x, y, z, w: use (x, y, z, 1))")
        _put4(self, v)


class BezierSplinePoint(_Point):
    __slots__ = ()
    co = Vec()
    handle_left = Vec()
    handle_right = Vec()
    handle_left_type = Enum()
    handle_right_type = Enum()
    select_control_point = Ghost("select_control_point", False)
    select_left_handle = Ghost("select_left_handle", False)
    select_right_handle = Ghost("select_right_handle", False)


class _Points(bpy_prop_collection):
    __slots__ = ("cls",)
    WIDTH = {"co": 3, "handle_left": 3, "handle_right": 3}

    def __init__(self, spline, cls):
        self._o = spline
        self.cls = cls

    def _where(self):
        o = self._o
        return o._id._k, o._id.name, o._p + "points"

    def __len__(self):
        s = self._o
        return K.len(*self._where()) if (s._get("type") == "BEZIER") == (self.cls is BezierSplinePoint) else 0

    def _names(self):
        return [None] * len(self)

    def _make(self, name, i):
        p = self.cls(self._o._id, f"{self._o._p}points[{i}].")
        p.index = i
        return p

    def add(self, count=1):
        if not len(self) and K.len(*self._where()):
            raise RuntimeError(f"Error: this spline is of type {self._o.type}, its points are in `{'bezier_points' if self._o.type == 'BEZIER' else 'points'}`")
        w = self._where()
        l = K.get(*w)
        new = dict(co=[0, 0, 0], handle_left=[0, 0, 0], handle_right=[0, 0, 0], handle_left_type="FREE", handle_right_type="FREE", weight=0.0 if self.cls is SplinePoint else 1.0)
        l += [new] * int(count)
        K.set(*w, l)

    def foreach_set(self, attr, seq):
        w = self._where()
        l = K.get(*w)
        seq = list(seq)
        k = 4 if attr == "co" and self.cls is SplinePoint else self.WIDTH.get(attr, 1)
        if len(seq) != k * len(l):
            raise RuntimeError(f"foreach_set: {attr} needs {k * len(l)} values ({k} for each of {len(l)} points), not {len(seq)}")
        for i, p in enumerate(l):
            v = seq[i * k : i * k + k]
            if k == 4:
                p["co"] = v[:3]
                p["weight"] = v[3]
            elif attr in p:
                p[attr] = v if k > 1 else v[0]
        K.set(*w, l)

    def foreach_get(self, attr, seq):
        l = K.get(*self._where())
        if attr == "co" and self.cls is SplinePoint:
            return fill(seq, [x for p in l for x in (*p["co"], p["weight"])])
        fill(seq, [x for p in l for x in (p[attr] if isinstance(p[attr], list) else [p[attr]])])


class Spline(bpy_struct):
    """A spline of a curve"""

    __slots__ = ("index",)
    use_cyclic_u = Flag("use_cyclic")
    use_endpoint_u = Flag("use_endpoint")
    order_u = Num("order")

    @property
    def type(self):
        return self._get("type")

    @type.setter
    def type(self, v):
        if v not in ("POLY", "BEZIER", "NURBS"):
            raise enum_error("Spline", "type", v, ("POLY", "BEZIER", "NURBS"))
        old = self.type
        self._set("type", v)
        if old == v:
            return
        l = self._get("points")
        n = len(l)
        for i, p in enumerate(l):
            if v == "BEZIER":
                a, b = l[max(i - 1, 0)]["co"], l[min(i + 1, n - 1)]["co"]
                c = p["co"]
                p["handle_left"] = [x + (y - x) / 3 for x, y in zip(c, a)]
                p["handle_right"] = [x + (y - x) / 3 for x, y in zip(c, b)]
                p["handle_left_type"] = p["handle_right_type"] = "VECTOR" if old == "POLY" else "AUTO"
            elif old == "BEZIER":
                p["weight"] = 1.0
        self._set("points", l)

    @property
    def points(self):
        return _Points(self, SplinePoint)

    @property
    def bezier_points(self):
        return _Points(self, BezierSplinePoint)

    point_count_u = property(lambda s: K.len(s._id._k, s._id._n, s._p + "points"))
    point_count_v = Const(1)

    def calc_length(self, resolution=0):
        l = self._get("points")
        if self.type != "BEZIER":
            p = [Vector(x["co"]) for x in l]
        else:
            from mathutils.geometry import interpolate_bezier

            p = []
            m = len(l) if self.use_cyclic_u else len(l) - 1
            for i in range(m):
                a, b = l[i], l[(i + 1) % len(l)]
                p += interpolate_bezier(a["co"], a["handle_right"], b["handle_left"], b["co"], (resolution or 12) + 1)
        d = sum((b - a).length for a, b in zip(p, p[1:]))
        if self.use_cyclic_u and self.type != "BEZIER" and len(p) > 1:
            d += (p[0] - p[-1]).length
        return d


ghosts(Spline, "Spline")


class CurveSplines(bpy_prop_collection):
    __slots__ = ()

    def _where(self):
        return self._o._k, self._o.name, "splines"

    def _names(self):
        return [None] * K.len(*self._where())

    def _make(self, name, i):
        s = Spline(self._o, f"splines[{i}].")
        s.index = i
        return s

    def new(self, type):
        names = ("POLY", "BEZIER", "NURBS")
        if type not in names:
            raise TypeError(f'CurveSplines.new(): error with argument 1, "type" -  enum "{type}" not found in {names}{hint(type, names)}')
        p = dict(co=[0, 0, 0], handle_left=[0, 0, 0], handle_right=[0, 0, 0], handle_left_type="FREE", handle_right_type="FREE", weight=1.0 if type == "BEZIER" else 0.0)
        K.list_insert(*self._where(), None, dict(type=type, points=[p], order=4))
        return self._make(None, len(self) - 1)

    def remove(self, spline):
        K.list_remove(*self._where(), spline.index)

    def clear(self):
        K.set(*self._where(), [])

    @property
    def active(self):
        n = len(self)
        return self._make(None, n - 1) if n else None


class Curve(ID):
    """bpy.types.Curve"""

    __slots__ = ()
    dimensions = Enum()
    resolution_u = Num()
    bevel_depth = Num()
    bevel_resolution = Num()
    bevel_object = Ref("bevel_object", "objects")
    taper_object = Ref("taper_object", "objects")
    extrude = Num()
    offset = Num()
    use_fill_caps = Flag()
    bevel_factor_start = Num()
    bevel_factor_end = Num()
    splines = property(CurveSplines)
    materials = property(IDMaterials)
    shape_keys = Const(None)

    @property
    def bevel_mode(self):
        return "OBJECT" if self.bevel_object is not None else _ghost.get(_key(self), {}).get("bevel_mode", "ROUND")

    @bevel_mode.setter
    def bevel_mode(self, v):
        if v not in ("ROUND", "OBJECT", "PROFILE"):
            raise enum_error("Curve", "bevel_mode", v, ("ROUND", "OBJECT", "PROFILE"))
        if v == "PROFILE":
            note("curve bevels with a custom profile", "use bevel_mode = 'OBJECT' with a profile curve")
        _ghost.setdefault(_key(self), {})["bevel_mode"] = v

    @property
    def fill_mode(self):
        return _ghost.get(_key(self), {}).get("fill_mode", "HALF" if self.dimensions == "3D" else "BOTH")

    @fill_mode.setter
    def fill_mode(self, v):
        names = ("FULL", "BACK", "FRONT", "HALF") if self.dimensions == "3D" else ("NONE", "BACK", "FRONT", "BOTH")
        if v not in names:
            raise enum_error("Curve", "fill_mode", v, names)
        _ghost.setdefault(_key(self), {})["fill_mode"] = v

    def transform(self, matrix, shape_keys=False):
        m = matrix if isinstance(matrix, Matrix) else Matrix(matrix)
        l = self._get("splines")
        for s in l:
            for p in s["points"]:
                for k in ("co", "handle_left", "handle_right"):
                    p[k] = list(m @ Vector(p[k]))
        self._set("splines", l)

    def validate_material_indices(self):
        return False

    def update_gpu_tag(self):
        pass

    def cycles(self):
        return None


ghosts(Curve, "Curve")
register("curves", Curve)


class _Body(Text):
    __slots__ = ()


class VectorFont:
    """A font file"""

    def __init__(self, path):
        self.filepath = path
        self.name = os.path.splitext(os.path.basename(path))[0] if path != "<builtin>" else "Bfont"
        self.users = 0

    def pack(self):
        pass

    def __eq__(self, o):
        return isinstance(o, VectorFont) and o.filepath == self.filepath

    def __hash__(self):
        return hash(self.filepath)

    def __repr__(self):
        return f"bpy.data.fonts[{self.name!r}]"


_fonts = {}


def font(path):
    return _fonts.setdefault(path or "<builtin>", VectorFont(path or "<builtin>"))


class Fonts(bpy_prop_collection):
    """`bpy.data.fonts`"""

    __slots__ = ()

    def _names(self):
        return [f.name for f in _fonts.values()]

    def _make(self, name, i):
        return list(_fonts.values())[i]

    def load(self, filepath, check_existing=False):
        if filepath == "<builtin>":
            return font(None)
        p = K.path(filepath)
        if not os.path.exists(p):
            raise RuntimeError(f"Error: Cannot read '{filepath}': No such file or directory")
        return font(filepath)

    def remove(self, f, **k):
        _fonts.pop(f.filepath, None)


class TextBox:
    def __init__(self, t):
        self._t = t
        self.height = 0.0
        self.x = 0.0
        self.y = 0.0

    @property
    def width(self):
        return self._t._get("width")

    @width.setter
    def width(self, v):
        self._t._set("width", v)


class TextCurve(ID):
    """bpy.types.TextCurve"""

    __slots__ = ()
    body = _Body()
    size = Num()
    align_x = Enum(names={"LEFT": "LEFT", "JUSTIFY": "LEFT", "FLUSH": "LEFT"})
    align_y = Enum(names={"BOTTOM": "BOTTOM", "BOTTOM_BASELINE": "BOTTOM"})
    space_character = Num()
    space_line = Num()
    extrude = Num()
    bevel_depth = Num()
    bevel_resolution = Num()
    materials = property(IDMaterials)
    splines = Const(())
    shape_keys = Const(None)

    @property
    def font(self):
        return font(self._get("font"))

    @font.setter
    def font(self, f):
        if f is not None and not isinstance(f, VectorFont):
            raise TypeError(f"bpy_struct: item.attr = val: TextCurve.font expected a VectorFont type, not {type(f).__name__} (use bpy.data.fonts.load(path))")
        self._set("font", None if f is None or f.filepath == "<builtin>" else f.filepath)

    @property
    def text_boxes(self):
        return [TextBox(self)]

    @property
    def fill_mode(self):
        return "FRONT"

    @fill_mode.setter
    def fill_mode(self, v):
        pass

    def update_gpu_tag(self):
        pass


for _n in ("font_bold", "font_italic", "font_bold_italic"):
    type.__setattr__(TextCurve, _n, property(lambda s: font(None), lambda s, v: note("separate fonts for bold and italic", "set text.font")))
ghosts(TextCurve, "TextCurve", "Curve")
register("texts", TextCurve)


class Curves(IDs):
    """`bpy.data.curves`: curves and texts"""

    __slots__ = ()

    def new(self, name, type):
        names = ("CURVE", "SURFACE", "FONT")
        if type not in names:
            raise TypeError(f'BlendDataCurves.new(): error with argument 2, "type" -  enum "{type}" not found in {names}{hint(type, names)}')
        if type == "SURFACE":
            raise unsupported("NURBS surfaces", "Use a mesh, or a curve with a bevel.")
        if type == "FONT":
            return self._new("texts", name, dict(body=""))
        return self._new("curves", name, dict(dimensions="2D"))


# ---------------------------------------------------------------- armatures


def _bone_mat3(b):
    m = K.bone_matrix(b._get("head"), b._get("tail"), b._get("roll"))
    return Matrix((m[0:3], m[3:6], m[6:9]))


def _rest(b):
    """Bone space -> armature space at rest."""
    m = _bone_mat3(b).to_4x4()
    m.translation = b._get("head")
    return m


def roll_of(head, tail, mat):
    """The roll that turns a bone from head to tail as far as this matrix says."""
    z = K.bone_matrix(list(head), list(tail), 0.0)
    r = Matrix((z[0:3], z[3:6], z[6:9])).transposed() @ mat.to_3x3()
    return atan2(r[0][2], r[2][2])


class _BoneBase(bpy_struct):
    __slots__ = ()
    use_connect = Flag()
    use_deform = Flag()
    hide = Flag()

    @property
    def _bone(self):
        return self._p[7:-3].replace('\\"', '"').replace("\\\\", "\\")

    @property
    def name(self):
        return self._bone

    @name.setter
    def name(self, new):
        old = self._bone
        if new == old:
            return
        from ._objects import unique

        a = self._id
        new = unique(new, [n for n in K.keys("armatures", a._n, "bones") if n != old])
        K.map_rename("armatures", a._n, "bones", old, new)
        for n in K.keys("armatures", a._n, "bones"):
            p = f"bones{quote(n)}.parent"
            if K.get("armatures", a._n, p) == old:
                K.set("armatures", a._n, p, new)
        for ob in K.names("objects"):
            if K.get("objects", ob, "type") == "ARMATURE" and K.get("objects", ob, "data") == a._n and old in K.keys("objects", ob, "pose.bones"):
                K.map_rename("objects", ob, "pose.bones", old, new)
        self._p = f"bones{quote(new)}."

    @property
    def parent(self):
        n = self._get("parent")
        return type(self)(self._id, f"bones{quote(n)}.") if n else None

    @property
    def children(self):
        me = self._bone
        a = self._id
        return [type(self)(a, f"bones{quote(n)}.") for n in K.keys("armatures", a._n, "bones") if K.get("armatures", a._n, f"bones{quote(n)}.parent") == me]

    @property
    def children_recursive(self):
        out = []
        for c in self.children:
            out.append(c)
            out.extend(c.children_recursive)
        return out

    @property
    def parent_recursive(self):
        out = []
        p = self.parent
        while p is not None:
            out.append(p)
            p = p.parent
        return out

    @property
    def basename(self):
        return self.name.split(".")[0]

    x_axis = property(lambda s: _bone_mat3(s).col[0].copy())
    y_axis = property(lambda s: _bone_mat3(s).col[1].copy())
    z_axis = property(lambda s: _bone_mat3(s).col[2].copy())

    @property
    def vector(self):
        return Vector(self._get("tail")) - Vector(self._get("head"))

    @property
    def center(self):
        return (Vector(self._get("tail")) + Vector(self._get("head"))) / 2


class EditBone(_BoneBase):
    """A bone as edit mode sees it: head, tail and roll."""

    __slots__ = ()
    roll = Num()
    _head = Vec("head")
    _tail = Vec("tail")

    @property
    def head(self):
        return EditBone._head.__get__(self)

    @head.setter
    def head(self, v):
        EditBone._head.__set__(self, v)

    @property
    def tail(self):
        return EditBone._tail.__get__(self)

    @tail.setter
    def tail(self, v):
        EditBone._tail.__set__(self, v)
        t = self._get("tail")
        for c in self.children:
            if c.use_connect:
                c._set("head", t)

    @property
    def parent(self):
        return _BoneBase.parent.fget(self)

    @parent.setter
    def parent(self, p):
        if p is not None and not isinstance(p, EditBone):
            raise TypeError(f"bpy_struct: item.attr = val: EditBone.parent expected a EditBone type, not {type(p).__name__}")
        self._set("parent", p.name if p is not None else None)
        if p is None:
            self._set("use_connect", False)
        elif self._get("use_connect"):
            self._set("head", p._get("tail"))

    @property
    def use_connect(self):
        return self._get("use_connect")

    @use_connect.setter
    def use_connect(self, v):
        self._set("use_connect", bool(v))
        p = self.parent
        if v and p is not None:
            self._set("head", p._get("tail"))

    @property
    def length(self):
        return self.vector.length

    @length.setter
    def length(self, v):
        d = self.vector
        if d.length:
            self.tail = Vector(self._get("head")) + d.normalized() * v

    @property
    def matrix(self):
        return _rest(self)

    @matrix.setter
    def matrix(self, m):
        m = m if isinstance(m, Matrix) else Matrix(m)
        n = self.length or 1.0
        h = m.translation.copy() if len(m._m) == 4 else self.head.copy()
        y = m.to_3x3().col[1].normalized()
        self.head = h
        self.tail = h + y * n
        self.roll = roll_of(h, h + y * n, m)

    def align_roll(self, vector):
        z = Vector(vector)
        y = self.vector.normalized()
        z = z - y * z.dot(y)
        if z.length > 1e-6:
            z.normalize()
            x = y.cross(z)
            self.roll = roll_of(self._get("head"), self._get("tail"), Matrix((x, y, z)).transposed())

    def align_orientation(self, other):
        self.tail = Vector(self._get("head")) + other.vector.normalized() * self.length
        self.roll = other.roll

    def transform(self, matrix, scale=True, roll=True):
        m = matrix if isinstance(matrix, Matrix) else Matrix(matrix)
        z = m.to_3x3() @ self.z_axis
        self.head = m @ self.head
        self.tail = m @ self.tail
        if roll:
            self.align_roll(z)

    def translate(self, v):
        self.head = self.head + Vector(v)
        self.tail = self.tail + Vector(v)


ghosts(EditBone, "EditBone")
EditBone.color = property(lambda s: _BoneColor(s))


class _BoneColor(bpy_struct):
    palette = Ghost("palette", "DEFAULT")

    def __init__(self, b):
        bpy_struct.__init__(self, b._id, b._p + "color.")


class Bone(_BoneBase):
    """A bone of the finished armature. head and tail are relative to the parent."""

    __slots__ = ()
    head_local = property(lambda s: Vector(s._get("head")))
    tail_local = property(lambda s: Vector(s._get("tail")))
    matrix_local = property(_rest)
    length = property(lambda s: s.vector.length)

    def _in_parent(self, p):
        q = self.parent
        if q is None:
            return Vector(p)
        m = _bone_mat3(q).transposed()
        return m @ (Vector(p) - Vector(q._get("tail")))

    @property
    def head(self):
        return self._in_parent(self._get("head"))

    @property
    def tail(self):
        return self._in_parent(self._get("tail"))

    @property
    def matrix(self):
        q = self.parent
        m = _bone_mat3(self)
        return m if q is None else _bone_mat3(q).transposed() @ m

    @property
    def select(self):
        s = K.selection()
        return self.name in s["bones"]

    @select.setter
    def select(self, v):
        have = [n for n in K.selection()["bones"] if n != self.name]
        K.select_bones(have + [self.name] if v else have)

    def convert_local_to_pose(self, matrix, matrix_local, parent_matrix=None, parent_matrix_local=None, invert=False):
        if parent_matrix is None:
            m = Matrix(matrix_local)
        else:
            m = Matrix(parent_matrix) @ Matrix(parent_matrix_local).inverted() @ Matrix(matrix_local)
        return (m.inverted() if invert else m) @ Matrix(matrix)

    @staticmethod
    def MatrixFromAxisRoll(axis, roll):
        m = K.bone_matrix([0, 0, 0], list(axis), roll)
        return Matrix((m[0:3], m[3:6], m[6:9]))

    @staticmethod
    def AxisRollFromMatrix(matrix, axis=None):
        m = Matrix(matrix).to_3x3()
        a = Vector(axis) if axis is not None else m.col[1].normalized()
        return a, roll_of((0, 0, 0), a, m)


ghosts(Bone, "Bone")
Bone.color = property(lambda s: _BoneColor(s))


class ArmatureBones(bpy_prop_collection):
    __slots__ = ("cls",)

    def __init__(self, a, cls):
        self._o = a
        self.cls = cls

    def _names(self):
        return K.keys("armatures", self._o.name, "bones")

    def _make(self, name, i):
        return self.cls(self._o, f"bones{quote(name)}.")

    @property
    def active(self):
        n = K.selection()["bone"]
        names = self._names()
        return self._make(n, 0) if n in names else self._make(names[-1], 0) if names and self.cls is EditBone else None

    @active.setter
    def active(self, b):
        K.select_bones(K.selection()["bones"], None if b is None else b.name)


class ArmatureEditBones(ArmatureBones):
    __slots__ = ()

    def __getitem__(self, k):
        a = self._o
        s = K.selection()
        if not len(self) and isinstance(k, str):
            raise KeyError(f'bpy_prop_collection[key]: key "{k}" not found (the armature "{a.name}" has no bones yet: edit_bones.new({k!r}))')
        return ArmatureBones.__getitem__(self, k)

    def new(self, name):
        from ._objects import unique

        if not isinstance(name, str):
            raise TypeError("ArmatureEditBones.new(name): the name is a string")
        n = unique(name, self._names())
        K.map_set("armatures", self._o.name, "bones", n, dict(head=[0, 0, 0], tail=[0, 0, 0]))
        return self._make(n, 0)

    def remove(self, bone):
        a = self._o
        n = bone.name
        for x in self._names():
            p = f"bones{quote(x)}.parent"
            if K.get("armatures", a._n, p) == n:
                K.set("armatures", a._n, p, K.get("armatures", a._n, f"bones{quote(n)}.parent"))
        K.map_set("armatures", a._n, "bones", n)


class _Layers32:
    """Bone and object layers of Blender 2.7 to 3.6"""

    def __init__(self, n):
        self.v = [True] + [False] * (n - 1)

    def __getitem__(self, i):
        return self.v[i]

    def __setitem__(self, i, x):
        self.v[i] = x


class BoneCollections(list):
    """Bone collections: kept by name, without effect."""

    def new(self, name, parent=None):
        c = _BoneCollection(name)
        self.append(c)
        return c

    def get(self, name, default=None):
        return next((c for c in self if c.name == name), default)

    def __getitem__(self, k):
        if isinstance(k, str):
            c = self.get(k)
            if c is None:
                raise KeyError(f'bpy_prop_collection[key]: key "{k}" not found')
            return c
        return list.__getitem__(self, k)


class _BoneCollection:
    def __init__(self, name):
        self.name = name
        self.is_visible = True
        self.bones = []

    def assign(self, bone):
        self.bones.append(bone)
        return True

    def unassign(self, bone):
        return True


_bone_collections = {}


class Armature(ID):
    """bpy.types.Armature"""

    __slots__ = ()
    bones = property(lambda s: ArmatureBones(s, Bone))
    edit_bones = property(lambda s: ArmatureEditBones(s, EditBone))
    collections = property(lambda s: _bone_collections.setdefault(s._n, BoneCollections()))
    collections_all = collections
    layers = property(lambda s: _Layers32(32), lambda s, v: None)

    def transform(self, matrix):
        for b in self.edit_bones:
            m = Matrix(matrix)
            z = m.to_3x3() @ b.z_axis
            b._set("head", list(m @ b.head))
            b._set("tail", list(m @ b.tail))
            b.align_roll(z)

    is_editmode = property(lambda s: K.selection()["mode"] == "EDIT")


ghosts(Armature, "Armature")
register("armatures", Armature)


def drop_empty_bones(name):
    """Blender removes bones without length when edit mode ends."""
    for n in K.keys("armatures", name, "bones"):
        b = EditBone(by_name("armatures", name), f"bones{quote(n)}.")
        if b.vector.length < 1e-6:
            print(f'Warning: the bone "{n}" has no length (its head and tail are the same) and was removed; set its tail')
            by_name("armatures", name).edit_bones.remove(b)


# ---------------------------------------------------------------- poses


def _chain(ob):
    """name -> pose matrix in armature space, without constraints."""
    a = K.get("objects", ob._n, "data")
    bones = K.get("armatures", a, "bones")
    out = {}
    rest = {}

    def mat(n):
        if n in out:
            return out[n]
        b = bones[n]
        m = K.bone_matrix(b["head"], b["tail"], b["roll"])
        h = b["head"]
        r = rest[n] = Matrix((m[0:3] + [h[0]], m[3:6] + [h[1]], m[6:9] + [h[2]], [0, 0, 0, 1]))
        basis = PoseBone(ob, f"pose.bones{quote(n)}.")._basis()
        p = b["parent"]
        if p and p in bones:
            pm = mat(p)
            out[n] = pm @ rest[p].inverted() @ r @ basis
        else:
            out[n] = r @ basis
        return out[n]

    for n in bones:
        mat(n)
    return out


def _eval_bones(ob):
    """Pose matrices with constraints, where the evaluator knows them."""
    names = K.keys("armatures", K.get("objects", ob._n, "data"), "bones")
    if any(p.get("constraints") for p in K.get("objects", ob._n, "pose.bones").values()):
        v = K.bones(ob._n)
        if len(v) == 16 * len(names):
            return {n: Matrix(rows(v[16 * i : 16 * i + 16])) for i, n in enumerate(names)}
    return _chain(ob)


class _BoneRotationMode:
    def __get__(self, o, t=None):
        return self if o is None else o._get("rotation_mode")

    def __set__(self, o, v):
        old = o._get("rotation_mode")
        if v == old:
            return
        q = o._quat()
        o._set("rotation_mode", v)
        if v == "QUATERNION":
            o.rotation_quaternion = q
        elif v == "AXIS_ANGLE":
            a, r = q.to_axis_angle()
            o.rotation_axis_angle = (r, *a)
        else:
            o.rotation_euler = q.to_euler(v)


def _pose_basis_set(b, m):
    m = Matrix(m)
    l, q, s = m.decompose()
    b.location = l
    b.scale = s
    mode = b.rotation_mode
    if mode == "QUATERNION":
        b.rotation_quaternion = q
    elif mode == "AXIS_ANGLE":
        a, r = q.to_axis_angle()
        b.rotation_axis_angle = (r, *a)
    else:
        b.rotation_euler = q.to_euler(mode, b.rotation_euler)


def _pose_matrix_set(b, m):
    ob = b._id
    mats = _chain(ob)
    me = b.bone
    r = _rest(me)
    p = me.parent
    base = mats[p.name] @ _rest(p).inverted() @ r if p is not None else r
    _pose_basis_set(b, base.inverted() @ Matrix(m))


from ._objects import EulerProp  # noqa: E402


class PoseBone(bpy_struct):
    """A bone in pose mode"""

    __slots__ = ()
    location = Vec()
    rotation_quaternion = Vec(base=Quaternion, size=4)
    rotation_euler = EulerProp(base=Euler)
    rotation_axis_angle = Array(size=4)
    scale = Vec()
    rotation_mode = _BoneRotationMode()
    constraints = property(Constraints)
    matrix_basis = Mat(lambda b: b._basis()._m, lambda b, m: _pose_basis_set(b, m))
    matrix = Mat(lambda b: _eval_bones(b._id)[b.name]._m, lambda b, m: _pose_matrix_set(b, m))

    @property
    def name(self):
        return self._p[12:-3].replace('\\"', '"').replace("\\\\", "\\")

    @name.setter
    def name(self, v):
        b = self.bone
        b.name = v
        self._p = f"pose.bones{quote(b.name)}."

    def _quat(self):
        m = self._get("rotation_mode")
        if m == "QUATERNION":
            return Quaternion(self._get("rotation_quaternion"))
        if m == "AXIS_ANGLE":
            a = self._get("rotation_axis_angle")
            return Quaternion(a[1:], a[0])
        return Euler(self._get("rotation_euler"), m).to_quaternion()

    def _basis(self):
        q = self._quat()
        return Matrix.LocRotScale(self._get("location"), q.normalized() if q.magnitude else q, self._get("scale"))

    @property
    def matrix_channel(self):
        return self.matrix @ self.bone.matrix_local.inverted()

    @property
    def bone(self):
        a = by_name("armatures", K.get("objects", self._id._n, "data"))
        return Bone(a, f"bones{quote(self.name)}.")

    @property
    def head(self):
        return self.matrix.translation.copy()

    @property
    def tail(self):
        m = self.matrix.copy()
        return m @ Vector((0, self.bone.length, 0))

    @property
    def length(self):
        return (self.tail - self.head).length

    @property
    def vector(self):
        return self.tail - self.head

    @property
    def center(self):
        return (self.tail + self.head) / 2

    x_axis = property(lambda s: s.matrix.to_3x3().col[0].normalized())
    y_axis = property(lambda s: s.matrix.to_3x3().col[1].normalized())
    z_axis = property(lambda s: s.matrix.to_3x3().col[2].normalized())

    @property
    def parent(self):
        p = self.bone.parent
        return PoseBone(self._id, f"pose.bones{quote(p.name)}.") if p is not None else None

    @property
    def children(self):
        return [PoseBone(self._id, f"pose.bones{quote(c.name)}.") for c in self.bone.children]

    @property
    def parent_recursive(self):
        return [PoseBone(self._id, f"pose.bones{quote(c.name)}.") for c in self.bone.parent_recursive]

    children_recursive = property(lambda s: [PoseBone(s._id, f"pose.bones{quote(c.name)}.") for c in s.bone.children_recursive])
    is_in_ik_chain = Const(False)

    @property
    def custom_shape(self):
        return _ghost.get(_key(self), {}).get("custom_shape")

    @custom_shape.setter
    def custom_shape(self, v):
        _ghost.setdefault(_key(self), {})["custom_shape"] = v

    @property
    def select(self):
        return self.bone.select

    @select.setter
    def select(self, v):
        self.bone.select = v

    def bbone_segment_matrix(self, *a, **k):
        raise unsupported("bendy bones", "Use a chain of short bones.")


ghosts(PoseBone, "PoseBone")
PoseBone.color = property(lambda s: _BoneColor(s))


class PoseBones(bpy_prop_collection):
    __slots__ = ()

    def _names(self):
        return K.pose_bones(self._o._id.name)

    def _make(self, name, i):
        return PoseBone(self._o._id, f"pose.bones{quote(name)}.")


class Pose(bpy_struct):
    __slots__ = ()
    bones = property(PoseBones)
    bone_groups = Const(BoneCollections())
    use_auto_ik = Ghost("use_auto_ik", False)
    use_mirror_x = Ghost("use_mirror_x", False)
    ik_solver = Ghost("ik_solver", "LEGACY")


# ---------------------------------------------------------------- images


class ColorSettings(bpy_struct):
    __slots__ = ()
    NAMES = {"Linear": "Linear Rec.709", "Raw": "Non-Color", "Linear Rec.2020": "Linear Rec.709", "Linear FilmLight E-Gamut": "Linear Rec.709", "Linear CIE-XYZ D65": "Linear Rec.709", "ACEScg": "Linear Rec.709", "Rec.1886": "sRGB", "sRGB OETF": "sRGB"}

    @property
    def name(self):
        return self._get("colorspace")

    @name.setter
    def name(self, v):
        v = self.NAMES.get(v, v)
        names = ("sRGB", "Non-Color", "Linear Rec.709")
        if v not in names:
            raise enum_error("ColorManagedInputColorspaceSettings", "name", v, names)
        self._set("colorspace", v)

    is_data = property(lambda s: s.name == "Non-Color")


class _Pixels:
    """`image.pixels`: RGBA numbers, bottom row first."""

    __slots__ = ("_i",)
    typecode = "f"

    def __init__(self, i):
        self._i = i

    def _all(self):
        return self._i._read(True)[2:]

    def __len__(self):
        w, h = self._i._read(False)[:2]
        return int(w * h * 4)

    def __iter__(self):
        return iter(self._all())

    def __getitem__(self, i):
        return self._all()[i]

    def __setitem__(self, i, v):
        if isinstance(i, slice) and i == slice(None, None, None):
            self._i._write(v)
            return
        p = self._i._buffer()
        p[i] = v

    def foreach_get(self, a):
        fill(a, self._all())

    def foreach_set(self, a):
        self._i._write(a)


_buffers = {}  # image -> pixels a script is changing one by one


def flush_pixels():
    for n in list(_buffers):
        w, h, p = _buffers.pop(n)
        if K.has("images", n):
            by_name("images", n)._pack(w, h, p)


class Image(ID):
    """bpy.types.Image"""

    __slots__ = ()
    generated_type = Ghost("generated_type", "UV_GRID")

    def _read(self, data):
        n = self.name
        if n in _buffers:
            w, h, p = _buffers[n]
            return [w, h, *p] if data else [w, h]
        try:
            return K.pixels(n, data)
        except RuntimeError as e:
            if not data:
                return [0, 0]
            raise RuntimeError(f"Error: Image \"{n}\" does not have any image data ({e})") from None

    def _buffer(self):
        n = self.name
        if n not in _buffers:
            v = self._read(True)
            _buffers[n] = (int(v[0]), int(v[1]), v[2:])
        return _buffers[n][2]

    def _write(self, v):
        w, h = self.size
        n = len(v)
        if n != w * h * 4:
            raise ValueError(f"bpy_prop_array[slice] = value: Image.pixels needs {w * h * 4} numbers ({w} x {h} x RGBA), not {n}")
        _buffers.pop(self._n, None)
        self._pack(w, h, v)

    @property
    def size(self):
        v = self._read(False)
        return (int(v[0]), int(v[1]))

    @property
    def pixels(self):
        return _Pixels(self)

    @pixels.setter
    def pixels(self, v):
        self._write(v)

    @property
    def filepath(self):
        return _ghost.get(_key(self), {}).get("filepath") or self._get("filepath")

    @filepath.setter
    def filepath(self, v):
        if self._get("packed"):
            _ghost.setdefault(_key(self), {})["filepath"] = v  # where save() writes
        else:
            K.set("images", self._n, "filepath", v)
            K.set("images", self._n, "generated", None)

    filepath_raw = filepath

    def filepath_from_user(self, image_user=None):
        return K.path(self.filepath) if self.filepath else ""

    @property
    def source(self):
        return "GENERATED" if self._get("generated") else _ghost.get(_key(self), {}).get("source", "FILE")

    @source.setter
    def source(self, v):
        _ghost.setdefault(_key(self), {})["source"] = v
        if v in ("SEQUENCE", "MOVIE") and self._get("frame_duration") < 2:
            note(f"image source {v}", "set the number of frames on the image: image.frame_duration")

    @property
    def generated_color(self):
        g = self._get("generated")
        return tuple(g["color"]) if g else (0.0, 0.0, 0.0, 1.0)

    @generated_color.setter
    def generated_color(self, v):
        w, h = self.size
        K.set("images", self._n, "packed", [])
        K.set("images", self._n, "generated", dict(width=w or 1024, height=h or 1024, color=list(v), uv_grid=False))

    @property
    def generated_width(self):
        return self.size[0]

    @property
    def generated_height(self):
        return self.size[1]

    @property
    def colorspace_settings(self):
        return ColorSettings(self, "")

    file_format = Ghost("file_format", "PNG")
    alpha_mode = Ghost("alpha_mode", "STRAIGHT")
    is_dirty = Const(False)
    has_data = property(lambda s: s.size[0] > 0)
    channels = Const(4)
    depth = property(lambda s: 128 if s.is_float else 32)

    @property
    def is_float(self):
        f = _ghost.get(_key(self), {}).get("float")
        return bool(f) if f is not None else self.filepath.lower().endswith((".exr", ".hdr"))

    def _pack(self, w, h, v):
        K.png(self._n, w, h, v, self.is_float)
    type = property(lambda s: "IMAGE")
    packed_file = property(lambda s: True if K.get("images", s.name, "packed") else None)
    packed_files = property(lambda s: [True] if s.packed_file else [])

    @property
    def frame_duration(self):
        return self._get("frame_duration")

    @frame_duration.setter
    def frame_duration(self, v):
        self._set("frame_duration", v)

    def pack(self, data=None, data_len=0):
        flush_pixels()
        if not self._get("packed") and not self._get("generated"):
            with open(K.path(self.filepath), "rb") as f:
                K.set("images", self._n, "packed", list(f.read()))

    def unpack(self, method="USE_LOCAL"):
        pass

    def save(self, filepath="", quality=0, save_copy=False):
        flush_pixels()
        p = filepath or self.filepath
        if not p:
            raise RuntimeError(f"Error: Image '{self.name}' does not have a valid file path; set image.filepath_raw = \"/path/name.png\"")
        self._store(p)

    def save_render(self, filepath, scene=None, quality=0):
        flush_pixels()
        self._store(filepath)

    def _store(self, path):
        K.image_save(self._n, K.path(path, True))

    def update(self):
        flush_pixels()

    def reload(self):
        _buffers.pop(self._n, None)

    def scale(self, width, height, frame=0, tile_index=0):
        v = self._read(True)
        w, h = int(v[0]), int(v[1])
        p = v[2:]
        out = []
        for y in range(height):
            r = min(int((y + 0.5) * h / height), h - 1) * w
            for x in range(width):
                i = 4 * (r + min(int((x + 0.5) * w / width), w - 1))
                out += p[i : i + 4]
        _buffers.pop(self._n, None)
        self._pack(width, height, out)

    def gl_load(self, frame=0):
        return 0

    def gl_free(self):
        pass

    def buffers_free(self):
        pass


ghosts(Image, "Image")
register("images", Image)


class RenderResult:
    """`bpy.data.images['Render Result']`"""

    name = "Render Result"
    type = "RENDER_RESULT"
    size = (0, 0)
    users = 0

    def save_render(self, filepath, scene=None):
        from .ops import last_render
        import shutil

        if not last_render():
            raise RuntimeError("Error: there is no render yet; call bpy.ops.render.render(write_still=True) first")
        shutil.copyfile(last_render(), K.path(filepath, True))

    @property
    def pixels(self):
        raise RuntimeError("the pixels of the Render Result cannot be read (nor in Blender); render to a file and load it with bpy.data.images.load(path)")


class Images(IDs):
    """`bpy.data.images`"""

    __slots__ = ()

    def new(self, name, width, height, alpha=False, float_buffer=False, stereo3d=False, is_data=False, tiled=False):
        if width < 1 or height < 1:
            raise ValueError("images.new(name, width, height): the size must be at least 1 x 1")
        i = self._new("images", name, dict(generated=dict(width=int(width), height=int(height), color=[0.0, 0.0, 0.0, 0.0 if alpha else 1.0], uv_grid=False)))
        if float_buffer:
            _ghost.setdefault(_key(i), {})["float"] = True
        if is_data or float_buffer:
            i.colorspace_settings.name = "Non-Color" if is_data else "Linear Rec.709"
        return i

    def load(self, filepath, check_existing=False):
        p = K.path(filepath)
        if not os.path.exists(p):
            raise RuntimeError(f"Error: Cannot read '{filepath}': No such file or directory")
        if check_existing:
            for n in K.names("images"):
                f = K.get("images", n, "filepath")
                if f and K.path(f) == p:
                    return by_name("images", n)
        v = dict(filepath=filepath)
        if os.path.splitext(p)[1].lower() in (".hdr", ".exr"):
            v["colorspace"] = "Linear Rec.709"
        return self._new("images", os.path.basename(p), v)

    def __getitem__(self, k):
        if k == "Render Result" and not K.has("images", k):
            return RenderResult()
        return IDs.__getitem__(self, k)

    def get(self, k, default=None):
        return RenderResult() if k == "Render Result" else IDs.get(self, k, default)


# ---------------------------------------------------------------- sounds


class Sound(ID):
    __slots__ = ()
    filepath = Text()

    def pack(self):
        pass


ghosts(Sound, "Sound")
register("sounds", Sound)


class Sounds(IDs):
    __slots__ = ()

    def load(self, filepath, check_existing=False):
        p = K.path(filepath)
        if not os.path.exists(p):
            raise RuntimeError(f"Error: Cannot read '{filepath}': No such file or directory")
        return self._new("sounds", os.path.basename(p), dict(filepath=filepath))


# ---------------------------------------------------------------- textures of the displace modifier

TEXTURES = {
    "CLOUDS": dict(noise_scale=0.25, noise_depth=2, noise_basis="BLENDER_ORIGINAL", noise_type="SOFT_NOISE", cloud_type="GRAYSCALE", nabla=0.025),
    "VORONOI": dict(noise_scale=0.25, noise_intensity=1.0, distance_metric="DISTANCE", color_mode="INTENSITY", minkovsky_exponent=2.5, weight_1=1.0, weight_2=0.0, weight_3=0.0, weight_4=0.0, nabla=0.025),
    "MUSGRAVE": dict(noise_scale=0.25, noise_intensity=1.0, noise_basis="BLENDER_ORIGINAL", musgrave_type="MULTIFRACTAL", dimension_max=1.0, lacunarity=2.0, octaves=2.0, offset=1.0, gain=1.0, nabla=0.025),
    "WOOD": dict(noise_scale=0.25, turbulence=5.0, noise_basis="BLENDER_ORIGINAL", noise_basis_2="SIN", wood_type="BANDS", noise_type="SOFT_NOISE", nabla=0.025),
    "MARBLE": dict(noise_scale=0.25, turbulence=5.0, noise_depth=2, noise_basis="BLENDER_ORIGINAL", noise_basis_2="SIN", marble_type="SOFT", noise_type="SOFT_NOISE", nabla=0.025),
    "STUCCI": dict(noise_scale=0.25, turbulence=5.0, noise_basis="BLENDER_ORIGINAL", stucci_type="PLASTIC", noise_type="SOFT_NOISE"),
    "IMAGE": dict(image=None, extension="REPEAT", repeat_x=1, repeat_y=1, use_alpha=True),
    "BLEND": dict(progression="LINEAR", use_flip_axis="HORIZONTAL"),
    "MAGIC": dict(noise_depth=2, turbulence=5.0),
    "DISTORTED_NOISE": dict(noise_scale=0.25, distortion=1.0, noise_basis="BLENDER_ORIGINAL", noise_distortion="BLENDER_ORIGINAL", nabla=0.025),
    "NOISE": {},
    "NONE": {},
}
ALL_TEXTURE = dict(intensity=1.0, contrast=1.0, saturation=1.0, factor_red=1.0, factor_green=1.0, factor_blue=1.0, use_clamp=False, use_color_ramp=False, use_nodes=False)


class Texture:
    """A texture for modifiers. Genga keeps it inside the modifier that uses it."""

    def __init__(self, name, type):
        self.__dict__.update(_users=[], name=name, type=type, _v=dict(ALL_TEXTURE, **TEXTURES[type]))

    def __getattr__(self, n):
        v = self.__dict__.get("_v", {})
        if n in v:
            return v[n]
        raise AttributeError(f"'{self.type.title()}Texture' object has no attribute '{n}'{hint(n, v)}")

    def __setattr__(self, n, v):
        if n == "type":
            if v not in TEXTURES:
                raise enum_error("Texture", "type", v, TEXTURES)
            keep = {k: x for k, x in self._v.items() if k in TEXTURES[v] or k in ALL_TEXTURE}
            self.__dict__["type"] = v
            self.__dict__["_v"] = dict(ALL_TEXTURE, **TEXTURES[v])
            self._v.update(keep)
        elif n == "name":
            self.__dict__["name"] = v
        elif n in self._v:
            self._v[n] = v
        else:
            raise AttributeError(f"'{self.type.title()}Texture' object has no attribute '{n}'{hint(n, self._v)}")
        for m in self._users:
            self._put(m)

    def _use(self, modifier):
        self._users.append(modifier)
        self._put(modifier)

    def _put(self, m):
        if self.type in ("BLEND", "MAGIC", "DISTORTED_NOISE", "NOISE"):
            note(f"texture type {self.type} for modifiers", "CLOUDS, VORONOI, MUSGRAVE, WOOD, MARBLE, STUCCI and IMAGE work")
        v = self._v
        t = dict(type="CLOUDS" if self.type in ("MAGIC", "DISTORTED_NOISE", "NOISE") else "NONE" if self.type == "BLEND" else self.type)
        if "noise_scale" in v:
            t["noise_scale"] = v["noise_scale"]
        if "noise_depth" in v:
            t["noise_depth"] = v["noise_depth"]
        if "turbulence" in v:
            t["turbulence"] = v["turbulence"]
        if v.get("image"):
            t["image"] = v["image"].name
        t["intensity"] = v["intensity"]
        t["contrast"] = v["contrast"]
        old = m._get("texture")
        m._set("texture", {**old, **{k: x for k, x in t.items() if k in old or k == "type"}})

    def __repr__(self):
        return f"bpy.data.textures[{self.name!r}]"


_textures = {}


class Textures(bpy_prop_collection):
    """`bpy.data.textures`"""

    __slots__ = ()

    def _names(self):
        return list(_textures)

    def _make(self, name, i):
        return _textures[name]

    def new(self, name, type):
        from ._objects import unique

        if type not in TEXTURES:
            raise TypeError(f'BlendDataTextures.new(): error with argument 2, "type" -  enum "{type}" not found in {tuple(TEXTURES)}{hint(type, TEXTURES)}')
        n = unique(name, _textures)
        _textures[n] = Texture(n, type)
        return _textures[n]

    def remove(self, t, **k):
        _textures.pop(t.name, None)
