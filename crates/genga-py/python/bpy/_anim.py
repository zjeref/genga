"""Keyframes, actions, F-curves, drivers and the NLA."""

import re

import _genga as K
from mathutils import Vector, _live

from ._rna import (
    ID, Const, Enum, Flag, Ghost, IDs, Num, Prop, Read, Text, _ghost, _key, _segments, bpy_prop_collection, bpy_struct, by_name, enum_error, fill, ghosts, gone, hint, note, quote, register,
    unsupported,
)

ANIMATED = ("objects", "meshes", "curves", "texts", "lights", "cameras", "materials", "worlds", "node_groups", "scene")
new_interpolation = "BEZIER"  # bpy.context.preferences.edit.keyframe_new_interpolation_type


def place(o, path):
    """(datablock, Genga's path, index or None, function for the values) of a Blender data path."""
    if not isinstance(path, str):
        raise TypeError(f"bpy_struct.keyframe_insert(): error with argument 1, \"data_path\" - expected a string type, not {type(path).__name__}")
    i = o._id
    if i._n is None:
        raise gone(i)
    index = None
    m = re.match(r"(.*)\[(\d+)\]$", path)
    if m and not m.group(1).endswith(("inputs", "outputs", "elements", "splines", "points", "modifiers", "constraints", "material_slots")):
        path, index = m.group(1), int(m.group(2))
    k = path.rpartition(".")
    if k[2] in ("x", "y", "z") and k[0]:
        path, index = k[0], "xyz".index(k[2])
    full = o._p + path
    if type(o).__name__ == "ShapeKey":
        if path != "value":
            raise TypeError(f'bpy_struct.keyframe_insert() property "{path}" not animatable')
        return i, o._path(), index
    if full.startswith("key_blocks["):
        full = full.replace("key_blocks[", "shape_keys[").replace("].value", "]")
    if i._k in ("materials", "worlds", "node_groups") and (full.startswith("nodes[") or full.startswith("node_tree.nodes[")):
        full = _node_path(i, full if full.startswith("node_tree.") else "node_tree." + full)
    if i._k == "objects" and full.startswith("modifiers["):
        # nested groups of Blender are flat in Genga
        full = full.replace("].settings.", "].").replace("].collision_settings.", "].")
    s = full.split(".")[-1]
    d = _descriptor(o, path)
    if isinstance(d, Prop) and d.path and d.path != s:
        full = full[: len(full) - len(s)] + d.path
    return i, full, index


def _descriptor(o, path):
    """The property a path ends at, as this package defines it."""
    try:
        s = _segments(path)
        for kind, x in s[:-1]:
            o = getattr(o, x) if kind == "." else o[x]
        kind, x = s[-1]
        return getattr(type(o), x, None) if kind == "." else None
    except (AttributeError, KeyError, IndexError, TypeError):
        return None


def _node_path(i, full):
    """`node_tree.nodes["X"].inputs[2].default_value` with the name Genga has for the socket"""
    from ._nodes import NodeTree

    s = _segments(full)
    if len(s) < 5 or s[3][1] not in ("inputs", "outputs"):
        return full
    n = NodeTree(i, "node_tree.").nodes[s[2][1]] if i._k != "node_groups" else i.nodes[s[2][1]]
    sock = getattr(n, s[3][1])[s[4][1]]
    k = sock._genga
    if k is None:
        raise unsupported(f'animation of the input "{sock.name}" of {n.bl_label} nodes', "Animate another input.")
    return f"node_tree.nodes{quote(n.name)}.{s[3][1]}{quote(k)}" + "".join(f".{x}" if t == "." else f"[{x!r}]" for t, x in s[5:])


def insert(o, path, index=-1, frame=None, group=""):
    i, full, at = place(o, path)
    if at is None and index is not None and index >= 0:
        at = index
    if frame is None:
        frame = K.get("scene", "Scene", "frame_current")
    v = None
    d = _descriptor(o, path)
    if type(d).__name__ == "_Percent":
        v = None  # the factor is stored, its path is already in `full`
    if isinstance(d, Ghost):
        if i._k == "curves" and d.name == "eval_time":
            _late.append((i._n, frame, o.eval_time))
            return True
        raise TypeError(f'bpy_struct.keyframe_insert() property "{path}" has no effect in Genga and cannot be animated')
    try:
        K.key(i._k, i._n, full, at, float(frame), "CONSTANT" if isinstance(d, Flag) or type(d).__name__ in ("Enum", "Text") else new_interpolation, v)
    except RuntimeError as e:
        raise TypeError(f'bpy_struct.keyframe_insert() property "{path}" not found ({e})') from None
    return True


_late = []  # keys of curve.eval_time: they move what follows the path


def finish():
    """Blender moves followers of a path with the curve's `eval_time`; Genga with the constraint."""
    if not _late:
        return
    users = {}
    for n in K.names("objects"):
        for c in K.get("objects", n, "constraints"):
            if c["type"] == "FOLLOW_PATH" and c["target"]:
                users.setdefault(K.get("objects", c["target"], "data"), []).append((n, c["name"]))
    for curve, frame, v in _late:
        if K.has("curves", curve):
            t = by_name("curves", curve).path_duration or 100
            for ob, c in users.get(curve, ()):
                K.key("objects", ob, f"constraints{quote(c)}.offset_factor", None, float(frame), new_interpolation, [v / t])
    _late.clear()


