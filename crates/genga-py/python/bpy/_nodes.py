"""Materials, worlds, node groups and their node trees."""

import _genga as K
from mathutils import Color, Vector, _live

from ._nodedefs import NODES
from ._rna import (
    ID, Arr, Array, Const, Enum, Flag, Ghost, IDs, Num, Prop, Vec, _ghost, _key, bpy_prop_collection, bpy_struct, by_name, closest, enum_error, fail, ghosts, gone, hint, note, quote,
    register, unsupported,
)

_defs = None


def defs():
    """Genga's own node types: {type: [label, category, inputs, outputs, props, prop kinds]}"""
    global _defs
    if _defs is None:
        _defs = K.node_defs()
        for d in _defs.values():
            d[5] = dict(d[5])
    return _defs


ALIAS = {"ShaderNodeBsdfAnisotropic": "ShaderNodeBsdfGlossy"}  # Blender's name -> Genga's
BACK = {v: k for k, v in ALIAS.items()}
OLD_NODES = {
    "ShaderNodeTexMusgrave": "Blender removed it in 4.1; use 'ShaderNodeTexNoise' (its noise_type has the Musgrave types)",
    "ShaderNodeSeparateRGB": "use 'ShaderNodeSeparateColor' (input \"Color\", outputs \"Red\", \"Green\", \"Blue\")",
    "ShaderNodeCombineRGB": "use 'ShaderNodeCombineColor' (inputs \"Red\", \"Green\", \"Blue\", output \"Color\")",
    "ShaderNodeSeparateHSV": "use 'ShaderNodeSeparateColor' with mode = 'HSV'",
    "ShaderNodeCombineHSV": "use 'ShaderNodeCombineColor' with mode = 'HSV'",
    "ShaderNodeBsdfVelvet": "use 'ShaderNodeBsdfSheen'",
}
NOT_HERE = {
    "ShaderNodeBevel": "Use a BEVEL modifier for round edges.",
    "ShaderNodeBsdfMetallic": "Use 'ShaderNodeBsdfPrincipled' with Metallic = 1.0.",
    "ShaderNodeBsdfHair": "Use 'ShaderNodeBsdfPrincipled'.",
    "ShaderNodeBsdfHairPrincipled": "Use 'ShaderNodeBsdfPrincipled'.",
    "ShaderNodeEeveeSpecular": "Use 'ShaderNodeBsdfPrincipled'.",
    "ShaderNodeFloatCurve": "Use 'ShaderNodeValToRGB' (a colour ramp) or 'ShaderNodeMapRange'.",
    "ShaderNodeVectorCurve": "Use 'ShaderNodeRGBCurve' or 'ShaderNodeVectorMath'.",
    "ShaderNodeVectorDisplacement": "Use 'ShaderNodeDisplacement'.",
    "ShaderNodeTexGabor": "Use 'ShaderNodeTexWave' with distortion, or 'ShaderNodeTexNoise'.",
    "ShaderNodeTexIES": "Use a spot light.",
    "ShaderNodeScript": "Build the pattern from Math nodes.",
    "ShaderNodeRadialTiling": "Use 'ShaderNodeVectorMath' and 'ShaderNodeMath'.",
}
# socket names of older Blender versions
OLD_SOCKETS = {
    "ShaderNodeBsdfPrincipled": {
        "Specular": "Specular IOR Level", "Subsurface": "Subsurface Weight", "Transmission": "Transmission Weight", "Emission": "Emission Color", "Clearcoat": "Coat Weight",
        "Clearcoat Roughness": "Coat Roughness", "Clearcoat Normal": "Coat Normal", "Sheen": "Sheen Weight", "Coat": "Coat Weight", "Color": "Base Color",
    },
}
IGNORED = {
    "ShaderNodeBsdfPrincipled": {"Subsurface Color": ("RGBA", [0.8, 0.8, 0.8, 1.0]), "Transmission Roughness": ("VALUE", 0.0)},
}
TYPES = {"FLOAT": "VALUE", "COLOR": "RGBA", "VECTOR": "VECTOR", "SHADER": "SHADER"}
IDNAMES = {
    "VALUE": "NodeSocketFloat", "RGBA": "NodeSocketColor", "VECTOR": "NodeSocketVector", "SHADER": "NodeSocketShader", "INT": "NodeSocketInt", "BOOLEAN": "NodeSocketBool", "STRING": "NodeSocketString",
    "ROTATION": "NodeSocketRotation",
}
MIX = {"FLOAT": "Float", "VECTOR": "Vector", "RGBA": "Color", "ROTATION": "Rotation"}
_socks = {}


def specs(kind, out):
    """[(name, identifier, type, default, shown, Genga's socket or None)] of a node type"""
    r = _socks.get((kind, out))
    if r is None:
        d = defs().get(ALIAS.get(kind, kind))
        have = [s[0] for s in d[3 if out else 2]]
        b = NODES.get(kind)
        if b is None:
            r = [(n, n, TYPES[t], None, 1, n) for n, t in d[3 if out else 2]]
        else:
            r = [(n, i, t, v, e, i if i in have else n if n in have and i in (n, "Fac", "Vector_001") or n in have and kind != "ShaderNodeMix" and not i.endswith("_FLOAT3") else None) for n, i, t, v, e in b[3 if out else 2]]
        _socks[kind, out] = r
    return r


def touch(o):
    """A script changed the nodes of this material; its viewport colour is then no longer copied."""
    _ghost.setdefault((o._k, o._n, ""), {})["nodes"] = True


