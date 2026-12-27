"""Objects, their modifiers, constraints and physics, and collections."""

from math import pi

import _genga as K
from mathutils import Color, Euler, Matrix, Quaternion, Vector, _live

from ._rna import (
    ID, Arr, Array, Const, Enum, Flag, Ghost, IDs, Items, Num, Prop, Read, Ref, Sub, Text, Vec, _ghost, _key, bpy_prop_collection, bpy_struct,
    by_name, call, closest, enum_error, fail, forget, ghosts, gone, hint, note, quote, register, remove_ids, remove_item, sync, unlinked, unsupported,
)

DATA = {"MESH": "meshes", "CURVE": "curves", "SURFACE": "curves", "FONT": "texts", "LIGHT": "lights", "CAMERA": "cameras", "ARMATURE": "armatures"}
KIND_TYPE = {"meshes": "MESH", "curves": "CURVE", "texts": "FONT", "lights": "LIGHT", "cameras": "CAMERA", "armatures": "ARMATURE"}


def rows(v):
    return [v[0:4], v[4:8], v[8:12], v[12:16]]


def flat(m):
    m = m if isinstance(m, Matrix) else Matrix(m)
    m = m if len(m._m) == 4 else m.to_4x4()
    return [x for r in m._m for x in r]


class Mat:
    """A matrix of an object that the document computes."""

    __slots__ = ("cls",)

    def __init__(self, get, put):
        self.cls = _live(Matrix, get, put)

    def __get__(self, o, t=None):
        return self if o is None else self.cls(o)

    def __set__(self, o, m):
        c = self.cls(o)
        c._m = rows(flat(m))


def _obj(o):
    if o._n is None:
        raise gone(o)
    return o._n


class DocProps:
    """Custom properties that are saved with the document."""

    __slots__ = ("o",)

    def __init__(self, o):
        self.o = o

    def _keys(self):
        return K.keys(self.o._k, self.o._n, "props")

    def get(self, k, default=None):
        return self[k] if k in self else default

    def __contains__(self, k):
        return k in self._keys()

    def __iter__(self):
        return iter(self._keys())

    def __getitem__(self, k):
        v = K.get(self.o._k, self.o._n, quote(k))
        if isinstance(v, str) and v.startswith("\0ref:"):
            _, kind, name = v.split(":", 2)
            return by_name(kind, name) if K.has(kind, name) else None
        return v

    def __setitem__(self, k, v):
        if isinstance(v, ID):
            v = f"\0ref:{v._k}:{v._n}"
        K.map_set(self.o._k, self.o._n, "props", k, v)

    def __delitem__(self, k):
        K.map_set(self.o._k, self.o._n, "props", k)


class RotationMode(Enum):
    __slots__ = ()


class EulerProp(Vec):
    """Euler angles know the rotation order of their owner."""

    __slots__ = ()

    def _class(self):
        c = Vec._class(self)
        c.order = property(lambda e: _order(e._o), lambda e, v: setattr(e._o, "rotation_mode", v))
        return c


def _order(o):
    m = K.get(o._id._k, o._id._n, o._p + "rotation_mode")
    return m if len(m) == 3 else "XYZ"


# ---------------------------------------------------------------- modifiers


class Modifier(bpy_struct):
    __slots__ = ()
    type = Read()
    show_viewport = Flag()
    show_render = Flag()

    @property
    def name(self):
        return self._get("name")

    @name.setter
    def name(self, v):
        new = unique(v, [n for n in self._id.modifiers.keys() if n != self.name])
        self._set("name", new)
        self._p = f"modifiers{quote(new)}."


ghosts(Modifier, "Modifier")


def unique(name, taken):
    if name not in taken:
        return name
    stem, _, num = name.rpartition(".")
    if not (stem and num.isdigit()):
        stem = name
    i = 1
    while f"{stem}.{i:03}" in taken:
        i += 1
    return f"{stem}.{i:03}"


def simple(names, cls=Prop):
    return {n: cls() for n in names.split()}


def make(name, base, props, *structs):
    """A class from a table of properties."""
    d = {"__slots__": ()}
    d.update(props)
    c = type(base)(name, (base,), d)
    return ghosts(c, *(structs or (name,)))


class Axis(bpy_struct):
    pass


class _Item:
    """One entry of a list of switches as its own property: `use_x` for `use_axis[0]`."""

    __slots__ = ("p", "i")

    def __init__(self, p, i):
        self.p = p
        self.i = i

    def __get__(self, o, t=None):
        return self if o is None else o._get(self.p)[self.i]

    def __set__(self, o, v):
        a = o._get(self.p)
        a[self.i] = v if isinstance(a[self.i], float) else bool(v)
        o._set(self.p, a)


class _Both(Num):
    """`angle` and `factor` of Simple Deform are one number."""

    __slots__ = ()

    def __set__(self, o, v):
        Num.__set__(self, o, v)
        o._set("factor" if self.path == "angle" else "angle", v)


class _Octree(Ghost):
    """The octree modes of Remesh become a voxel size."""

    __slots__ = ()

    def __set__(self, o, v):
        Ghost.__set__(self, o, v)
        if o.mode != "VOXEL":
            d = o._id.dimensions
            s = o._id.scale
            size = max([abs(a / b) for a, b in zip(d, s) if b] + [0.01])
            o._set("voxel_size", max(size / o.scale / 2**o.octree_depth, 0.001))


class _Texture:
    __slots__ = ()

    def __get__(self, o, t=None):
        return self if o is None else _ghost.get(_key(o), {}).get("texture")

    def __set__(self, o, v):
        _ghost.setdefault(_key(o), {})["texture"] = v
        if v is None:
            o._set("texture", dict(type="NONE"))
        else:
            v._use(o)


POS = {"POS_X": "X", "POS_Y": "Y", "POS_Z": "Z"}


class CollSettings(bpy_struct):
    """Settings of a cloth or collision modifier, which Genga keeps in the modifier itself."""

    __slots__ = ()


class _Pressure(Num):
    __slots__ = ()

    def __set__(self, o, v):
        Num.__set__(self, o, v)


CLOTH = {
    "ClothSettings": dict(
        quality=Num(), mass=Num(), tension_stiffness=Num(), bending_stiffness=Num(), air_damping=Num(), tension_damping=Num("damping"), uniform_pressure_force=Num("pressure"),
        vertex_group_mass=Text("pin_group"),
    ),
    "ClothCollisionSettings": dict(distance_min=Num("collision_distance"), use_self_collision=Flag()),
}
ClothSettings = make("ClothSettings", bpy_struct, CLOTH["ClothSettings"])
ClothCollisionSettings = make("ClothCollisionSettings", bpy_struct, CLOTH["ClothCollisionSettings"])
CollisionSettings = make("CollisionSettings", bpy_struct, dict(thickness_outer=Num("thickness"), cloth_friction=Num("friction")))
ClothSettings.effector_weights = property(lambda s: EffectorWeights(s))


class EffectorWeights:
    def __init__(self, o):
        self.gravity = 1.0
        self.all = 1.0
        self.wind = self.force = self.turbulence = 1.0


class PointCache:
    """Genga caches simulations by itself; the range follows the scene."""

    def __init__(self):
        s = by_name("scene", "Scene")
        self.frame_start = s.frame_start
        self.frame_end = s.frame_end
        self.frame_step = 1
        self.name = ""
        self.use_disk_cache = False
        self.is_baked = False


_cache = PointCache.__new__(PointCache)


def cache(o):
    if not hasattr(_cache, "frame_start"):
        _cache.__init__()
    return _cache