def delete(o, path, index=-1, frame=None):
    i, full, at = place(o, path)
    if frame is None:
        frame = K.get("scene", "Scene", "frame_current")
    if at is None and index is not None and index >= 0:
        at = index
    return K.unkey(i._k, i._n, full, at, float(frame))


# ---------------------------------------------------------------- animation data


KEYS = "shape_keys["  # curves that belong to `mesh.shape_keys` in Blender, to the object in Genga


def _curves(action):
    """(path, index) of the curves that this view of the action shows."""
    l = K.fcurves(action.name)
    return [c for c in l if c[0].startswith(KEYS) == action._keys] if action._keys or any(c[0].startswith(KEYS) for c in l) else l


def _only_keys(name):
    l = K.fcurves(name)
    return bool(l) and all(c[0].startswith(KEYS) for c in l)


def _has(i, keys=False):
    a = K.find(i._k, i.name, "animation")
    if not a:
        return False
    if keys:
        return any(d["data_path"].startswith(KEYS) for d in a["drivers"]) or bool(a["action"]) and any(c[0].startswith(KEYS) for c in K.fcurves(a["action"]))
    return a["action"] is not None and not _only_keys(a["action"]) or bool(a["nla_tracks"]) or any(not d["data_path"].startswith(KEYS) for d in a["drivers"])


def animation_data(i):
    if i._k not in ANIMATED:
        return None
    if _has(i) or _ghost.get(("anim", i._k, i._n)):
        return AnimData(i)
    return None


def key_animation_data(i):
    """Of `mesh.shape_keys`: the part of the object's animation that moves shape keys."""
    return KeyAnimData(i) if _has(i, True) else None


def clear(i):
    _ghost.pop(("anim", i._k, i._n), None)
    if K.find(i._k, i.name, "animation"):
        for f, v in (("action", None), ("nla_tracks", []), ("drivers", [])):
            K.set(i._k, i._n, "animation." + f, v)


class AnimData(bpy_struct):
    """`id.animation_data`"""

    __slots__ = ()

    def __init__(self, i, path="animation."):
        if i._k not in ANIMATED:
            raise RuntimeError(f"{type(i).__name__} data has no animation in Genga; animate the object instead")
        self._id = i
        self._p = path
        _ghost[("anim", i._k, i._n)] = {"on": True}

    @property
    def action(self):
        n = K.get(self._id._k, self._id.name, "animation.action")
        return by_name("actions", n) if n and not _only_keys(n) else None

    @action.setter
    def action(self, v):
        if v is not None and not isinstance(v, Action):
            raise TypeError(f"bpy_struct: item.attr = val: AnimData.action expected a Action type, not {type(v).__name__}")
        K.set(self._id._k, self._id.name, "animation.action", v.name if v is not None else None)

    @property
    def action_slot(self):
        a = self.action
        return ActionSlot(a, self._id) if a is not None else None

    @action_slot.setter
    def action_slot(self, v):
        pass

    action_slot_handle = property(lambda s: 0 if s.action is None else 1)

    @property
    def action_suitable_slots(self):
        a = self.action
        return [ActionSlot(a, self._id)] if a is not None else []

    @property
    def nla_tracks(self):
        return NlaTracks(self)

    @property
    def drivers(self):
        return Drivers(self)

    use_nla = Ghost("use_nla", True)


ghosts(AnimData, "AnimData")


class KeyAnimData(AnimData):
    __slots__ = ()

    @property
    def action(self):
        n = K.get(self._id._k, self._id.name, "animation.action")
        return _key_actions.setdefault(n, KeyAction(n)) if n else None

    @action.setter
    def action(self, v):
        AnimData.action.fset(self, v)


_key_actions = {}


# ---------------------------------------------------------------- actions


def _user(action):
    """A datablock that uses this action, to show paths as Blender does."""
    for k in ("objects", "materials", "worlds", "lights", "cameras", "curves", "texts", "node_groups", "scene", "meshes"):
        for n in K.names(k):
            a = K.find(k, n, "animation")
            if a and (a["action"] == action or any(s["action"] == action for t in a["nla_tracks"] for s in t["strips"])):
                return by_name(k, n)
    return None


def _shown(action, path):
    from ._rna import _to_blender

    if path.startswith("shape_keys["):
        return "key_blocks" + path[10:] + ".value"
    if path.startswith("node_tree.nodes["):
        u = _user(action)
        return _to_blender(u, path) if u is not None else path[10:]
    return path


def _stored(action, path):
    """Blender's path -> the one in the document"""
    if path.startswith("key_blocks["):
        return path.replace("key_blocks[", "shape_keys[").replace("].value", "]")
    if path.startswith("nodes["):
        u = _user(action)
        return _node_path(u, "node_tree." + path) if u is not None else "node_tree." + path
    return path