class NodeSocket(bpy_struct):
    """An input or output of a node"""

    __slots__ = ("node", "is_output", "name", "identifier", "type", "_d", "_e", "_real", "_index")

    def __init__(self, node, out, spec, index):
        self.node = node
        self._id = node._id
        self.is_output = out
        self.name, self.identifier, self.type, self._d, e, self._real = spec
        self._e = bool(e)
        self._index = index
        self._p = f"{node._p}{'outputs' if out else 'inputs'}[{index}]."

    @property
    def enabled(self):
        if self.node._kind != "ShaderNodeMix":
            return self._e
        base, _, t = self.identifier.partition("_")
        return t == ("Float" if base == "Factor" else MIX.get(self.node._read("data_type")))

    @enabled.setter
    def enabled(self, v):
        self._e = bool(v)

    @property
    def _genga(self):
        """The socket's name in the document, or None when Genga has nothing like it."""
        n = self.node
        if n._kind == "ShaderNodeMix":
            base, _, t = self.identifier.partition("_")
            if base == "Factor":
                return "Factor" if t == "Float" else None
            return base if MIX.get(n._read("data_type")) == t else None
        return self._real

    @property
    def is_linked(self):
        k = self._genga
        n = self.node
        if self.is_output:
            return any(l[0] == n._name and l[1] == k for l in n._tree._links())
        return any(l[2] == n._name and l[3] == k for l in n._tree._links())

    @property
    def links(self):
        k = self._genga
        me = self.node._name
        return tuple(NodeLink(self.node._tree, l) for l in self.node._tree._links() if ((l[0], l[1]) if self.is_output else (l[2], l[3])) == (me, k))

    is_unavailable = property(lambda s: not s.enabled)
    is_multi_input = Const(False)
    bl_idname = property(lambda s: IDNAMES.get(s.type, "NodeSocketFloat"))
    label = property(lambda s: s.name)

    def _stored(self):
        k = self._genga
        v = None
        if k is not None:
            v = K.socket_get(*self.node._at, self.node._name, self.is_output, k)
        if v is None:
            v = _ghost.get(_key(self), {}).get("v", self._d)
        if v is None:
            v = {"VALUE": 0.0, "RGBA": [0.0, 0.0, 0.0, 1.0], "VECTOR": [0.0, 0.0, 0.0]}.get(self.type)
        return v

    def _store(self, v):
        t = self.type
        k = self._genga
        if t in ("RGBA", "VECTOR", "ROTATION"):
            size = 4 if t == "RGBA" else 3
            if isinstance(v, (int, float)):
                if self.name == "Specular Tint":  # a number before Blender 4.0
                    v = [1.0, 1.0, 1.0, 1.0]
                elif t == "RGBA":
                    raise TypeError(f"bpy_struct: item.attr = val: NodeSocketColor.default_value expected a sequence of 4 numbers, not {type(v).__name__} (\"{self.name}\" is a colour: (r, g, b, 1.0))")
                else:
                    v = [v] * 3
            try:
                v = [float(x) for x in v]
            except TypeError:
                raise TypeError(f"bpy_struct: item.attr = val: \"{self.name}\".default_value expected a sequence of {size} numbers, not {type(v).__name__}") from None
            if len(v) != size:
                raise ValueError(f"bpy_struct: item.attr = val: sequences of dimension 0 should contain {size} items, not {len(v)}" + (f" (\"{self.name}\" is a colour with alpha: use (r, g, b, 1.0))" if size == 4 else ""))
        elif t in ("VALUE", "INT", "BOOLEAN"):
            if not isinstance(v, (int, float)):
                raise TypeError(f"bpy_struct: item.attr = val: NodeSocketFloat.default_value expected a float type, not {type(v).__name__} (\"{self.name}\" is one number)")
        elif t == "SHADER":
            raise AttributeError(f"'NodeSocketShader' object has no attribute 'default_value' (\"{self.name}\" takes a shader: connect one with links.new)")
        touch(self._id)
        if k is None:
            _ghost.setdefault(_key(self), {})["v"] = v
            if self.enabled and v != self._d:
                note(f'the input "{self.name}" of {self.node.bl_label} nodes', "")
        else:
            K.socket_set(*self.node._at, self.node._name, self.is_output, k, v)

    @property
    def default_value(self):
        if self.type == "SHADER":
            raise AttributeError(f"'NodeSocketShader' object has no attribute 'default_value' (\"{self.name}\" takes a shader)")
        v = self._stored()
        if self.type == "RGBA":
            return Arr(self._stored, self._store)
        if self.type in ("VECTOR", "ROTATION"):
            return _SocketVector(self)
        return v

    @default_value.setter
    def default_value(self, v):
        self._store(v)

    def __eq__(self, o):
        return isinstance(o, NodeSocket) and o.node == self.node and o.is_output == self.is_output and o._index == self._index

    def __hash__(self):
        return hash((self._index, self.is_output))

    def __repr__(self):
        return f"{self.node!r}.{'outputs' if self.is_output else 'inputs'}[{self._index}]"


_SocketVector = _live(Vector, lambda s: s._stored(), lambda s, v: s._store(v))
ghosts(NodeSocket, "NodeSocket")