MODIFIERS = {
    "SUBSURF": ("SubsurfModifier", dict(levels=Num(), render_levels=Num(), subdivision_type=Enum(), use_creases=Flag())),
    "MIRROR": ("MirrorModifier", dict(
        use_axis=Array(size=3, kind=bool), use_bisect_axis=Array(size=3, kind=bool), use_clip=Flag(), use_mirror_merge=Flag(), merge_threshold=Num(), mirror_object=Ref("mirror_object", "objects"),
        use_x=_Item("use_axis", 0), use_y=_Item("use_axis", 1), use_z=_Item("use_axis", 2))),
    "ARRAY": ("ArrayModifier", dict(
        fit_type=Enum(), count=Num(), fit_length=Num(), curve=Ref("curve", "objects"), use_relative_offset=Flag(), relative_offset_displace=Vec(), use_constant_offset=Flag(),
        constant_offset_displace=Vec(), use_object_offset=Flag(), offset_object=Ref("offset_object", "objects"), use_merge_vertices=Flag(), merge_threshold=Num())),
    "SOLIDIFY": ("SolidifyModifier", dict(
        thickness=Num(), offset=Num(), use_even_offset=Flag(), use_rim=Flag(), use_rim_only=Flag(), use_flip_normals=Flag(), material_offset=Num(), vertex_group=Text())),
    "BEVEL": ("BevelModifier", dict(
        width=Num(), segments=Num(), profile=Num(), limit_method=Enum(), angle_limit=Num(), affect=Enum(), vertex_group=Text(), harden_normals=Flag())),
    "BOOLEAN": ("BooleanModifier", dict(operation=Enum(), object=Ref("object", "objects"))),
    "DECIMATE": ("DecimateModifier", dict(decimate_type=Enum(), ratio=Num(), iterations=Num(), angle_limit=Num())),
    "REMESH": ("RemeshModifier", dict(voxel_size=Num(), use_smooth_shade=Flag(), octree_depth=_Octree("octree_depth", 4), scale=_Octree("scale", 0.9), mode=_Octree("mode", "VOXEL"))),
    "TRIANGULATE": ("TriangulateModifier", {}),
    "WELD": ("WeldModifier", dict(merge_threshold=Num())),
    "WIREFRAME": ("WireframeModifier", dict(thickness=Num(), use_replace=Flag(), use_boundary=Flag())),
    "SCREW": ("ScrewModifier", dict(angle=Num(), screw_offset=Num(), iterations=Num(), steps=Num(), axis=Enum(), use_merge_vertices=Flag())),
    "SKIN": ("SkinModifier", dict(branch_smoothing=Num())),
    "BUILD": ("BuildModifier", dict(frame_start=Num(), frame_duration=Num(), use_reverse=Flag(), use_random_order=Flag(), seed=Num())),
    "MASK": ("MaskModifier", dict(vertex_group=Text(), invert_vertex_group=Flag(), threshold=Num())),
    "EDGE_SPLIT": ("EdgeSplitModifier", dict(split_angle=Num(), use_edge_sharp=Flag())),
    "ARMATURE": ("ArmatureModifier", dict(object=Ref("object", "objects"), use_vertex_groups=Flag(), use_deform_preserve_volume=Flag())),
    "DISPLACE": ("DisplaceModifier", dict(
        strength=Num(), mid_level=Num(), direction=Enum(names={"RGB_TO_XYZ": "RGB"}), vertex_group=Text(), texture=_Texture())),
    "SIMPLE_DEFORM": ("SimpleDeformModifier", dict(
        deform_method=Enum(), deform_axis=Enum(), angle=_Both(), factor=_Both(), origin=Ref("origin", "objects"), limits=Vec(size=2))),
    "SMOOTH": ("SmoothModifier", dict(
        factor=Num(), iterations=Num(), vertex_group=Text(), use_x=_Item("use_axis", 0), use_y=_Item("use_axis", 1), use_z=_Item("use_axis", 2))),
    "CAST": ("CastModifier", dict(cast_type=Enum(), factor=Num(), radius=Num(), size=Num())),
    "WAVE": ("WaveModifier", dict(
        use_x=Flag(), use_y=Flag(), use_cyclic=Flag(), height=Num(), width=Num(), narrowness=Num(), speed=Num(), time_offset=Num(), vertex_group=Text())),
    "SHRINKWRAP": ("ShrinkwrapModifier", dict(target=Ref("target", "objects"), wrap_method=Enum(), offset=Num(), vertex_group=Text())),
    "CURVE": ("CurveModifier", dict(object=Ref("object", "objects"), deform_axis=Enum(names=POS), vertex_group=Text())),
    "OCEAN": ("OceanModifier", dict(resolution=Num(), wave_scale=Num(), choppiness=Num(), wind_velocity=Num(), spatial_size=Num(), time=Num(), random_seed=Num("seed"))),
    "CLOTH": ("ClothModifier", dict(settings=Sub("", ClothSettings), collision_settings=Sub("", ClothCollisionSettings), point_cache=property(cache))),
    "COLLISION": ("CollisionModifier", dict(settings=Sub("", CollisionSettings))),
    "SCATTER": ("ScatterModifier", dict(
        object=Ref("object", "objects"), collection=Ref("collection", "collections"), density=Num(), count=Num(), seed=Num(), vertex_group=Text(), distance_min=Num(), scale_min=Num(),
        scale_max=Num(), align_to_normal=Num(), random_rotation=Num(), random_tilt=Num(), offset=Num(), show_surface=Flag())),
}
MODIFIER_CLASSES = {t: make(n, Modifier, p) for t, (n, p) in MODIFIERS.items()}
del MODIFIERS


class ParticleModifier(Modifier):
    """A particle system in the list of modifiers."""

    __slots__ = ()
    type = Const("PARTICLE_SYSTEM")

    @property
    def particle_system(self):
        return ParticleSystem(self._id, self._p)

    @property
    def name(self):
        return self._get("name")


SCATTER_HINT = "Use a modifier of type 'SCATTER' (copies of an object on a surface), build the mesh with bmesh, or combine the ordinary modifiers."
NOT_HERE = {
    "NODES": ("Geometry Nodes", SCATTER_HINT),
    "HOOK": ("Hook modifier", "Animate the vertices with shape keys, or use an armature."),
    "LATTICE": ("Lattice modifier", "Use SIMPLE_DEFORM, CURVE or CAST, or shape keys."),
    "MESH_DEFORM": ("Mesh Deform modifier", "Use an armature or SHRINKWRAP."),
    "SURFACE_DEFORM": ("Surface Deform modifier", "Use an armature or SHRINKWRAP."),
    "WARP": ("Warp modifier", "Use SIMPLE_DEFORM or shape keys."),
    "LAPLACIANSMOOTH": ("Laplacian Smooth modifier", "Use SMOOTH."),
    "CORRECTIVE_SMOOTH": ("Corrective Smooth modifier", "Use SMOOTH."),
    "LAPLACIANDEFORM": ("Laplacian Deform modifier", "Use an armature or shape keys."),
    "MULTIRES": ("Multiresolution modifier", "Use SUBSURF, apply it, and sculpt the result."),
    "SOFT_BODY": ("soft bodies", "Use a CLOTH modifier with uniform_pressure_force, or a rigid body."),
    "FLUID": ("fluid simulation", "Use particles, or an OCEAN modifier for water surfaces."),
    "DYNAMIC_PAINT": ("Dynamic Paint", "Animate a material instead."),
    "EXPLODE": ("Explode modifier", "Separate the pieces and use rigid bodies."),
    "VOLUME_TO_MESH": ("volume modifiers", "Use REMESH on a mesh."),
    "MESH_TO_VOLUME": ("volume modifiers", "Use a volume shader (Principled Volume) on a closed mesh."),
    "UV_PROJECT": ("UV Project modifier", "Use Generated or Camera coordinates in the material."),
    "UV_WARP": ("UV Warp modifier", "Use a Mapping node in the material."),
    "MESH_SEQUENCE_CACHE": ("mesh caches", "Import the model as glTF with animation."),
}
QUIET = {"WEIGHTED_NORMAL": "shading normals come from smooth shading and sharp edges", "NORMAL_EDIT": "shading normals come from smooth shading and sharp edges"}
LABELS = {
    "SUBSURF": "Subdivision", "EDGE_SPLIT": "EdgeSplit", "SIMPLE_DEFORM": "SimpleDeform", "PARTICLE_SYSTEM": "ParticleSystem",
}


def modifier_name(type):
    return LABELS.get(type, type.replace("_", " ").title().replace(" ", ""))


