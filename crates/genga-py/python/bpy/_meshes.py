"""Meshes: vertices, edges, faces, loops and their layers."""

from math import pi

import _genga as K
from mathutils import Color, Matrix, Vector, _live

from ._rna import (
    ID, Arr, IDs, _ghost, _key, bpy_prop_collection, bpy_struct, by_name, fill, ghosts, gone, hint, note, quote, register,
)

_build = {}  # meshes whose arrays a script is filling by hand: name -> Build


def _bad(e):
    m = str(e)
    return IndexError(m) if "out of range" in m else RuntimeError(m)


class Elem:
    """One vertex, edge, face or loop: the mesh and an index."""

    __slots__ = ("_mesh", "index")

    def __init__(self, mesh, i):
        self._mesh = mesh
        self.index = i

    @property
    def id_data(self):
        return self._mesh

    def __eq__(self, o):
        return type(self) is type(o) and self._mesh is o._mesh and self.index == o.index

    def __hash__(self):
        return hash(self.index)

    def __repr__(self):
        return f"{self._mesh!r}.{self._where}[{self.index}]"

    _where = "vertices"


class One:
    """One number or switch per element."""

    __slots__ = ("what", "cast", "name")

    def __init__(self, what, cast):
        self.what = what
        self.cast = cast

    def __set_name__(self, cls, name):
        self.name = name

    def __get__(self, e, t=None):
        if e is None:
            return self
        try:
            return self.cast(K.mesh_at(e._mesh._name(), self.what, e.index)[0])
        except RuntimeError as x:
            raise _bad(x) from None

    def __set__(self, e, v):
        if not isinstance(v, (int, float)):
            raise TypeError(f"bpy_struct: item.attr = val: {type(e).__name__}.{self.name} expected a number, not {type(v).__name__}")
        K.mesh_put(e._mesh._name(), self.what, e.index, [v])


def _live_at(base, what):
    def get(e):
        try:
            return K.mesh_at(e._mesh._name(), what if isinstance(what, str) else what(e), e.index)
        except RuntimeError as x:
            raise _bad(x) from None

    return _live(base, get, lambda e, v: K.mesh_put(e._mesh._name(), what if isinstance(what, str) else what(e), e.index, v))


class Three:
    """A vector per element."""

    __slots__ = ("cls", "what", "name", "size", "read")

    def __init__(self, what, base=Vector, size=3, read=False):
        self.what = what
        self.cls = _live_at(base, what)
        self.size = size
        self.read = read

    def __set_name__(self, cls, name):
        self.name = name

    def __get__(self, e, t=None):
        return self if e is None else self.cls(e)

    def __set__(self, e, v):
        if self.read:
            raise AttributeError(f'bpy_struct: attribute "{self.name}" from "{type(e).__name__}" is read-only')
        try:
            v = [float(x) for x in v]
        except TypeError:
            raise TypeError(f"bpy_struct: item.attr = val: {type(e).__name__}.{self.name} expected a sequence of {self.size} numbers, not {type(v).__name__}") from None
        if len(v) != self.size:
            raise ValueError(f"bpy_struct: item.attr = val: sequences of dimension 0 should contain {self.size} items, not {len(v)} ({type(e).__name__}.{self.name})")
        K.mesh_put(e._mesh._name(), self.what if isinstance(self.what, str) else self.what(e), e.index, v)


class Hidden:
    """`hide`: Genga always edits the whole mesh."""

    __slots__ = ()

    def __get__(self, e, t=None):
        return self if e is None else False

    def __set__(self, e, v):
        if v:
            note("hidden parts of a mesh (hide)")


class VertexGroupElement:
    __slots__ = ("_mesh", "_v", "group", "_w")

    def __init__(self, mesh, v, g, w):
        self._mesh = mesh
        self._v = v
        self.group = g
        self._w = w

    @property
    def weight(self):
        return self._w

    @weight.setter
    def weight(self, w):
        self._w = w
        K.weight_add(self._mesh._name(), self.group, [self._v], w, "REPLACE")


class MeshVertex(Elem):
    __slots__ = ()
    co = Three("position")
    normal = Three("vert_normal", read=True)
    select = One("vert_select", bool)
    hide = Hidden()
    bevel_weight = property(lambda s: 0.0)

    @property
    def undeformed_co(self):
        return self.co

    @property
    def groups(self):
        return [VertexGroupElement(self._mesh, self.index, g, w) for g, w in K.weights_of(self._mesh._name(), self.index)]


class MeshEdge(Elem):
    __slots__ = ()
    _where = "edges"
    select = One("edge_select", bool)
    use_seam = One("edge_seam", bool)
    use_edge_sharp = One("edge_sharp", bool)
    crease = One("edge_crease", float)
    bevel_weight = One("edge_bevel", float)
    hide = Hidden()
    use_freestyle_mark = property(lambda s: False, lambda s, v: note("Freestyle edge marks", "use line art of the toon engine: genga.ops.render.settings"))

    @property
    def vertices(self):
        try:
            return tuple(K.mesh_at(self._mesh._name(), "edge_verts", self.index))
        except RuntimeError as x:
            raise _bad(x) from None

    @property
    def key(self):
        a, b = self.vertices
        return (a, b) if a < b else (b, a)

    @property
    def is_loose(self):
        return self.index not in set(K.mesh_read(self._mesh._name(), "corner_edge"))


