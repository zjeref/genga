"""bpy.props: properties that scripts add to operators, property groups and datablocks."""

from mathutils import Color, Euler, Matrix, Quaternion, Vector, _live

from ._rna import ID, _key, _props, bpy_struct, closest


def _store(o):
    """Where the values of an object live: in the document for datablocks, else in the object."""
    if isinstance(o, ID):
        return o._props()
    if isinstance(o, bpy_struct):
        return _props.setdefault(_key(o), {})
    return o.__dict__.setdefault("_values", {})


class Registered:
    """The descriptor behind a property on a class."""

    def __init__(self, d, name):
        self.d = d
        self.name = name

    def __get__(self, o, t=None):
        if o is None:
            return self.d
        d = self.d
        if d.k.get("get"):
            return d.k["get"](o)
        return d.read(o, self.name)

    def __set__(self, o, v):
        d = self.d
        if d.k.get("set"):
            d.k["set"](o, d.check(v, type(o).__name__, self.name, o))
        elif d.k.get("get"):
            raise AttributeError(f'bpy_struct: attribute "{self.name}" from "{type(o).__name__}" is read-only')
        else:
            d.write(o, self.name, d.check(v, type(o).__name__, self.name, o))
        u = d.k.get("update")
        if u:
            from ._scene import context

            u(o, context)

    def __delete__(self, o):
        _store(o).pop(self.name, None)


class Deferred:
    """What bpy.props.FloatProperty(...) returns."""

    default = None

    def __init__(self, function, k):
        self.function = function
        self.keywords = self.k = k
        if k.get("default") is not None:
            self.default = k["default"]
        elif self.what in ("BoolVector", "IntVector", "FloatVector"):
            self.default = (type(self).default,) * k["size"] if isinstance(k["size"], int) else type(self).default

    what = ""

    def _make_property(self, name):
        return Registered(self, name)

    def read(self, o, name):
        return _store(o).get(name, self.default)

    def write(self, o, name, v):
        _store(o)[name] = v

    def fail(self, cls, name, want, v):
        return TypeError(f"bpy_struct: item.attr = val: {cls}.{name} expected {want}, not {type(v).__name__}")

    def __repr__(self):
        return f"<_PropertyDeferred, <built-in function {self.function}>, {self.k}>"


class _Bool(Deferred):
    default = False

    def check(self, v, cls, name, o=None):
        if not isinstance(v, (bool, int)):
            raise self.fail(cls, name, "True/False or 0/1", v)
        return bool(v)

    def read(self, o, name):
        return bool(_store(o).get(name, self.default))


class _Int(Deferred):
    default = 0

    def check(self, v, cls, name, o=None):
        if not hasattr(v, "__index__"):
            raise self.fail(cls, name, "an int type", v)
        return int(min(max(v.__index__(), self.k["min"]), self.k["max"]))


class _Float(Deferred):
    default = 0.0

    def check(self, v, cls, name, o=None):
        if isinstance(v, str) or not hasattr(v, "__float__") and not hasattr(v, "__index__"):
            raise self.fail(cls, name, "a float type", v)
        return min(max(float(v), self.k["min"]), self.k["max"])


class _String(Deferred):
    default = ""

    def check(self, v, cls, name, o=None):
        if not isinstance(v, str):
            raise self.fail(cls, name, "a string type", v)
        n = self.k.get("maxlen", 0)
        return v[: n - 1] if n else v


def _enum_items(d, o):
    i = d.k["items"]
    if callable(i):
        from ._scene import context

        i = i(o, context)
    return [x[0] for x in i if x]


class _Enum(Deferred):
    def __init__(self, function, k):
        Deferred.__init__(self, function, k)
        if self.default is None and not callable(k["items"]):
            n = _enum_items(self, None)
            self.default = set() if "ENUM_FLAG" in k["options"] else n[0] if n else ""
        elif isinstance(self.default, int) and not callable(k["items"]):
            self.default = _enum_items(self, None)[self.default]

    def read(self, o, name):
        v = _store(o).get(name, self.default)
        if v is None:
            n = _enum_items(self, o)
            v = n[0] if n else ""
        return set(v) if "ENUM_FLAG" in self.k["options"] else v

    def write(self, o, name, v):
        _store(o)[name] = sorted(v) if isinstance(v, (set, frozenset)) else v

    def check(self, v, cls, name, o=None):
        names = _enum_items(self, o)
        for x in v if isinstance(v, (set, frozenset)) else (v,):
            if x not in names:
                c = closest(str(x), names)
                raise TypeError(f'bpy_struct: item.attr = val: enum "{x}" not found in {tuple(names)!r}' + (f"; did you mean {c!r}?" if c else ""))
        return v


