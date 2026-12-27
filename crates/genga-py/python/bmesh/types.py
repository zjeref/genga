"""The mesh as connected vertices, edges, loops and faces."""

from math import acos, pi

import _genga as K
from mathutils import Matrix, Vector, _vec3
from mathutils.geometry import normal as _poly_normal


def _dead(e):
    return ReferenceError(f"BMesh data of type {type(e).__name__} has been removed")


class BMLayerItem:
    """A layer of custom data; `element[layer]` reads and writes it."""

    __slots__ = ("name", "kind", "_seq")

    def __init__(self, seq, name, kind):
        self._seq = seq
        self.name = name
        self.kind = kind

    def copy_from(self, other):
        for e in self._seq._seq:
            if other in e._d:
                e[self] = e[other]

    def __repr__(self):
        return f"<BMLayerItem {self.name!r} ({self.kind})>"


class _DVert(dict):
    """Weights of a vertex: {group index: weight}"""


class BMLoopUV:
    __slots__ = ("uv", "select", "select_edge", "pin_uv")

    def __init__(self, uv=(0.0, 0.0)):
        object.__setattr__(self, "uv", Vector(uv))
        object.__setattr__(self, "select", False)
        object.__setattr__(self, "select_edge", False)
        object.__setattr__(self, "pin_uv", False)

    def __setattr__(self, n, v):
        if n == "uv":
            v = Vector(v)
            if len(v) != 2:
                raise ValueError("BMLoopUV.uv is (u, v): 2 numbers")
        object.__setattr__(self, n, v)

    def copy(self):
        return BMLoopUV(self.uv)


DEFAULT = {
    "uv": BMLoopUV, "color": lambda: Vector((0.0, 0.0, 0.0, 0.0)), "float_color": lambda: Vector((0.0, 0.0, 0.0, 0.0)), "float": float, "int": int, "bool": bool, "string": bytes,
    "float_vector": lambda: Vector((0.0, 0.0, 0.0)), "deform": _DVert, "shape": lambda: Vector((0.0, 0.0, 0.0)), "skin": lambda: _Skin(),
}


class _Skin:
    def __init__(self):
        self.radius = (0.25, 0.25)
        self.use_root = False
        self.use_loose = False


class BMLayerCollection:
    """`bm.loops.layers.uv` and the others"""

    def __init__(self, seq, kind):
        self._seq = seq
        self._kind = kind
        self._l = []

    def new(self, name=""):
        if self._kind in ("deform", "skin") and self._l:
            raise ValueError("layers.new(): this layer exists already, use layers.verify()")
        names = {l.name for l in self._l}
        base = name or {"uv": "UVMap", "color": "Col", "float_color": "Color"}.get(self._kind, self._kind.title())
        n = base
        i = 0
        while n in names:
            i += 1
            n = f"{base}.{i:03}"
        l = BMLayerItem(self, n, self._kind)
        self._l.append(l)
        return l

    def verify(self):
        return self._l[0] if self._l else self.new()

    def remove(self, layer):
        self._l.remove(layer)
        for e in self._seq:
            e._d.pop(layer, None)

    @property
    def active(self):
        return self._l[0] if self._l else None

    def get(self, name, default=None):
        return next((l for l in self._l if l.name == name), default)

    def keys(self):
        return [l.name for l in self._l]

    def values(self):
        return list(self._l)

    def items(self):
        return [(l.name, l) for l in self._l]

    def __getitem__(self, k):
        if isinstance(k, int):
            return self._l[k]
        l = self.get(k)
        if l is None:
            import difflib

            m = difflib.get_close_matches(str(k), self.keys(), 1, 0.6)
            raise KeyError(f'BMLayerCollection[key]: key "{k}" not found' + (f"; did you mean {m[0]!r}?" if m else "") + "; make it with layers.new(name)")
        return l

    def __contains__(self, k):
        return self.get(k) is not None

    def __iter__(self):
        return iter(self._l)

    def __len__(self):
        return len(self._l)

    def __bool__(self):
        return bool(self._l)


class BMLayerAccess:
    def __init__(self, seq, kinds):
        self._kinds = kinds
        for k in kinds:
            setattr(self, k, BMLayerCollection(seq, k))

    def __getattr__(self, n):
        # Blender 3 had their own layer types for these
        if n in ("crease", "bevel_weight") and "float" in self.__dict__:
            return _Legacy(self.float, n)
        if n == "paint_mask":
            return self.float
        raise AttributeError(f"'BMLayerAccess' object has no attribute '{n}' (it has {', '.join(self.__dict__.get('_kinds', ()))})")

    def _all(self):
        return [getattr(self, k) for k in self._kinds]


class _Legacy:
    def __init__(self, floats, what):
        self._f = floats
        self._n = what

    def verify(self):
        n = self._n + ("_edge" if isinstance(self._f._seq, BMEdgeSeq) else "_vert")
        return self._f.get(n) or self._f.new(n)

    new = lambda self, name="": self.verify()
    active = property(verify)