class ActionSlot:
    """Actions of Blender 4.4 and later have a slot for each datablock; Genga's have one."""

    __slots__ = ("_a", "_id")

    def __init__(self, a, i=None):
        self._a = a
        self._id = i or _user(a._n)

    handle = 1
    target_id_type = property(lambda s: {"objects": "OBJECT", "materials": "MATERIAL", "scene": "SCENE", "lights": "LIGHT", "cameras": "CAMERA"}.get(s._id._k if s._id else "objects", "OBJECT"))
    name_display = property(lambda s: s._id.name if s._id else s._a.name)
    identifier = property(lambda s: "OB" + s.name_display)

    def users(self):
        return [self._id] if self._id else []

    def __eq__(self, o):
        return isinstance(o, ActionSlot) and o._a is self._a

    def __hash__(self):
        return hash(self._a)


class _Slots(list):
    def new(self, id_type="OBJECT", name=""):
        return ActionSlot(self._a)

    def __getitem__(self, k):
        return list.__getitem__(self, 0 if isinstance(k, str) else k)

    def get(self, k, default=None):
        return self[0]

    active = property(lambda s: s[0])


class _Bag:
    """`strip.channelbag(slot)`"""

    def __init__(self, a):
        self.action = a
        self.slot = ActionSlot(a)
        self.slot_handle = 1

    fcurves = property(lambda s: ActionFCurves(s.action))
    groups = property(lambda s: ActionGroups(s.action))


class _KeyStrip:
    type = "KEYFRAME"

    def __init__(self, a):
        self._a = a

    def channelbag(self, slot=None, ensure=False):
        return _Bag(self._a)

    channelbags = property(lambda s: [_Bag(s._a)])


class _Strips(list):
    def new(self, type="KEYFRAME"):
        return self[0]


class _Layer:
    name = "Layer"

    def __init__(self, a):
        self.strips = _Strips([_KeyStrip(a)])


class _ALayers(list):
    def new(self, name="Layer"):
        return self[0]


class ActionGroups(bpy_prop_collection):
    """Groups of curves: one per bone, one for the transforms"""

    __slots__ = ()

    def _names(self):
        out = {}
        for p, i in K.fcurves(self._o.name):
            m = re.match(r'pose\.bones\["(.*?)"\]', p)
            out[m.group(1) if m else "Object Transforms"] = 1
        return list(out)

    def _make(self, name, i):
        return ActionGroup(self._o, name)

    def new(self, name):
        return ActionGroup(self._o, name)


class ActionGroup:
    def __init__(self, a, name):
        self.name = name
        self._a = a
        self.mute = self.lock = self.select = False

    @property
    def channels(self):
        return [c for c in ActionFCurves(self._a) if (f'["{self.name}"]' in c._path) or (self.name == "Object Transforms" and "pose.bones" not in c._path)]


class Action(ID):
    """bpy.types.Action"""

    __slots__ = ()
    _keys = False
    fcurves = property(lambda s: ActionFCurves(s))
    groups = property(ActionGroups)

    @property
    def slots(self):
        l = _Slots([ActionSlot(self)])
        l._a = self
        return l

    layers = property(lambda s: _ALayers([_Layer(s)]))
    is_action_layered = Const(True)
    is_action_legacy = Const(False)
    is_empty = property(lambda s: not K.fcurves(s.name))

    @property
    def curve_frame_range(self):
        r = [K.keys_co(self.name, p, i) for p, i in K.fcurves(self.name)]
        f = [x for c in r for x in c[::2]]
        return Vector((min(f), max(f))) if f else Vector((0.0, 0.0))

    @property
    def frame_range(self):
        if self.use_frame_range:
            return Vector((self.frame_start, self.frame_end))
        return self.curve_frame_range

    def fcurve_ensure_for_datablock(self, datablock, data_path, index=0, group_name=""):
        ad = datablock.animation_data_create() if datablock.animation_data is None else datablock.animation_data
        if ad.action is None:
            ad.action = self
        return self.fcurves.find(data_path, index=index) or self.fcurves.new(data_path, index=index)

    def flip_with_pose(self, ob):
        raise unsupported("Action.flip_with_pose", "Mirror the values of the curves yourself.")


ghosts(Action, "Action")
register("actions", Action)


class KeyAction(Action):
    """The curves of shape keys in an object's action"""

    __slots__ = ()
    _keys = True


class Actions(IDs):
    __slots__ = ()

    def new(self, name):
        return self._new("actions", name)


class ActionFCurves(bpy_prop_collection):
    __slots__ = ()

    def _names(self):
        return [None] * len(_curves(self._o))

    def _make(self, name, i):
        p, n = _curves(self._o)[i]
        return FCurve(self._o, p, n)

    def __iter__(self):
        return iter([FCurve(self._o, p, n) for p, n in _curves(self._o)])

    def find(self, data_path, index=0):
        for p, n in _curves(self._o):
            if n == index and (p == data_path or _shown(self._o._n, p) == data_path):
                return FCurve(self._o, p, n)
        return None

    def new(self, data_path, index=0, action_group="", group_name=""):
        p = _stored(self._o.name, data_path)
        try:
            K.fcurve_new(self._o._n, p, index)
        except RuntimeError as e:
            raise RuntimeError(f"Error: {e}") from None
        return FCurve(self._o, p, index)

    def ensure(self, data_path, index=0, group_name=""):
        return self.find(data_path, index=index) or self.new(data_path, index=index)

    def remove(self, fcurve):
        K.fcurve_remove(self._o.name, fcurve._path, fcurve.array_index)

    def clear(self):
        for p, i in _curves(self._o):
            K.fcurve_remove(self._o._n, p, i)