class ObjectModifiers(bpy_prop_collection):
    __slots__ = ()

    def _where(self):
        return "objects", _obj(self._o), "modifiers"

    def _names(self):
        return K.keys("objects", _obj(self._o), "modifiers") + K.keys("objects", self._o._n, "particle_systems")

    def _make(self, name, i):
        o = self._o
        p = f"modifiers{quote(name)}."
        t = K.find("objects", o._n, p + "type")
        if t is None:
            return ParticleModifier(o, f"particle_systems{quote(name)}.")
        return MODIFIER_CLASSES[t](o, p)

    def new(self, name, type):
        if not isinstance(name, str) or not isinstance(type, str):
            raise TypeError("ObjectModifiers.new(name, type): both are strings, like new(name=\"Bevel\", type='BEVEL')")
        o = self._o
        t = K.get("objects", _obj(o), "type")
        if type == "PARTICLE_SYSTEM":
            ps = add_particles(o, name)
            return ParticleModifier(o, ps._p)
        if type in QUIET:
            note(f"modifier {type}", QUIET[type])
            return Ignored(o, name, type)
        if type in NOT_HERE:
            raise unsupported(*NOT_HERE[type])
        if type not in MODIFIER_CLASSES:
            raise TypeError(f'ObjectModifiers.new(): error with keyword argument "type" -  enum "{type}" not found in {tuple(MODIFIER_CLASSES)}{hint(type, MODIFIER_CLASSES)}')
        if t not in ("MESH", "CURVE", "FONT"):
            raise RuntimeError(f"Error: cannot add modifiers to a {t.lower()} object (\"{o._n}\")")
        name = unique(name or modifier_name(type), self._names())
        v = K.defaults("modifier", type)
        v["name"] = name
        if type == "ARRAY":
            v["constant_offset_displace"] = [1.0, 0.0, 0.0]
        K.list_insert("objects", o._n, "modifiers", None, v)
        return self._make(name, 0)

    def remove(self, modifier):
        if isinstance(modifier, Ignored):
            return
        if not isinstance(modifier, Modifier):
            raise TypeError(f"ObjectModifiers.remove(): expected a Modifier, not {type(modifier).__name__}")
        if isinstance(modifier, ParticleModifier):
            self._o.particle_systems._remove(modifier.name)
            return
        remove_item(self, modifier, "Modifier")

    def clear(self):
        K.set("objects", _obj(self._o), "modifiers", [])
        K.set("objects", self._o._n, "particle_systems", [])

    def move(self, from_index, to_index):
        K.list_move("objects", _obj(self._o), "modifiers", from_index, to_index)

    @property
    def active(self):
        n = self._names()
        return self._make(n[-1], len(n) - 1) if n else None

    @active.setter
    def active(self, v):
        pass


class Ignored:
    """Something Genga does without: settings can be written, nothing happens."""

    def __init__(self, owner, name, type):
        self.__dict__.update(name=name, type=type, id_data=owner)

    def __getattr__(self, n):
        if n.startswith("__"):
            raise AttributeError(n)
        return None


# ---------------------------------------------------------------- constraints

AXES = {}
for _a in "XYZ":
    for _p in ("TRACK_", "UP_", "FORWARD_", "LOCK_"):
        AXES[_p + _a] = _a
    AXES["TRACK_NEGATIVE_" + _a] = AXES["TRACK_FORWARD_" + _a] = "NEGATIVE_" + _a


class AxisEnum(Enum):
    """`TRACK_NEGATIVE_Z`, `UP_Y`, `LOCK_X`... for what Genga calls NEGATIVE_Z, Y, X."""

    __slots__ = ("pre",)

    def __init__(self, path, pre):
        Enum.__init__(self, path, AXES)
        self.pre = pre

    def __get__(self, o, t=None):
        return self if o is None else self.pre + Prop.__get__(self, o)


class _Limit:
    """min_x with use_min_x: Genga stores a number, or nothing for no limit."""

    __slots__ = ("side", "i", "use", "name")

    def __init__(self, side, i, use):
        self.side = side
        self.i = i
        self.use = use

    def __set_name__(self, cls, name):
        self.name = name

    def __get__(self, o, t=None):
        if o is None:
            return self
        v = o._get(self.side)[self.i]
        if self.use:
            return v is not None
        return v if v is not None else _ghost.get(_key(o), {}).get((self.side, self.i), 0.0)

    def __set__(self, o, v):
        a = o._get(self.side)
        g = _ghost.setdefault(_key(o), {})
        if self.use:
            if v and a[self.i] is None:
                a[self.i] = g.get((self.side, self.i), 0.0)
            elif not v:
                a[self.i] = None
        else:
            g[(self.side, self.i)] = v
            if a[self.i] is None:
                return
            a[self.i] = v
        o._set(self.side, a)


def limits(rot=False):
    d = {}
    for i, a in enumerate("xyz"):
        for s in ("min", "max"):
            d[f"{s}_{a}"] = _Limit(s, i, False)
            d[f"use_{s}_{a}"] = _Limit(s, i, True)
        if rot:
            d[f"use_limit_{a}"] = _RotLimit(i)
    return d


class _RotLimit:
    __slots__ = ("i",)

    def __init__(self, i):
        self.i = i

    def __get__(self, o, t=None):
        return self if o is None else o._get("min")[self.i] is not None

    def __set__(self, o, v):
        g = _ghost.setdefault(_key(o), {})
        for s in ("min", "max"):
            a = o._get(s)
            a[self.i] = g.get((s, self.i), 0.0) if v else None
            o._set(s, a)


class _Percent(Num):
    """Follow Path: `offset` in percent, backwards; Genga has a factor along the curve."""

    __slots__ = ()

    def __get__(self, o, t=None):
        return self if o is None else -100.0 * Prop.__get__(self, o)

    def __set__(self, o, v):
        Num.__set__(self, o, (-v / 100.0) % 1.0 if v % 100 or not v else 1.0)


class Constraint(bpy_struct):
    __slots__ = ()
    type = Read()
    mute = Flag()
    influence = Num()

    @property
    def enabled(self):
        return not self.mute

    @enabled.setter
    def enabled(self, v):
        self.mute = not v

    is_valid = Const(True)

    @property
    def name(self):
        return self._get("name")

    @name.setter
    def name(self, v):
        pre, _, _ = self._p.rpartition("constraints[")
        o = K.keys(self._id._k, self._id._n, pre + "constraints")
        new = unique(v, [n for n in o if n != self.name])
        self._set("name", new)
        self._p = f"{pre}constraints{quote(new)}."


ghosts(Constraint, "Constraint")
T = dict(target=lambda: Ref("target", "objects"), subtarget=Text)
USE = dict(use_x=Flag, use_y=Flag, use_z=Flag)


def _t(*more, **props):
    d = {k: v() for m in (T, *more) for k, v in m.items()}
    d.update(props)
    return d


CONSTRAINT_CLASSES = {
    t: make(n, Constraint, p)
    for t, n, p in (
        ("COPY_LOCATION", "CopyLocationConstraint", _t(USE, use_offset=Flag())),
        ("COPY_ROTATION", "CopyRotationConstraint", _t(USE)),
        ("COPY_SCALE", "CopyScaleConstraint", _t()),
        ("COPY_TRANSFORMS", "CopyTransformsConstraint", _t()),
        ("LIMIT_LOCATION", "LimitLocationConstraint", limits()),
        ("LIMIT_ROTATION", "LimitRotationConstraint", limits(True)),
        ("LIMIT_SCALE", "LimitScaleConstraint", limits()),
        ("LIMIT_DISTANCE", "LimitDistanceConstraint", _t(distance=Num(), limit_mode=Enum())),
        ("TRACK_TO", "TrackToConstraint", _t(track_axis=AxisEnum("track_axis", "TRACK_"), up_axis=AxisEnum("up_axis", "UP_"))),
        ("DAMPED_TRACK", "DampedTrackConstraint", _t(track_axis=AxisEnum("track_axis", "TRACK_"))),
        ("LOCKED_TRACK", "LockedTrackConstraint", _t(track_axis=AxisEnum("track_axis", "TRACK_"), lock_axis=AxisEnum("lock_axis", "LOCK_"))),
        ("STRETCH_TO", "StretchToConstraint", _t(rest_length=Num(), bulge=Num())),
        ("FOLLOW_PATH", "FollowPathConstraint", dict(
            target=Ref("target", "objects"), offset_factor=Num(), offset=_Percent("offset_factor"), use_curve_follow=Flag(), forward_axis=AxisEnum("forward_axis", "FORWARD_"),
            up_axis=AxisEnum("up_axis", "UP_"))),
        ("CHILD_OF", "ChildOfConstraint", _t(inverse_matrix=Mat(
            lambda c: Matrix(rows(c._get("inverse_matrix"))).transposed()._m, lambda c, m: c._set("inverse_matrix", flat(Matrix(m).transposed()))))),
        ("IK", "KinematicConstraint", _t(pole_target=Ref("pole_target", "objects"), pole_subtarget=Text(), pole_angle=Num(), chain_count=Num(), use_rotation=Flag(), use_stretch=Flag(), distance=Ghost("distance", 1.0))),
        ("FLOOR", "FloorConstraint", _t(offset=Num())),
        ("SHRINKWRAP", "ShrinkwrapConstraint", dict(target=Ref("target", "objects"), distance=Num())),
    )
}
NO_CONSTRAINT = {
    "TRANSFORM": "Use a driver, or COPY_LOCATION / COPY_ROTATION.", "ARMATURE": "Use CHILD_OF, or parent to a bone.", "ACTION": "Use the NLA.", "SPLINE_IK": "Use IK, or a CURVE modifier.",
    "PIVOT": "Parent the object to an empty at the pivot.", "MAINTAIN_VOLUME": "Animate the scale (scale.x = scale.y = 1 / sqrt(scale.z)).", "CAMERA_SOLVER": "", "FOLLOW_TRACK": "", "OBJECT_SOLVER": "",
    "TRANSFORM_CACHE": "", "GEOMETRY_ATTRIBUTE": "",
}