class _Elem:
    __slots__ = ("_bm", "_d", "index", "select_", "hide", "tag", "__weakref__")

    def _init(self, bm):
        self._bm = bm
        self._d = {}
        self.index = -1
        self.select_ = False
        self.hide = False
        self.tag = False

    @property
    def is_valid(self):
        return self._bm is not None

    def __getitem__(self, layer):
        if not isinstance(layer, BMLayerItem):
            raise TypeError(f"BMElem[layer]: expected a layer (bm.loops.layers.uv.verify()), not {type(layer).__name__}")
        d = self._d
        if layer not in d:
            d[layer] = v = DEFAULT[layer.kind]()
            if layer.kind == "shape":
                d[layer] = v = self.co.copy()
            return v
        return d[layer]

    def __setitem__(self, layer, v):
        if not isinstance(layer, BMLayerItem):
            raise TypeError(f"BMElem[layer]: expected a layer (bm.loops.layers.uv.verify()), not {type(layer).__name__}")
        k = layer.kind
        if k == "uv":
            v = v.copy() if isinstance(v, BMLoopUV) else BMLoopUV(v)
        elif k in ("color", "float_color"):
            v = Vector(v)
            if len(v) != 4:
                raise ValueError(f"BMElem[color layer] = value: a colour has 4 numbers (r, g, b, a), not {len(v)}")
        elif k in ("float_vector", "shape"):
            v = Vector(v)
        elif k in ("float", "int", "bool"):
            if not isinstance(v, (int, float)):
                raise TypeError(f"BMElem[layer] = value: \"{layer.name}\" holds a number, not {type(v).__name__}")
            v = {"float": float, "int": int, "bool": bool}[k](v)
        self._d[layer] = v

    def _copy_data(self, o):
        d = o._d
        self._d = {k: v.copy() if hasattr(v, "copy") else v for k, v in d.items()} if d else {}

    def __repr__(self):
        return f"<{type(self).__name__}({hex(id(self))}), index={self.index}>" if self._bm is not None else f"<{type(self).__name__} dead at {hex(id(self))}>"

    def __lt__(self, o):
        return self.index < o.index


class BMVert(_Elem):
    __slots__ = ("_co", "_no", "_e")

    @property
    def co(self):
        return self._co

    @co.setter
    def co(self, v):
        if type(v) is not Vector:
            v = Vector(v)
        n = v._v
        if len(n) != 3:
            raise ValueError(f"BMVert.co needs 3 numbers, not {len(n)}")
        self._co = _vec3(*n)

    @property
    def normal(self):
        if self._no is None:
            self._bm._normals(self)
        return self._no

    @normal.setter
    def normal(self, v):
        self._no = Vector(v)

    @property
    def select(self):
        return self.select_

    @select.setter
    def select(self, v):
        self.select_set(v)

    def select_set(self, v):
        self.select_ = bool(v)
        if not v:
            for e in self._e:
                e.select_ = False
                for l in e._l:
                    l.face.select_ = False

    @property
    def link_edges(self):
        return list(self._e)

    @property
    def link_loops(self):
        return [l for e in self._e for l in e._l if l.vert is self]

    @property
    def link_faces(self):
        out = {}
        for e in self._e:
            for l in e._l:
                out[l.face] = None
        return list(out)

    is_wire = property(lambda s: bool(s._e) and all(not e._l for e in s._e))
    is_boundary = property(lambda s: any(len(e._l) == 1 for e in s._e))

    @property
    def is_manifold(self):
        if not self._e or any(len(e._l) not in (1, 2) for e in self._e):
            return False
        # one fan of faces only
        f = self.link_faces
        seen = {f[0]}
        todo = [f[0]]
        while todo:
            x = todo.pop()
            for l in x.loops:
                if self in l.edge.verts:
                    for r in l.edge._l:
                        if r.face not in seen:
                            seen.add(r.face)
                            todo.append(r.face)
        return len(seen) == len(f)

    def calc_edge_angle(self, fallback=None):
        if len(self._e) == 2:
            a, b = (e.other_vert(self)._co - self._co for e in self._e)
            return pi - a.angle(b, 0.0)
        if fallback is None:
            raise ValueError("BMVert.calc_edge_angle(): vert must connect to exactly 2 edges")
        return fallback

    def calc_shell_factor(self):
        n = self.normal
        s = t = 0.0
        for l in self.link_loops:
            a = l.calc_angle()
            d = abs(l.face.normal.dot(n))
            s += a / max(d, 1e-3)
            t += a
        return s / t if t else 1.0

    def copy_from(self, o):
        self.select_, self.hide, self.tag = o.select_, o.hide, o.tag
        self._no = o._no
        self._copy_data(o)

    def copy_from_face_interp(self, face):
        pass

    def copy_from_vert_interp(self, pair, fac):
        a, b = pair
        for k in a._d:
            v = _mix(a[k], b[k], fac)
            if v is not None:
                self._d[k] = v

    def normal_update(self):
        self._no = None
        self._bm._normals(self)


def _mix(a, b, t):
    if isinstance(a, BMLoopUV):
        return BMLoopUV(a.uv.lerp(b.uv, t))
    if isinstance(a, dict):
        return _DVert({g: a.get(g, 0.0) * (1 - t) + b.get(g, 0.0) * t for g in {*a, *b}})
    if isinstance(a, Vector):
        return a.lerp(b, t)
    if isinstance(a, float):
        return a + (b - a) * t
    return a


