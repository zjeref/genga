"""The machinery behind every bpy object: thin proxies that read and write the document through
property paths. Nothing is cached, so nothing goes stale."""

import _genga as K
from mathutils import Color, Euler, Matrix, Quaternion, Vector, _live

from ._ghosts import GHOSTS

_ids = {}  # (kind, name) -> proxy; one proxy per datablock
_classes = {}  # kind -> class
_notes = {}  # what a script used that has no effect in Genga
unlinked = set()  # objects and collections that are in no scene yet


def note(what, instead=""):
    """Remember that something was accepted without effect; told once, at the end of the run."""
    _notes.setdefault(what, instead)


def unsupported(what, instead):
    return RuntimeError(f"Genga has no {what}. {instead}")


# ---------------------------------------------------------------- errors


def _variants(msg):
    import re

    m = re.search(r"unknown variant `(.*?)`, expected (?:one of )?(.*)", msg)
    if not m:
        return None
    return m.group(1), re.findall(r"`(.*?)`", m.group(2))


def closest(name, names):
    """The likely intended spelling."""
    import difflib

    names = [n for n in names if isinstance(n, str)]
    low = {n.lower(): n for n in names}
    if name.lower() in low:
        return low[name.lower()]
    m = difflib.get_close_matches(name.lower(), list(low), 1, 0.6)
    return low[m[0]] if m else None


def hint(name, names):
    c = closest(str(name), names)
    return f"; did you mean {c!r}?" if c and c != name else ""


def enum_error(cls, attr, value, names):
    names = list(names)
    return TypeError(f'bpy_struct: item.attr = val: enum "{value}" not found in {tuple(names)!r} for {cls}.{attr}{hint(value, names)}')


def fail(o, attr, v, e):
    """Turn an error of the document into the one Blender would raise."""
    i = o._id
    if i._n is None or not K.has(i._k, i._n):
        return gone(i)
    msg = str(e)
    cls = type(o).__name__
    en = _variants(msg)
    if en:
        return enum_error(cls, attr, en[0], en[1])
    if "invalid type" in msg or "expected" in msg and "numbers" not in msg:
        want = msg.rsplit("expected ", 1)[-1].replace("f32", "a number").replace("f64", "a number").replace("a string", "text").replace("a boolean", "True or False")
        return TypeError(f"{cls}.{attr} expected {want}, not {type(v).__name__} ({v!r:.60})")
    if "numbers" in msg:
        return ValueError(f"{cls}.{attr}: {msg}")
    return RuntimeError(f"{cls}.{attr}: {msg}")


def gone(i):
    return ReferenceError(f"StructRNA of type {type(i).__name__} has been removed (the script still holds it, but it was deleted or replaced)")


# ---------------------------------------------------------------- base classes


class _Meta(type):
    """Lets scripts add properties to classes: `bpy.types.Object.my_prop = bpy.props.IntProperty()`."""

    def __setattr__(cls, name, v):
        make = getattr(v, "_make_property", None)
        type.__setattr__(cls, name, make(name) if make else v)

    def __delattr__(cls, name):
        type.__delattr__(cls, name)