class Constraints(bpy_prop_collection):
    """Constraints of an object or a pose bone."""

    __slots__ = ()

    def _where(self):
        o = self._o
        return o._id._k, o._id.name, o._p + "constraints"

    def _names(self):
        w = self._where()
        return K.keys(*w) if K.find(*w) is not None else []

    def _make(self, name, i):
        o = self._o
        p = f"{o._p}constraints{quote(name)}."
        return CONSTRAINT_CLASSES[K.get(o._id._k, o._id._n, p + "type")](o._id, p)

    def new(self, type):
        if type in NO_CONSTRAINT:
            raise unsupported(f"{type} constraint", NO_CONSTRAINT[type])
        if type not in CONSTRAINT_CLASSES:
            raise TypeError(f'ObjectConstraints.new(): error with keyword argument "type" -  enum "{type}" not found in {tuple(CONSTRAINT_CLASSES)}{hint(type, CONSTRAINT_CLASSES)}')
        o = self._o
        if o._p and K.find(o._id._k, o._id._n, o._p + "constraints") is None:
            o.location = (0, 0, 0)  # makes the bone's entry
        v = K.defaults("constraint", type)
        v["name"] = name = unique("IK" if type == "IK" else type.replace("_", " ").title(), self._names())
        if type in ("TRACK_TO", "DAMPED_TRACK", "LOCKED_TRACK", "FOLLOW_PATH"):
            v.update({"TRACK_TO": dict(track_axis="Y", up_axis="Z"), "DAMPED_TRACK": {}, "LOCKED_TRACK": dict(lock_axis="Z"), "FOLLOW_PATH": dict(forward_axis="Y", up_axis="Z")}[type])
        K.list_insert(*self._where(), None, v)
        return self._make(name, 0)

    def remove(self, constraint):
        remove_item(self, constraint, "Constraint")

    def clear(self):
        K.set(*self._where(), [])

    def move(self, a, b):
        K.list_move(*self._where(), a, b)

    def copy(self, c):
        w = self._where()
        v = K.get(c._id._k, c._id._n, c._p.rstrip("."))
        v["name"] = name = unique(v["name"], self._names())
        K.list_insert(*w, None, v)
        return self._make(name, 0)

    @property
    def active(self):
        n = self._names()
        return self._make(n[-1], 0) if n else None

    @active.setter
    def active(self, v):
        pass


# ---------------------------------------------------------------- vertex groups, materials


class VertexGroup:
    __slots__ = ("_ob", "_name")
    lock_weight = Const(False)

    def __init__(self, ob, name):
        self._ob = ob
        self._name = name

    def _mesh(self):
        return self._ob.data._n

    @property
    def name(self):
        return self._name

    @name.setter
    def name(self, v):
        self._name = K.layer_rename(self._mesh(), "group", self._name, v)

    @property
    def index(self):
        return K.layers(self._mesh(), "group").index(self._name)

    def add(self, index, weight, type):
        if type not in ("REPLACE", "ADD", "SUBTRACT"):
            raise TypeError(f"VertexGroup.add(): error with argument 3, \"type\" -  enum \"{type}\" not found in ('REPLACE', 'ADD', 'SUBTRACT')")
        if isinstance(index, int):
            raise TypeError("VertexGroup.add(): error with argument 1, \"index\" - expected a list of vertex indices, like [0, 1, 2]")
        K.weight_add(self._mesh(), self.index, list(index), weight, type)

    def remove(self, index):
        K.weight_remove(self._mesh(), self.index, list(index))

    def weight(self, index):
        g = self.index
        for i, w in K.weights_of(self._mesh(), index):
            if i == g:
                return w
        raise RuntimeError("Error: Vertex not in group")

    def __eq__(self, o):
        return isinstance(o, VertexGroup) and o._ob is self._ob and o._name == self._name

    def __hash__(self):
        return hash(self._name)

    def __repr__(self):
        return f"{self._ob!r}.vertex_groups[{self._name!r}]"


class VertexGroups(bpy_prop_collection):
    __slots__ = ()

    def _mesh(self):
        d = self._o.data
        if d is None or d._k != "meshes":
            raise RuntimeError(f"\"{self._o.name}\" is not a mesh object, it has no vertex groups")
        return d._n

    def _names(self):
        d = self._o.data
        return K.layers(d._n, "group") if d is not None and d._k == "meshes" else []

    def _make(self, name, i):
        return VertexGroup(self._o, name)

    def new(self, name="Group"):
        n = K.layer_new(self._mesh(), "group", name)
        _ghost.setdefault(_key(self._o), {})["group"] = n
        return VertexGroup(self._o, n)

    def remove(self, group):
        K.layer_remove(self._mesh(), "group", group.name)

    def clear(self):
        for n in self._names():
            K.layer_remove(self._mesh(), "group", n)

    @property
    def active(self):
        n = self._names()
        a = _ghost.get(_key(self._o), {}).get("group")
        return VertexGroup(self._o, a if a in n else n[-1]) if n else None

    @active.setter
    def active(self, g):
        _ghost.setdefault(_key(self._o), {})["group"] = getattr(g, "name", g)

    @property
    def active_index(self):
        a = self.active
        return a.index if a else -1

    @active_index.setter
    def active_index(self, i):
        n = self._names()
        if 0 <= i < len(n):
            self.active = n[i]


class MaterialSlot:
    __slots__ = ("_ob", "slot_index")

    def __init__(self, ob, i):
        self._ob = ob
        self.slot_index = i

    @property
    def material(self):
        own = K.get("objects", self._ob._n, "materials")
        i = self.slot_index
        n = own[i] if i < len(own) else None
        if n is None:
            d = self._ob.data
            m = K.get(d._k, d._n, "materials")
            n = m[i] if i < len(m) else None
        return by_name("materials", n) if n else None

    @material.setter
    def material(self, m):
        if m is not None and getattr(m, "_k", None) != "materials":
            raise TypeError(f"MaterialSlot.material expected a Material type, not {type(m).__name__}")
        n = None if m is None else m.name
        i = self.slot_index
        own = K.get("objects", self._ob._n, "materials")
        if i < len(own) and own[i] is not None:
            own[i] = n
            K.set("objects", self._ob._n, "materials", own)
        else:
            d = self._ob.data
            l = K.get(d._k, d._n, "materials")
            l[i] = n
            K.set(d._k, d._n, "materials", l)

    @property
    def link(self):
        own = K.get("objects", self._ob._n, "materials")
        return "OBJECT" if self.slot_index < len(own) and own[self.slot_index] is not None else "DATA"

    @link.setter
    def link(self, v):
        if v == self.link:
            return
        own = K.get("objects", self._ob._n, "materials")
        i = self.slot_index
        own += [None] * (i + 1 - len(own))
        m = self.material
        own[i] = m.name if v == "OBJECT" and m else None
        K.set("objects", self._ob._n, "materials", own)

    @property
    def name(self):
        m = self.material
        return m.name if m else ""