class FCurve:
    """bpy.types.FCurve"""

    __slots__ = ("_a", "_path", "_i", "__dict__")
    is_valid = True
    driver = None
    color_mode = "AUTO_RAINBOW"
    is_empty = property(lambda s: not K.keys_len(*s._at))

    def __init__(self, action, path, index):
        self._a = action
        self._path = path
        self._i = index

    @property
    def _at(self):
        return self._a.name, self._path, self._i

    @property
    def data_path(self):
        return _shown(self._a._n, self._path)

    @data_path.setter
    def data_path(self, v):
        p = _stored(self._a.name, v)
        K.fcurve_set(*self._at, "data_path", p)
        self._path = p

    @property
    def array_index(self):
        return self._i

    @array_index.setter
    def array_index(self, v):
        K.fcurve_set(*self._at, "array_index", v)
        self._i = v

    @property
    def id_data(self):
        return self._a

    @property
    def group(self):
        m = re.match(r'pose\.bones\["(.*?)"\]', self._path)
        return ActionGroup(self._a, m.group(1) if m else "Object Transforms")

    @group.setter
    def group(self, v):
        pass

    @property
    def mute(self):
        return K.fcurve_get(*self._at)["mute"]

    @mute.setter
    def mute(self, v):
        K.fcurve_set(*self._at, "mute", bool(v))

    @property
    def extrapolation(self):
        return K.fcurve_get(*self._at)["extrapolation"]

    @extrapolation.setter
    def extrapolation(self, v):
        if v not in ("CONSTANT", "LINEAR"):
            raise enum_error("FCurve", "extrapolation", v, ("CONSTANT", "LINEAR"))
        K.fcurve_set(*self._at, "extrapolation", v)

    @property
    def keyframe_points(self):
        return KeyframePoints(self)

    @property
    def modifiers(self):
        return FModifiers(self)

    def evaluate(self, frame):
        return K.fcurve_eval(*self._at, float(frame))

    def update(self):
        K.fcurve_update(*self._at)

    def range(self):
        c = K.keys_co(*self._at)[::2]
        return Vector((min(c), max(c))) if c else Vector((0.0, 0.0))

    def convert_to_samples(self, start, end):
        v = [(f, self.evaluate(f)) for f in range(start, end + 1)]
        K.keys_remove(*self._at)
        for f, x in v:
            K.keys_insert(*self._at, float(f), x, "LINEAR")

    def bake(self, start, end, step=1.0, remove="IN_RANGE"):
        self.convert_to_samples(int(start), int(end))

    def __eq__(self, o):
        return isinstance(o, FCurve) and o._at == self._at

    def __hash__(self):
        return hash((self._path, self._i))

    def __repr__(self):
        return f"bpy.data.actions[{self._a.name!r}].fcurves[\"{self.data_path}\"][{self._i}]"


class Keyframe:
    __slots__ = ("_c", "_i")
    type = "KEYFRAME"
    select_control_point = select_left_handle = select_right_handle = False

    def __init__(self, c, i):
        self._c = c
        self._i = i

    def _get(self, f):
        return K.key_get(*self._c._at, self._i, f)

    def _put(self, f, v):
        K.key_set(*self._c._at, self._i, f, v)

    def __setattr__(self, n, v):
        if n in ("type", "select_control_point", "select_left_handle", "select_right_handle", "amplitude", "back", "period"):
            return
        object.__setattr__(self, n, v)

    def __eq__(self, o):
        return isinstance(o, Keyframe) and o._c == self._c and o._i == self._i

    def __hash__(self):
        return self._i

    amplitude = back = period = 0.0


def _pair(f):
    cls = _live(Vector, lambda k: k._get(f), lambda k, v: k._put(f, v))

    def put(k, v):
        v = [float(x) for x in v]
        if len(v) != 2:
            raise ValueError(f"bpy_struct: item.attr = val: sequences of dimension 0 should contain 2 items, not {len(v)} (Keyframe.{f} is (frame, value))")
        k._put(f, v)

    return property(cls, put)


def _word(f, names):
    def put(k, v):
        if v not in names:
            raise enum_error("Keyframe", f, v, names)
        k._put(f, v)

    return property(lambda k: k._get(f), put)


INTERPOLATION = ("CONSTANT", "LINEAR", "BEZIER", "SINE", "QUAD", "CUBIC", "QUART", "QUINT", "EXPO", "CIRC", "BACK", "BOUNCE", "ELASTIC")
HANDLES = ("FREE", "ALIGNED", "VECTOR", "AUTO", "AUTO_CLAMPED")
for _f in ("co", "handle_left", "handle_right"):
    type.__setattr__(Keyframe, _f, _pair(_f))