class bpy_struct(metaclass=_Meta):
    """`_id` is the datablock this belongs to (itself for datablocks), `_p` the path inside it."""

    __slots__ = ("_id", "_p", "__weakref__")
    _rna = None

    def __init__(self, id, path=""):
        self._id = id
        self._p = path

    def __eq__(self, o):
        return self is o or (type(self) is type(o) and self._id is o._id and self._p == o._p)

    def __ne__(self, o):
        return not self == o

    def __hash__(self):
        return hash((id(self._id), self._p))

    def __repr__(self):
        return f"{self._id!r}.{self._p.rstrip('.')}"

    def _get(self, path):
        i = self._id
        try:
            return K.get(i._k, i._n, self._p + path)
        except RuntimeError as e:
            raise fail(self, path, None, e) from None

    def _set(self, path, v, attr=None):
        i = self._id
        try:
            K.set(i._k, i._n, self._p + path, v)
        except (RuntimeError, ValueError, TypeError) as e:
            raise fail(self, attr or path, v, e) from None

    # common RNA functions
    @property
    def id_data(self):
        return self._id

    @property
    def rna_type(self):
        return type(self).bl_rna

    def as_pointer(self):
        return id(self._id) ^ hash(self._p)

    def path_from_id(self, property=""):
        p = _to_blender(self._id, self._p + property)
        return p.rstrip(".") if property == "" else p

    def path_resolve(self, path, coerce=True):
        """Follow a data path like `pose.bones["Arm"].location`."""
        o = self
        for kind, x in _segments(path):
            o = getattr(o, x) if kind == "." else o[x]
        return o

    def bl_rna_get_subclass(self, *a):
        return None

    def keys(self):
        # what bpy.props registered on the type is an attribute, not a custom property
        c = type(self)
        return [k for k in self._props() if not hasattr(getattr(c, k, None), "_make_property")]

    def values(self):
        return [self[k] for k in self.keys()]

    def items(self):
        return [(k, self[k]) for k in self.keys()]

    def get(self, key, default=None):
        return self[key] if key in self else default

    def pop(self, key, default=None):
        if key in self:
            v = self[key]
            del self[key]
            return v
        return default

    # custom properties
    def _props(self):
        return _props.setdefault(_key(self), {})

    def __contains__(self, k):
        return k in self._props()

    def __getitem__(self, k):
        p = self._props()
        if k not in p:
            raise KeyError(f'bpy_struct[key]: key "{k}" not found{hint(k, list(p))}')
        v = p[k]
        return _IDArray(self, k) if isinstance(v, list) and v and isinstance(v[0], (int, float)) else v

    def __setitem__(self, k, v):
        p = self._props()
        p[k] = _plain(v)

    def __delitem__(self, k):
        p = self._props()
        if k not in p:
            raise KeyError(f'bpy_struct[key]: key "{k}" not found')
        del p[k]

    def id_properties_ui(self, name):
        return _UIData()

    def id_properties_ensure(self):
        return self

    def id_properties_clear(self):
        for k in self.keys():
            del self[k]

    def property_unset(self, name):
        d = _ghost_default(type(self), name)
        if d is not None:
            setattr(self, name, d)

    def is_property_set(self, name, ghost=True):
        return True

    def is_property_readonly(self, name):
        return False

    def is_property_hidden(self, name):
        return False

    def type_recast(self):
        return self

    # animation, on anything that can be keyed
    def keyframe_insert(self, data_path, index=-1, frame=None, group="", options=set(), keytype="KEYFRAME"):
        from ._anim import insert

        return insert(self, data_path, index, frame, group)

    def keyframe_delete(self, data_path, index=-1, frame=None, group=""):
        from ._anim import delete

        return delete(self, data_path, index, frame)

    def driver_add(self, path, index=-1):
        from ._anim import driver_add

        return driver_add(self, path, index)

    def driver_remove(self, path, index=-1):
        from ._anim import driver_remove

        return driver_remove(self, path, index)


_props = {}  # custom properties of things that have no place for them in the document
_ghost = {}  # settings Blender has and Genga does not: (id key, path) -> {name: value}


def _key(o):
    i = o._id
    return (i._k, i._n, o._p)


def _plain(v):
    if isinstance(v, (str, int, float, bool)) or v is None:
        return v
    if isinstance(v, dict):
        return {str(k): _plain(x) for k, x in v.items()}
    if isinstance(v, bpy_struct):
        return v
    if hasattr(v, "_v"):
        return list(v._v)
    if hasattr(v, "__iter__"):
        return [_plain(x) for x in v]
    raise TypeError(f"a custom property cannot hold a {type(v).__name__}")


class _UIData:
    def update(self, **k):
        pass

    def update_from(self, *a):
        pass

    def as_dict(self):
        return {}

    def clear(self):
        pass