class MaterialSlots(bpy_prop_collection):
    __slots__ = ()

    def _names(self):
        d = self._o.data
        if d is None or d._k not in ("meshes", "curves", "texts"):
            return []
        own = K.get("objects", self._o._n, "materials")
        m = K.get(d._k, d._n, "materials")
        return [(own[i] if i < len(own) and own[i] else n) or "" for i, n in enumerate(m)]

    def _make(self, name, i):
        return MaterialSlot(self._o, i)


# ---------------------------------------------------------------- physics

RigidBodyObject = make("RigidBodyObject", bpy_struct, dict(
    type=Enum(), mass=Num(), collision_shape=Enum(), friction=Num(), restitution=Num(), linear_damping=Num(), angular_damping=Num(), kinematic=Flag(), enabled=Flag()))
FieldSettings = make("FieldSettings", bpy_struct, dict(
    type=Enum(), strength=Num(), flow=Num(), noise=Num(), falloff_power=Num(), distance_max=Num(), seed=Num()))


class _Render(Ghost):
    """`render_type`: Genga draws small shapes, or copies of an object."""

    __slots__ = ()

    def __set__(self, o, v):
        Ghost.__set__(self, o, v)
        if v == "NONE":
            o._set("size", 0.0)
        if v == "COLLECTION":
            note("particles that show a collection", "use an object (render_type = 'OBJECT') or a SCATTER modifier")


class _PSCollection(Ghost):
    """Particles show one object; of a collection it is the first."""

    __slots__ = ()

    def __set__(self, o, v):
        Ghost.__set__(self, o, v)
        obs = list(v.objects) if v is not None else []
        if obs:
            o.instance_object = obs[0]


class _Hair(Ghost):
    __slots__ = ()

    def __set__(self, o, v):
        if v == "HAIR":
            raise unsupported("hair particles", "Use a SCATTER modifier with a blade or strand object, or curves with a bevel.")
        Ghost.__set__(self, o, v)


ParticleSettings = make("ParticleSettings", bpy_struct, dict(
    name=Text(), count=Num(), frame_start=Num(), frame_end=Num(), lifetime=Num(), lifetime_random=Num(), emit_from=Enum(), normal_factor=Num("normal_velocity"),
    object_align_factor=Vec("object_velocity"), factor_random=Num("random_velocity"), angular_velocity_factor=Num("angular_velocity"), particle_size=Num("size"), size_random=Num(),
    drag_factor=Num("drag"), instance_object=Ref("instance_object", "objects"), brownian_factor=Num("turbulence"), type=_Hair("type", "EMITTER"), render_type=_Render("render_type", "HALO"),
    instance_collection=_PSCollection("instance_collection", None), use_die_on_collision=Flag("collide")))
ParticleSettings.dupli_object = ParticleSettings.__dict__["instance_object"]
ParticleSettings.effector_weights = property(lambda s: _Weights(s))


class _Weights:
    """Only gravity has a counterpart."""

    __slots__ = ("_s", "__dict__")

    def __init__(self, s):
        self._s = s
        self.all = self.force = self.wind = self.turbulence = 1.0

    @property
    def gravity(self):
        return self._s._get("gravity")

    @gravity.setter
    def gravity(self, v):
        self._s._set("gravity", v)


class ParticleSystem(bpy_struct):
    __slots__ = ()
    seed = Num()

    @property
    def name(self):
        return self._get("name")

    @name.setter
    def name(self, v):
        new = unique(v, [n for n in K.keys("objects", self._id._n, "particle_systems") if n != self.name])
        self._set("name", new)
        self._p = f"particle_systems{quote(new)}."

    @property
    def settings(self):
        return ParticleSettings(self._id, self._p)

    @settings.setter
    def settings(self, s):
        if not isinstance(s, (ParticleSettings, FreeSettings)):
            raise TypeError(f"ParticleSystem.settings expected a ParticleSettings, not {type(s).__name__}")
        v = s._json()
        v["name"] = self.name
        K.set("objects", self._id._n, self._p.rstrip("."), v)
        if isinstance(s, FreeSettings):
            s._bind(self)

    particles = Const(())
    point_cache = property(cache)


ghosts(ParticleSystem, "ParticleSystem")
ParticleSettings._json = lambda s: K.get("objects", s._id._n, s._p.rstrip("."))


class FreeSettings:
    """`bpy.data.particles.new()`: settings that belong to no system yet. What is set is kept and
    handed over when a system gets them."""

    def __init__(self, name):
        self.__dict__["_late"] = []
        self.__dict__["_to"] = None
        self.__dict__["name"] = name

    def __setattr__(self, k, v):
        if self._to is not None:
            setattr(self._to, k, v)
        else:
            if k not in ParticleSettings.__dict__ and not hasattr(ParticleSettings, k):
                raise AttributeError(f"'ParticleSettings' object has no attribute '{k}'{hint(k, dir(ParticleSettings))}")
            self._late.append((k, v))

    def __getattr__(self, k):
        if k.startswith("_"):
            raise AttributeError(k)
        if self._to is not None:
            return getattr(self._to, k)
        for n, v in reversed(self._late):
            if n == k:
                return v
        d = ParticleSettings.__dict__.get(k)
        return getattr(d, "default", None)

    def _json(self):
        return dict(name=self.name)

    def _bind(self, ps):
        s = ParticleSettings(ps._id, ps._p)
        self.__dict__["_to"] = s
        for k, v in self._late:
            setattr(s, k, v)


class ParticleSystems(bpy_prop_collection):
    __slots__ = ()

    def _names(self):
        return K.keys("objects", _obj(self._o), "particle_systems")

    def _make(self, name, i):
        return ParticleSystem(self._o, f"particle_systems{quote(name)}.")

    def _remove(self, name):
        K.list_remove("objects", _obj(self._o), "particle_systems", self._names().index(name))

    @property
    def active(self):
        n = self._names()
        return self._make(n[-1], 0) if n else None

    @property
    def active_index(self):
        return max(len(self) - 1, 0)

    @active_index.setter
    def active_index(self, i):
        pass


def add_particles(ob, name="ParticleSystem"):
    if ob.type != "MESH":
        raise RuntimeError(f"Error: \"{ob.name}\" is not a mesh object, it cannot have particles")
    name = unique(name or "ParticleSystem", K.keys("objects", ob._n, "particle_systems"))
    K.list_insert("objects", ob._n, "particle_systems", None, dict(name=name))
    return ParticleSystem(ob, f"particle_systems{quote(name)}.")


# ---------------------------------------------------------------- objects


def _bounds(o):
    b = K.bounds(_obj(o))
    return (b[:3], b[3:]) if b else ([0.0] * 3, [0.0] * 3)


def _dims_get(o):
    a, b = _bounds(o)
    s = K.get("objects", o._n, "scale")
    return [(y - x) * abs(k) for x, y, k in zip(a, b, s)]


def _dims_set(o, v):
    a, b = _bounds(o)
    s = K.get("objects", _obj(o), "scale")
    K.set("objects", o._n, "scale", [(d / (y - x) if s >= 0 else -d / (y - x)) if y - x > 1e-9 else s for d, x, y, s in zip(v, a, b, s)])


def _world_get(o):
    return rows(K.world(_obj(o)))


class _Dims:
    cls = _live(Vector, _dims_get, _dims_set)

    def __get__(self, o, t=None):
        return self if o is None else self.cls(o)

    def __set__(self, o, v):
        v = [float(x) for x in v]
        if len(v) != 3:
            raise ValueError("Object.dimensions needs 3 numbers")
        _dims_set(o, v)


class Hide(Flag):
    __slots__ = ()


class _HideViewport(Flag):
    """Genga has one switch where Blender has two, the eye (`hide_set`) and the monitor
    (`hide_viewport`): which of them a script used is kept beside it."""

    def __get__(self, o, cls=None):
        if o is None:
            return self
        g = _ghost.get(_key(o), {})
        return Flag.__get__(self, o, cls) and (g.get("monitor", False) or not g.get("eye", False))

    def __set__(self, o, v):
        g = _ghost.setdefault(_key(o), {})
        g["monitor"] = bool(v)
        Flag.__set__(self, o, v)
        if v:
            K.select(o._n, False)
        elif g.get("eye"):
            Flag.__set__(self, o, True)