class BMEdge(_Elem):
    __slots__ = ("_v", "_l", "seam", "smooth")

    @property
    def verts(self):
        return self._v

    @property
    def select(self):
        return self.select_

    @select.setter
    def select(self, v):
        self.select_set(v)

    def select_set(self, v):
        self.select_ = bool(v)
        if v:
            for x in self._v:
                x.select_ = True
        else:
            for l in self._l:
                l.face.select_ = False
            for x in self._v:
                if not any(e.select_ for e in x._e):
                    x.select_ = False

    @property
    def link_loops(self):
        return list(self._l)

    @property
    def link_faces(self):
        return [l.face for l in self._l]

    is_wire = property(lambda s: not s._l)
    is_boundary = property(lambda s: len(s._l) == 1)
    is_manifold = property(lambda s: len(s._l) == 2)

    @property
    def is_contiguous(self):
        return len(self._l) == 2 and self._l[0].vert is not self._l[1].vert

    @property
    def is_convex(self):
        return self.calc_face_angle_signed(0.0) > 0

    def other_vert(self, v):
        a, b = self._v
        return b if v is a else a if v is b else None

    def calc_length(self):
        return (self._v[0]._co - self._v[1]._co).length

    def calc_face_angle(self, *fallback):
        if len(self._l) != 2:
            if fallback:
                return fallback[0]
            raise ValueError("BMEdge.calc_face_angle(): edge doesn't use 2 faces (pass a value for this case: calc_face_angle(0.0))")
        return self._l[0].face.normal.angle(self._l[1].face.normal, 0.0)

    def calc_face_angle_signed(self, *fallback):
        if len(self._l) != 2:
            if fallback:
                return fallback[0]
            raise ValueError("BMEdge.calc_face_angle_signed(): edge doesn't use 2 faces")
        a, b = self._l
        t = a.face.normal.angle(b.face.normal, 0.0)
        o = b.face.calc_center_median() - self._v[0]._co
        return -t if a.face.normal.dot(o) > 0 else t

    def calc_tangent(self, loop):
        return loop.face.normal.cross((loop.link_loop_next.vert._co - loop.vert._co)).normalized()

    def copy_from(self, o):
        self.select_, self.hide, self.tag, self.seam, self.smooth = o.select_, o.hide, o.tag, o.seam, o.smooth
        self._copy_data(o)

    def normal_update(self):
        pass


class BMLoop(_Elem):
    __slots__ = ("vert", "edge", "face", "link_loop_next", "link_loop_prev")
    select = property(lambda s: s.select_, lambda s, v: setattr(s, "select_", bool(v)))

    @property
    def link_loops(self):
        return [l for l in self.edge._l if l is not self]

    @property
    def link_loop_radial_next(self):
        r = self.edge._l
        return r[(r.index(self) + 1) % len(r)]

    @property
    def link_loop_radial_prev(self):
        r = self.edge._l
        return r[r.index(self) - 1]

    def calc_angle(self):
        a = self.link_loop_prev.vert._co - self.vert._co
        b = self.link_loop_next.vert._co - self.vert._co
        return a.angle(b, 0.0)

    def calc_normal(self):
        """Points against the face's normal at an ordinary corner; that is how Blender has it."""
        return -self._turn()

    def _turn(self):
        a = self.vert._co - self.link_loop_prev.vert._co
        b = self.link_loop_next.vert._co - self.vert._co
        n = a.cross(b)
        return n.normalized() if n.length > 1e-12 else self.face.normal.copy()

    def calc_tangent(self):
        a = (self.link_loop_prev.vert._co - self.vert._co).normalized()
        b = (self.link_loop_next.vert._co - self.vert._co).normalized()
        t = a + b
        if t.length < 1e-8:
            return self.face.normal.cross(b)
        return t.normalized() if self.is_convex else -t.normalized()

    @property
    def is_convex(self):
        return self._turn().dot(self.face.normal) > 0

    def copy_from(self, o):
        self.tag = o.tag
        self._copy_data(o)

    def copy_from_face_interp(self, face, vert=True, multires=True):
        """Values of `face` at this corner's place, weighted by distance to its corners."""
        p = self.vert._co
        w = [1.0 / max((l.vert._co - p).length, 1e-9) ** 2 for l in face.loops]
        t = sum(w)
        for k in face.loops[0]._d:
            v = None
            s = 0.0
            for l, x in zip(face.loops, w):
                s += x
                v = l[k] if v is None else _mix(v, l[k], x / s)
            self._d[k] = v.copy() if hasattr(v, "copy") else v