class _IDArray:
    """A list in a custom property; changing an item changes the property."""

    __slots__ = ("_o", "_k")
    typecode = "d"

    def __init__(self, o, k):
        self._o = o
        self._k = k

    @property
    def _v(self):
        return list(self._o._props()[self._k])

    def __len__(self):
        return len(self._v)

    def __iter__(self):
        return iter(self._v)

    def __getitem__(self, i):
        return self._v[i]

    def __setitem__(self, i, x):
        v = self._v
        v[i] = x
        self._o[self._k] = v

    def __eq__(self, o):
        return self._v == (o._v if isinstance(o, _IDArray) else list(o))

    def __repr__(self):
        return f"<bpy id property array [{len(self)}]>"

    def to_list(self):
        return self._v


class PropGroup(dict):
    """Items of dictionaries stored as custom properties."""


# ---------------------------------------------------------------- properties


class Prop:
    """A property that is stored in the document as it is."""

    __slots__ = ("name", "path")

    def __init__(self, path=None):
        self.path = path

    def __set_name__(self, cls, name):
        self.name = name
        if self.path is None:
            self.path = name

    def __get__(self, o, t=None):
        if o is None:
            return self
        i = o._id
        try:
            return K.get(i._k, i._n, o._p + self.path)
        except RuntimeError as e:
            raise fail(o, self.name, None, e) from None

    def __set__(self, o, v):
        i = o._id
        try:
            K.set(i._k, i._n, o._p + self.path, v)
        except (RuntimeError, ValueError, TypeError) as e:
            raise fail(o, self.name, v, e) from None


class Num(Prop):
    """A number; anything else is refused."""

    __slots__ = ()

    def __set__(self, o, v):
        if not isinstance(v, (int, float)):
            if hasattr(v, "__float__") and not hasattr(v, "__len__"):
                v = float(v)
            else:
                raise TypeError(f"bpy_struct: item.attr = val: {type(o).__name__}.{self.name} expected a number, not {type(v).__name__}")
        Prop.__set__(self, o, v)


class Text(Prop):
    __slots__ = ()

    def __set__(self, o, v):
        if not isinstance(v, str):
            raise TypeError(f"bpy_struct: item.attr = val: {type(o).__name__}.{self.name} expected a string, not {type(v).__name__}")
        Prop.__set__(self, o, v)


class Flag(Prop):
    __slots__ = ()

    def __set__(self, o, v):
        if not isinstance(v, (bool, int, float)):
            raise TypeError(f"bpy_struct: item.attr = val: {type(o).__name__}.{self.name} expected True/False or 0/1, not {type(v).__name__}")
        Prop.__set__(self, o, bool(v))


class Read(Prop):
    __slots__ = ()

    def __set__(self, o, v):
        raise AttributeError(f'bpy_struct: attribute "{self.name}" from "{type(o).__name__}" is read-only')


class Enum(Prop):
    """A choice. `names` maps Blender's words to Genga's where they differ; other words pass through."""

    __slots__ = ("names", "back")

    def __init__(self, path=None, names=None):
        self.path = path
        self.names = names or {}
        self.back = {}
        for k, v in self.names.items():
            self.back.setdefault(v, k)

    def __get__(self, o, t=None):
        if o is None:
            return self
        v = Prop.__get__(self, o, t)
        return self.back.get(v, v)

    def __set__(self, o, v):
        if not isinstance(v, str):
            raise TypeError(f"bpy_struct: item.attr = val: {type(o).__name__}.{self.name} expected a string enum, not {type(v).__name__}")
        Prop.__set__(self, o, self.names.get(v, v))