class Object(ID):
    """bpy.types.Object"""

    __slots__ = ()
    type = Read()
    location = Vec()
    rotation_euler = EulerProp(base=Euler)
    rotation_quaternion = Vec(base=Quaternion, size=4)
    rotation_axis_angle = Array(size=4)
    scale = Vec()
    dimensions = _Dims()
    parent_bone = property(lambda s: s._get("parent_bone") or "")
    hide_viewport = _HideViewport()
    hide_render = Flag()
    hide_select = Flag()
    visible_camera = Flag()
    visible_diffuse = Flag()
    visible_glossy = Flag()
    visible_transmission = Flag()
    visible_shadow = Flag()
    is_shadow_catcher = Flag()
    is_holdout = Flag()
    color = Array(size=4)
    pass_index = Num()
    display_type = Enum()
    show_name = Flag()
    show_in_front = Flag()
    show_wire = Flag()
    empty_display_type = Enum(names={"IMAGE": "PLAIN_AXES"})
    empty_display_size = Num()
    matrix_world = Mat(_world_get, lambda o, m: K.set_world(_obj(o), flat(m)))
    matrix_basis = Mat(lambda o: rows(K.basis(_obj(o))), lambda o, m: K.set_basis(_obj(o), flat(m)))
    matrix_parent_inverse = Mat(lambda o: rows(K.parent_inverse(_obj(o))), lambda o, m: K.parent_inverse(_obj(o), flat(m)))
    is_evaluated = Const(False)
    is_instancer = property(lambda s: s.instance_collection is not None)

    def _props(self):
        return DocProps(self)

    # what it is made of
    @property
    def data(self):
        t = K.get("objects", _obj(self), "type")
        k = DATA.get(t)
        return by_name(k, K.get("objects", self._n, "data")) if k else None

    @data.setter
    def data(self, v):
        k = DATA.get(K.get("objects", _obj(self), "type"))
        if v is None or getattr(v, "_k", None) is None or k is None:
            raise TypeError(f"Object.data: \"{self._n}\" is a {self.type} object, its data cannot be {v!r}")
        if v._k != k and not {v._k, k} <= {"curves", "texts"}:
            raise TypeError(f"Object.data expected a {k} datablock for a {self.type} object, not {type(v).__name__}")
        K.set_data(self._n, v._k, v.name)

    @property
    def rotation_mode(self):
        return K.get("objects", _obj(self), "rotation_mode")

    @rotation_mode.setter
    def rotation_mode(self, v):
        # like Blender: the other representations take over the current rotation
        old = self.rotation_mode
        if v == old:
            return
        q = self.rotation_quaternion.copy() if old == "QUATERNION" else Quaternion(self.rotation_axis_angle[1:], self.rotation_axis_angle[0]) if old == "AXIS_ANGLE" else self.rotation_euler.to_quaternion()
        self._set("rotation_mode", v)
        if v == "QUATERNION":
            self.rotation_quaternion = q
        elif v == "AXIS_ANGLE":
            a, r = q.to_axis_angle()
            self.rotation_axis_angle = (r, *a)
        else:
            self.rotation_euler = q.to_euler(v)

    # family
    @property
    def parent(self):
        n = K.get("objects", _obj(self), "parent")
        return by_name("objects", n) if n else None

    @parent.setter
    def parent(self, p):
        if p is not None and not isinstance(p, Object):
            raise TypeError(f"bpy_struct: item.attr = val: Object.parent expected a Object type, not {type(p).__name__}")
        q = p
        while q is not None:
            if q is self:
                raise RuntimeError(f"Object.parent: \"{self.name}\" cannot be its own ancestor")
            q = q.parent
        self._set("parent", None if p is None else p.name)
        if p is None:
            self._set("parent_bone", None)

    @parent_bone.setter
    def parent_bone(self, v):
        self._set("parent_bone", v or None)

    @property
    def parent_type(self):
        return "BONE" if self._get("parent_bone") else _ghost.get(_key(self), {}).get("parent_type", "OBJECT")

    @parent_type.setter
    def parent_type(self, v):
        if v not in ("OBJECT", "ARMATURE", "LATTICE", "VERTEX", "VERTEX_3", "BONE"):
            raise enum_error("Object", "parent_type", v, ("OBJECT", "ARMATURE", "LATTICE", "VERTEX", "VERTEX_3", "BONE"))
        _ghost.setdefault(_key(self), {})["parent_type"] = v
        if v != "BONE":
            self._set("parent_bone", None)

    @property
    def children(self):
        return tuple(by_name("objects", n) for n in K.children(_obj(self)))

    @property
    def children_recursive(self):
        out = []
        for c in self.children:
            out.append(c)
            out.extend(c.children_recursive)
        return out

    @property
    def matrix_local(self):
        return _LocalMatrix(self)

    @matrix_local.setter
    def matrix_local(self, m):
        _local_set(self, rows(flat(m)))

    @property
    def bound_box(self):
        (x, y, z), (a, b, c) = _bounds(self)
        return tuple(Vector(v) for v in ((x, y, z), (x, y, c), (x, b, c), (x, b, z), (a, y, z), (a, y, c), (a, b, c), (a, b, z)))

    # selection and visibility
    def select_set(self, state, view_layer=None):
        K.select(_obj(self), bool(state))

    def select_get(self, view_layer=None):
        return K.selected(_obj(self))

    select = property(select_get, lambda s, v: s.select_set(v))

    def hide_set(self, state, view_layer=None):
        g = _ghost.setdefault(_key(self), {})
        g["eye"] = bool(state)
        self._set("hide_viewport", bool(state) or g.get("monitor", False))
        if state:
            K.select(self._n, False)

    def hide_get(self, view_layer=None):
        g = _ghost.get(_key(self), {})
        return bool(g.get("eye", self._get("hide_viewport") and not g.get("monitor")))

    def visible_get(self, view_layer=None, viewport=None):
        return not self._get("hide_viewport") and self._n not in unlinked and not any(c.hide_viewport for c in self.users_collection)

    def visible_in_viewport_get(self, viewport=None):
        return self.visible_get()

    def holdout_get(self, view_layer=None):
        return self.is_holdout

    def indirect_only_get(self, view_layer=None):
        return False

    def local_view_get(self, v):
        return True

    def local_view_set(self, v, s):
        pass

    # lists
    @property
    def modifiers(self):
        return ObjectModifiers(self)

    @property
    def constraints(self):
        return Constraints(self)

    @property
    def vertex_groups(self):
        return VertexGroups(self)

    @property
    def material_slots(self):
        return MaterialSlots(self)

    @property
    def particle_systems(self):
        return ParticleSystems(self)

    grease_pencil_modifiers = Const(())
    shader_effects = Const(())

    @property
    def active_material_index(self):
        n = len(MaterialSlots(self))
        return min(_ghost.get(_key(self), {}).get("slot", 0), max(n - 1, 0))

    @active_material_index.setter
    def active_material_index(self, i):
        _ghost.setdefault(_key(self), {})["slot"] = int(i)

    @property
    def active_material(self):
        s = MaterialSlots(self)
        return MaterialSlot(self, self.active_material_index).material if len(s) else None

    @active_material.setter
    def active_material(self, m):
        if m is not None and getattr(m, "_k", None) != "materials":
            raise TypeError(f"bpy_struct: item.attr = val: Object.active_material expected a Material type, not {type(m).__name__}")
        d = self.data
        if d is None or d._k not in ("meshes", "curves", "texts"):
            raise RuntimeError(f"\"{self.name}\" is a {self.type} object and cannot have a material")
        if not len(MaterialSlots(self)):
            if m is not None:
                d.materials.append(m)
        else:
            MaterialSlot(self, self.active_material_index).material = m

    @property
    def users_collection(self):
        n = K.collections_of(_obj(self))
        if n:
            return tuple(by_name("collections", x) for x in n)
        return () if self._n in unlinked else (master("Collection"),)

    @property
    def users_scene(self):
        return () if self._n in unlinked else (by_name("scene", "Scene"),)

    @property
    def instance_collection(self):
        n = self._get("instance_collection")
        return by_name("collections", n) if n else None

    @instance_collection.setter
    def instance_collection(self, c):
        self._set("instance_collection", c.name if c else None)

    @property
    def instance_type(self):
        return "COLLECTION" if self._get("instance_collection") else _ghost.get(_key(self), {}).get("instance_type", "NONE")

    @instance_type.setter
    def instance_type(self, v):
        if v in ("FACES", "VERTS"):
            note(f"instancing on {v.lower()} (Object.instance_type)", "use a SCATTER modifier")
        _ghost.setdefault(_key(self), {})["instance_type"] = v
        if v == "NONE":
            self._set("instance_collection", None)

    dupli_type = instance_type
    dupli_group = instance_collection

    # physics
    @property
    def rigid_body(self):
        return RigidBodyObject(self, "rigid_body.") if self._get("rigid_body") is not None else None

    rigid_body_constraint = Const(None)

    @property
    def field(self):
        return FieldSettings(self, "force_field.") if self._get("force_field") is not None else NoField(self)

    @property
    def collision(self):
        for m in ObjectModifiers(self):
            if m.type == "COLLISION":
                return m.settings
        return None

    soft_body = Const(None)

    # pose
    @property
    def pose(self):
        from ._datas import Pose

        return Pose(self, "pose.") if self.type == "ARMATURE" else None

    @property
    def mode(self):
        s = K.selection()
        return s["mode"] if s["active"] == _obj(self) else "OBJECT"

    # shape keys
    def copy(self):
        c = ID.copy(self)
        unlinked.add(c._n)
        if K.selected(self._n):
            _ghost.setdefault(_key(c), {})["picked"] = True
        return c

    def _linked(self):
        """It became part of the scene; a copy of a selected object is selected then."""
        unlinked.discard(self._n)
        if _ghost.get(_key(self), {}).pop("picked", False):
            K.select(self._n, True)

    def shape_key_add(self, name="Key", from_mix=True):
        d = self.data
        if d is None or d._k != "meshes":
            raise RuntimeError(f"Error: \"{self.name}\" is a {self.type} object; Genga has shape keys on meshes only")
        from ._meshes import ShapeKey

        old = K.layers(d._n, "key")
        n = K.layer_new(d._n, "key", name)
        if from_mix and old:
            base = K.mesh_read(d._n, "key:" + old[0])
            mix = base
            for k in old[1:]:
                v = ShapeKey(d, k, self)
                if v.value and not v.mute:
                    mix = [m + v.value * (x - b) for m, x, b in zip(mix, K.mesh_read(d._n, "key:" + k), base)]
            if mix is not base:
                K.mesh_write(d._n, "key:" + n, mix)
        k = ShapeKey(d, n, self)
        k.value = 1.0
        return k

    def shape_key_remove(self, key):
        K.layer_remove(self.data._n, "key", key.name)
        if key.name in K.keys("objects", self._n, "shape_keys"):
            K.map_set("objects", self._n, "shape_keys", key.name)

    def shape_key_clear(self):
        for n in K.layers(self.data._n, "key"):
            K.layer_remove(self.data._n, "key", n)
        K.set("objects", self._n, "shape_keys", {})

    @property
    def active_shape_key_index(self):
        n = len(K.layers(self.data._n, "key")) if self.type == "MESH" else 0
        return min(_ghost.get(_key(self), {}).get("key", 0), max(n - 1, 0))

    @active_shape_key_index.setter
    def active_shape_key_index(self, i):
        _ghost.setdefault(_key(self), {})["key"] = int(i)

    @property
    def active_shape_key(self):
        from ._meshes import ShapeKey

        n = K.layers(self.data._n, "key") if self.type == "MESH" else []
        return ShapeKey(self.data, n[self.active_shape_key_index], self) if n else None

    # evaluated geometry
    def evaluated_get(self, depsgraph=None):
        return Evaluated(self)

    def to_mesh(self, preserve_all_data_layers=False, depsgraph=None):
        from ._meshes import temp_mesh

        return temp_mesh(self, True if depsgraph else self.type != "MESH")

    def to_mesh_clear(self):
        from ._meshes import free_temp

        free_temp(self)

    def ray_cast(self, origin, direction, distance=1.70141e38, depsgraph=None):
        r = K.ray(_obj(self), Vector(origin)._v, Vector(direction)._v, min(distance, 1e30))
        return (True, Vector(r[0]), Vector(r[1]), r[2]) if r else (False, Vector(), Vector(), -1)

    def closest_point_on_mesh(self, origin, distance=1.84467e19, depsgraph=None):
        r = K.near(_obj(self), Vector(origin)._v, min(distance, 1e30))
        return (True, Vector(r[0]), Vector(r[1]), r[2]) if r else (False, Vector(), Vector(), -1)

    def convert_space(self, pose_bone=None, matrix=None, from_space="WORLD", to_space="WORLD"):
        m = Matrix(matrix) if matrix is not None else Matrix()
        base = {"WORLD": Matrix(), "LOCAL": self.matrix_world.copy() @ self.matrix_basis.inverted(), "LOCAL_WITH_PARENT": self.matrix_world.copy()}
        if pose_bone is not None:
            w = self.matrix_world.copy()
            base = {"WORLD": Matrix(), "POSE": w, "LOCAL_WITH_PARENT": w @ pose_bone.matrix, "LOCAL": w @ pose_bone.matrix @ pose_bone.matrix_basis.inverted()}
        return base[to_space].inverted() @ base[from_space] @ m

    def camera_fit_coords(self, depsgraph, coordinates):
        raise unsupported("Object.camera_fit_coords", "Use genga.ops.camera.frame(objects=...).")

    def calc_matrix_camera(self, depsgraph=None, x=1, y=1, scale_x=1.0, scale_y=1.0):
        return self.data._projection(x * scale_x, y * scale_y)

    def update_from_editmode(self):
        """Edits made in edit mode so far become visible in `object.data`."""
        import bmesh

        bm = bmesh._edit.get(self.data) if self.type == "MESH" else None
        if bm is not None and bm._dirty:
            bm._write(self.data._n)
        return bm is not None

    def cache_release(self):
        pass

    def is_deform_modified(self, scene, settings):
        return any(m.type in ("ARMATURE", "CLOTH", "WAVE", "DISPLACE") for m in self.modifiers)

    def is_modified(self, scene, settings):
        return len(self.modifiers) > 0

    def find_armature(self):
        for m in self.modifiers:
            if m.type == "ARMATURE":
                return m.object
        return None

    def crazyspace_eval(self, *a):
        pass