class Sockets(bpy_prop_collection):
    """`node.inputs`, `node.outputs`"""

    __slots__ = ("_out",)

    def __init__(self, node, out):
        self._o = node
        self._out = out

    def _specs(self):
        return self._o._specs(self._out)

    def _names(self):
        return [s[0] for s in self._specs()]

    def _make(self, name, i):
        return NodeSocket(self._o, self._out, self._specs()[i], i)

    def __iter__(self):
        return iter([NodeSocket(self._o, self._out, s, i) for i, s in enumerate(self._specs())])

    def _find(self, k):
        l = self._specs()
        hit = [i for i, s in enumerate(l) if s[0] == k]
        if not hit:
            hit = [i for i, s in enumerate(l) if s[1] == k]
        if not hit and k in ("Fac", "Factor"):
            hit = [i for i, s in enumerate(l) if s[0] in ("Fac", "Factor")]
        if len(hit) > 1:  # the one in use (Mix has A and B for every type of data)
            for i in hit:
                if NodeSocket(self._o, self._out, l[i], i)._genga is not None:
                    return i
        if not hit:
            old = OLD_SOCKETS.get(self._o._kind, {}).get(k)
            if old:
                return self._find(old)
        return hit[0] if hit else None

    def __getitem__(self, k):
        if isinstance(k, str):
            i = self._find(k)
            if i is None:
                g = IGNORED.get(self._o._kind, {}).get(k)
                if g:
                    return NodeSocket(self._o, self._out, (k, k, g[0], g[1], 1, None), 100 + hash(k) % 100)
                n = list(dict.fromkeys(self._names()))
                raise KeyError(f'bpy_prop_collection[key]: key "{k}" not found{hint(k, n)} ({self._o.bl_label} has the {"outputs" if self._out else "inputs"} {", ".join(repr(x) for x in n)})')
            return self._make(k, i)
        return bpy_prop_collection.__getitem__(self, k)

    def __contains__(self, k):
        if isinstance(k, str):
            return self._find(k) is not None
        return isinstance(k, NodeSocket) and k.node == self._o

    def get(self, k, default=None):
        return self[k] if k in self or k in IGNORED.get(self._o._kind, {}) else default

    def new(self, *a, **k):
        raise RuntimeError("Error: Unable to create socket; the sockets of a group come from its interface: group.interface.new_socket(name, in_out='INPUT', socket_type='NodeSocketFloat')")


class _NodeProp:
    """A setting of a node that Genga has too."""

    __slots__ = ("name",)

    def __init__(self, name):
        self.name = name

    def __get__(self, o, t=None):
        return self if o is None else o._read(self.name)

    def __set__(self, o, v):
        o._write(self.name, v)


class _ImageProp:
    def __get__(self, o, t=None):
        if o is None:
            return self
        n = o._read("image")
        return by_name("images", n) if n else None

    def __set__(self, o, v):
        if v is not None and getattr(v, "_k", None) != "images":
            raise TypeError(f"bpy_struct: item.attr = val: {o.bl_idname}.image expected a Image type, not {type(v).__name__} (load one with bpy.data.images.load(path))")
        o._write("image", v.name if v is not None else None)


class _GroupProp:
    def __get__(self, o, t=None):
        if o is None:
            return self
        n = o._read("node_tree")
        return by_name("node_groups", n) if n else None

    def __set__(self, o, v):
        if v is not None and getattr(v, "_k", None) != "node_groups":
            raise TypeError(f"bpy_struct: item.attr = val: ShaderNodeGroup.node_tree expected a NodeTree type, not {type(v).__name__}")
        o._write("node_tree", v.name if v is not None else "")
        if v is not None:
            for s in K.get("node_groups", v.name, "inputs"):
                if s["default"] is not None:
                    K.socket_set(*o._at, o._name, False, s["name"], s["default"])


class _RampProp:
    def __get__(self, o, t=None):
        return self if o is None else ColorRamp(o)


class _CurvesProp:
    def __get__(self, o, t=None):
        return self if o is None else CurveMapping(o)


class Mapping:
    """`node.texture_mapping`: use a Mapping node instead."""

    def __init__(self):
        self.translation = Vector()
        self.rotation = Vector()
        self.scale = Vector((1, 1, 1))


class ImageUser(bpy_struct):
    """`node.image_user`: which frame of a sequence or movie is shown"""

    __slots__ = ("_node",)

    def __init__(self, node):
        self._node = node
        self._id = node._id
        self._p = node._p + "image_user."


ghosts(ImageUser, "ImageUser")


class Node(bpy_struct):
    """bpy.types.Node"""

    __slots__ = ("_tree", "_name", "_kind")
    bl_idname = property(lambda s: s._kind)
    bl_label = property(lambda s: NODES[s._kind][1] if s._kind in NODES else defs()[s._kind][0])
    type = property(lambda s: NODES[s._kind][0] if s._kind in NODES else "CUSTOM")

    def __init__(self, tree, name, kind):
        self._tree = tree
        self._id = tree._id
        self._name = name
        self._kind = kind

    @property
    def _at(self):
        i = self._id
        if i._n is None:
            raise gone(i)
        return i._k, i._n

    @property
    def _p(self):
        return f"node_tree.nodes{quote(self._name)}."

    @_p.setter
    def _p(self, v):
        pass

    def _read(self, field):
        try:
            return K.node_get(*self._at, self._name, field)
        except RuntimeError as e:
            raise ReferenceError(f"StructRNA of type {type(self).__name__} has been removed ({e})") from None

    def _write(self, field, v):
        touch(self._id)
        try:
            K.node_set(*self._at, self._name, field, v)
        except RuntimeError as e:
            names = defs()[ALIAS.get(self._kind, self._kind)][5].get(field)
            if isinstance(names, list):
                if isinstance(v, str):
                    raise enum_error(self._kind, field, v, names) from None
                raise TypeError(f"bpy_struct: item.attr = val: {self._kind}.{field} expected a string enum, not {type(v).__name__}") from None
            raise TypeError(f"{self._kind}.{field}: {e}") from None

    def _specs(self, out):
        k = self._kind
        if k in ("ShaderNodeGroup", "NodeGroupInput", "NodeGroupOutput"):
            if k == "ShaderNodeGroup":
                g = self._read("node_tree")
                l = K.get("node_groups", g, "outputs" if out else "inputs") if g else []
            elif (k == "NodeGroupInput") == out and self._id._k == "node_groups":
                l = K.get("node_groups", self._id._n, "inputs" if out else "outputs")
            else:
                l = []
            return [(s["name"], s["name"], TYPES[s["kind"]], s["default"], 1, s["name"]) for s in l]
        return specs(k, out)

    @property
    def inputs(self):
        return Sockets(self, False)

    @property
    def outputs(self):
        return Sockets(self, True)

    @property
    def name(self):
        return self._name

    @name.setter
    def name(self, v):
        if v != self._name:
            old = self._name
            self._name = K.node_rename(*self._at, old, v)
            _nodes.pop((self._id, old), None)
            _nodes[(self._id, self._name)] = self

    label = _NodeProp("label")
    mute = _NodeProp("mute")

    @property
    def location(self):
        return _NodeLocation(self)

    @location.setter
    def location(self, v):
        v = [float(x) for x in v]
        if len(v) != 2:
            raise ValueError(f"bpy_struct: item.attr = val: sequences of dimension 0 should contain 2 items, not {len(v)} (Node.location is (x, y))")
        self._write("location", v)

    location_absolute = location
    dimensions = property(lambda s: Vector((140.0, 100.0)))

    @property
    def parent(self):
        return _ghost.get(_key(self), {}).get("parent")

    @parent.setter
    def parent(self, v):
        _ghost.setdefault(_key(self), {})["parent"] = v

    internal_links = Const(())

    def __eq__(self, o):
        return isinstance(o, Node) and o._id is self._id and o._name == self._name

    def __hash__(self):
        return hash(self._name)

    def __repr__(self):
        return f"{self._tree!r}.nodes[{self._name!r}]"

    def update(self):
        pass

    def poll(self, tree=None):
        return True

    def socket_value_update(self, context=None):
        pass