class Vec(Prop):
    """A vector, colour or rotation that can be changed in place."""

    __slots__ = ("base", "cls", "size")

    def __init__(self, path=None, base=Vector, size=3):
        self.path = path
        self.base = base
        self.size = size
        self.cls = None

    def _class(self):
        path = self.path
        name = self.name

        def get(o):
            i = o._id
            try:
                return K.get(i._k, i._n, o._p + path)
            except RuntimeError as e:
                raise fail(o, name, None, e) from None

        def put(o, v):
            i = o._id
            K.set(i._k, i._n, o._p + path, v)

        self.cls = _live(self.base, get, put)
        return self.cls

    def __get__(self, o, t=None):
        if o is None:
            return self
        return (self.cls or self._class())(o)

    def __set__(self, o, v):
        i = o._id
        try:
            v = v._v if hasattr(v, "_v") else [float(x) for x in v]
        except TypeError:
            raise TypeError(f"bpy_struct: item.attr = val: {type(o).__name__}.{self.name} expected a sequence of {self.size} numbers, not {type(v).__name__}") from None
        if len(v) != self.size:
            raise ValueError(f"bpy_struct: item.attr = val: sequences of dimension 0 should contain {self.size} items, not {len(v)} ({type(o).__name__}.{self.name})")
        try:
            K.set(i._k, i._n, o._p + self.path, v)
        except (RuntimeError, ValueError) as e:
            raise fail(o, self.name, v, e) from None


class Arr:
    """A live list of numbers or switches, like Blender's `bpy_prop_array`."""

    __slots__ = ("_g", "_s")

    def __init__(self, get, put):
        self._g = get
        self._s = put

    @property
    def _v(self):
        return list(self._g())

    def __len__(self):
        return len(self._v)

    def __iter__(self):
        return iter(self._v)

    def __getitem__(self, i):
        r = self._v[i]
        return tuple(r) if isinstance(i, slice) else r

    def __setitem__(self, i, x):
        v = self._v
        if isinstance(i, slice):
            x = list(x)
            if len(x) != len(v[i]):
                raise ValueError(f"cannot put {len(x)} values into {len(v[i])}")
        v[i] = x
        self._s(v)

    def __contains__(self, x):
        return x in self._v

    def __eq__(self, o):
        return self._v == list(o)

    def __repr__(self):
        return f"bpy.data...bpy_prop_array[{len(self)}] {self._v}"

    def foreach_get(self, a):
        fill(a, self._v)

    def foreach_set(self, a):
        self._s(list(a))


class Array(Prop):
    """Several numbers or switches that are no vector: RGBA colours, layers, `use_axis`."""

    __slots__ = ("size", "kind")

    def __init__(self, path=None, size=None, kind=None):
        self.path = path
        self.size = size
        self.kind = kind

    def __get__(self, o, t=None):
        if o is None:
            return self
        return Arr(lambda: Prop.__get__(self, o), lambda v: Prop.__set__(self, o, v))

    def __set__(self, o, v):
        if isinstance(v, (int, float)) and self.kind is bool:
            v = [v] * self.size
        try:
            v = list(v)
        except TypeError:
            raise TypeError(f"bpy_struct: item.attr = val: {type(o).__name__}.{self.name} expected a sequence of {self.size} values, not {type(v).__name__}") from None
        if self.size and len(v) != self.size:
            raise ValueError(f"bpy_struct: item.attr = val: sequences of dimension 0 should contain {self.size} items, not {len(v)} ({type(o).__name__}.{self.name})")
        if self.kind is bool:
            v = [bool(x) for x in v]
        Prop.__set__(self, o, v)


class Ref(Prop):
    """A reference to another datablock."""

    __slots__ = ("kinds",)

    def __init__(self, path, *kinds):
        self.path = path
        self.kinds = kinds

    def __get__(self, o, t=None):
        if o is None:
            return self
        n = Prop.__get__(self, o, t)
        return by_name(self.kinds[0], n) if n else None

    def __set__(self, o, v):
        if v is not None:
            want = _classes[self.kinds[0]].__name__
            if not isinstance(v, bpy_struct) or getattr(v, "_k", None) not in self.kinds:
                raise TypeError(f"bpy_struct: item.attr = val: {type(o).__name__}.{self.name} expected a {want} type, not {type(v).__name__}")
            if v._n is None:
                raise gone(v)
        Prop.__set__(self, o, None if v is None else v._n)


class Sub:
    """A group of settings inside a datablock."""

    __slots__ = ("path", "cls")

    def __init__(self, path, cls):
        self.path = path
        self.cls = cls

    def __get__(self, o, t=None):
        if o is None:
            return self
        return self.cls(o._id, o._p + self.path)

    def __set__(self, o, v):
        raise AttributeError(f'bpy_struct: attribute from "{type(o).__name__}" is read-only')