class BMFace(_Elem):
    __slots__ = ("_loops", "_no", "material_index", "smooth")

    @property
    def verts(self):
        return _Seq(l.vert for l in self._loops)

    @property
    def edges(self):
        return _Seq(l.edge for l in self._loops)

    @property
    def loops(self):
        return _Seq(self._loops)

    @property
    def select(self):
        return self.select_

    @select.setter
    def select(self, v):
        self.select_set(v)

    def select_set(self, v):
        self.select_ = bool(v)
        if v:
            for l in self._loops:
                l.vert.select_ = True
                l.edge.select_ = True
        else:
            for l in self._loops:
                if not any(r.face.select_ for r in l.edge._l):
                    l.edge.select_ = False
            for l in self._loops:
                if not any(e.select_ for e in l.vert._e):
                    l.vert.select_ = False

    @property
    def normal(self):
        n = self._no
        if n is None:
            n = self._no = _face_normal([l.vert._co for l in self._loops])
        return n

    @normal.setter
    def normal(self, v):
        self._no = Vector(v)

    def normal_update(self):
        self._no = _face_normal([l.vert._co for l in self._loops])

    def normal_flip(self):
        """Turn the face around, keeping the data of its corners."""
        ls = self._loops
        old = [(l.vert, l._d) for l in ls]
        for l in ls:
            l.edge._l.remove(l)
        n = len(ls)
        new = [old[0]] + old[:0:-1]
        edges = [l.edge for l in ls]
        for i, l in enumerate(ls):
            l.vert, l._d = new[i]
            l.edge = edges[n - 1 - i]
            l.edge._l.append(l)
        if self._no is not None:
            self._no = -self._no

    def calc_area(self):
        c = [l.vert._co for l in self._loops]
        o = c[0]
        s = Vector((0.0, 0.0, 0.0))
        for a, b in zip(c[1:], c[2:]):
            s += (a - o).cross(b - o)
        return s.length / 2

    def calc_perimeter(self):
        return sum(l.edge.calc_length() for l in self._loops)

    def calc_center_median(self):
        c = [l.vert._co for l in self._loops]
        n = len(c)
        return Vector((sum(v.x for v in c) / n, sum(v.y for v in c) / n, sum(v.z for v in c) / n))

    def calc_center_median_weighted(self):
        s = Vector((0.0, 0.0, 0.0))
        t = 0.0
        for l in self._loops:
            w = l.edge.calc_length() + l.link_loop_prev.edge.calc_length()
            s += l.vert._co * w
            t += w
        return s / t if t else self.calc_center_median()

    def calc_center_bounds(self):
        c = [l.vert._co for l in self._loops]
        return Vector([(min(v[i] for v in c) + max(v[i] for v in c)) / 2 for i in range(3)])

    def calc_tangent_edge(self):
        l = max(self._loops, key=lambda l: l.edge.calc_length())
        return (l.vert._co - l.link_loop_next.vert._co).normalized()

    calc_tangent_edge_pair = calc_tangent_edge_diagonal = calc_tangent_vert_diagonal = calc_tangent_edge

    def copy(self, verts=True, edges=True):
        bm = self._bm
        v = [bm.verts.new(l.vert._co, l.vert) for l in self._loops] if verts else list(self.verts)
        return bm.faces.new(v, self)

    def copy_from(self, o):
        self.select_, self.hide, self.tag, self.smooth, self.material_index = o.select_, o.hide, o.tag, o.smooth, o.material_index
        self._copy_data(o)

    def copy_from_face_interp(self, face, vert=True):
        self.copy_from(face)
        for l in self._loops:
            l.copy_from_face_interp(face)


class _Seq(tuple):
    """`face.verts`: a fixed list"""

    __slots__ = ()

    def index(self, x, *a):
        for i, y in enumerate(self):
            if y is x:
                return i
        raise ValueError("BMElemSeq.index(): element not in it")

    def index_update(self):
        for i, x in enumerate(self):
            x.index = i


def _face_normal(c):
    if len(c) == 4:
        n = (c[2] - c[0]).cross(c[3] - c[1])
    elif len(c) == 3:
        n = (c[1] - c[0]).cross(c[2] - c[0])
    else:
        x = y = z = 0.0
        p = c[-1]
        for q in c:
            x += (p.y - q.y) * (p.z + q.z)
            y += (p.z - q.z) * (p.x + q.x)
            z += (p.x - q.x) * (p.y + q.y)
            p = q
        n = Vector((x, y, z))
    k = n.length
    return n / k if k > 1e-20 else Vector((0.0, 0.0, 0.0))


class _ElemSeq:
    KINDS = ("float", "int", "bool", "float_vector", "float_color", "color", "string")

    def __init__(self, bm):
        self._bm = bm
        self._s = {}
        self._table = None
        self.layers = BMLayerAccess(self, self.KINDS)

    def __len__(self):
        return len(self._s)

    def __bool__(self):
        return bool(self._s)

    def __iter__(self):
        return iter(list(self._s))

    def __contains__(self, x):
        return x in self._s

    def __getitem__(self, i):
        t = self._table
        if t is None:
            t = self._table = list(self._s)
        try:
            return t[i]
        except IndexError:
            raise IndexError(f"{type(self).__name__}[index]: index {i} out of range, there are {len(t)}") from None

    def ensure_lookup_table(self):
        self._table = list(self._s)

    def index_update(self):
        for i, e in enumerate(self._s):
            e.index = i

    def sort(self, key=None, reverse=False):
        l = sorted(self._s, key=key or (lambda e: e.index), reverse=reverse)
        self._s = dict.fromkeys(l)
        self._table = None
        self.index_update()

    def _add(self, e):
        e.index = len(self._s)
        self._s[e] = None
        self._table = None

    def _drop(self, e):
        self._s.pop(e, None)
        self._table = None

    def _check(self, e, cls):
        if not isinstance(e, cls):
            raise TypeError(f"expected a {cls.__name__}, not {type(e).__name__}")
        if e._bm is None:
            raise _dead(e)