Keyframe.co_ui = Keyframe.co
Keyframe.interpolation = _word("interpolation", INTERPOLATION)
Keyframe.easing = _word("easing", ("AUTO", "EASE_IN", "EASE_OUT", "EASE_IN_OUT"))
Keyframe.handle_left_type = _word("handle_left_type", HANDLES)
Keyframe.handle_right_type = _word("handle_right_type", HANDLES)


class KeyframePoints(bpy_prop_collection):
    __slots__ = ()

    def __len__(self):
        return K.keys_len(*self._o._at)

    def _names(self):
        return [None] * len(self)

    def _make(self, name, i):
        return Keyframe(self._o, i)

    def insert(self, frame, value, options=set(), keyframe_type="KEYFRAME"):
        return Keyframe(self._o, K.keys_insert(*self._o._at, float(frame), float(value), new_interpolation))

    def add(self, count=1):
        K.keys_add(*self._o._at, int(count))

    def remove(self, keyframe, fast=False):
        K.keys_remove(*self._o._at, keyframe._i)

    def clear(self):
        K.keys_remove(*self._o._at)

    def foreach_get(self, attr, seq):
        if attr == "co":
            fill(seq, K.keys_co(*self._o._at))
        else:
            bpy_prop_collection.foreach_get(self, attr, seq)

    def foreach_set(self, attr, seq):
        if attr == "co":
            K.keys_set_co(*self._o._at, seq)
        elif attr == "interpolation" and not isinstance(list(seq)[0], str):
            for k, v in zip(self, seq):
                k.interpolation = INTERPOLATION[v]
        else:
            bpy_prop_collection.foreach_set(self, attr, seq)

    def sort(self):
        K.fcurve_update(*self._o._at)

    handles_recalc = deduplicate = sort


# ---------------------------------------------------------------- curve modifiers

FMODS = {
    "CYCLES": dict(mode_before="REPEAT", mode_after="REPEAT", cycles_before=0, cycles_after=0),
    "NOISE": dict(strength=1.0, scale=1.0, phase=1.0, offset=0.0),
    "STEPPED": dict(frame_step=2.0, frame_offset=0.0),
}
IGNORED = {
    "CYCLES": {}, "NOISE": dict(depth=0, blend_type="REPLACE", lacunarity=2.0, roughness=0.5, use_legacy_noise=False),
    "STEPPED": dict(use_frame_start=False, use_frame_end=False, frame_start=0.0, frame_end=0.0),
}
COMMON = dict(name="", mute=False, show_expanded=True, active=True, use_restricted_range=False, frame_start=0.0, frame_end=0.0, blend_in=0.0, blend_out=0.0, use_influence=False, influence=1.0)


class FModifier:
    __slots__ = ("_c", "_i")

    def __init__(self, c, i):
        object.__setattr__(self, "_c", c)
        object.__setattr__(self, "_i", i)

    def _all(self):
        return K.fcurve_get(*self._c._at)["modifiers"]

    @property
    def type(self):
        return self._all()[self._i]["type"]

    def __getattr__(self, n):
        v = self._all()[self._i]
        if n in v:
            return v[n]
        more = {**COMMON, **IGNORED[v["type"]]}
        if n in more:
            return _ghost.get(("fmod", self._c._at, self._i), {}).get(n, more[n])
        raise AttributeError(f"'FModifier{v['type'].title()}' object has no attribute '{n}'{hint(n, [*v, *more])}")

    def __setattr__(self, n, x):
        l = self._all()
        v = l[self._i]
        if n in v:
            v[n] = x
            K.fcurve_set(*self._c._at, "modifiers", l)
        elif n in COMMON or n in IGNORED[v["type"]]:
            _ghost.setdefault(("fmod", self._c._at, self._i), {})[n] = x
            if n in ("use_restricted_range", "influence", "blend_type") and x not in (False, 1.0, "REPLACE"):
                note(f"F-curve modifiers with {n}", "")
        else:
            raise AttributeError(f"'FModifier{v['type'].title()}' object has no attribute '{n}'{hint(n, [*v, *COMMON])}")


class FModifiers(bpy_prop_collection):
    __slots__ = ()

    def _names(self):
        return [m["type"].title() for m in K.fcurve_get(*self._o._at)["modifiers"]]

    def _make(self, name, i):
        return FModifier(self._o, i)

    def new(self, type):
        if type not in FMODS:
            names = ("GENERATOR", "FNGENERATOR", "ENVELOPE", "CYCLES", "NOISE", "LIMITS", "STEPPED")
            if type in names:
                raise unsupported(f"F-curve modifier {type}", "CYCLES, NOISE and STEPPED work; for a formula use driver_add with an expression of `frame`.")
            raise TypeError(f'FCurveModifiers.new(): error with argument 1, "type" -  enum "{type}" not found in {names}{hint(type, names)}')
        l = K.fcurve_get(*self._o._at)["modifiers"]
        l.append(dict(type=type, **FMODS[type]))
        K.fcurve_set(*self._o._at, "modifiers", l)
        return FModifier(self._o, len(l) - 1)

    def remove(self, modifier):
        l = K.fcurve_get(*self._o._at)["modifiers"]
        del l[modifier._i]
        K.fcurve_set(*self._o._at, "modifiers", l)

    @property
    def active(self):
        n = len(self)
        return FModifier(self._o, n - 1) if n else None