def _local_get(o):
    # Blender: parent inverse * basis
    return (Matrix(rows(K.parent_inverse(_obj(o)))) @ Matrix(rows(K.basis(o._n))))._m


def _local_set(o, m):
    K.set_basis(_obj(o), flat(Matrix(rows(K.parent_inverse(o._n))).inverted_safe() @ Matrix(m)))


_LocalMatrix = _live(Matrix, _local_get, _local_set)
ghosts(Object, "Object")
register("objects", Object)


class NoField:
    """`ob.field` of an object without a force field; setting a type makes one."""

    __slots__ = ("_ob",)
    strength = 1.0

    def __init__(self, ob):
        self._ob = ob

    @property
    def type(self):
        return "NONE"

    @type.setter
    def type(self, v):
        if v != "NONE":
            K.set("objects", self._ob._n, "force_field", dict(type=v))


class Evaluated:
    """An object as the renderer sees it: the same, with the geometry after modifiers."""

    __slots__ = ("original",)
    is_evaluated = True

    def __init__(self, ob):
        self.original = ob

    def __getattr__(self, n):
        if n in ("_id", "_n", "_k", "_p"):
            return getattr(self.original, n)
        return getattr(self.original, n)

    @property
    def data(self):
        from ._meshes import temp_mesh

        o = self.original
        return temp_mesh(o, True) if o.type == "MESH" else o.data

    def to_mesh(self, preserve_all_data_layers=False, depsgraph=None):
        from ._meshes import temp_mesh

        return temp_mesh(self.original, True)

    def to_mesh_clear(self):
        self.original.to_mesh_clear()

    def evaluated_get(self, depsgraph=None):
        return self

    def __eq__(self, o):
        return isinstance(o, Evaluated) and o.original is self.original

    def __hash__(self):
        return hash(self.original)


# ---------------------------------------------------------------- collections