BASES = {"COLOR": (Color, 3), "COLOR_GAMMA": (Color, 3), "EULER": (Euler, 3), "QUATERNION": (Quaternion, 4), "TRANSLATION": (Vector, 3), "XYZ": (Vector, 3), "DIRECTION": (Vector, 3), "VELOCITY": (Vector, 3),
         "ACCELERATION": (Vector, 3), "COORDINATES": (Vector, 3)}


class _Vector(Deferred):
    one = None
    default = 0.0

    def __init__(self, function, k):
        Deferred.__init__(self, function, k)
        self.size = k["size"]
        n = self.size if isinstance(self.size, int) else self.size[0] * self.size[1]
        self.n = n
        if len(self.flat(self.default)) != n:
            raise TypeError(f"{function}(...): 'default' has {len(self.flat(self.default))} values, size={self.size} needs {n}")
        b = BASES.get(k.get("subtype"))
        self.base = _live(b[0], self.raw, self.put) if b and b[1] == n else None

    def flat(self, v):
        v = list(v)
        return [x for r in v for x in r] if v and hasattr(v[0], "__iter__") else v

    def raw(self, ref):
        o, name = ref
        return list(_store(o).get(name, self.flat(self.default)))

    def put(self, ref, v):
        setattr(ref[0], ref[1], list(v))

    def read(self, o, name):
        if self.base is not None:
            return self.base((o, name))
        v = self.raw((o, name))
        if self.k.get("subtype") == "MATRIX":
            m = int(self.n**0.5)
            return Matrix([v[i * m : i * m + m] for i in range(m)])
        return _List(self, o, name, v)

    def check(self, v, cls, name, o=None):
        try:
            l = self.flat(v)
        except TypeError:
            raise self.fail(cls, name, f"a sequence of {self.n} values", v) from None
        if len(l) != self.n:
            raise ValueError(f"bpy_struct: item.attr = val: sequences of dimension 0 should contain {self.n} items, not {len(l)}")
        return [self.one(x) for x in l]


class _List(list):
    def __init__(self, d, o, name, v):
        list.__init__(self, v)
        self._w = (o, name)

    def __setitem__(self, i, v):
        list.__setitem__(self, i, v)
        setattr(self._w[0], self._w[1], list(self))


class _FloatVector(_Vector):
    what = "FloatVector"
    one = float


class _IntVector(_Vector):
    what = "IntVector"
    default = 0
    one = int


class _BoolVector(_Vector):
    what = "BoolVector"
    default = False
    one = bool


_objects = {}  # (owner, name) -> property groups and pointers, which stay in Python


def _place(o, name):
    if isinstance(o, bpy_struct):
        return _objects, (_key(o), name)
    return o.__dict__.setdefault("_groups", {}), name


class _Pointer(Deferred):
    def group(self):
        from .types import PropertyGroup

        t = self.k["type"]
        return isinstance(t, type) and issubclass(t, PropertyGroup)

    def read(self, o, name):
        d, key = _place(o, name)
        v = d.get(key)
        if v is None and self.group():
            v = d[key] = self.k["type"]._new(o)
        if v is not None and isinstance(v, ID) and v._n is None:
            v = d[key] = None
        return v

    def write(self, o, name, v):
        d, key = _place(o, name)
        d[key] = v

    def check(self, v, cls, name, o=None):
        if self.group():
            raise AttributeError(f'bpy_struct: attribute "{name}" from "{cls}" is read-only (set the values inside it)')
        t = self.k["type"]
        if v is not None and not isinstance(v, t):
            raise self.fail(cls, name, f"a {getattr(t, '__name__', t)} type", v)
        p = self.k.get("poll")
        if v is not None and p and not p(o, v):
            raise ValueError(f"bpy_struct: item.attr = val: {cls}.{name}: the poll function refused {v!r}")
        return v