_NodeLocation = _live(Vector, lambda n: n._read("location"), lambda n, v: n._write("location", v))
ghosts(Node, "Node")
Node.show_texture = Ghost("show_texture", False)
_nodes = {}  # (datablock, name) -> proxy
_classes = {}


class _DataType(_NodeProp):
    """Mix nodes keep a value for every type of data."""

    __slots__ = ()

    def __set__(self, o, v):
        if v == o._read("data_type"):
            return
        old = [(s, s._stored()) for s in o.inputs if s._genga in ("A", "B")]
        o._write("data_type", v)
        for s, x in old:
            _ghost.setdefault(_key(s), {})["v"] = x
        for s in o.inputs:
            if s._genga in ("A", "B"):
                K.socket_set(*o._at, o._name, False, s._genga, _ghost.get(_key(s), {}).get("v", s._d))


def node_class(kind):
    """A class for each type of node, with the settings it has."""
    c = _classes.get(kind)
    if c is None:
        d = defs().get(ALIAS.get(kind, kind))
        a = {"__slots__": ()}
        for p, what in d[5].items():
            a[p] = {"IMAGE": _ImageProp, "RAMP": _RampProp, "CURVES": _CurvesProp}[what]() if isinstance(what, str) else _NodeProp(p)
        if kind == "ShaderNodeGroup":
            a["node_tree"] = _GroupProp()
        if kind == "ShaderNodeMix":
            a["data_type"] = _DataType("data_type")
        if kind.startswith("ShaderNodeTex"):
            a["texture_mapping"] = a["color_mapping"] = property(lambda s: Mapping())
        if kind in ("ShaderNodeTexImage", "ShaderNodeTexEnvironment"):
            a["image_user"] = property(ImageUser)
        for p, v in NODES.get(kind, (0, 0, 0, 0, {}))[4].items():
            if p not in a:
                a[p] = Ghost(p, v, p in ("only_local", "is_active_output", "target", "factor_mode", "text", "shrink", "label_size"))
        c = _classes[kind] = type(Node)(kind, (Node,), a)
    return c


def node(tree, name, kind):
    kind = BACK.get(kind, kind)
    key = (tree._id, name)
    n = _nodes.get(key)
    if n is None or n._kind != kind:
        n = _nodes[key] = node_class(kind)(tree, name, kind)
    return n


# what new nodes have in Blender 5.3 where Genga's own defaults are others
NEW = {
    "ShaderNodeBlackbody": {"Temperature": 6500.0}, "ShaderNodeBump": {"Distance": 0.001}, "ShaderNodeDisplacement": {"Scale": 0.01}, "ShaderNodeMix": {"Factor": 1.0},
    "ShaderNodeSubsurfaceScattering": {"Scale": 0.005}, "ShaderNodeBsdfPrincipled": {"Subsurface Scale": 0.005},
}


class Nodes(bpy_prop_collection):
    """`tree.nodes`"""

    __slots__ = ()

    def _list(self):
        return K.nodes(*self._o._at)

    def _names(self):
        return [n for n, _ in self._list()]

    def _make(self, name, i):
        return node(self._o, name, self._list()[i][1])

    def __iter__(self):
        return iter([node(self._o, n, k) for n, k in self._list()])

    def __contains__(self, k):
        return (k._name if isinstance(k, Node) else k) in self._names()

    def new(self, type):
        if not isinstance(type, str):
            raise TypeError(f"Nodes.new(): error with argument 1, \"type\" - expected a string type, not {type.__class__.__name__}")
        kind = ALIAS.get(type, type)
        if kind not in defs():
            if type in OLD_NODES:
                raise RuntimeError(f"Error: Node type {type} undefined: {OLD_NODES[type]}")
            if type in NODES:
                raise unsupported(f"node {type}", NOT_HERE.get(type, "Build the look with the other nodes."))
            if type.startswith(("GeometryNode", "FunctionNode")):
                raise unsupported("geometry nodes", "Use modifiers (SCATTER, ARRAY, DISPLACE...) or build the mesh with bmesh.")
            if type.startswith("CompositorNode"):
                raise RuntimeError(f"Error: Cannot add node of type {type} to node tree '{self._o.name}'")
            raise RuntimeError(f"Error: Node type {type} undefined{hint(type, [*defs(), *NODES])}")
        touch(self._o._id)
        n = node(self._o, K.node_new(*self._o._at, kind), kind)
        for s, v in NEW.get(kind, {}).items():
            K.socket_set(*self._o._at, n._name, False, s, v)
        if kind == "ShaderNodeMix":
            n._write("data_type", "FLOAT")
            for s in ("A", "B"):
                K.socket_set(*self._o._at, n._name, False, s, 0.0)
        return n

    def remove(self, node):
        if not isinstance(node, Node):
            raise TypeError(f"Nodes.remove(): error with argument 1, \"node\" -  Function.node expected a Node type, not {type(node).__name__}")
        touch(self._o._id)
        if not K.node_remove(*self._o._at, node._name):
            raise RuntimeError(f"Error: Unable to locate node '{node._name}' in node tree")
        _nodes.pop((self._o._id, node._name), None)

    def clear(self):
        touch(self._o._id)
        K.nodes_clear(*self._o._at)
        for k in [k for k in _nodes if k[0] is self._o._id]:
            del _nodes[k]

    @property
    def active(self):
        a = _ghost.get(_key(self._o), {}).get("active")
        n = self._list()
        return next((node(self._o, x, k) for x, k in n if x == a), None)

    @active.setter
    def active(self, v):
        _ghost.setdefault(_key(self._o), {})["active"] = v._name if v is not None else None