# ---------------------------------------------------------------- drivers

_drivers = {}  # (kind, name, path, index) -> Driver, with what Blender knows about it


class Drivers(bpy_prop_collection):
    __slots__ = ()

    def _list(self):
        i = self._o._id
        keys = isinstance(self._o, KeyAnimData)
        return [d for d in K.find(i._k, i.name, "animation.drivers") or [] if d["data_path"].startswith(KEYS) == keys]

    def _names(self):
        return [None] * len(self._list())

    def _make(self, name, k):
        d = self._list()[k]
        return DriverCurve(self._o._id, d["data_path"], d["array_index"])

    def find(self, data_path, index=0):
        for d in self:
            if d.data_path == data_path and d.array_index == index:
                return d
        return None

    def new(self, data_path, index=0):
        return driver_add(self._o._id, data_path, index)

    def remove(self, d):
        _drop(self._o._id, d._path, d.array_index)


def _drop(i, path, index):
    l = K.find(i._k, i.name, "animation.drivers") or []
    keep = [d for d in l if not (d["data_path"] == path and (index is None or d["array_index"] == index))]
    K.set(i._k, i._n, "animation.drivers", keep)
    return len(keep) < len(l)


def driver_add(o, path, index=-1):
    i, full, at = place(o, path)
    if i._k not in ANIMATED:
        raise RuntimeError(f"{type(i).__name__} data has no drivers in Genga")
    try:
        n = len(K.numbers(i._k, i._n, full))
    except RuntimeError as e:
        raise TypeError(f'bpy_struct.driver_add() property "{path}" not found ({e})') from None
    if at is None and index >= 0:
        at = index
    if at is None and n > 1:
        return [DriverCurve(i, full, k)._new() for k in range(n)]
    if (at or 0) >= n:
        raise TypeError(f'bpy_struct.driver_add() index {at} was given while the array "{path}" has {n} components')
    return DriverCurve(i, full, at or 0)._new()


def driver_remove(o, path, index=-1):
    i, full, at = place(o, path)
    if at is None and index >= 0:
        at = index
    return _drop(i, full, at)


class DriverCurve:
    """The F-curve that holds a driver"""

    __slots__ = ("_id", "_path", "array_index")
    mute = False
    is_valid = True

    def __init__(self, i, path, index):
        self._id = i
        self._path = path
        self.array_index = index

    def _new(self):
        _drop(self._id, self._path, self.array_index)
        _drivers.pop(self._k, None)
        K.list_insert(self._id._k, self._id._n, "animation.drivers", None, dict(data_path=self._path, array_index=self.array_index, expression="0.0", variables=[]))
        return self

    @property
    def _k(self):
        return (self._id._k, self._id._n, self._path, self.array_index)

    @property
    def data_path(self):
        from ._rna import _to_blender

        return _to_blender(self._id, self._path)

    @property
    def driver(self):
        d = _drivers.get(self._k)
        if d is None:
            d = _drivers[self._k] = Driver(self)
            for x in K.find(self._id._k, self._id.name, "animation.drivers") or []:
                if x["data_path"] == self._path and x["array_index"] == self.array_index:
                    d.__dict__["expression"] = x["expression"]
                    for v in x["variables"]:
                        w = DriverVariable(d, v["name"])
                        d.variables.append(w)
                        w.targets[0].__dict__.update(id=by_name(v["id_type"], v["id"]) if v["id"] and K.has(v["id_type"], v["id"]) else None, data_path=v["data_path"])
        return d

    modifiers = ()
    keyframe_points = ()

    def update(self):
        pass


class Driver:
    """bpy.types.Driver"""

    def __init__(self, curve):
        self.__dict__.update(_c=curve, type="SCRIPTED", expression="0.0", use_self=False, is_valid=True, is_simple_expression=True)
        self.__dict__["variables"] = v = DriverVariables()
        v._d = self

    def __setattr__(self, n, v):
        if n == "type" and v not in ("AVERAGE", "SUM", "SCRIPTED", "MIN", "MAX"):
            raise enum_error("Driver", "type", v, ("AVERAGE", "SUM", "SCRIPTED", "MIN", "MAX"))
        if n == "expression" and not isinstance(v, str):
            raise TypeError(f"bpy_struct: item.attr = val: Driver.expression expected a string type, not {type(v).__name__}")
        if n not in self.__dict__:
            raise AttributeError(f"'Driver' object has no attribute '{n}'{hint(n, self.__dict__)}")
        self.__dict__[n] = v
        self._write()

    def _write(self):
        """Turn it into Genga's form: one expression over properties."""
        c = self._c
        subst = {}
        out = []
        for v in self.variables:
            e, l = v._compile()
            subst[v.name] = e
            out += l
        if self.type == "SCRIPTED":
            e = self.expression.lstrip("#")
            if subst:
                e = re.sub(r"\b(" + "|".join(re.escape(n) for n in subst) + r")\b", lambda m: subst[m.group(1)], e)
        else:
            s = [subst[v.name] for v in self.variables]
            e = {"SUM": " + ".join(s), "AVERAGE": f"({' + '.join(s)}) / {len(s) or 1}", "MIN": f"min({', '.join(s)})", "MAX": f"max({', '.join(s)})"}[self.type] if s else "0.0"
            if len(s) == 1:
                e = s[0]
        e = re.sub(r"\b(?:math|np|numpy)\.", "", e)
        i = c._id
        l = K.find(i._k, i.name, "animation.drivers") or []
        for d in l:
            if d["data_path"] == c._path and d["array_index"] == c.array_index:
                d["expression"] = e
                d["variables"] = out
        K.set(i._k, i._n, "animation.drivers", l)