class BMVertSeq(_ElemSeq):
    KINDS = ("deform", "shape", "skin", "float", "int", "bool", "float_vector", "float_color", "color", "string")

    def new(self, co=(0.0, 0.0, 0.0), example=None):
        v = BMVert()
        v._init(self._bm)
        n = (co if type(co) is Vector else Vector(co))._v
        if len(n) != 3:
            raise TypeError(f"BMVertSeq.new(co): co needs 3 numbers, not {len(n)}")
        v._co = _vec3(*n)
        v._no = None
        v._e = []
        self._add(v)
        if example is not None:
            v.copy_from(example)
            v._no = None
        return v

    def remove(self, v):
        self._check(v, BMVert)
        for e in list(v._e):
            self._bm.edges.remove(e)
        self._drop(v)
        v._bm = None


class BMEdgeSeq(_ElemSeq):
    def new(self, verts, example=None):
        verts = tuple(verts)
        if len(verts) != 2:
            raise ValueError(f"BMEdgeSeq.new(verts): an edge has 2 vertices, not {len(verts)}")
        a, b = verts
        self._bm.verts._check(a, BMVert)
        self._bm.verts._check(b, BMVert)
        if a is b:
            raise ValueError("BMEdgeSeq.new(verts): the two vertices are the same")
        if self.get(verts) is not None:
            raise ValueError("edges.new(): this edge exists")
        return self._make(a, b, example)

    def _make(self, a, b, example=None):
        e = BMEdge()
        e._init(self._bm)
        e._v = (a, b)
        e._l = []
        e.seam = False
        e.smooth = True
        a._e.append(e)
        b._e.append(e)
        self._add(e)
        if example is not None:
            e.copy_from(example)
        return e

    def get(self, verts, fallback=None):
        a, b = verts
        if len(a._e) > len(b._e):
            a, b = b, a
        for e in a._e:
            if e._v[0] is b or e._v[1] is b:
                return e
        return fallback

    def remove(self, e):
        self._check(e, BMEdge)
        for l in list(e._l):
            self._bm.faces.remove(l.face)
        for v in e._v:
            v._e.remove(e)
        self._drop(e)
        e._bm = None


class BMFaceSeq(_ElemSeq):
    active = None

    def new(self, verts, example=None):
        verts = list(verts)
        if len(verts) < 3:
            raise ValueError(f"faces.new(verts): a face needs at least 3 vertices, got {len(verts)}")
        vs = self._bm.verts
        for v in verts:
            vs._check(v, BMVert)
        if len(set(verts)) != len(verts):
            raise ValueError("faces.new(verts): found the same (BMVert) used multiple times")
        if self.get(verts) is not None:
            raise ValueError("faces.new(verts): face already exists")
        return self._make(verts, example)

    def _make(self, verts, example=None):
        bm = self._bm
        f = BMFace()
        f._init(bm)
        f._no = None
        f.material_index = 0
        f.smooth = False
        ls = []
        n = len(verts)
        edges = bm.edges
        a = verts[0]
        for b in [*verts[1:], a]:
            for e in a._e:
                x, y = e._v
                if x is b or y is b:
                    break
            else:
                e = edges._make(a, b)
            l = BMLoop()
            l._bm = bm
            l._d = {}
            l.index = -1
            l.select_ = l.hide = l.tag = False
            l.vert = a
            l.edge = e
            l.face = f
            e._l.append(l)
            ls.append(l)
            a = b
        m = ls[-1]
        for l in ls:
            m.link_loop_next = l
            l.link_loop_prev = m
            m = l
        f._loops = ls
        self._add(f)
        if example is not None:
            f.copy_from(example)
        return f

    def get(self, verts, fallback=None):
        verts = list(verts)
        s = set(verts)
        n = len(verts)
        v = min(verts, key=lambda v: len(v._e))
        for f in v.link_faces:
            if len(f._loops) == n and all(l.vert in s for l in f._loops):
                return f
        return fallback

    def remove(self, f):
        self._check(f, BMFace)
        for l in f._loops:
            l.edge._l.remove(l)
            l._bm = None
        self._drop(f)
        f._bm = None


class BMLoopSeq:
    def __init__(self, bm):
        self._bm = bm
        self.layers = BMLayerAccess(self, ("uv", "color", "float_color", "float", "int", "bool", "float_vector", "string"))

    def __iter__(self):
        return iter([l for f in self._bm.faces._s for l in f._loops])

    def __len__(self):
        return sum(len(f._loops) for f in self._bm.faces._s)


class _History(list):
    def add(self, e):
        if e not in self:
            self.append(e)

    @property
    def active(self):
        return self[-1] if self else None

    def validate(self):
        self[:] = [e for e in self if e._bm is not None and e.select_]

    def discard(self, e):
        if e in self:
            self.remove(e)