class NodeLink:
    __slots__ = ("_tree", "_l")
    is_valid = True
    is_muted = False
    is_hidden = False

    def __init__(self, tree, l):
        self._tree = tree
        self._l = l

    from_node = property(lambda s: s._tree.nodes[s._l[0]])
    to_node = property(lambda s: s._tree.nodes[s._l[2]])

    @staticmethod
    def _sock(coll, name):
        for s in coll:
            if s._genga == name:
                return s
        return None

    from_socket = property(lambda s: s._sock(s.from_node.outputs, s._l[1]))
    to_socket = property(lambda s: s._sock(s.to_node.inputs, s._l[3]))

    def __eq__(self, o):
        return isinstance(o, NodeLink) and o._l == self._l

    def __hash__(self):
        return hash(tuple(self._l))

    def __repr__(self):
        return f"<link {self._l[0]}.{self._l[1]} -> {self._l[2]}.{self._l[3]}>"


class NodeLinks(bpy_prop_collection):
    __slots__ = ()

    def _names(self):
        return [None] * len(self._o._links())

    def _make(self, name, i):
        return NodeLink(self._o, self._o._links()[i])

    def new(self, input, output, verify_limits=True, handle_dynamic_sockets=False):
        for s in (input, output):
            if not isinstance(s, NodeSocket):
                raise TypeError(f"NodeLinks.new(): expected two NodeSocket types, got {type(s).__name__}: use node.outputs[\"...\"] and node.inputs[\"...\"]")
        a, b = (input, output) if input.is_output else (output, input)
        if not a.is_output or b.is_output:
            raise RuntimeError(f"Error: Same input/output direction of sockets: \"{input.name}\" and \"{output.name}\" are both {'outputs' if input.is_output else 'inputs'}")
        t = self._o
        touch(t._id)
        ka, kb = a._genga, b._genga
        l = [a.node._name, ka or a.name, b.node._name, kb or b.name]
        if ka is None or kb is None:
            s = a if ka is None else b
            if s.enabled or s.node._kind == "ShaderNodeMix":
                note(f'the {"output" if s.is_output else "input"} "{s.name}" of {s.node.bl_label} nodes' + (f" while data_type is {s.node._read('data_type')}" if s.node._kind == "ShaderNodeMix" else ""), "")
            return NodeLink(t, l)
        K.link_new(*t._at, *l)
        return NodeLink(t, l)

    def remove(self, link):
        touch(self._o._id)
        K.link_remove(*self._o._at, link._l[2], link._l[3])

    def clear(self):
        touch(self._o._id)
        K.link_remove(*self._o._at)


class NodeTree(bpy_struct):
    """The node tree of a material, world or group"""

    __slots__ = ()
    type = Const("SHADER")
    bl_idname = Const("ShaderNodeTree")
    name = property(lambda s: "Shader Nodetree")

    @property
    def _at(self):
        i = self._id
        if i._n is None:
            raise gone(i)
        return i._k, i._n

    def _links(self):
        return K.links(*self._at)

    nodes = property(Nodes)
    links = property(NodeLinks)

    @property
    def animation_data(self):
        return self._id.animation_data

    def animation_data_create(self):
        return self._id.animation_data_create()

    def animation_data_clear(self):
        self._id.animation_data_clear()

    def get_output_node(self, target="ALL"):
        for n in self.nodes:
            if n._kind in ("ShaderNodeOutputMaterial", "ShaderNodeOutputWorld"):
                return n
        return None

    def update_tag(self, **k):
        pass

    def update(self):
        pass

    users = Const(1)


# ---------------------------------------------------------------- colour ramps and curves


class ColorRampElement(bpy_struct):
    __slots__ = ("_r", "_i")

    def __init__(self, r, i):
        self._r = r
        self._i = i
        self._id = r._n._id
        self._p = f"{r._n._p}color_ramp.elements[{i}]."

    def _field(self, f):
        return self._r._read()["elements"][self._i][f]

    def _set_field(self, f, v):
        r = self._r._read()
        r["elements"][self._i][f] = v
        self._r._write(r)

    @property
    def position(self):
        return self._field("position")

    @position.setter
    def position(self, v):
        self._set_field("position", min(max(float(v), 0.0), 1.0))

    @property
    def color(self):
        return Arr(lambda: self._field("color"), lambda v: self._set_field("color", v))

    @color.setter
    def color(self, v):
        v = [float(x) for x in v]
        if len(v) != 4:
            raise ValueError(f"bpy_struct: item.attr = val: sequences of dimension 0 should contain 4 items, not {len(v)} (a ramp colour has alpha: (r, g, b, 1.0))")
        self._set_field("color", v)

    @property
    def alpha(self):
        return self._field("color")[3]

    @alpha.setter
    def alpha(self, v):
        c = self._field("color")
        c[3] = v
        self._set_field("color", c)

    def __eq__(self, o):
        return isinstance(o, ColorRampElement) and (o._id, o._p) == (self._id, self._p)

    def __hash__(self):
        return hash(self._p)