class CollectionObjects(bpy_prop_collection):
    """`collection.objects`"""

    __slots__ = ()

    def _names(self):
        return K.get("collections", self._o.name, "objects")

    def _make(self, name, i):
        return by_name("objects", name)

    def link(self, ob):
        if not isinstance(ob, Object):
            raise TypeError(f"CollectionObjects.link(): error with argument 1, \"object\" -  Function.object expected a Object type, not {type(ob).__name__}")
        if ob._n is None:
            raise gone(ob)
        if not K.link(self._o.name, ob._n):
            raise RuntimeError(f"Error: Object '{ob._n}' already in collection '{self._o.name}'")
        if in_scene(self._o._n):
            ob._linked()

    def unlink(self, ob):
        n = _obj(ob)
        if not K.unlink(self._o.name, n):
            raise RuntimeError(f"Error: Object '{n}' not in collection '{self._o.name}'")
        if not K.collections_of(n):
            unlinked.add(n)


def in_scene(name):
    return "\0" + name not in unlinked


class CollectionChildren(bpy_prop_collection):
    __slots__ = ()

    def _names(self):
        return K.get("collections", self._o.name, "children")

    def _make(self, name, i):
        return by_name("collections", name)

    def link(self, c):
        if not isinstance(c, Collection):
            raise TypeError(f"CollectionChildren.link(): expected a Collection, not {type(c).__name__}")
        n = self._names()
        if c.name in n:
            raise RuntimeError(f"Error: Collection '{c.name}' already in collection '{self._o.name}'")
        K.set("collections", self._o.name, "children", n + [c.name])
        if in_scene(self._o._n):
            show(c)

    def unlink(self, c):
        n = self._names()
        if c.name not in n:
            raise RuntimeError(f"Error: Collection '{c.name}' not in collection '{self._o.name}'")
        n.remove(c.name)
        K.set("collections", self._o.name, "children", n)
        unlinked.add("\0" + c.name)


def show(c):
    """A collection became part of the scene, with everything in it."""
    unlinked.discard("\0" + c.name)
    unlinked.difference_update(K.get("collections", c.name, "objects"))
    for x in K.get("collections", c.name, "children"):
        show(by_name("collections", x))


class _HideCollection(Flag):
    def __set__(self, o, v):
        Flag.__set__(self, o, v)
        if v:
            for ob in o.all_objects:
                K.select(ob._n, False)


class Collection(ID):
    """bpy.types.Collection"""

    __slots__ = ()
    hide_viewport = _HideCollection()
    hide_render = Flag()

    @property
    def objects(self):
        return CollectionObjects(self)

    @property
    def children(self):
        return CollectionChildren(self)

    @property
    def children_recursive(self):
        out = []
        for c in self.children:
            out.append(c)
            out.extend(c.children_recursive)
        return out

    @property
    def all_objects(self):
        return Names(lambda: list(dict.fromkeys([n for c in [self, *self.children_recursive] for n in c.objects._names()])))

    @property
    def users_dupli_group(self):
        return tuple(o for o in (by_name("objects", n) for n in K.names("objects")) if o.instance_collection is self)

    @property
    def users_scene(self):
        return ()


ghosts(Collection, "Collection")
register("collections", Collection)


class Names(bpy_prop_collection):
    """Objects by a function that lists their names."""

    __slots__ = ("f",)

    def __init__(self, f):
        self._o = None
        self.f = f

    def _names(self):
        return self.f()

    def _make(self, name, i):
        return by_name("objects", name)


def loose():
    """Objects that are in the scene but in no collection."""
    inside = {n for c in K.names("collections") for n in K.get("collections", c, "objects")}
    return [n for n in K.names("objects") if n not in inside and n not in unlinked]


def visible_names():
    return [n for n in K.names("objects") if n not in unlinked] if unlinked else K.names("objects")


class MasterObjects(bpy_prop_collection):
    __slots__ = ()

    def _names(self):
        return loose()

    def _make(self, name, i):
        return by_name("objects", name)

    def link(self, ob):
        if not isinstance(ob, Object):
            raise TypeError(f"CollectionObjects.link(): error with argument 1, \"object\" -  Function.object expected a Object type, not {type(ob).__name__}")
        n = _obj(ob)
        if n not in unlinked and not K.collections_of(n):
            raise RuntimeError(f"Error: Object '{n}' already in collection '{self._o.name}'")
        ob._linked()

    def unlink(self, ob):
        n = _obj(ob)
        if n in unlinked:
            raise RuntimeError(f"Error: Object '{n}' not in collection '{self._o.name}'")
        if not K.collections_of(n):
            unlinked.add(n)


class MasterChildren(bpy_prop_collection):
    __slots__ = ()

    def _names(self):
        inside = {n for c in K.names("collections") for n in K.get("collections", c, "children")}
        return [c for c in K.names("collections") if c not in inside and in_scene(c)]

    def _make(self, name, i):
        return by_name("collections", name)

    def link(self, c):
        if not isinstance(c, (Collection, Master)):
            raise TypeError(f"CollectionChildren.link(): expected a Collection, not {type(c).__name__}")
        if isinstance(c, Master):
            return
        if c.name in self._names():
            raise RuntimeError(f"Error: Collection '{c.name}' already in collection '{self._o.name}'")
        show(c)

    def unlink(self, c):
        if isinstance(c, Master):
            return
        if c.name not in self._names():
            raise RuntimeError(f"Error: Collection '{c.name}' not in collection '{self._o.name}'")
        unlinked.add("\0" + c.name)


class Master:
    """The scene's own collection. Genga has none, objects can be in no collection at all; those are
    its objects. Blender's start-up file also has one called "Collection", which is the same here."""

    _k = "collections"
    hide_viewport = False
    hide_render = False
    hide_select = False
    color_tag = "NONE"
    users = 1

    def __init__(self, name):
        self.__dict__["_n"] = name
        self.__dict__["objects"] = MasterObjects(self)
        self.__dict__["children"] = MasterChildren(self)

    @property
    def name(self):
        return self._n

    @name.setter
    def name(self, v):
        pass

    @property
    def all_objects(self):
        return Names(visible_names)

    @property
    def children_recursive(self):
        out = []
        for c in self.children:
            out.append(c)
            out.extend(c.children_recursive)
        return out

    def __eq__(self, o):
        return isinstance(o, Master)

    def __hash__(self):
        return 1

    def __repr__(self):
        return f"bpy.data.collections[{self._n!r}]" if self._n == "Collection" else "bpy.data.scenes['Scene'].collection"


_masters = {}


def master(name="Scene Collection"):
    if name not in _masters:
        _masters[name] = Master(name)
    return _masters[name]


class Collections(IDs):
    """`bpy.data.collections`; "Collection" is there even when the document has none."""

    __slots__ = ()

    def _virtual(self):
        return not K.has("collections", "Collection")

    def _names(self):
        n = IDs._names(self)
        return sorted(n + ["Collection"], key=str.lower) if self._virtual() else n

    def __len__(self):
        return len(self._names())

    def _make(self, name, i):
        return master("Collection") if name == "Collection" and self._virtual() else by_name("collections", name)

    def __contains__(self, k):
        return k == "Collection" or isinstance(k, Master) or IDs.__contains__(self, k)

    def __getitem__(self, k):
        if k == "Collection" and self._virtual():
            return master("Collection")
        return IDs.__getitem__(self, k)

    def new(self, name):
        c = self._new("collections", name)
        unlinked.add("\0" + c._n)
        return c

    def remove(self, c, do_unlink=True, **k):
        if isinstance(c, Master):
            return
        # its objects stay, but are in no collection: gone from the scene, like in Blender
        obs = K.get("collections", c.name, "objects")
        kids = K.get("collections", c.name, "children")
        IDs.remove(self, c)
        unlinked.discard("\0" + c._n if c._n else "")
        for o in obs:
            if not K.collections_of(o):
                unlinked.add(o)
        for x in kids:
            unlinked.add("\0" + x)


class Objects(IDs):
    __slots__ = ()

    def new(self, name, object_data):
        if object_data is None:
            v = dict(type="EMPTY")
        else:
            k = getattr(object_data, "_k", None)
            if k not in KIND_TYPE:
                raise TypeError(f"BlendDataObjects.new(): error with argument 2, \"object_data\" -  Function.object_data expected a ID type, not {type(object_data).__name__}")
            v = dict(type=KIND_TYPE[k], data=object_data.name)
        o = self._new("objects", name, v)
        unlinked.add(o._n)
        return o