class GroupList(list):
    """The items of a CollectionProperty"""

    def __init__(self, type, owner):
        list.__init__(self)
        self._type = type
        self._owner = owner

    def add(self):
        g = self._type._new(self._owner)
        list.append(self, g)
        return g

    def remove(self, i):
        if not isinstance(i, int):
            raise TypeError(f"CollectionProperty.remove(index): expected an int, not {type(i).__name__}")
        if 0 <= i < len(self):
            del self[i]

    def move(self, a, b):
        self.insert(b, self.pop(a))

    def __getitem__(self, k):
        if isinstance(k, str):
            for g in self:
                if g.name == k:
                    return g
            raise KeyError(f'bpy_prop_collection[key]: key "{k}" not found')
        return list.__getitem__(self, k)

    def __contains__(self, k):
        return any(g.name == k for g in self) if isinstance(k, str) else list.__contains__(self, k)

    def get(self, k, default=None):
        return self[k] if k in self else default

    def find(self, k):
        return next((i for i, g in enumerate(self) if g.name == k), -1)

    def keys(self):
        return [g.name for g in self]

    def values(self):
        return list(self)

    def items(self):
        return [(g.name, g) for g in self]


class _Collection(Deferred):
    def read(self, o, name):
        d, key = _place(o, name)
        if key not in d:
            d[key] = GroupList(self.k["type"], o)
        return d[key]

    def write(self, o, name, v):
        l = self.read(o, name)
        l.clear()
        for x in v:
            g = l.add()
            for a, b in (x.items() if hasattr(x, "items") else ()):
                setattr(g, a, b)

    def check(self, v, cls, name, o=None):
        return v


COMMON = dict(name="", description="", translation_context="*", options={"ANIMATABLE"}, override=set(), tags=set(), update=None, get=None, set=None, get_transform=None, set_transform=None, default=None)
LIMITS = dict(min=-1e30, max=1e30, soft_min=-1e30, soft_max=1e30, step=3)


def _maker(function, cls, **more):
    known = {**COMMON, **more}
    needed = [k for k, v in more.items() if v is ...]

    def make(*args, **k):
        if args:
            raise TypeError(f"{function}(): takes keyword arguments only, like {function}(name=\"Size\", default=...)")
        for x in k:
            if x not in known:
                c = closest(x, known)
                raise TypeError(f"'{x}' is an invalid keyword argument for {function}()" + (f"; did you mean '{c}'?" if c else ""))
        for x in needed:
            if x not in k:
                raise TypeError(f"{function}() missing required argument '{x}'")
        return cls(function, {**known, **k})

    make.__name__ = make.__qualname__ = function
    return make


SUB = dict(subtype="NONE")
BoolProperty = _maker("BoolProperty", _Bool, **SUB)
IntProperty = _maker("IntProperty", _Int, **SUB, **dict(LIMITS, min=-(2**31), max=2**31 - 1, step=1))
FloatProperty = _maker("FloatProperty", _Float, **SUB, **LIMITS, precision=2, unit="NONE")
StringProperty = _maker("StringProperty", _String, **SUB, maxlen=0, search=None, search_options=set())
EnumProperty = _maker("EnumProperty", _Enum, items=...)
BoolVectorProperty = _maker("BoolVectorProperty", _BoolVector, **SUB, size=3)
IntVectorProperty = _maker("IntVectorProperty", _IntVector, **SUB, **LIMITS, size=3)
FloatVectorProperty = _maker("FloatVectorProperty", _FloatVector, **SUB, **LIMITS, size=3, precision=2, unit="NONE")
PointerProperty = _maker("PointerProperty", _Pointer, type=..., poll=None)
CollectionProperty = _maker("CollectionProperty", _Collection, type=...)


def RemoveProperty(cls, attr):
    type.__delattr__(cls, attr)


def declared(cls):
    """name -> property, from the annotations of a class and its bases."""
    out = {}
    for c in reversed(cls.__mro__):
        if c is object or c.__dict__.get("_own"):
            continue
        for src in (c.__dict__, getattr(c, "__annotations__", None) or {}):
            for n, v in list(src.items()):
                if isinstance(v, Registered):
                    v = v.d
                if isinstance(v, Deferred):
                    out[n] = v
    return out


def install(cls):
    for n, d in declared(cls).items():
        type.__setattr__(cls, n, Registered(d, n))


def apply(o, cls, k, prefix=""):
    """Give a new operator the values it was called with."""
    p = declared(cls)
    for n, v in k.items():
        if n not in p:
            c = closest(n, p)
            raise TypeError(f'{prefix}keyword "{n}" unrecognized' + (f"; did you mean {c!r}?" if c else f"; {cls.bl_idname} has: {', '.join(p) or 'no properties'}"))
        d, name = p[n], n
        if isinstance(d, _Collection):
            d.write(o, name, v)
        else:
            d.write(o, name, d.check(v, cls.__name__, name, o))
