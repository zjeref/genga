"""bpy.types: the classes behind bpy.data, and the ones scripts derive from."""

from . import _anim, _datas, _meshes, _nodes, _objects, _rna, _scene
from ._rna import ID, bpy_prop_collection, bpy_struct, closest
from ._typenames import NAMES as _names

_known = set(_names.split())


def _collect():
    g = globals()
    for m in (_rna, _objects, _meshes, _datas, _nodes, _anim, _scene):
        for n, c in list(vars(m).items()):
            if isinstance(c, type) and n in _known:
                g[n] = c
    for c in list(_objects.MODIFIER_CLASSES.values()) + list(_objects.CONSTRAINT_CLASSES.values()):
        g.setdefault(c.__name__, c)


_collect()
bpy_prop_array = _rna.Arr
BlendDataObjects = _objects.Objects
Text = _scene.TextBlock
SunLight = PointLight = SpotLight = AreaLight = Light = _datas.Light
FreestyleSettings = _scene.Nil


class _Registerable(type):
    def __setattr__(cls, name, v):
        make = getattr(v, "_make_property", None)
        type.__setattr__(cls, name, make(name) if make else v)


class _RnaInfo:
    def __init__(self, cls):
        self.identifier = getattr(cls, "bl_idname", cls.__name__)
        self.name = getattr(cls, "bl_label", cls.__name__)
        self.description = getattr(cls, "bl_description", "") or (cls.__doc__ or "")
        from .props import declared

        self.properties = declared(cls)


class _Base(metaclass=_Registerable):
    _own = True
    bl_options = set()
    bl_description = ""

    @classmethod
    def poll(cls, context):
        return True

    @classmethod
    def is_registered(cls):
        from .utils import _registered

        return cls in _registered


class PropertyGroup(_Base):
    """A set of properties; use it with PointerProperty or CollectionProperty."""

    _own = True
    name = ""

    @classmethod
    def _new(cls, owner):
        from .props import declared, install
        from .utils import _registered

        if cls not in _registered:
            raise TypeError(f"{cls.__name__} is not registered: bpy.utils.register_class({cls.__name__}) must come before it is used as a property")
        g = cls.__new__(cls)
        g.id_data = getattr(owner, "id_data", owner)
        return g

    def keys(self):
        return self.__dict__.get("_values", {}).keys()

    def values(self):
        return self.__dict__.get("_values", {}).values()

    def items(self):
        return self.__dict__.get("_values", {}).items()

    def get(self, k, default=None):
        return self.__dict__.get("_values", {}).get(k, default)

    def __getitem__(self, k):
        return self.__dict__.get("_values", {})[k]

    def __setitem__(self, k, v):
        self.__dict__.setdefault("_values", {})[k] = v

    def __contains__(self, k):
        return k in self.__dict__.get("_values", {})

    def property_unset(self, k):
        self.__dict__.get("_values", {}).pop(k, None)

    def is_property_set(self, k):
        return k in self.__dict__.get("_values", {})


class Operator(_Base):
    """Derive from this, register it, and it is in bpy.ops."""

    _own = True

    def report(self, type, message):
        t = set(type)
        ok = {"DEBUG", "INFO", "OPERATOR", "PROPERTY", "WARNING", "ERROR", "ERROR_INVALID_INPUT", "ERROR_INVALID_CONTEXT", "ERROR_OUT_OF_MEMORY"}
        if not t <= ok:
            raise TypeError(f"Operator.report(type, message): type is a set like {{'INFO'}}, {{'WARNING'}} or {{'ERROR'}}, not {type!r}")
        self.__dict__.setdefault("_reports", []).append((t, str(message)))
        if not any(x.startswith("ERROR") for x in t):
            print(f"{next(iter(t)).title()}: {message}")

    def is_repeat(self):
        return False

    @classmethod
    def poll_message_set(cls, message, *args):
        cls._poll_message = message

    @property
    def properties(self):
        return self

    @property
    def layout(self):
        return _scene.Nil("layout")

    def as_keywords(self, ignore=()):
        from .props import declared

        return {n: getattr(self, n) for n in declared(type(self)) if n not in ignore}

    def is_property_set(self, n):
        return n in self.__dict__.get("_values", {})


class Macro(_Base):
    _own = True

    @classmethod
    def define(cls, name):
        cls.__dict__.get("_steps") or type.__setattr__(cls, "_steps", [])
        cls._steps.append(name)
        return _scene.Nil("macro")

    def execute(self, context):
        from . import ops

        for n in self._steps:
            a, b = n.split("_OT_")
            getattr(getattr(ops, a.lower()), b)()
        return {"FINISHED"}


class Panel(_Base):
    """Accepted; Genga's window has its own panels."""

    _own = True


class Menu(_Base):
    _own = True


class Header(_Base):
    _own = True


class UIList(_Base):
    _own = True


class AddonPreferences(_Base):
    _own = True


class KeyingSetInfo(_Base):
    _own = True


class RenderEngine(_Base):
    _own = True


class NodeTree(_nodes.NodeTree):
    __slots__ = ()


class Gizmo(_Base):
    _own = True


class GizmoGroup(_Base):
    _own = True


class WorkSpaceTool(_Base):
    _own = True


class FileHandler(_Base):
    _own = True


class AssetShelf(_Base):
    _own = True


REGISTERABLE = (PropertyGroup, Operator, Macro, Panel, Menu, Header, UIList, AddonPreferences, KeyingSetInfo, RenderEngine, Gizmo, GizmoGroup, WorkSpaceTool, FileHandler, AssetShelf)
for _c in REGISTERABLE:
    pass


class _Drawn(type):
    """VIEW3D_MT_mesh_add and the like: `append(function)` is accepted."""

    def append(cls, f):
        _rna.note("menu entries and panels", "the window of Genga has its own; operators work with bpy.ops")

    prepend = append

    def remove(cls, f):
        pass


def __getattr__(n):
    if n.startswith("__"):
        raise AttributeError(n)
    from .utils import _registered

    for c in _registered:
        if getattr(c, "bl_idname", c.__name__) == n or c.__name__ == n:
            return c
    if any(x in n for x in ("_MT_", "_PT_", "_HT_", "_UL_")):
        c = globals()[n] = _Drawn(n, (), {})
        return c
    if "_OT_" in n:
        from .ops import Operator as Op

        a, b = n.split("_OT_")
        return type(n, (Operator,), {"bl_idname": f"{a.lower()}.{b}"})
    if n in _known or n.startswith(("ShaderNode", "GeometryNode", "FunctionNode", "CompositorNode", "NodeSocket")):
        c = globals()[n] = type(n, (bpy_struct,), {"__slots__": (), "__doc__": f"{n}: Genga has nothing of this type"})
        return c
    c = closest(n, _known)
    raise AttributeError(f"module 'bpy.types' has no attribute '{n}'" + (f"; did you mean '{c}'?" if c else ""))


def __dir__():
    return sorted(_known)