class Const:
    """A fixed answer."""

    __slots__ = ("v",)

    def __init__(self, v):
        self.v = v

    def __get__(self, o, t=None):
        return self if o is None else self.v

    def __set__(self, o, v):
        pass


class Ghost:
    """A setting Blender has and Genga has no use for: kept, so that reading gives what was written."""

    __slots__ = ("name", "default", "live", "quiet")

    def __init__(self, name, default, quiet=True):
        self.name = name
        self.default = default
        self.quiet = quiet

    def __get__(self, o, t=None):
        if o is None:
            return self
        g = _ghost.get(_key(o))
        v = g.get(self.name, self.default) if g else self.default
        if isinstance(v, (list, tuple)) and v and isinstance(v[0], (int, float)):
            def put(x):
                self.__set__(o, x)

            return _GHOST_VEC(self, o) if len(v) == 3 and isinstance(v[0], float) else Arr(lambda: v, put)
        return v

    def __set__(self, o, v):
        d = self.default
        if isinstance(d, (list, tuple)):
            try:
                v = list(v)
            except TypeError:
                raise TypeError(f"bpy_struct: item.attr = val: {type(o).__name__}.{self.name} expected a sequence, not {type(v).__name__}") from None
        elif isinstance(d, (int, float)) and not isinstance(v, (int, float)):
            raise TypeError(f"bpy_struct: item.attr = val: {type(o).__name__}.{self.name} expected a number, not {type(v).__name__}")
        elif isinstance(d, str) and not isinstance(v, (str, set)):
            raise TypeError(f"bpy_struct: item.attr = val: {type(o).__name__}.{self.name} expected a string, not {type(v).__name__}")
        _ghost.setdefault(_key(o), {})[self.name] = v
        if v != d and not self.quiet:
            note(f"{type(o).__name__}.{self.name}")


class _GhostOwner:
    __slots__ = ("p", "o")

    def __init__(self, p, o):
        self.p = p
        self.o = o


def _ghost_get(g):
    d = _ghost.get(_key(g.o))
    return list(d.get(g.p.name, g.p.default) if d else g.p.default)


_GhostVector = _live(Vector, _ghost_get, lambda g, v: g.p.__set__(g.o, v))


def _GHOST_VEC(p, o):
    return _GhostVector(_GhostOwner(p, o))


def _ghost_default(cls, name):
    for c in cls.__mro__:
        d = c.__dict__.get(name)
        if isinstance(d, Ghost):
            return d.default
    return None


# settings that change the picture: worth a word when a script relies on them
_LOUD = {
    "RenderSettings": {"use_freestyle"},
    "SceneEEVEE": {"use_volumetric_shadows"},
}


def ghosts(cls, *structs):
    """Give a class the properties of the Blender structs that it does not have itself."""
    have = set()
    for c in cls.__mro__[:-1]:
        have.update(c.__dict__)
    for s in structs:
        loud = _LOUD.get(s, ())
        for name, d in _parse(GHOSTS.get(s, "")):
            if name not in have:
                have.add(name)
                type.__setattr__(cls, name, Ghost(name, d, name not in loud))
    return cls


def _parse(text):
    """`name=default` lines; see tools/ghosts.py."""
    for line in text.split("\n"):
        if line:
            name, _, d = line.partition("=")
            yield name, eval(d) if d else None


# ---------------------------------------------------------------- paths


def _segments(path):
    """`a.b["c"][2]` -> ('.', 'a'), ('.', 'b'), ('[', 'c'), ('[', 2)"""
    out = []
    i = 0
    n = len(path)
    while i < n:
        c = path[i]
        if c == ".":
            i += 1
        elif c == "[":
            q = path[i + 1 : i + 2]
            if q in ('"', "'"):
                j = i + 2
                s = ""
                while j < n and path[j] != q:
                    if path[j] == "\\":
                        j += 1
                    s += path[j : j + 1]
                    j += 1
                out.append(("[", s))
                i = j + 2
            else:
                j = path.find("]", i)
                if j < 0:
                    raise ValueError(f"path {path!r}: missing ]")
                out.append(("[", int(path[i + 1 : j])))
                i = j + 1
        else:
            j = i
            while j < n and path[j] not in ".[":
                j += 1
            out.append((".", path[i:j]))
            i = j
    return out