class DriverVariables(list):
    def new(self):
        names = {v.name for v in self}
        n = "var"
        k = 0
        while n in names:
            k += 1
            n = f"var_{k:03}"
        v = DriverVariable(self._d, n)
        self.append(v)
        return v

    def remove(self, v):
        list.remove(self, v)
        self._d._write()

    def __getitem__(self, k):
        if isinstance(k, str):
            for v in self:
                if v.name == k:
                    return v
            raise KeyError(f'bpy_prop_collection[key]: key "{k}" not found{hint(k, [v.name for v in self])}')
        return list.__getitem__(self, k)

    def get(self, k, default=None):
        return next((v for v in self if v.name == k), default)


TRANSFORMS = {"LOC": "location", "ROT": "rotation_euler", "SCALE": "scale"}


class DriverVariable:
    def __init__(self, d, name):
        self.__dict__.update(_d=d, name=name, type="SINGLE_PROP", is_name_valid=True)
        self.__dict__["targets"] = [DriverTarget(d)]

    def __setattr__(self, n, v):
        if n == "type":
            names = ("SINGLE_PROP", "TRANSFORMS", "ROTATION_DIFF", "LOC_DIFF", "CONTEXT_PROP")
            if v not in names:
                raise enum_error("DriverVariable", "type", v, names)
            if v in ("ROTATION_DIFF", "CONTEXT_PROP"):
                raise unsupported(f"driver variables of type {v}", "Use SINGLE_PROP, TRANSFORMS or LOC_DIFF.")
            n_ = 2 if v == "LOC_DIFF" else 1
            t = self.targets
            while len(t) < n_:
                t.append(DriverTarget(self._d))
            del t[n_:]
        self.__dict__[n] = v
        self._d._write()

    def _compile(self):
        """(expression, variables) in Genga's terms"""
        n = self.name
        t = self.targets

        def var(name, target, path):
            i = target.id
            return dict(name=name, id_type=i._k, id=i._n, data_path=path)

        if any(x.id is None for x in t):
            return "0.0", []
        if self.type == "SINGLE_PROP":
            if not t[0].data_path:
                return "0.0", []
            return n, [var(n, t[0], _var_path(t[0].id, t[0].data_path))]

        def comp(x, field, i):
            b = f"pose.bones{quote(x.bone_target)}." if x.bone_target else ""
            return f"{b}{field}[{i}]"

        if self.type == "TRANSFORMS":
            kind, _, a = t[0].transform_type.partition("_")
            if a == "AVG":
                l = [var(f"{n}_{c}", t[0], comp(t[0], "scale", i)) for i, c in enumerate("xyz")]
                return f"(({n}_x + {n}_y + {n}_z) / 3)", l
            if a == "W":
                raise unsupported("driver variables with the W of a rotation", "Use ROT_X, ROT_Y or ROT_Z.")
            return n, [var(n, t[0], comp(t[0], TRANSFORMS[kind], "XYZ".index(a)))]
        l = []
        for k, x in zip("ab", t):
            l += [var(f"{n}_{k}{c}", x, comp(x, "location", i)) for i, c in enumerate("xyz")]
        e = " + ".join(f"({n}_a{c} - {n}_b{c}) * ({n}_a{c} - {n}_b{c})" for c in "xyz")
        return f"sqrt({e})", l


def _var_path(i, path):
    """Checked, and in the document's words"""
    if i._k == "objects":
        d = i.data
        if path.startswith("data.shape_keys.key_blocks["):
            path = path[16:]
    try:
        o, full, at = place(i, path)
    except (KeyError, IndexError) as e:
        raise RuntimeError(f"driver variable: {e}") from None
    return full + (f"[{at}]" if at is not None else "")


class DriverTarget:
    def __init__(self, d):
        self.__dict__.update(_d=d, id=None, id_type="OBJECT", data_path="", bone_target="", transform_type="LOC_X", transform_space="WORLD_SPACE", rotation_mode="AUTO", use_fallback_value=False,
                             fallback_value=0.0)

    def __setattr__(self, n, v):
        if n not in self.__dict__:
            raise AttributeError(f"'DriverTarget' object has no attribute '{n}'{hint(n, self.__dict__)}")
        if n == "id" and v is not None and not isinstance(v, ID):
            v = getattr(v, "_id", None) or v
            if not isinstance(v, ID):
                raise TypeError(f"bpy_struct: item.attr = val: DriverTarget.id expected a ID type, not {type(v).__name__}")
        self.__dict__[n] = v
        self._d._write()