EDGE_FLOATS = {"crease_edge": "edge_crease", "bevel_weight_edge": "edge_bevel"}


class _Freed:
    def __getattr__(self, name):
        raise ReferenceError("BMesh data of type BMesh has been removed: bm.free() was called before; do this first, or make a new one")

    def __iter__(self):
        self.gone

    __getitem__ = __len__ = lambda s, *a: s.gone


class BMesh:
    """A mesh that can be cut and joined freely"""

    is_wrapped = False

    def __init__(self):
        self.verts = BMVertSeq(self)
        self.edges = BMEdgeSeq(self)
        self.faces = BMFaceSeq(self)
        self.loops = BMLoopSeq(self)
        self._mode = {"VERT"}
        self.select_history = _History()
        self.is_valid = True
        self._stale = False
        self._dirty = False

    @property
    def select_mode(self):
        return self._mode

    @select_mode.setter
    def select_mode(self, v):
        v = set(v)
        if not v or not v <= {"VERT", "EDGE", "FACE"}:
            raise TypeError(f"BMesh.select_mode is a set of 'VERT', 'EDGE' and 'FACE', not {v!r}")
        self._mode = v

    def _share(self, other):
        """Use the layers of another BMesh, so that elements can move over."""
        for a, b in ((self.verts, other.verts), (self.edges, other.edges), (self.faces, other.faces), (self.loops, other.loops)):
            for x, y in zip(a.layers._all(), b.layers._all()):
                x._l = list(y._l)

    # ---------------------------------------------------------------- mesh -> bmesh

    def from_mesh(self, mesh, face_normals=True, vertex_normals=True, use_shape_key=False, shape_key_index=0):
        """Add a mesh to this one."""
        if not hasattr(mesh, "_name"):
            raise TypeError(f"BMesh.from_mesh(mesh): expected a Mesh (ob.data), not {type(mesh).__name__}")
        self._read(mesh._name(), f"key:{mesh.shape_keys.key_blocks[shape_key_index].name}" if use_shape_key and mesh.shape_keys else "position")

    def from_object(self, object, depsgraph=None, cage=False, face_normals=True, vertex_normals=True):
        t = K.mesh_eval(object.name, True)
        self._read(t, "position")
        K.mesh_free(t)

    def _read(self, n, where):
        co = K.mesh_read(n, where)
        no = K.mesh_read(n, "vert_normal")
        fresh = not self.verts._s
        base = len(self.verts._s)
        vs = []
        add = self.verts._s
        for i in range(0, len(co), 3):
            v = BMVert()
            v._bm = self
            v._d = {}
            v.index = base + i // 3
            v.select_ = v.hide = v.tag = False
            v._co = _vec3(co[i], co[i + 1], co[i + 2])
            v._no = _vec3(no[i], no[i + 1], no[i + 2])
            v._e = []
            vs.append(v)
            add[v] = None
        self.verts._table = None
        ev = K.mesh_read(n, "edge_verts")
        es = [self.edges._make(vs[ev[i]], vs[ev[i + 1]]) for i in range(0, len(ev), 2)]
        fv = K.mesh_read(n, "face_verts")
        ce = K.mesh_read(n, "corner_edge")
        st = K.mesh_read(n, "face_start") + [len(fv)]
        fn = K.mesh_read(n, "face_normal")
        fm = K.mesh_read(n, "face_material")
        sm = K.mesh_read(n, "face_smooth")
        fs = []
        ls = []
        for k in range(len(st) - 1):
            f = BMFace()
            f._init(self)
            f._no = _vec3(fn[3 * k], fn[3 * k + 1], fn[3 * k + 2])
            f.material_index = fm[k]
            f.smooth = bool(sm[k])
            mine = []
            for c in range(st[k], st[k + 1]):
                l = BMLoop()
                l._init(self)
                l.vert = vs[fv[c]]
                l.edge = e = es[ce[c]]
                l.face = f
                l.index = c
                e._l.append(l)
                mine.append(l)
            for i, l in enumerate(mine):
                m = mine[i + 1 - len(mine)]
                l.link_loop_next = m
                m.link_loop_prev = l
            f._loops = mine
            self.faces._add(f)
            fs.append(f)
            ls += mine
        for what, elems, put in (
            ("vert_select", vs, lambda e: setattr(e, "select_", True)), ("edge_select", es, lambda e: setattr(e, "select_", True)), ("face_select", fs, lambda e: setattr(e, "select_", True)),
            ("edge_seam", es, lambda e: setattr(e, "seam", True)), ("edge_sharp", es, lambda e: setattr(e, "smooth", False)),
        ):
            for e, x in zip(elems, K.mesh_read(n, what)):
                if x:
                    put(e)
        for name, what in EDGE_FLOATS.items():
            v = K.mesh_read(n, what)
            if any(v):
                l = self.edges.layers.float.get(name) or self.edges.layers.float.new(name)
                for e, x in zip(es, v):
                    e._d[l] = x
        for name in K.layers(n, "uv"):
            v = K.mesh_read(n, f"uv:{name}")
            l = self.loops.layers.uv.get(name) or self.loops.layers.uv.new(name)
            for i, x in enumerate(ls):
                x._d[l] = BMLoopUV((v[2 * i], v[2 * i + 1]))
        for name in K.layers(n, "color"):
            dom = K.layer_info(n, "color", name)[0]
            v = K.mesh_read(n, f"color:{name}")
            seq, elems = (self.verts, vs) if dom == "POINT" else (self.loops, ls)
            l = seq.layers.color.get(name) or seq.layers.color.new(name)
            for i, x in enumerate(elems):
                x._d[l] = Vector(v[4 * i : 4 * i + 4])
        for name in K.layers(n, "attr"):
            dom, t = K.layer_info(n, "attr", name)
            seq, elems = {"POINT": (self.verts, vs), "EDGE": (self.edges, es), "FACE": (self.faces, fs), "CORNER": (self.loops, ls)}[dom]
            kind, w = {"FLOAT": ("float", 1), "INT": ("int", 1), "VECTOR": ("float_vector", 3), "COLOR": ("float_color", 4)}[t]
            v = K.mesh_read(n, f"attr:{name}")
            c = getattr(seq.layers, kind)
            l = c.get(name) or c.new(name)
            for i, x in enumerate(elems):
                x._d[l] = v[i] if w == 1 else Vector(v[w * i : w * i + w])
        for name in K.layers(n, "key"):
            v = K.mesh_read(n, f"key:{name}")
            l = self.verts.layers.shape.get(name) or self.verts.layers.shape.new(name)
            for i, x in enumerate(vs):
                x._d[l] = Vector(v[3 * i : 3 * i + 3])
        if K.layers(n, "group"):
            l = self.verts.layers.deform.verify()
            for x, w in zip(vs, K.weights_all(n)):
                x._d[l] = _DVert({g: y for g, y in w})

    # ---------------------------------------------------------------- bmesh -> mesh

    def to_mesh(self, mesh):
        """Replace the geometry of a mesh with this one."""
        if not hasattr(mesh, "_name"):
            raise TypeError(f"BMesh.to_mesh(mesh): expected a Mesh (bpy.data.meshes.new(name) or ob.data), not {type(mesh).__name__}")
        if type(mesh).__name__ == "Mesh" and K.mode() == "EDIT" and mesh.is_editmode and not self.is_wrapped:
            raise ValueError("to_mesh(): Mesh '%s' is in editmode; use bmesh.update_edit_mesh or leave edit mode first" % mesh.name)
        self._write(mesh._name())

    def _write(self, n):
        vs = list(self.verts._s)
        es = list(self.edges._s)
        fs = list(self.faces._s)
        for i, v in enumerate(vs):
            v.index = i
        for i, e in enumerate(es):
            e.index = i
        for i, f in enumerate(fs):
            f.index = i
        faces = [[l.vert.index for l in f._loops] for f in fs]
        K.mesh_pydata(n, [x for v in vs for x in v._co._v], [v.index for e in es for v in e._v], faces)
        w = K.mesh_write
        if any(f.material_index for f in fs):
            w(n, "face_material", [f.material_index for f in fs])
        if any(f.smooth for f in fs):
            w(n, "face_smooth", [f.smooth for f in fs])
        w(n, "vert_select", [v.select_ for v in vs])
        if es:
            w(n, "edge_select", [e.select_ for e in es])
        if fs:
            w(n, "face_select", [f.select_ for f in fs])
        if any(e.seam for e in es):
            w(n, "edge_seam", [e.seam for e in es])
        if not all(e.smooth for e in es):
            w(n, "edge_sharp", [not e.smooth for e in es])
        ls = [l for f in fs for l in f._loops]
        for i, l in enumerate(ls):
            l.index = i
        for l in self.loops.layers.uv:
            name = K.layer_new(n, "uv", l.name)
            zero = (0.0, 0.0)
            w(n, f"uv:{name}", [x._d[l].uv._v if l in x._d else zero for x in ls])
        white = (1.0, 1.0, 1.0, 1.0)
        for seq, elems, dom in ((self.verts, vs, "POINT"), (self.edges, es, "EDGE"), (self.faces, fs, "FACE"), (self.loops, ls, "CORNER")):
            for l in seq.layers.color:
                if dom in ("POINT", "CORNER"):
                    name = K.layer_new(n, "color", l.name, dom, "COLOR")
                    w(n, f"color:{name}", [x._d[l]._v if l in x._d else white for x in elems])
            for kind, t in (("float", "FLOAT"), ("int", "INT"), ("bool", "INT"), ("float_vector", "VECTOR"), ("float_color", "COLOR")):
                for l in getattr(seq.layers, kind):
                    if dom == "EDGE" and l.name in EDGE_FLOATS:
                        w(n, EDGE_FLOATS[l.name], [x._d.get(l, 0.0) for x in elems])
                        continue
                    if kind == "float_color" and dom in ("POINT", "CORNER"):
                        name = K.layer_new(n, "color", l.name, dom, "COLOR")
                        w(n, f"color:{name}", [x._d[l]._v if l in x._d else white for x in elems])
                        continue
                    name = K.layer_new(n, "attr", l.name, dom, t)
                    w(n, f"attr:{name}", [y._v if hasattr(y, "_v") else y for y in (x[l] for x in elems)])
        for i, l in enumerate(self.verts.layers.shape):
            name = K.layer_new(n, "key", l.name)
            w(n, f"key:{name}", [x._co._v if i == 0 else x[l]._v for x in vs])
        d = self.verts.layers.deform.active
        if d is not None:
            top = max((g for v in vs if d in v._d for g in v._d[d]), default=-1)
            have = len(K.layers(n, "group"))
            for g in range(have, top + 1):
                K.layer_new(n, "group", "Group")
            K.weights_put(n, [[[g, x] for g, x in v._d[d].items()] if d in v._d else [] for v in vs])

    def _reload(self, n):
        """Read the mesh again after something else changed it."""
        for s in (self.verts, self.edges, self.faces):
            for e in s._s:
                e._bm = None
            s.__init__(self)
        self.loops = BMLoopSeq(self)
        self.select_history.clear()
        self._read(n, "position")

    # ---------------------------------------------------------------- the rest

    def _normals(self, vert=None):
        """Vertex normals: weighted by the angle of the corners, like Blender's."""
        if vert is None or self._stale:
            self._stale = False
            at = {}
            for v in self.verts._s:
                at[v] = len(at)
            no = K.mesh_normals([v._co._v for v in at], [[at[l.vert] for l in f._loops] for f in self.faces._s])
            i = 0
            for s in (self.faces._s, at):
                for x in s:
                    x._no = _vec3(no[i], no[i + 1], no[i + 2])
                    i += 3
            return
        for v in (vert,):
            s = Vector((0.0, 0.0, 0.0))
            for e in v._e:
                for l in e._l:
                    if l.vert is v:
                        s += l.face.normal * l.calc_angle()
            k = s.length
            v._no = s / k if k > 1e-20 else (v._co.normalized() if v._co.length else Vector((0.0, 0.0, 1.0)))

    def normal_update(self):
        self._normals()

    def free(self):
        self.is_valid = self.is_wrapped
        if not self.is_wrapped:
            self.clear()
            self.verts = self.edges = self.faces = self.loops = _Freed()

    def clear(self):
        for s in (self.verts, self.edges, self.faces):
            for e in s._s:
                e._bm = None
            s.__init__(self)
        self.loops = BMLoopSeq(self)
        self.select_history.clear()

    def copy(self):
        n = K.mesh_new_temp()
        self._write(n)
        b = BMesh()
        b._read(n, "position")
        K.mesh_free(n)
        b._mode = set(self._mode)
        return b

    def transform(self, matrix, filter=None):
        m = matrix if isinstance(matrix, Matrix) else Matrix(matrix)
        for v in self.verts._s:
            v._co = m @ v._co
        for f in self.faces._s:
            f._no = None
        for v in self.verts._s:
            v._no = None
        self._stale = True  # the first normal asked for brings all: moving vertices along them must not mix old and new

    def calc_volume(self, signed=False):
        s = 0.0
        for f in self.faces._s:
            c = [l.vert._co for l in f._loops]
            for a, b in zip(c[1:], c[2:]):
                s += c[0].dot(a.cross(b))
        return s / 6 if signed else abs(s / 6)

    def calc_loop_triangles(self):
        out = []
        from mathutils.geometry import tessellate_polygon

        for f in self.faces._s:
            l = f._loops
            if len(l) == 3:
                out.append(tuple(l))
            else:
                out += [(l[a], l[b], l[c]) for a, b, c in tessellate_polygon([[x.vert._co for x in l]])]
        return out

    calc_tessface = calc_loop_triangles

    def select_flush(self, select):
        if select:
            for e in self.edges._s:
                if e._v[0].select_ and e._v[1].select_:
                    e.select_ = True
            for f in self.faces._s:
                if all(l.vert.select_ for l in f._loops):
                    f.select_ = True
        else:
            for e in self.edges._s:
                if not (e._v[0].select_ and e._v[1].select_):
                    e.select_ = False
            for f in self.faces._s:
                if not all(l.edge.select_ for l in f._loops):
                    f.select_ = False

    def select_flush_mode(self, flush_down=False):
        m = self._mode
        if "VERT" in m:
            for e in self.edges._s:
                e.select_ = e._v[0].select_ and e._v[1].select_
            for f in self.faces._s:
                f.select_ = all(l.vert.select_ for l in f._loops)
        elif "EDGE" in m:
            for v in self.verts._s:
                v.select_ = any(e.select_ for e in v._e)
            for f in self.faces._s:
                f.select_ = all(l.edge.select_ for l in f._loops)
        else:
            for e in self.edges._s:
                if e._l:
                    e.select_ = any(l.face.select_ for l in e._l)
            for v in self.verts._s:
                v.select_ = any(e.select_ for e in v._e)

    def uv_select_flush(self, select):
        pass

    def __repr__(self):
        return f"<BMesh({hex(id(self))}), totvert={len(self.verts)}, totedge={len(self.edges)}, totface={len(self.faces)}>"