def quote(name):
    return '["' + name.replace("\\", "\\\\").replace('"', '\\"') + '"]'


def _to_blender(id, path):
    """Genga's path -> the one Blender shows."""
    k = id._k
    if k in ("materials", "worlds") and path.startswith("node_tree."):
        from ._nodes import blender_path

        return blender_path(id, path)
    if path.startswith("shape_keys["):
        return "key_blocks" + path[len("shape_keys") :] + ".value"
    return path


# ---------------------------------------------------------------- collections


def fill(a, v):
    """Put values into a list, tuple-like buffer or array."""
    n = len(a)
    if n != len(v):
        raise TypeError(f"foreach_get(attr, sequence): the sequence must have {len(v)} items, it has {n}")
    if hasattr(a, "typecode"):
        import array

        c = a.typecode
        a[:] = array.array(c, v if c in "fd" else [int(x) for x in v])
    else:
        a[:] = v


class bpy_prop_collection:
    """A list of things that also have names. Subclasses give `_names()` and `_make(name, index)`."""

    __slots__ = ("_o",)
    _what = "bpy_prop_collection"

    def __init__(self, owner=None):
        self._o = owner

    def _names(self):
        raise NotImplementedError

    def _make(self, name, i):
        raise NotImplementedError

    def __len__(self):
        return len(self._names())

    def __bool__(self):
        return len(self) > 0

    def __iter__(self):
        return iter([self._make(n, i) for i, n in enumerate(self._names())])

    def __contains__(self, k):
        if isinstance(k, str):
            return k in self._names()
        if isinstance(k, tuple):
            return k[0] in self._names()
        if isinstance(k, bpy_struct):
            return getattr(k, "name", None) in self._names()
        raise TypeError(f"bpy_prop_collection.__contains__: expected a string or a tuple of strings, not {type(k).__name__}")

    def __getitem__(self, k):
        names = self._names()
        if isinstance(k, str):
            if k not in names:
                shown = ", ".join(repr(n) for n in names[:12]) + (" ..." if len(names) > 12 else "")
                raise KeyError(f'bpy_prop_collection[key]: key "{k}" not found{hint(k, names)} (there {"are: " + shown if names else "is nothing in it"})')
            return self._make(k, names.index(k))
        if isinstance(k, slice):
            return [self._make(names[i], i) for i in range(*k.indices(len(names)))]
        if isinstance(k, tuple):
            return self[k[0]]
        if not isinstance(k, int):
            raise TypeError(f"bpy_prop_collection[key]: invalid key, must be a string or an int, not {type(k).__name__}")
        n = len(names)
        if not -n <= k < n:
            raise IndexError(f"bpy_prop_collection[index]: index {k} out of range, size {n}")
        k %= n
        return self._make(names[k], k)

    def get(self, k, default=None):
        names = self._names()
        return self._make(k, names.index(k)) if k in names else default

    def keys(self):
        return list(self._names())

    def values(self):
        return list(self)

    def items(self):
        return list(zip(self._names(), self))

    def find(self, k):
        n = self._names()
        return n.index(k) if k in n else -1

    def foreach_get(self, attr, seq):
        out = []
        for x in self:
            v = getattr(x, attr)
            if hasattr(v, "__iter__") and not isinstance(v, str):
                out.extend(v)
            else:
                out.append(v)
        fill(seq, out)

    def foreach_set(self, attr, seq):
        seq = list(seq)
        n = len(self)
        if n and len(seq) % n:
            raise RuntimeError(f"foreach_set: {len(seq)} values do not fit {n} items")
        w = len(seq) // n if n else 0
        for i, x in enumerate(self):
            setattr(x, attr, seq[i] if w == 1 else seq[i * w : i * w + w])

    @property
    def bl_rna(self):
        return None

    def __repr__(self):
        return f"<bpy_collection[{len(self)}], {type(self).__name__}>"

    def __eq__(self, o):
        return type(self) is type(o) and self._o == o._o

    def __hash__(self):
        return hash(type(self).__name__)