# ---------------------------------------------------------------- NLA


class NlaStrip(bpy_struct):
    __slots__ = ("_t",)
    action_frame_start = Num()
    action_frame_end = Num()
    blend_type = Enum()
    blend_in = Num()
    blend_out = Num()
    influence = Num()
    mute = Flag()
    name = Text()

    @property
    def action(self):
        return by_name("actions", self._get("action"))

    @action.setter
    def action(self, a):
        self._set("action", a.name)

    @property
    def frame_start(self):
        return self._get("frame_start")

    @frame_start.setter
    def frame_start(self, v):
        d = v - self._get("frame_start")
        self._set("frame_start", v)
        self._set("frame_end", self._get("frame_end") + d)

    frame_start_ui = frame_start_raw = frame_start

    @property
    def frame_end(self):
        return self._get("frame_end")

    @frame_end.setter
    def frame_end(self, v):
        self._set("frame_end", v)
        n = (self._get("action_frame_end") - self._get("action_frame_start")) * self._get("scale")
        if n:
            self._set("repeat", max((v - self._get("frame_start")) / n, 0.01))

    frame_end_ui = frame_end_raw = frame_end

    def _length(self):
        n = (self._get("action_frame_end") - self._get("action_frame_start")) * self._get("scale") * self._get("repeat")
        self._set("frame_end", self._get("frame_start") + n)

    @property
    def scale(self):
        return self._get("scale")

    @scale.setter
    def scale(self, v):
        self._set("scale", max(float(v), 0.0001))
        self._length()

    @property
    def repeat(self):
        return self._get("repeat")

    @repeat.setter
    def repeat(self, v):
        self._set("repeat", max(float(v), 0.1))
        self._length()

    @property
    def extrapolation(self):
        return _ghost.get(_key(self), {}).get("extrapolation", "HOLD" if self._get("hold") else "NOTHING")

    @extrapolation.setter
    def extrapolation(self, v):
        if v not in ("NOTHING", "HOLD", "HOLD_FORWARD"):
            raise enum_error("NlaStrip", "extrapolation", v, ("NOTHING", "HOLD", "HOLD_FORWARD"))
        _ghost.setdefault(_key(self), {})["extrapolation"] = v
        self._set("hold", v != "NOTHING")

    type = Const("CLIP")


ghosts(NlaStrip, "NlaStrip")


class NlaStrips(bpy_prop_collection):
    __slots__ = ()

    def _where(self):
        return self._o._id._k, self._o._id.name, self._o._p + "strips"

    def _names(self):
        return [s["name"] for s in K.get(*self._where())]

    def _make(self, name, i):
        s = NlaStrip(self._o._id, f"{self._o._p}strips[{i}].")
        return s

    def new(self, name, start, action):
        if not isinstance(action, Action):
            raise TypeError(f"NlaStrips.new(): error with argument 3, \"action\" -  expected a Action type, not {type(action).__name__}")
        a, b = action.frame_range
        if b <= a:
            b = a + 1
        l = K.get(*self._where())
        end = start + b - a
        for s in l:
            if s["frame_start"] < end and s["frame_end"] > start:
                raise RuntimeError(f"Error: Unable to add strip (the track does not have any space to accommodate this new strip: \"{s['name']}\" is at {s['frame_start']}..{s['frame_end']}; use another track)")
        i = sum(s["frame_start"] < start for s in l)
        K.list_insert(*self._where(), i, dict(name=name, action=action.name, frame_start=float(start), frame_end=float(end), action_frame_start=a, action_frame_end=b))
        return self._make(name, i)

    def remove(self, strip):
        n = self._names()
        i = n.index(strip.name)
        K.list_remove(*self._where(), i)


class NlaTrack(bpy_struct):
    __slots__ = ()
    name = Text()
    mute = Flag()
    strips = property(NlaStrips)

    @property
    def is_solo(self):
        return False

    @is_solo.setter
    def is_solo(self, v):
        if v:
            i = self._id
            for k in range(K.len(i._k, i._n, "animation.nla_tracks")):
                p = f"animation.nla_tracks[{k}]."
                K.set(i._k, i._n, p + "mute", p != self._p)


ghosts(NlaTrack, "NlaTrack")


class NlaTracks(bpy_prop_collection):
    __slots__ = ()

    def _where(self):
        return self._o._id._k, self._o._id.name, "animation.nla_tracks"

    def _names(self):
        return [t["name"] for t in K.find(*self._where()) or []]

    def _make(self, name, i):
        return NlaTrack(self._o._id, f"animation.nla_tracks[{i}].")

    def new(self, prev=None):
        from ._objects import unique

        n = unique("NlaTrack", self._names())
        K.list_insert(*self._where(), None, dict(name=n, strips=[]))
        return self._make(n, len(self) - 1)

    def remove(self, track):
        K.list_remove(*self._where(), int(track._p[track._p.rindex("[") + 1 : -2]))

    @property
    def active(self):
        n = self._names()
        return self._make(n[-1], len(n) - 1) if n else None