class ColorRampElements(bpy_prop_collection):
    __slots__ = ()

    def _names(self):
        return [None] * len(self._o._read()["elements"])

    def _make(self, name, i):
        return ColorRampElement(self._o, i)

    def new(self, position):
        r = self._o._read()
        c = list(self._o.evaluate(position))
        e = r["elements"]
        i = next((i for i, x in enumerate(e) if x["position"] > position), len(e))
        if len(e) >= 32:
            raise RuntimeError("Error: Unable to add element to colorband (limit 32)")
        e.insert(i, dict(position=position, color=c))
        self._o._write(r)
        return ColorRampElement(self._o, i)

    def remove(self, element):
        r = self._o._read()
        if len(r["elements"]) < 2:
            raise RuntimeError("Error: Unable to remove element from colorband: a ramp keeps at least one")
        del r["elements"][element._i]
        self._o._write(r)


class ColorRamp(bpy_struct):
    """`node.color_ramp`"""

    __slots__ = ("_n",)

    def __init__(self, node):
        self._n = node
        self._id = node._id
        self._p = node._p + "color_ramp."

    def _read(self):
        return self._n._read("color_ramp")

    def _write(self, v):
        self._n._write("color_ramp", v)

    elements = property(ColorRampElements)

    @property
    def interpolation(self):
        return self._read()["interpolation"]

    @interpolation.setter
    def interpolation(self, v):
        names = ("EASE", "CARDINAL", "LINEAR", "B_SPLINE", "CONSTANT")
        if v not in names:
            raise enum_error("ColorRamp", "interpolation", v, names)
        r = self._read()
        r["interpolation"] = v
        self._write(r)

    def evaluate(self, position):
        r = self._read()
        e = sorted(r["elements"], key=lambda x: x["position"])
        if position <= e[0]["position"]:
            return tuple(e[0]["color"])
        for a, b in zip(e, e[1:]):
            if position <= b["position"]:
                if r["interpolation"] == "CONSTANT":
                    return tuple(a["color"] if position < b["position"] else b["color"])
                t = (position - a["position"]) / ((b["position"] - a["position"]) or 1.0)
                if r["interpolation"] == "EASE":
                    t = t * t * (3 - 2 * t)
                return tuple(x + (y - x) * t for x, y in zip(a["color"], b["color"]))
        return tuple(e[-1]["color"])


ghosts(ColorRamp, "ColorRamp")


class CurveMapPoint:
    def __init__(self, c, i):
        self._c = c
        self._i = i
        self.handle_type = "AUTO"
        self.select = False

    @property
    def location(self):
        return Vector(self._c._pts()[self._i])

    @location.setter
    def location(self, v):
        p = self._c._pts()
        p[self._i] = [float(v[0]), float(v[1])]
        self._c._put(p)


class CurveMapPoints(list):
    def new(self, x, y):
        p = self._c._pts() + [[float(x), float(y)]]
        p.sort()
        self._c._put(p)
        return CurveMapPoint(self._c, p.index([float(x), float(y)]))

    def remove(self, point):
        p = self._c._pts()
        del p[point._i]
        self._c._put(p)


class CurveMap:
    def __init__(self, m, i):
        self._m = m
        self._i = i

    def _pts(self):
        return self._m._n._read("mapping")["curves"][self._i]

    def _put(self, p):
        v = self._m._n._read("mapping")
        v["curves"][self._i] = p
        self._m._n._write("mapping", v)

    @property
    def points(self):
        l = CurveMapPoints(CurveMapPoint(self, i) for i in range(len(self._pts())))
        l._c = self
        return l


class CurveMapping(bpy_struct):
    """`node.mapping` of RGB Curves"""

    __slots__ = ("_n",)

    def __init__(self, node):
        self._n = node
        self._id = node._id
        self._p = node._p + "mapping."

    @property
    def curves(self):
        return [CurveMap(self, i) for i in range(4)]

    def update(self):
        pass

    initialize = reset_view = update


ghosts(CurveMapping, "CurveMapping")


# ---------------------------------------------------------------- the datablocks that have trees


class _Tree:
    __slots__ = ()

    def __get__(self, o, t=None):
        return self if o is None else NodeTree(o, "node_tree.")

    def __set__(self, o, v):
        raise AttributeError('bpy_struct: attribute "node_tree" is read-only')


class _CyclesMaterial(bpy_struct):
    __slots__ = ()
    displacement_method = Ghost("displacement_method", "BUMP")
    emission_sampling = Ghost("emission_sampling", "AUTO")
    use_transparent_shadow = Ghost("use_transparent_shadow", True)
    use_bump_map_correction = Ghost("use_bump_map_correction", True)
    homogeneous_volume = Ghost("homogeneous_volume", False)
    volume_sampling = Ghost("volume_sampling", "MULTIPLE_IMPORTANCE")
    volume_interpolation = Ghost("volume_interpolation", "LINEAR")
    volume_step_rate = Ghost("volume_step_rate", 1.0)
    sample_as_light = Ghost("sample_as_light", True)