class Items(bpy_prop_collection):
    """A named list inside a datablock (modifiers, constraints, markers...)."""

    __slots__ = ("path", "cls")

    def __init__(self, owner, path, cls):
        self._o = owner
        self.path = path
        self.cls = cls

    def _where(self):
        o = self._o
        return o._id._k, o._id._n, o._p + self.path

    def _names(self):
        return K.keys(*self._where())

    def _make(self, name, i):
        return self.cls(self._o._id, f"{self._o._p}{self.path}{quote(name)}.")


def remove_item(coll, item, what):
    names = coll._names()
    name = getattr(item, "name", item)
    if name not in names:
        raise RuntimeError(f"Error: {what} '{name}' not found{hint(name, names)}")
    K.list_remove(*coll._where(), names.index(name))


# ---------------------------------------------------------------- datablocks


class ID(bpy_struct):
    """A datablock. `_k` is its kind in the document, `_n` its name (None once removed)."""

    __slots__ = ("_n", "_x")
    _k = None

    use_fake_user = Ghost("use_fake_user", False)
    use_extra_user = Ghost("use_extra_user", False)
    is_library_indirect = Const(False)
    library = override_library = asset_data = preview = Const(None)

    def __init__(self, name):
        self._id = self
        self._p = ""
        self._n = name
        self._x = None

    def __eq__(self, o):
        return self is o

    def __ne__(self, o):
        return self is not o

    def __hash__(self):
        return id(self)

    def __repr__(self):
        return f"bpy.data.{self._in}[{self._n!r}]" if self._n is not None else f"<bpy_struct, {type(self).__name__} invalid>"

    __str__ = __repr__
    _in = "objects"

    @property
    def name(self):
        if self._n is None:
            raise gone(self)
        return self._n

    @name.setter
    def name(self, new):
        if not isinstance(new, str):
            raise TypeError(f"bpy_struct: item.attr = val: {type(self).__name__}.name expected a string, not {type(new).__name__}")
        if self._n is None:
            raise gone(self)
        if new != self._n and new:
            rename(self, new)

    name_full = property(lambda self: self.name)

    @property
    def users(self):
        return K.users(self._k, self.name) + (1 if _ghost.get(_key(self), {}).get("use_fake_user") else 0)

    @property
    def is_evaluated(self):
        return False

    @property
    def original(self):
        return self

    @property
    def library(self):
        return None

    @property
    def override_library(self):
        return None

    @property
    def preview(self):
        return None

    @property
    def tag(self):
        return False

    @tag.setter
    def tag(self, v):
        pass

    def copy(self):
        n = K.copy(self._k, self.name)
        c = by_name(self._k, n)
        for d in (_ghost, _props):
            for (k, name, p), v in list(d.items()):
                if k == self._k and name == self._n:
                    d[(k, n, p)] = dict(v)
        return c

    def evaluated_get(self, depsgraph=None):
        return self

    def user_clear(self):
        pass

    def user_remap(self, new):
        pass

    def user_of_id(self, id):
        return 0

    def asset_mark(self):
        note("asset libraries", "")

    def asset_clear(self):
        pass

    def make_local(self, **k):
        return self

    def update_tag(self, refresh=set()):
        pass

    def preview_ensure(self):
        return None

    @property
    def animation_data(self):
        from ._anim import animation_data

        return animation_data(self)

    def animation_data_create(self):
        from ._anim import AnimData

        return AnimData(self)

    def animation_data_clear(self):
        from ._anim import clear

        clear(self)


def register(kind, cls, where=None):
    _classes[kind] = cls
    type.__setattr__(cls, "_k", kind)
    type.__setattr__(cls, "_in", where or kind)
    return cls


def by_name(kind, name):
    """The proxy of a datablock."""
    p = _ids.get((kind, name))
    if p is None:
        p = _ids[(kind, name)] = _classes[kind](name)
    return p