class MeshLoop(Elem):
    __slots__ = ()
    _where = "loops"
    vertex_index = One("corner_vert", int)
    edge_index = One("corner_edge", int)
    normal = Three("corner_normal")
    tangent = property(lambda s: Vector((1, 0, 0)))
    bitangent_sign = property(lambda s: 1.0)


class MeshPolygon(Elem):
    __slots__ = ()
    _where = "polygons"
    select = One("face_select", bool)
    use_smooth = One("face_smooth", bool)
    material_index = One("face_material", int)
    loop_start = One("face_start", int)
    loop_total = One("face_total", int)
    area = One("face_area", float)
    normal = Three("face_normal", read=True)
    center = Three("face_center", read=True)
    hide = Hidden()

    @property
    def vertices(self):
        try:
            return tuple(K.mesh_at(self._mesh._name(), "face_verts", self.index))
        except RuntimeError as x:
            raise _bad(x) from None

    @property
    def loop_indices(self):
        s = self.loop_start
        return range(s, s + self.loop_total)

    @property
    def edge_keys(self):
        v = self.vertices
        return [(a, b) if a < b else (b, a) for a, b in zip(v, v[1:] + v[:1])]

    def flip(self):
        K.mesh_flip(self._mesh._name(), [self.index])


class MeshLoopTriangle:
    __slots__ = ("_mesh", "index", "loops", "polygon_index")

    def __init__(self, mesh, i, loops, face):
        self._mesh = mesh
        self.index = i
        self.loops = loops
        self.polygon_index = face

    @property
    def vertices(self):
        n = self._mesh._name()
        return tuple(K.mesh_at(n, "corner_vert", c)[0] for c in self.loops)

    @property
    def _poly(self):
        return MeshPolygon(self._mesh, self.polygon_index)

    material_index = property(lambda s: s._poly.material_index)
    use_smooth = property(lambda s: s._poly.use_smooth)

    @property
    def _points(self):
        n = self._mesh._name()
        return [Vector(K.mesh_at(n, "position", v)) for v in self.vertices]

    @property
    def normal(self):
        a, b, c = self._points
        return (b - a).cross(c - a).normalized()

    @property
    def area(self):
        a, b, c = self._points
        return (b - a).cross(c - a).length / 2

    @property
    def center(self):
        a, b, c = self._points
        return (a + b + c) / 3

    @property
    def split_normals(self):
        n = self._mesh._name()
        return tuple(tuple(K.mesh_at(n, "corner_normal", c)) for c in self.loops)


class Elems(bpy_prop_collection):
    """`mesh.vertices` and the others. Whole columns are read and written at once."""

    __slots__ = ()
    cls = MeshVertex
    count = 0  # which of the four counts
    cols = {}
    what = "vertices"

    def __init__(self, mesh):
        self._o = mesh

    def __len__(self):
        b = _build.get(self._o._n)
        return b.size(self.what) if b else K.mesh_counts(self._o._name())[self.count]

    def __iter__(self):
        m = self._o
        c = self.cls
        return iter([c(m, i) for i in range(len(self))])

    def __getitem__(self, k):
        n = len(self)
        if isinstance(k, slice):
            return [self.cls(self._o, i) for i in range(*k.indices(n))]
        if not isinstance(k, int):
            if hasattr(k, "__index__"):
                k = k.__index__()
            else:
                raise TypeError(f"bpy_prop_collection[key]: invalid key, must be an int, not {type(k).__name__} (elements of a mesh have no names)")
        if not -n <= k < n:
            raise IndexError(f"bpy_prop_collection[index]: index {k} out of range, size {n}")
        return self.cls(self._o, k % n)

    def __contains__(self, e):
        return isinstance(e, self.cls) and e._mesh is self._o

    def get(self, k, default=None):
        return default

    def keys(self):
        return []

    def items(self):
        return list(enumerate(self))

    def values(self):
        return list(self)

    def _col(self, attr):
        if attr not in self.cols:
            raise AttributeError(f"foreach_get/foreach_set: \"{self.cls.__name__}.{attr}\" not found{hint(attr, self.cols)} (there are: {', '.join(self.cols)})")
        return self.cols[attr]

    def foreach_get(self, attr, seq):
        c = self._col(attr)
        if c == "":
            return
        if c == "index":
            return fill(seq, list(range(len(self))))
        fill(seq, K.mesh_read(self._o._name(), c))

    def foreach_set(self, attr, seq):
        c = self._col(attr)
        m = self._o
        b = _build.get(m._n)
        if b is not None and b.put(self.what, attr, seq):
            return
        if c in ("", "index"):
            return
        try:
            K.mesh_write(m._name(), c, seq)
        except RuntimeError as e:
            raise RuntimeError(f"internal error setting the array: {e}") from None

    def add(self, count):
        """Room for new elements, to be filled with foreach_set."""
        m = self._o
        b = _build.get(m._n)
        if b is None:
            b = _build[m._n] = Build(m._name())
        b.add(self.what, count)


class MeshVertices(Elems):
    __slots__ = ()
    cols = {"co": "position", "undeformed_co": "position", "normal": "vert_normal", "select": "vert_select", "index": "index", "hide": ""}