class Material(ID):
    """bpy.types.Material"""

    __slots__ = ()
    node_tree = _Tree()

    @property
    def use_nodes(self):
        return True

    @use_nodes.setter
    def use_nodes(self, v):
        pass

    @property
    def diffuse_color(self):
        d = lambda: K.get("materials", self._n, "diffuse_color") or [0.8, 0.8, 0.8, 1.0]
        return Arr(d, lambda v: K.set("materials", self._n, "diffuse_color", v))

    @diffuse_color.setter
    def diffuse_color(self, v):
        v = [float(x) for x in v]
        if len(v) != 4:
            raise ValueError(f"bpy_struct: item.attr = val: sequences of dimension 0 should contain 4 items, not {len(v)} (Material.diffuse_color is (r, g, b, a))")
        K.set("materials", self.name, "diffuse_color", v)

    cycles = property(lambda s: _CyclesMaterial(s, "cycles."))
    grease_pencil = Const(None)
    is_grease_pencil = Const(False)

    def inline_shader_nodes(self):
        pass


ghosts(Material, "Material")
register("materials", Material)


def viewport_to_nodes():
    """A new material that only got a viewport colour looks like that in the render too."""
    for n in K.names("materials"):
        c = K.get("materials", n, "diffuse_color")
        g = _ghost.get(("materials", n, ""), {})
        if g.get("nodes") or not g.get("new") or (c is None and "metallic" not in g and "roughness" not in g):
            continue
        p = next((x for x, k in K.nodes("materials", n) if k == "ShaderNodeBsdfPrincipled"), None)
        if p:
            if c is not None:
                K.socket_set("materials", n, p, False, "Base Color", c[:3] + [1.0])
                if c[3] < 1.0:
                    K.socket_set("materials", n, p, False, "Alpha", c[3])
            for a, s in (("metallic", "Metallic"), ("roughness", "Roughness")):
                if a in g:
                    K.socket_set("materials", n, p, False, s, g[a])
        g["new"] = False


class Materials(IDs):
    __slots__ = ()

    def new(self, name):
        m = self._new("materials", name)
        _ghost.setdefault(("materials", m._n, ""), {})["new"] = True
        return m

    def create_gpencil_data(self, m):
        raise unsupported("Grease Pencil", "Use curves with a bevel, or the toon engine's line art.")


class _MistSettings(bpy_struct):
    __slots__ = ()
    use_mist = Flag()
    start = Num("mist_start")
    depth = Num("mist_depth")


ghosts(_MistSettings, "WorldMistSettings")


class _CyclesWorld(bpy_struct):
    __slots__ = ()
    sampling_method = Ghost("sampling_method", "AUTOMATIC")
    sample_map_resolution = Ghost("sample_map_resolution", 1024)
    max_bounces = Ghost("max_bounces", 1024)
    homogeneous_volume = Ghost("homogeneous_volume", False)


class World(ID):
    """bpy.types.World"""

    __slots__ = ()
    node_tree = _Tree()
    use_nodes = Material.use_nodes
    mist_settings = property(lambda s: _MistSettings(s, ""))
    cycles = property(lambda s: _CyclesWorld(s, "cycles."))

    def _bg(self):
        return next((n for n in self.node_tree.nodes if n._kind == "ShaderNodeBackground"), None)

    @property
    def color(self):
        b = self._bg()
        if b is None:
            return Color((0.05, 0.05, 0.05))
        return _WorldColor(b)

    @color.setter
    def color(self, v):
        b = self._bg()
        if b is not None and not b.inputs[0].is_linked:
            b.inputs[0].default_value = [*list(v)[:3], 1.0]


_WorldColor = _live(Color, lambda b: b.inputs[0]._stored()[:3], lambda b, v: b.inputs[0]._store([*v, 1.0]))
ghosts(World, "World")
register("worlds", World)


# ---------------------------------------------------------------- groups


class InterfaceSocket(bpy_struct):
    """A socket of a node group's interface"""

    __slots__ = ("in_out", "_i")
    item_type = "SOCKET"

    def __init__(self, group, side, i):
        self._id = group
        self.in_out = side
        self._i = i
        self._p = f"{'inputs' if side == 'INPUT' else 'outputs'}[{i}]."

    @property
    def name(self):
        return self._get("name")

    @name.setter
    def name(self, v):
        old = self.name
        self._set("name", v)
        g = self._id._n
        # links inside and outside follow the name
        inner = "NodeGroupInput" if self.in_out == "INPUT" else "NodeGroupOutput"
        for k in ("materials", "worlds", "node_groups"):
            for n in K.names(k):
                for x, t in K.nodes(k, n):
                    mine = t == "ShaderNodeGroup" and K.node_get(k, n, x, "node_tree") == g or t == inner and k == "node_groups" and n == g
                    if not mine:
                        continue
                    for l in K.links(k, n):
                        out = l[0] == x and l[1] == old and (t == "NodeGroupInput" or self.in_out == "OUTPUT" and t == "ShaderNodeGroup")
                        inn = l[2] == x and l[3] == old and (t == "NodeGroupOutput" or self.in_out == "INPUT" and t == "ShaderNodeGroup")
                        if out or inn:
                            K.link_remove(k, n, l[2], l[3])
                            K.link_new(k, n, l[0], v if out else l[1], l[2], v if inn else l[3])

    identifier = property(lambda s: s.name)
    socket_type = property(lambda s: IDNAMES[TYPES[s._get("kind")]])
    bl_socket_idname = socket_type

    @property
    def default_value(self):
        v = self._get("default")
        if isinstance(v, list):
            return Arr(lambda: self._get("default"), lambda v: self._set("default", v))
        return v if v is not None else 0.0

    @default_value.setter
    def default_value(self, v):
        self._set("default", list(v) if hasattr(v, "__iter__") else v)

    min_value = Ghost("min_value", -3.4e38)
    max_value = Ghost("max_value", 3.4e38)
    description = Ghost("description", "")
    subtype = Ghost("subtype", "NONE")
    hide_value = Ghost("hide_value", False)
    hide_in_modifier = Ghost("hide_in_modifier", False)
    default_input = Ghost("default_input", "VALUE")
    attribute_domain = Ghost("attribute_domain", "POINT")
    position = property(lambda s: s._i)