def rename(p, new):
    k = p._k
    old = p._n
    n = K.rename(k, old, new)
    _ids.pop((k, old), None)
    p._n = n
    _ids[(k, n)] = p
    if k == "objects" and old in unlinked:
        unlinked.discard(old)
        unlinked.add(n)
    for d in (_ghost, _props):
        for key in [key for key in d if key[0] == k and key[1] == old]:
            d[(k, n, key[2])] = d.pop(key)
    return n


def forget(kind, names):
    """Proxies of removed datablocks become invalid."""
    for n in names:
        p = _ids.pop((kind, n), None)
        if p is not None:
            p._n = None
        for d in (_ghost, _props):
            for key in [key for key in d if key[0] == kind and key[1] == n]:
                del d[key]


def remove_ids(kind, names):
    names = list(names)
    dead = K.remove(kind, names)
    forget(kind, names)
    if kind == "objects":
        unlinked.difference_update(names)
    if dead:
        forget("objects", dead)
        unlinked.difference_update(dead)


def sync():
    """After an operator: proxies of what it deleted become invalid."""
    have = {}
    for (k, n), p in list(_ids.items()):
        if k not in have:
            have[k] = set(K.names(k))
        if n not in have[k] and k != "scene":
            forget(k, [n])
    if unlinked:
        unlinked.intersection_update(K.names("objects") + ["\0" + c for c in K.names("collections")])


def call(op, **params):
    """Run a Genga operator; its warnings show up in the output."""
    r = K.call(op, params)
    if r["gone"] or "rename" in op:
        sync()
    for w in r["warnings"]:
        print("Warning:", w)
    return r["result"]


def reset():
    """Another file was opened: nothing a script holds is valid any more, except the scene."""
    for (k, n), p in list(_ids.items()):
        if k != "scene":
            p._n = None
            del _ids[(k, n)]
    _notes.clear()
    unlinked.clear()
    _ghost.clear()
    _props.clear()


class IDs(bpy_prop_collection):
    """`bpy.data.<kind>`: sorted by name, like in Blender."""

    __slots__ = ("kinds",)

    def __init__(self, *kinds):
        self._o = None
        self.kinds = kinds

    def _names(self):
        n = K.names(self.kinds[0])
        if len(self.kinds) > 1:
            n = n + [x for k in self.kinds[1:] for x in K.names(k) if x not in n]
        n.sort(key=str.lower)
        return n

    def _make(self, name, i):
        for k in self.kinds:
            if len(self.kinds) == 1 or K.has(k, name):
                return by_name(k, name)

    def __len__(self):
        return sum(K.count(k) for k in self.kinds)

    def __contains__(self, k):
        if isinstance(k, tuple):
            k = k[0]
        if isinstance(k, str):
            return any(K.has(x, k) for x in self.kinds)
        if isinstance(k, ID):
            return k._n is not None and k._k in self.kinds
        raise TypeError(f"bpy_prop_collection.__contains__: expected a string or a tuple of strings, not {type(k).__name__}")

    def __getitem__(self, k):
        if isinstance(k, str):
            for x in self.kinds:
                if K.has(x, k):
                    return by_name(x, k)
        return bpy_prop_collection.__getitem__(self, k)

    def get(self, k, default=None):
        return self[k] if k in self else default

    def _new(self, kind, name, value=None):
        if not isinstance(name, str):
            raise TypeError(f"new(): error with argument 1, \"name\" - expected a string type, not {type(name).__name__}")
        return by_name(kind, K.new(kind, name, value))

    def remove(self, item, do_unlink=True, do_id_user=True, do_ui_user=True):
        if not isinstance(item, ID) or item._k not in self.kinds:
            raise TypeError(f"BlendData{self.kinds[0].title()}.remove(): expected a {_classes[self.kinds[0]].__name__}, not {type(item).__name__}")
        if item._n is None:
            raise gone(item)
        remove_ids(item._k, [item._n])

    def tag(self, v):
        pass


def dir_names(cls):
    out = set()
    for c in cls.__mro__:
        out.update(n for n in c.__dict__ if not n.startswith("_"))
    return out