class MeshEdges(Elems):
    __slots__ = ()
    cls = MeshEdge
    count = 1
    what = "edges"
    cols = {
        "vertices": "edge_verts", "select": "edge_select", "use_seam": "edge_seam", "use_edge_sharp": "edge_sharp", "crease": "edge_crease", "bevel_weight": "edge_bevel", "index": "index",
        "hide": "",
    }


class MeshLoops(Elems):
    __slots__ = ()
    cls = MeshLoop
    count = 3
    what = "loops"
    cols = {"vertex_index": "corner_vert", "edge_index": "corner_edge", "normal": "corner_normal", "index": "index"}


class MeshPolygons(Elems):
    __slots__ = ()
    cls = MeshPolygon
    count = 2
    what = "polygons"
    cols = {
        "vertices": "face_verts", "loop_start": "face_start", "loop_total": "face_total", "material_index": "face_material", "use_smooth": "face_smooth", "select": "face_select",
        "normal": "face_normal", "center": "face_center", "area": "face_area", "index": "index", "hide": "",
    }


class Build:
    """A mesh made with `vertices.add`, `loops.add`, `polygons.add` and foreach_set. It becomes a
    real mesh at update(), validate() or when anything else needs it."""

    def __init__(self, name):
        self.co = list(K.mesh_read(name, "position"))
        self.edges = list(K.mesh_read(name, "edge_verts"))
        self.loops = list(K.mesh_read(name, "corner_vert"))
        self.start = list(K.mesh_read(name, "face_start"))
        self.total = None
        self.more = []
        self.edge_count = len(self.edges) // 2
        self.face_count = len(self.start)
        self.loop_count = len(self.loops)

    def size(self, what):
        return {"vertices": len(self.co) // 3, "edges": self.edge_count, "loops": self.loop_count, "polygons": self.face_count}[what]

    def add(self, what, n):
        if what == "vertices":
            self.co += [0.0] * (3 * n)
        elif what == "edges":
            self.edge_count += n
            self.edges += [0] * (2 * n)
        elif what == "loops":
            self.loop_count += n
            self.loops += [0] * n
        else:
            self.face_count += n
            self.start += [0] * n

    def put(self, what, attr, seq):
        want = {"co": ("co", 3 * self.size("vertices")), "vertices": ("edges", 2 * self.edge_count), "vertex_index": ("loops", self.loop_count), "loop_start": ("start", self.face_count),
                "loop_total": ("total", self.face_count)}
        if attr == "vertices" and what == "polygons":
            attr = "vertex_index"
        if attr not in want:
            self.more.append((what, attr, list(seq)))
            return True
        slot, n = want[attr]
        v = [float(x) for x in seq] if slot == "co" else [int(x) for x in seq]
        if len(v) != n:
            raise RuntimeError(f"foreach_set: {attr} needs {n} values, not {len(v)}")
        setattr(self, slot, v)
        return True

    def finish(self, mesh):
        s = self.start
        n = self.loop_count
        if self.total is not None and not any(s) and len(s) > 1:
            s = []
            at = 0
            for t in self.total:
                s.append(at)
                at += t
        ends = s[1:] + [n]
        faces = [self.loops[a:b] for a, b in zip(s, ends)] if self.total is None else [self.loops[a : a + t] for a, t in zip(s, self.total)]
        faces = [f for f in faces if len(f) > 2]
        K.mesh_pydata(mesh._n, self.co, self.edges, faces)
        for what, attr, seq in self.more:
            getattr(mesh, what).foreach_set(attr, seq)


def flush():
    for n in list(_build):
        b = _build.pop(n)
        if K.has("meshes", n):
            b.finish(by_name("meshes", n))


# ---------------------------------------------------------------- layers


class Column:
    """The values of a layer: `layer.data`."""

    __slots__ = ("_mesh", "_what", "_cls", "_count", "_cols")

    def __init__(self, mesh, what, cls, count, cols):
        self._mesh = mesh
        self._what = what
        self._cls = cls
        self._count = count
        self._cols = cols

    def __len__(self):
        return K.mesh_counts(self._mesh._name())[self._count]

    def __iter__(self):
        return iter([self._cls(self._mesh, i, self._what) for i in range(len(self))])

    def __getitem__(self, k):
        n = len(self)
        if isinstance(k, slice):
            return [self._cls(self._mesh, i, self._what) for i in range(*k.indices(n))]
        if not isinstance(k, int):
            raise TypeError(f"bpy_prop_collection[key]: invalid key, must be an int, not {type(k).__name__}")
        if not -n <= k < n:
            raise IndexError(f"bpy_prop_collection[index]: index {k} out of range, size {n}")
        return self._cls(self._mesh, k % n, self._what)

    def values(self):
        return list(self)

    def foreach_get(self, attr, seq):
        self._check(attr)
        fill(seq, K.mesh_read(self._mesh._name(), self._what))

    def foreach_set(self, attr, seq):
        self._check(attr)
        K.mesh_write(self._mesh._name(), self._what, seq)

    def _check(self, attr):
        if attr not in self._cols:
            raise AttributeError(f'foreach_get/foreach_set: "{attr}" not found{hint(attr, self._cols)} (use {self._cols[0]!r})')


class LayerElem(Elem):
    __slots__ = ("_what",)

    def __init__(self, mesh, i, what):
        self._mesh = mesh
        self.index = i
        self._what = what


_what = lambda e: e._what


class MeshUVLoop(LayerElem):
    __slots__ = ()
    uv = Three(_what, Vector, 2)
    vector = uv
    select = property(lambda s: False, lambda s, v: None)
    select_edge = pin_uv = select


class MeshLoopColor(LayerElem):
    __slots__ = ()
    vector = None

    @property
    def color(self):
        n, w, i = self._mesh._name(), self._what, self.index
        return Arr(lambda: K.mesh_at(n, w, i), lambda v: K.mesh_put(n, w, i, v))

    @color.setter
    def color(self, v):
        v = [float(x) for x in v]
        K.mesh_put(self._mesh._name(), self._what, self.index, v + [1.0] * (4 - len(v)))

    @property
    def color_srgb(self):
        c = K.mesh_at(self._mesh._name(), self._what, self.index)
        return (*Color(c[:3]).from_scene_linear_to_srgb(), c[3])

    @color_srgb.setter
    def color_srgb(self, v):
        self.color = (*Color(v[:3]).from_srgb_to_scene_linear(), v[3] if len(v) > 3 else 1.0)


class _Number(LayerElem):
    __slots__ = ()
    cast = float

    @property
    def value(self):
        return type(self).cast(K.mesh_at(self._mesh._name(), self._what, self.index)[0])

    @value.setter
    def value(self, v):
        K.mesh_put(self._mesh._name(), self._what, self.index, [v])


class FloatAttributeValue(_Number):
    __slots__ = ()


class IntAttributeValue(_Number):
    __slots__ = ()
    cast = int


class BoolAttributeValue(_Number):
    __slots__ = ()
    cast = bool


class FloatVectorAttributeValue(LayerElem):
    __slots__ = ()
    vector = Three(_what)


class EdgeVerts(LayerElem):
    __slots__ = ()
    value = property(lambda s: tuple(K.mesh_at(s._mesh._name(), "edge_verts", s.index)))


COUNT = {"POINT": 0, "EDGE": 1, "FACE": 2, "CORNER": 3}


class Layer:
    """A UV map, colour attribute or other attribute."""

    __slots__ = ("_mesh", "_kind", "_name")

    def __init__(self, mesh, kind, name):
        self._mesh = mesh
        self._kind = kind
        self._name = name

    def _check(self):
        n = self._mesh._name()
        if self._name not in K.layers(n, self._kind):
            raise ReferenceError(f"the layer {self._name!r} was removed")
        return n

    @property
    def name(self):
        return self._name

    @name.setter
    def name(self, v):
        self._name = K.layer_rename(self._check(), self._kind, self._name, v)

    @property
    def id_data(self):
        return self._mesh

    def _info(self):
        return K.layer_info(self._check(), self._kind, self._name)

    @property
    def domain(self):
        return self._info()[0]

    @property
    def data_type(self):
        t = self._info()[1]
        return {"VECTOR": "FLOAT_VECTOR", "COLOR": "FLOAT_COLOR", "VECTOR2": "FLOAT2"}.get(t, t)

    is_internal = False
    is_required = False

    @property
    def data(self):
        domain, t = self._info()
        cls, cols = {
            "VECTOR2": (MeshUVLoop, ("uv", "vector")), "COLOR": (MeshLoopColor, ("color", "color_srgb")), "FLOAT": (FloatAttributeValue, ("value",)), "INT": (IntAttributeValue, ("value",)),
            "VECTOR": (FloatVectorAttributeValue, ("vector",)),
        }[t]
        return Column(self._mesh, f"{self._kind}:{self._name}", cls, COUNT[domain], cols)

    @property
    def active(self):
        n = K.layers(self._check(), self._kind)
        return n[_ghost.get((self._mesh._n, self._kind), 0) if n else 0] == self._name

    @active.setter
    def active(self, v):
        if v:
            _set_active(self._mesh, self._kind, self._name)

    active_render = active

    def __eq__(self, o):
        return isinstance(o, Layer) and (o._mesh, o._kind, o._name) == (self._mesh, self._kind, self._name)

    def __hash__(self):
        return hash((self._kind, self._name))

    def __repr__(self):
        return f"{self._mesh!r}.{ {'uv': 'uv_layers', 'color': 'color_attributes', 'attr': 'attributes'}[self._kind]}[{self._name!r}]"


class MeshUVLoopLayer(Layer):
    __slots__ = ()

    @property
    def uv(self):
        return self.data

    pin = vertex_selection = edge_selection = ()


def _get_active(mesh, kind):
    n = K.layers(mesh._name(), kind)
    i = _ghost.get(("active", mesh._n, kind), {}).get("i", 0)
    return min(i, len(n) - 1)


def _set_active(mesh, kind, name):
    n = K.layers(mesh._name(), kind)
    if name in n:
        _ghost[("active", mesh._n, kind)] = {"i": n.index(name)}


class Layers(bpy_prop_collection):
    __slots__ = ("_kind",)
    cls = Layer

    def __init__(self, mesh, kind):
        self._o = mesh
        self._kind = kind

    def _names(self):
        return K.layers(self._o._name(), self._kind)

    def _make(self, name, i):
        return self.cls(self._o, self._kind, name)

    def remove(self, layer):
        if not isinstance(layer, Layer):
            raise TypeError(f"remove(): expected a layer, not {type(layer).__name__}")
        K.layer_remove(self._o._name(), layer._kind, layer._name)

    @property
    def active_index(self):
        return _get_active(self._o, self._kind)

    @active_index.setter
    def active_index(self, i):
        _ghost[("active", self._o._n, self._kind)] = {"i": max(int(i), 0)}

    @property
    def active(self):
        n = self._names()
        return self._make(n[self.active_index], 0) if n else None

    @active.setter
    def active(self, v):
        if v is not None:
            _set_active(self._o, self._kind, v.name)

    active_color = active
    active_color_index = render_color_index = active_index


class UVLoopLayers(Layers):
    __slots__ = ()
    cls = MeshUVLoopLayer

    def new(self, name="UVMap", do_init=True):
        n = K.layer_new(self._o._name(), "uv", name)
        if len(self) == 1:
            self.active_index = 0
        return MeshUVLoopLayer(self._o, "uv", n)


class ColorAttributes(Layers):
    __slots__ = ()

    def new(self, name="Color", type="BYTE_COLOR", domain="CORNER"):
        _domain(domain)
        n = K.layer_new(self._o._name(), "color", name, domain, "COLOR")
        return Layer(self._o, "color", n)


class LoopColors(Layers):
    """Blender's old `mesh.vertex_colors`."""

    __slots__ = ()

    def new(self, name="Col", do_init=True):
        return Layer(self._o, "color", K.layer_new(self._o._name(), "color", name, "CORNER", "COLOR"))


def _domain(d):
    if d not in COUNT:
        raise TypeError(f'AttributeGroup.new(): error with argument 3, "domain" -  enum "{d}" not found in {tuple(COUNT)}{hint(d, COUNT)}')


BUILT_IN = {
    "position": ("position", "POINT", "FLOAT_VECTOR", FloatVectorAttributeValue, ("vector",)),
    "sharp_edge": ("edge_sharp", "EDGE", "BOOLEAN", BoolAttributeValue, ("value",)),
    "uv_seam": ("edge_seam", "EDGE", "BOOLEAN", BoolAttributeValue, ("value",)),
    "crease_edge": ("edge_crease", "EDGE", "FLOAT", FloatAttributeValue, ("value",)),
    "bevel_weight_edge": ("edge_bevel", "EDGE", "FLOAT", FloatAttributeValue, ("value",)),
    "material_index": ("face_material", "FACE", "INT", IntAttributeValue, ("value",)),
    ".select_vert": ("vert_select", "POINT", "BOOLEAN", BoolAttributeValue, ("value",)),
    ".select_edge": ("edge_select", "EDGE", "BOOLEAN", BoolAttributeValue, ("value",)),
    ".select_poly": ("face_select", "FACE", "BOOLEAN", BoolAttributeValue, ("value",)),
    ".edge_verts": ("edge_verts", "EDGE", "INT32_2D", EdgeVerts, ("value",)),
    ".corner_vert": ("corner_vert", "CORNER", "INT", IntAttributeValue, ("value",)),
    ".corner_edge": ("corner_edge", "CORNER", "INT", IntAttributeValue, ("value",)),
}


class BuiltIn:
    """Mesh data that Blender also shows as an attribute (`position`, `material_index`...)."""

    __slots__ = ("_mesh", "name", "domain", "data_type")
    is_required = True
    is_internal = False
    _kind = "attr"

    def __init__(self, mesh, name):
        self._mesh = mesh
        self.name = name
        _, self.domain, self.data_type, _, _ = BUILT_IN[name]

    @property
    def data(self):
        what, d, _, cls, cols = BUILT_IN[self.name]
        return Column(self._mesh, what, cls, COUNT[d], cols)


class AttributeGroup(Layers):
    """`mesh.attributes`: everything, UV maps and colours too."""

    __slots__ = ()

    def _names(self):
        n = self._o._name()
        out = ["position", ".edge_verts", ".corner_vert", ".corner_edge"]
        if any(K.mesh_read(n, "face_material")):
            out.append("material_index")
        if any(K.mesh_read(n, "edge_sharp")):
            out.append("sharp_edge")
        if any(K.mesh_read(n, "edge_seam")):
            out.append("uv_seam")
        if any(K.mesh_read(n, "edge_crease")):
            out.append("crease_edge")
        if any(K.mesh_read(n, "edge_bevel")):
            out.append("bevel_weight_edge")
        return out + K.layers(n, "uv") + K.layers(n, "color") + K.layers(n, "attr")

    def _make(self, name, i):
        n = self._o._name()
        for k, c in (("attr", Layer), ("color", Layer), ("uv", MeshUVLoopLayer)):
            if name in K.layers(n, k):
                return c(self._o, k, name)
        return BuiltIn(self._o, name)

    def new(self, name, type, domain):
        _domain(domain)
        n = self._o._name()
        if name in BUILT_IN:
            return BuiltIn(self._o, name)
        if type == "FLOAT2" and domain == "CORNER":
            return MeshUVLoopLayer(self._o, "uv", K.layer_new(n, "uv", name))
        if type in ("FLOAT_COLOR", "BYTE_COLOR"):
            return Layer(self._o, "color", K.layer_new(n, "color", name, domain, "COLOR"))
        known = ("FLOAT", "INT", "FLOAT_VECTOR", "FLOAT_COLOR", "BYTE_COLOR", "BOOLEAN", "INT8", "FLOAT2")
        if type not in known:
            raise TypeError(f'AttributeGroup.new(): error with argument 2, "type" -  enum "{type}" not found in {known}{hint(type, known)}')
        if type == "FLOAT2":
            type = "FLOAT_VECTOR"
        return Layer(self._o, "attr", K.layer_new(n, "attr", name, domain, type))

    def remove(self, layer):
        if isinstance(layer, BuiltIn):
            raise RuntimeError(f"Error: Attribute '{layer.name}' is required and can't be removed")
        Layers.remove(self, layer)

    @property
    def active(self):
        n = K.layers(self._o._name(), "attr")
        return Layer(self._o, "attr", n[0]) if n else None

    @active.setter
    def active(self, v):
        pass


# ---------------------------------------------------------------- materials


class IDMaterials(bpy_prop_collection):
    """`data.materials` of a mesh, curve or text."""

    __slots__ = ()

    def _list(self):
        return K.get(self._o._k, self._o.name, "materials")

    def _names(self):
        return [n or "" for n in self._list()]

    def _make(self, name, i):
        return by_name("materials", name) if name else None

    def _put(self, l):
        K.set(self._o._k, self._o._n, "materials", l)

    def __setitem__(self, i, m):
        l = self._list()
        if not isinstance(i, int):
            raise TypeError("materials[index] = material: the index is a number")
        if not -len(l) <= i < len(l):
            raise IndexError(f"bpy_prop_collection[index]: index {i} out of range, size {len(l)}; use materials.append(material)")
        l[i] = _mat(m)
        self._put(l)

    def append(self, material):
        self._put(self._list() + [_mat(material)])

    def pop(self, index=-1, update_data=True):
        l = self._list()
        if not l or not -len(l) <= index < len(l):
            raise IndexError("materials.pop(): index out of range")
        n = l.pop(index)
        self._put(l)
        return by_name("materials", n) if n else None

    def clear(self):
        self._put([])

    def __contains__(self, m):
        return m in self._names() if isinstance(m, str) else getattr(m, "_n", None) in self._list()


def _mat(m):
    if m is None:
        return None
    if getattr(m, "_k", None) != "materials":
        raise TypeError(f"IDMaterials.append(): error with argument 1, \"material\" -  Function.material expected a Material type, not {type(m).__name__}")
    return m.name


# ---------------------------------------------------------------- shape keys


class ShapeKeyPoint(LayerElem):
    __slots__ = ()
    co = Three(_what)


class ShapeKey(bpy_struct):
    """A shape key. Its value lives on the object, so this knows one."""

    __slots__ = ("_mesh", "_name")

    def __init__(self, mesh, name, ob=None):
        self._mesh = mesh
        self._name = name
        self._id = ob or _user(mesh)
        self._p = ""

    @property
    def name(self):
        return self._name

    @name.setter
    def name(self, v):
        v_ = K.layer_rename(self._mesh._name(), "key", self._name, v)
        if self._id is not None and self._name in K.keys("objects", self._id._n, "shape_keys"):
            K.map_rename("objects", self._id._n, "shape_keys", self._name, v_)
        self._name = v_

    def _path(self):
        return f"shape_keys{quote(self._name)}"

    @property
    def value(self):
        if self._id is None:
            return 0.0
        return K.find("objects", self._id._n, self._path()) or 0.0

    @value.setter
    def value(self, v):
        if not isinstance(v, (int, float)):
            raise TypeError(f"bpy_struct: item.attr = val: ShapeKey.value expected a float type, not {type(v).__name__}")
        if self._id is None:
            raise RuntimeError("ShapeKey.value: make an object with this mesh first, in Genga the value belongs to the object")
        K.map_set("objects", self._id._n, "shape_keys", self._name, min(max(float(v), self.slider_min), self.slider_max))

    @property
    def data(self):
        return Column(self._mesh, f"key:{self._name}", ShapeKeyPoint, 0, ("co",))

    points = data

    @property
    def relative_key(self):
        n = K.layers(self._mesh._name(), "key")
        return ShapeKey(self._mesh, n[0], self._id)

    @relative_key.setter
    def relative_key(self, k):
        if k is not None and k.name != K.layers(self._mesh._name(), "key")[0]:
            note("shape keys relative to another key than the first", "")

    def path_from_id(self, property=""):
        return f"key_blocks{quote(self._name)}" + (f".{property}" if property else "")

    def __eq__(self, o):
        return isinstance(o, ShapeKey) and o._mesh is self._mesh and o._name == self._name

    def __hash__(self):
        return hash(self._name)

    def __repr__(self):
        return f"bpy.data.shape_keys['Key'].key_blocks[{self._name!r}]"


ghosts(ShapeKey, "ShapeKey")


def _user(mesh):
    for n in K.names("objects"):
        if K.get("objects", n, "type") == "MESH" and K.get("objects", n, "data") == mesh._n:
            return by_name("objects", n)
    return None


class KeyBlocks(bpy_prop_collection):
    __slots__ = ()

    def _names(self):
        return K.layers(self._o._mesh._name(), "key")

    def _make(self, name, i):
        return ShapeKey(self._o._mesh, name, self._o._id)


class Key(bpy_struct):
    """`mesh.shape_keys`"""

    __slots__ = ("_mesh",)
    _k = "shape_keys"
    name = "Key"

    def __init__(self, mesh, ob=None):
        self._mesh = mesh
        self._id = ob or _user(mesh)
        self._p = ""

    @property
    def user(self):
        return self._mesh

    @property
    def key_blocks(self):
        return KeyBlocks(self)

    @property
    def reference_key(self):
        return self.key_blocks[0]

    @property
    def animation_data(self):
        from ._anim import key_animation_data

        return key_animation_data(self._id) if self._id else None

    def animation_data_create(self):
        from ._anim import KeyAnimData

        return KeyAnimData(self._id)

    def animation_data_clear(self):
        d = self.animation_data
        if d is not None:
            if d.action is not None:
                d.action.fcurves.clear()
            for x in list(d.drivers):
                d.drivers.remove(x)

    def keyframe_insert(self, data_path, index=-1, frame=None, group="", **k):
        return self._id.keyframe_insert(_key_path(data_path), index, frame, group)

    def driver_add(self, path, index=-1):
        return self._id.driver_add(_key_path(path), index)

    def __eq__(self, o):
        return isinstance(o, Key) and o._mesh is self._mesh

    def __hash__(self):
        return hash(self._mesh)

    def __repr__(self):
        return "bpy.data.shape_keys['Key']"


def _key_path(p):
    return p.replace("key_blocks[", "shape_keys[").replace("].value", "]")


ghosts(Key, "Key")


# ---------------------------------------------------------------- the mesh


class Mesh(ID):
    """bpy.types.Mesh"""

    __slots__ = ()

    def _name(self):
        n = self._n
        if n is None:
            raise gone(self)
        if n in _build:
            _build.pop(n).finish(self)
        return n

    vertices = property(MeshVertices)
    edges = property(MeshEdges)
    loops = property(MeshLoops)
    polygons = property(MeshPolygons)
    uv_layers = property(lambda s: UVLoopLayers(s, "uv"))
    color_attributes = property(lambda s: ColorAttributes(s, "color"))
    vertex_colors = property(lambda s: LoopColors(s, "color"))
    attributes = property(lambda s: AttributeGroup(s, "attr"))
    materials = property(IDMaterials)
    corner_normals = property(lambda s: Column(s, "corner_normal", FloatVectorAttributeValue, 3, ("vector",)))
    vertex_normals = property(lambda s: Column(s, "vert_normal", FloatVectorAttributeValue, 0, ("vector",)))
    polygon_normals = property(lambda s: Column(s, "face_normal", FloatVectorAttributeValue, 2, ("vector",)))
    normals_domain = property(lambda s: "CORNER" if any(K.mesh_read(s._name(), "face_smooth")) else "FACE")

    @property
    def uv_layer_stencil(self):
        return self.uv_layers.active

    @property
    def shape_keys(self):
        return Key(self) if K.layers(self._name(), "key") else None

    @property
    def edge_keys(self):
        e = K.mesh_read(self._name(), "edge_verts")
        return [(a, b) if a < b else (b, a) for a, b in zip(e[::2], e[1::2])]

    @property
    def loop_triangles(self):
        corners, faces = K.mesh_tris(self._name())
        return [MeshLoopTriangle(self, i, tuple(corners[3 * i : 3 * i + 3]), f) for i, f in enumerate(faces)]

    @property
    def loop_triangle_polygons(self):
        return [type("ReadOnlyInteger", (), {"value": f}) for f in K.mesh_tris(self._name())[1]]

    def from_pydata(self, vertices, edges, faces, shade_flat=True):
        """Make the geometry from lists."""
        n = self._name()
        if K.mesh_counts(n)[0]:
            # Blender appends to what is there
            old = K.mesh_counts(n)[0]
            co = K.mesh_read(n, "position")
            fv = K.mesh_read(n, "face_verts")
            st = K.mesh_read(n, "face_start") + [len(fv)]
            ev = K.mesh_read(n, "edge_verts")
            vertices = [co[i : i + 3] for i in range(0, len(co), 3)] + [tuple(v) for v in vertices]
            edges = [ev[i : i + 2] for i in range(0, len(ev), 2)] + [[a + old, b + old] for a, b in edges]
            faces = [fv[a:b] for a, b in zip(st, st[1:])] + [[i + old for i in f] for f in faces]
        try:
            K.mesh_pydata(n, vertices, edges, faces)
        except (RuntimeError, TypeError, ValueError) as e:
            raise type(e)(f"Mesh.from_pydata(vertices, edges, faces): {e}") from None
        if not shade_flat:
            K.mesh_smooth(n, True)

    def update(self, calc_edges=False, calc_edges_loose=False, calc_loop_triangles=False):
        self._name()

    def validate(self, verbose=False, clean_customdata=True):
        """True when something had to be repaired."""
        return K.mesh_check(self._name()) is not None

    def clear_geometry(self):
        _build.pop(self._n, None)
        K.mesh_clear(self._name())

    def transform(self, matrix, shape_keys=False):
        from ._objects import flat

        K.mesh_transform(self._name(), flat(matrix))

    def flip_normals(self):
        K.mesh_flip(self._name())

    def shade_smooth(self):
        K.mesh_smooth(self._name(), True)

    def shade_flat(self):
        K.mesh_smooth(self._name(), False)

    def shade_auto_smooth(self, angle=pi / 6):
        K.mesh_smooth(self._name(), True, angle)

    def set_sharp_from_angle(self, angle=pi):
        K.mesh_smooth(self._name(), True, angle)

    def calc_loop_triangles(self):
        self._name()

    def calc_tangents(self, uvmap=""):
        self._name()

    def calc_smooth_groups(self, use_bitflags=False):
        """Group number of every face; groups end at sharp edges."""
        n = self._name()
        sharp = K.mesh_read(n, "edge_sharp")
        ce = K.mesh_read(n, "corner_edge")
        faces = {}
        count = K.mesh_counts(n)[2]
        st = K.mesh_read(n, "face_start") + [len(ce)]
        for f in range(count):
            for e in ce[st[f] : st[f + 1]]:
                if not sharp[e]:
                    faces.setdefault(e, []).append(f)
        group = [0] * count
        num = 0
        for f in range(count):
            if group[f]:
                continue
            num += 1
            todo = [f]
            group[f] = num
            while todo:
                x = todo.pop()
                for e in ce[st[x] : st[x + 1]]:
                    for y in faces.get(e, ()):
                        if not group[y]:
                            group[y] = num
                            todo.append(y)
        return group, num

    calc_normals = calc_normals_split = free_normals_split = create_normals_split = free_tangents = calc_loop_triangles

    def normals_split_custom_set(self, normals):
        K.mesh_write(self._name(), "corner_normal", [tuple(n) for n in normals])

    def normals_split_custom_set_from_vertices(self, normals):
        normals = [tuple(n) for n in normals]
        K.mesh_write(self._name(), "corner_normal", [normals[v] for v in K.mesh_read(self._name(), "corner_vert")])

    @property
    def has_custom_normals(self):
        return False

    def update_gpu_tag(self):
        pass

    def unit_test_compare(self, mesh=None, threshold=1e-5):
        a, b = self._name(), mesh._name()
        if K.mesh_counts(a) != K.mesh_counts(b):
            return "Number of vertices, edges or faces differs"
        if any(abs(x - y) > threshold for x, y in zip(K.mesh_read(a, "position"), K.mesh_read(b, "position"))):
            return "Vertices differ"
        return "Same"

    def count_selected_items(self):
        n = self._name()
        return tuple(sum(K.mesh_read(n, w)) for w in ("vert_select", "edge_select", "face_select"))

    # removed from Blender in 4.1; many scripts still set them
    @property
    def use_auto_smooth(self):
        return _ghost.get(_key(self), {}).get("auto", False)

    @use_auto_smooth.setter
    def use_auto_smooth(self, v):
        _ghost.setdefault(_key(self), {})["auto"] = bool(v)
        if v and any(K.mesh_read(self._name(), "face_smooth")):
            K.mesh_smooth(self._n, True, self.auto_smooth_angle)

    @property
    def auto_smooth_angle(self):
        return _ghost.get(_key(self), {}).get("angle", pi / 6)

    @auto_smooth_angle.setter
    def auto_smooth_angle(self, v):
        _ghost.setdefault(_key(self), {})["angle"] = v
        if self.use_auto_smooth:
            self.use_auto_smooth = True

    @property
    def is_editmode(self):
        s = K.selection()
        return s["mode"] == "EDIT" and any(K.get("objects", n, "data") == self._n for n in s["objects"])


ghosts(Mesh, "Mesh")
register("meshes", Mesh)


class TempMesh(Mesh):
    """The evaluated mesh of an object. It is not in `bpy.data`; `to_mesh_clear` frees it."""

    __slots__ = ("_ob",)

    @property
    def name(self):
        return self._ob.data.name if self._ob is not None and self._ob.data else "Mesh"

    @property
    def materials(self):
        return [s.material for s in self._ob.material_slots]

    @property
    def users(self):
        return 0

    def copy(self):
        m = Meshes("meshes").new(self.name)
        K.mesh_assign(m._n, self._n)
        m.materials.clear()
        for x in self.materials:
            m.materials.append(x)
        return m

    def __repr__(self):
        return f"<evaluated mesh of {self._ob!r}>"


type.__setattr__(TempMesh, "__name__", "Mesh")
_temps = {}  # object name -> temporary meshes


def temp_mesh(ob, evaluated):
    n = K.mesh_eval(ob.name, bool(evaluated))
    m = TempMesh(n)
    m._ob = ob
    _temps.setdefault(ob._n, []).append(n)
    if len(_temps[ob._n]) > 8:  # `evaluated.data` in a loop
        K.mesh_free(_temps[ob._n].pop(0))
    return m


def free_temp(ob):
    for n in _temps.pop(ob._n, ()):
        K.mesh_free(n)


class Meshes(IDs):
    """`bpy.data.meshes`"""

    __slots__ = ()

    def new(self, name):
        return self._new("meshes", name)

    def new_from_object(self, object, preserve_all_data_layers=False, depsgraph=None):
        ob = getattr(object, "original", object)
        t = K.mesh_eval(ob.name, bool(depsgraph) or object.is_evaluated or ob.type != "MESH")
        d = ob.data
        n = K.mesh_keep(t, d.name if d else "Mesh")
        m = by_name("meshes", n)
        m.materials.clear()
        for s in ob.material_slots:
            m.materials.append(s.material)
        return m