SOCKET_KIND = {"Float": "FLOAT", "Int": "FLOAT", "Bool": "FLOAT", "Color": "COLOR", "Vector": "VECTOR", "Shader": "SHADER"}


def _socket_kind(t):
    if not isinstance(t, str) or not t.startswith("NodeSocket"):
        raise TypeError(f"new_socket(): socket_type \"{t}\" is unknown; use 'NodeSocketFloat', 'NodeSocketColor', 'NodeSocketVector' or 'NodeSocketShader'")
    for k, v in SOCKET_KIND.items():
        if t[10:].startswith(k):
            return v
    raise unsupported(f"socket type {t} in shader groups", "Use 'NodeSocketFloat', 'NodeSocketColor', 'NodeSocketVector' or 'NodeSocketShader'.")


class _Interface:
    """`group.interface`"""

    def __init__(self, g):
        self._g = g

    def new_socket(self, name, description="", in_out="INPUT", socket_type="NodeSocketFloat", parent=None):
        if in_out not in ("INPUT", "OUTPUT"):
            raise TypeError(f'NodeTreeInterface.new_socket(): enum "{in_out}" not found in (\'INPUT\', \'OUTPUT\')')
        kind = _socket_kind(socket_type)
        side = "inputs" if in_out == "INPUT" else "outputs"
        l = K.get("node_groups", self._g.name, side)
        names = [s["name"] for s in l]
        from ._objects import unique

        d = {"FLOAT": 0.0, "COLOR": [0.8, 0.8, 0.8, 1.0], "VECTOR": [0.0, 0.0, 0.0]}.get(kind)
        l.append(dict(name=unique(name, names), kind=kind, default=d))
        K.set("node_groups", self._g._n, side, l)
        return InterfaceSocket(self._g, in_out, len(l) - 1)

    def new_panel(self, name, description="", default_closed=False):
        note("panels in node groups", "")
        return None

    @property
    def items_tree(self):
        g = self._g
        return _ByName([InterfaceSocket(g, "OUTPUT", i) for i in range(K.len("node_groups", g.name, "outputs"))] + [InterfaceSocket(g, "INPUT", i) for i in range(K.len("node_groups", g._n, "inputs"))])

    def remove(self, item, move_content_to_parent=True):
        K.list_remove("node_groups", self._g.name, "inputs" if item.in_out == "INPUT" else "outputs", item._i)

    def clear(self):
        K.set("node_groups", self._g.name, "inputs", [])
        K.set("node_groups", self._g.name, "outputs", [])

    active = None
    active_index = 0


class _ByName(list):
    def __getitem__(self, k):
        if isinstance(k, str):
            for x in self:
                if x.name == k:
                    return x
            raise KeyError(f'bpy_prop_collection[key]: key "{k}" not found{hint(k, [x.name for x in self])}')
        return list.__getitem__(self, k)

    def get(self, k, default=None):
        return next((x for x in self if x.name == k), default)

    def keys(self):
        return [x.name for x in self]


class _Side(_ByName):
    """`group.inputs` of Blender 3"""

    def new(self, type, name):
        return _Interface(self._g).new_socket(name, in_out=self._s, socket_type=type)

    def clear(self):
        K.set("node_groups", self._g.name, "inputs" if self._s == "INPUT" else "outputs", [])


def _side(s):
    def get(g):
        l = _Side(InterfaceSocket(g, s, i) for i in range(K.len("node_groups", g.name, "inputs" if s == "INPUT" else "outputs")))
        l._g = g
        l._s = s
        return l

    return property(get)


class ShaderNodeTree(ID):
    """A node group"""

    __slots__ = ()
    type = Const("SHADER")
    bl_idname = Const("ShaderNodeTree")
    interface = property(_Interface)
    inputs = _side("INPUT")
    outputs = _side("OUTPUT")
    nodes = property(Nodes)
    links = property(NodeLinks)
    _at = NodeTree.__dict__["_at"]
    _links = NodeTree._links
    is_modifier = Const(False)

    def update(self):
        pass


register("node_groups", ShaderNodeTree)


class NodeGroups(IDs):
    __slots__ = ()

    def new(self, name, type):
        if type == "ShaderNodeTree":
            return self._new("node_groups", name)
        if type == "GeometryNodeTree":
            raise unsupported("geometry nodes", "Use modifiers (SCATTER, ARRAY, DISPLACE...) or build the mesh with bmesh.")
        if type == "CompositorNodeTree":
            from ._scene import FakeTree

            note("a compositor", "colour and glow are in genga.ops.render.settings(bloom=..., vignette=...)")
            return FakeTree(name)
        names = ("ShaderNodeTree", "GeometryNodeTree", "CompositorNodeTree", "TextureNodeTree")
        raise TypeError(f'BlendDataNodeTrees.new(): error with argument 2, "type" -  enum "{type}" not found in {names}{hint(type, names)}')


def blender_path(id, path):
    """`node_tree.nodes["X"].inputs["Roughness"].default_value` -> `nodes["X"].inputs[2].default_value`"""
    from ._rna import _segments

    s = _segments(path)
    out = "nodes" + quote(s[2][1])
    if len(s) > 4 and s[3][1] in ("inputs", "outputs") and isinstance(s[4][1], str):
        n = NodeTree(id, "node_tree.").nodes.get(s[2][1])
        if n is not None:
            for x in getattr(n, s[3][1]):
                if x._genga == s[4][1]:
                    out += f".{s[3][1]}[{x._index}]"
                    break
            s = s[5:]
    else:
        s = s[3:]
    for k, x in s:
        out += f".{x}" if k == "." else f"[{x}]" if isinstance(x, int) else quote(x)
    return out
