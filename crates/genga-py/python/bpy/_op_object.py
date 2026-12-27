"""Object, transform, material slot, constraint, rigid body and collection operators."""

from math import pi

import _genga as K
import bmesh
from mathutils import Euler, Matrix, Quaternion, Vector

from . import _datas, _meshes, _objects, _rna
from ._objects import Object, master, unique
from ._rna import by_name, call, note, quote, unlinked, unsupported
from ._scene import active_collection, context, data, selected_objects
from .ops import Refuse, active, enum, has_active, in_object, object_with_active, op, with_selected

ZERO = (0.0, 0.0, 0.0)
ONE = (1.0, 1.0, 1.0)
AXES = (False, False, False)


def scene():
    return by_name("scene", "Scene")


def done(ok=True):
    return {"FINISHED"} if ok else {"CANCELLED"}


# ---------------------------------------------------------------- modes

MODES = ("OBJECT", "EDIT", "POSE", "SCULPT", "VERTEX_PAINT", "WEIGHT_PAINT", "TEXTURE_PAINT")
CAN = {"MESH": MODES[:2] + MODES[3:], "ARMATURE": ("OBJECT", "EDIT", "POSE"), "CURVE": MODES[:2], "FONT": MODES[:2]}
editing = []  # names of the objects in edit mode


def set_mode(m):
    was = K.mode()
    if was == m:
        return
    if was == "EDIT":
        bmesh._leave()
        for n in editing:
            if K.has("objects", n) and K.get("objects", n, "type") == "ARMATURE":
                _datas.drop_empty_bones(K.get("objects", n, "data"))
        editing.clear()
    sel = K.selection()["objects"]
    act = K.active()
    K.call("object.mode", {"mode": m, "object": act} if act else {"mode": m})
    K.select_set(sel)
    if act:
        K.set_active(act)
    if m == "EDIT":
        t = K.get("objects", act, "type")
        editing.append(act)
        seen = {K.get("objects", act, "data")}
        for n in sel:
            d = K.get("objects", n, "data") if n != act and K.get("objects", n, "type") == t else None
            if d and d not in seen:
                seen.add(d)
                editing.append(n)


@op("object.mode_set", has_active)
def mode_set(mode="OBJECT", toggle=False):
    ob = active()
    can = CAN.get(ob.type, ("OBJECT",))
    if mode not in can:
        enum("mode_set", "mode", mode, can)
    if mode == "TEXTURE_PAINT":
        raise unsupported("texture painting", "Write into image.pixels, or use colour attributes.")
    if toggle and K.mode() == mode:
        mode = "OBJECT"
    if K.mode() != "OBJECT" and mode != "OBJECT":
        set_mode("OBJECT")
    set_mode(mode)


@op("object.editmode_toggle", has_active)
def editmode_toggle():
    set_mode("OBJECT" if K.mode() == "EDIT" else "EDIT")


@op("object.posemode_toggle", has_active)
def posemode_toggle():
    set_mode("OBJECT" if K.mode() == "POSE" else "POSE")


# ---------------------------------------------------------------- adding


def rot3(rotation):
    return Euler(rotation).to_matrix()


def add_object(name, block, location=ZERO, rotation=ZERO, scale=ONE, kind=None):
    """A new object in the active collection; it alone is selected and active."""
    ob = data.objects.new(name, block)
    active_collection().objects.link(ob)
    if any(location):
        ob.location = location
    if any(rotation):
        ob.rotation_euler = rotation
    if tuple(scale) != ONE and any(scale):
        ob.scale = scale
    K.select_set([ob._n])
    K.set_active(ob._n)
    return ob


def where(location):
    return location if location is not None else tuple(scene().cursor.location)


@op("object.empty_add", in_object)
def empty_add(type="PLAIN_AXES", radius=1.0, align="WORLD", location=None, rotation=ZERO, scale=ONE):
    ob = add_object("Empty", None, where(location), rotation, scale)
    enum("empty_add", "type", type, ("PLAIN_AXES", "ARROWS", "SINGLE_ARROW", "CIRCLE", "CUBE", "SPHERE", "CONE", "IMAGE"))
    ob.empty_display_type = type
    ob.empty_display_size = radius


@op("object.light_add", in_object)
def light_add(type="POINT", radius=1.0, align="WORLD", location=None, rotation=ZERO, scale=ONE):
    enum("light_add", "type", type, ("POINT", "SUN", "SPOT", "AREA"))
    n = type.title()
    l = data.lights.new(n, type)
    if type == "AREA":
        l.size = radius
    elif type != "SUN":
        l.shadow_soft_size = 0.1 * radius if radius != 1.0 else l.shadow_soft_size
    if type == "SUN":
        l.energy = 1.0
    add_object(n, l, where(location), rotation, scale)


@op("object.camera_add", in_object)
def camera_add(enter_editmode=False, align="VIEW", location=None, rotation=ZERO, scale=ONE):
    ob = add_object("Camera", data.cameras.new("Camera"), where(location), rotation, scale)
    if scene().camera is None:
        scene().camera = ob


@op("object.text_add", in_object)
def text_add(radius=1.0, enter_editmode=False, align="WORLD", location=None, rotation=ZERO, scale=ONE):
    c = data.curves.new("Text", "FONT")
    c.body = "Text"
    add_object("Text", c, where(location), rotation, scale if radius == 1.0 else [radius * x for x in scale])
    if enter_editmode:
        set_mode("EDIT")


@op("object.armature_add", in_object)
def armature_add(radius=1.0, enter_editmode=False, align="WORLD", location=None, rotation=ZERO, scale=ONE):
    a = data.armatures.new("Armature")
    K.map_set("armatures", a._n, "bones", "Bone", dict(head=[0, 0, 0], tail=[0, 0, radius]))
    add_object("Armature", a, where(location), rotation, scale)
    if enter_editmode:
        set_mode("EDIT")


@op("object.effector_add", in_object)
def effector_add(type="FORCE", radius=1.0, enter_editmode=False, align="WORLD", location=None, rotation=ZERO, scale=ONE):
    names = {"FORCE": "Force", "WIND": "Wind", "VORTEX": "Vortex", "MAGNET": "Magnet", "HARMONIC": "Harmonic", "CHARGE": "Charge", "LENNARDJ": "Lennard-Jones", "TEXTURE": "Texture", "GUIDE": "Guide", "BOID": "Boid",
             "TURBULENCE": "Turbulence", "DRAG": "Drag", "FLUID": "Fluid"}
    enum("effector_add", "type", type, tuple(names))
    ob = add_object(names[type], None, where(location), rotation, scale)
    ob.empty_display_size = radius
    ob.field.type = type
    ob.field.strength = 1.0


@op("object.speaker_add", in_object)
def speaker_add(**k):
    raise unsupported("speaker objects", "Add sound to the timeline: scene.sequence_editor_create().strips.new_sound(name, path, channel, frame_start).")


@op("object.add", in_object)
def add(radius=1.0, type="EMPTY", enter_editmode=False, align="WORLD", location=None, rotation=ZERO, scale=ONE):
    where_ = where(location)
    if type == "EMPTY":
        add_object("Empty", None, where_, rotation, scale)
    elif type == "MESH":
        add_object("Mesh", data.meshes.new("Mesh"), where_, rotation, scale)
    elif type in ("CURVE", "FONT"):
        n = "Curve" if type == "CURVE" else "Text"
        add_object(n, data.curves.new(n, type), where_, rotation, scale)
    elif type == "CAMERA":
        camera_add(location=location, rotation=rotation, scale=scale)
    elif type == "LIGHT":
        light_add(location=location, rotation=rotation, scale=scale)
    elif type == "ARMATURE":
        add_object("Armature", data.armatures.new("Armature"), where_, rotation, scale)
    else:
        raise unsupported(f"objects of type {type}", "There are MESH, CURVE, FONT, CAMERA, LIGHT, ARMATURE and EMPTY.")
    if enter_editmode:
        set_mode("EDIT")


@op("object.collection_instance_add object.group_instance_add", in_object)
def collection_instance_add(name="", collection="", align="WORLD", location=None, rotation=ZERO, scale=ONE, session_uid=0):
    c = collection or name
    if not K.has("collections", c):
        enum("collection_instance_add", "collection", c, tuple(K.names("collections")))
    ob = add_object(c, None, where(location), rotation, scale)
    ob.instance_type = "COLLECTION"
    ob.instance_collection = by_name("collections", c)


@op("object.add_named", in_object)
def add_named(linked=False, name="", session_uid=0, matrix=None, drop_x=0, drop_y=0):
    ob = data.objects[name]
    n = _copy([ob], linked)[0]
    K.select_set([n._n])
    K.set_active(n._n)


@op("object.load_background_image object.load_reference_image")
def load_reference_image(filepath="", view_align=True):
    image_empty(filepath)


def image_empty(path):
    ob = add_object("Empty", None, tuple(scene().cursor.location))
    note("pictures on empties", "use bpy.ops.image.import_as_mesh_planes(files=...) for a picture that also renders")
    return ob


@op("object.randomize_transform", with_selected)
def randomize_transform(random_seed=0, use_delta=False, use_loc=True, loc=ZERO, use_rot=True, rot=ZERO, use_scale=True, scale_even=False, scale=ONE):
    import random

    r = random.Random(random_seed)
    for ob in selected_objects():
        a = [r.uniform(-1, 1) for _ in range(9)]
        if use_loc:
            ob.location = ob.location + Vector([a[i] * loc[i] for i in range(3)])
        if use_rot:
            e = ob.rotation_euler
            ob.rotation_euler = [e[i] + a[3 + i] * rot[i] for i in range(3)]
        if use_scale:
            s = ob.scale
            f = [1 + a[6] * (scale[0] - 1)] * 3 if scale_even else [1 + a[6 + i] * (scale[i] - 1) for i in range(3)]
            ob.scale = [s[i] * f[i] for i in range(3)]


# ---------------------------------------------------------------- selecting


def all_names():
    from ._objects import visible_names

    return [n for n in visible_names() if not K.get("objects", n, "hide_viewport") and not K.get("objects", n, "hide_select")]


@op("object.select_all", in_object)
def select_all(action="TOGGLE"):
    enum("select_all", "action", action, ("TOGGLE", "SELECT", "DESELECT", "INVERT"))
    s = K.selection()["objects"]
    if action == "TOGGLE":
        action = "DESELECT" if s else "SELECT"
    if action == "DESELECT":
        if not s:
            return {"CANCELLED"}
        K.select_set([])
    else:
        old = set(s)
        n = all_names()
        K.select_set(n if action == "SELECT" else [x for x in n if x not in old])


@op("object.select_by_type", in_object)
def select_by_type(extend=False, type="MESH"):
    n = [x for x in all_names() if by_name("objects", x).type == type]
    K.select_set(n + (K.selection()["objects"] if extend else []))


@op("object.select_pattern", in_object)
def select_pattern(pattern="*", case_sensitive=False, extend=True):
    from fnmatch import fnmatchcase

    f = (lambda s: s) if case_sensitive else str.lower
    n = [x for x in all_names() if fnmatchcase(f(x), f(pattern))]
    K.select_set(n + (K.selection()["objects"] if extend else []))


@op("object.select_camera", in_object)
def select_camera(extend=False):
    c = scene().camera
    if c is None:
        raise Refuse("No camera found")
    K.select_set([c._n] + (K.selection()["objects"] if extend else []))
    K.set_active(c._n)


@op("object.select_hierarchy", object_with_active)
def select_hierarchy(direction="PARENT", extend=False):
    a = active()
    to = [a.parent] if direction == "PARENT" and a.parent else list(a.children)[:1] if direction == "CHILD" else []
    if not to:
        return {"CANCELLED"}
    K.select_set([o._n for o in to] + (K.selection()["objects"] if extend else []))
    K.set_active(to[0]._n)


@op("object.select_grouped", object_with_active)
def select_grouped(extend=False, type="CHILDREN_RECURSIVE"):
    a = active()
    if type == "CHILDREN_RECURSIVE":
        l = a.children_recursive
    elif type == "CHILDREN":
        l = a.children
    elif type == "PARENT":
        l = [a.parent] if a.parent else []
    elif type == "SIBLINGS":
        l = [o for o in data.objects if o.parent == a.parent]
    elif type == "TYPE":
        l = [o for o in data.objects if o.type == a.type]
    elif type == "COLLECTION":
        l = [o for c in a.users_collection for o in c.objects]
    else:
        l = []
    K.select_set([o._n for o in l] + (K.selection()["objects"] if extend else []))
    return done(l)


@op("object.select_linked", object_with_active)
def select_linked(extend=False, type="OBDATA"):
    a = active()
    if type == "MATERIAL":
        l = [o for o in data.objects if o.active_material is not None and o.active_material == a.active_material]
    else:
        l = [o for o in data.objects if o.data is not None and o.data is a.data]
    K.select_set([o._n for o in l] + (K.selection()["objects"] if extend else []))


@op("object.select_random", in_object)
def select_random(ratio=0.5, seed=0, action="SELECT"):
    import random

    r = random.Random(seed)
    s = set(K.selection()["objects"])
    n = [x for x in all_names() if r.random() < ratio]
    K.select_set([*s, *n] if action == "SELECT" else [x for x in s if x not in n])


# ---------------------------------------------------------------- deleting, copying, hiding


@op("object.delete", in_object)
def delete(use_global=False, confirm=True):
    s = [o._n for o in selected_objects()]
    if not s:
        return {"CANCELLED"}
    _rna.remove_ids("objects", s)


def _copy(objects, linked):
    """Copies that keep their relations among each other."""
    new = {}
    datas = {}
    for o in objects:
        c = o.copy()
        new[o._n] = c
        for col in o.users_collection:
            col.objects.link(c)
        if o._n in unlinked:
            unlinked.add(c._n)
        d = o.data
        if d is not None and not linked:
            if d._n not in datas:
                datas[d._n] = d.copy()
            c.data = datas[d._n]
        if not linked:
            _anim_copy(c)
    for o in objects:
        c = new[o._n]
        p = K.get("objects", o._n, "parent")
        if p in new:
            K.set("objects", c._n, "parent", new[p]._n)
        for path in ("constraints", "modifiers"):
            for i, x in enumerate(K.get("objects", c._n, path)):
                for key in ("target", "object", "mirror_object", "offset_object", "start_cap", "curve"):
                    v = x.get(key)
                    if isinstance(v, str) and v in new:
                        K.set("objects", c._n, f"{path}[{i}].{key}", new[v]._n)
    return list(new.values())


def _anim_copy(ob):
    a = ob.animation_data
    if a is not None and a.action is not None:
        a.action = a.action.copy()


@op("object.duplicate", in_object)
def duplicate(linked=False, mode="TRANSLATION"):
    s = selected_objects()
    if not s:
        return {"CANCELLED"}
    act = K.active()
    new = _copy(s, linked)
    K.select_set([o._n for o in new])
    for o, c in zip(s, new):
        if o._n == act:
            K.set_active(c._n)


@op("object.duplicate_move", in_object)
def duplicate_move(OBJECT_OT_duplicate=None, TRANSFORM_OT_translate=None):
    r = duplicate(**nested("object.duplicate", OBJECT_OT_duplicate))
    if r is None and TRANSFORM_OT_translate:
        nested_call("transform.translate", TRANSFORM_OT_translate)
    return r


@op("object.duplicate_move_linked", in_object)
def duplicate_move_linked(OBJECT_OT_duplicate=None, TRANSFORM_OT_translate=None):
    return duplicate_move({**(OBJECT_OT_duplicate or {}), "linked": True}, TRANSFORM_OT_translate)


def nested(name, d):
    """The arguments of an operator inside a macro: {"value": ...}"""
    from .ops import HANDLERS, OPS, _check, _types

    if d is None:
        return {}
    if not isinstance(d, dict):
        raise TypeError(f"Converting py args to operator properties: {name.replace('.', '_OT_', 1)} takes a dictionary like {{\"value\": (0, 0, 1)}}, not {type(d).__name__}")
    n, defs, more = _types(HANDLERS[name][0])
    known = OPS.get(name, "").split()
    out = {}
    for k, v in d.items():
        if k in defs:
            out[k] = _check(name, k, v, defs[k])
        elif k not in known:
            raise TypeError(f'Converting py args to operator properties: {name}: keyword "{k}" unrecognized')
    return out


def nested_call(name, d):
    from .ops import HANDLERS

    if d is None:
        return None
    return HANDLERS[name][0](**nested(name, d))


@op("object.hide_view_set", in_object)
def hide_view_set(unselected=False):
    s = set(K.selection()["objects"])
    for o in list(context.view_layer.objects):
        if (o._n in s) != unselected:
            o.hide_set(True)
    K.select_set([n for n in s if unselected])


@op("object.hide_view_clear")
def hide_view_clear(select=True):
    for n in K.names("objects"):
        if K.get("objects", n, "hide_viewport") and n not in unlinked:
            K.set("objects", n, "hide_viewport", False)
            if select:
                K.select(n, True)


@op("object.hide_render_clear_all")
def hide_render_clear_all():
    for n in K.names("objects"):
        if n not in unlinked:
            K.set("objects", n, "hide_render", False)


@op("object.make_single_user", in_object)
def make_single_user(type="SELECTED_OBJECTS", object=False, obdata=False, material=False, animation=False, obdata_animation=False):
    for o in selected_objects() if type == "SELECTED_OBJECTS" else list(data.objects):
        if obdata and o.data is not None and o.data.users > 1:
            o.data = o.data.copy()
        if material:
            for s in o.material_slots:
                if s.material is not None and s.material.users > 1:
                    s.material = s.material.copy()
        if animation:
            _anim_copy(o)


@op("object.make_links_data object.link_data", object_with_active)
def make_links_data(type="OBDATA"):
    a = active()
    for o in selected_objects():
        if o is a:
            continue
        if type == "OBDATA":
            if o.type == a.type:
                o.data = a.data
        elif type == "MATERIAL":
            m = [s.material for s in a.material_slots]
            if o.type in ("MESH", "CURVE", "FONT"):
                o.data.materials.clear()
                for x in m:
                    o.data.materials.append(x)
        elif type == "MODIFIERS":
            K.set("objects", o._n, "modifiers", K.get("objects", a._n, "modifiers"))
        elif type == "ANIMATION":
            if a.animation_data and a.animation_data.action:
                o.animation_data_create().action = a.animation_data.action
        elif type in ("GROUPS", "COLLECTION"):
            for c in a.users_collection:
                if o._n not in c.objects:
                    c.objects.link(o)
        else:
            raise unsupported(f"make_links_data(type='{type}')", "OBDATA, MATERIAL, MODIFIERS and ANIMATION work.")


@op("object.make_links_scene object.make_local object.make_override_library")
def make_local(**k):
    pass


@op("object.move_to_collection object.link_to_collection", in_object)
def move_to_collection(collection_index=-1, collection_uid=-1, is_new=False, new_collection_name=""):
    if is_new:
        c = data.collections.new(new_collection_name or "Collection")
        scene().collection.children.link(c)
    else:
        l = [scene().collection, *scene().collection.children_recursive]
        if not 0 <= collection_index < len(l):
            raise Refuse(f"collection_index={collection_index}: there are {len(l)} collections (0 is the scene itself); easier: collection.objects.link(ob)")
        c = l[collection_index]
    for o in selected_objects():
        for x in o.users_collection:
            if x != c:
                x.objects.unlink(o)
        if o._n not in c.objects:
            c.objects.link(o)


@op("collection.create")
def collection_create(name="Collection"):
    c = data.collections.new(name)
    for o in selected_objects():
        c.objects.link(o)


@op("object.collection_add", has_active)
def collection_add():
    data.collections.new("Collection").objects.link(active())


@op("object.collection_link", has_active)
def collection_link(collection=""):
    data.collections[collection].objects.link(active())


@op("collection.objects_remove_all", has_active)
def objects_remove_all():
    for c in active().users_collection:
        c.objects.unlink(active())


@op("object.duplicates_make_real", with_selected)
def duplicates_make_real(use_base_parent=False, use_hierarchy=False):
    for o in selected_objects():
        c = o.instance_collection
        if c is None:
            continue
        w = o.matrix_world.copy()
        for n in _copy(list(c.all_objects), True):
            for x in n.users_collection:
                x.objects.unlink(n)
            active_collection().objects.link(n)
            if n.parent is None:
                n.matrix_world = w @ n.matrix_world
        o.instance_type = "NONE"


# ---------------------------------------------------------------- parents


@op("object.parent_set", object_with_active)
def parent_set(type="OBJECT", xmirror=False, keep_transform=False):
    names = ("OBJECT", "ARMATURE", "ARMATURE_NAME", "ARMATURE_AUTO", "ARMATURE_ENVELOPE", "BONE", "BONE_RELATIVE", "CURVE", "FOLLOW", "PATH_CONST", "LATTICE", "VERTEX", "VERTEX_TRI")
    enum("parent_set", "type", type, names)
    p = active()
    kids = [o for o in selected_objects() if o is not p]
    if not kids:
        return {"CANCELLED"}
    for o in kids:
        x = p
        while x is not None:
            if x is o:
                raise Refuse("Loop in parents")
            x = x.parent
    if type in ("LATTICE", "VERTEX", "VERTEX_TRI"):
        raise unsupported(f"parent_set(type='{type}')", "OBJECT, ARMATURE_AUTO, ARMATURE, BONE and FOLLOW work.")
    if type.startswith("ARMATURE"):
        if p.type != "ARMATURE":
            raise Refuse("parent_set: the active object must be the armature; select the meshes, then the armature, and make the armature active")
        meshes = [o._n for o in kids if o.type == "MESH"]
        for o in kids:
            _set_parent(o, p)
        if type == "ARMATURE_AUTO" and meshes:
            _bind(p, meshes, "auto")
        elif type == "ARMATURE_ENVELOPE" and meshes:
            _bind(p, meshes, "envelope")
        else:
            for n in meshes:
                o = by_name("objects", n)
                if type == "ARMATURE_NAME":
                    for b in p.data.bones:
                        if b.use_deform and b.name not in o.vertex_groups:
                            o.vertex_groups.new(name=b.name)
        for n in meshes:
            o = by_name("objects", n)
            if not any(m.type == "ARMATURE" and m.object is p for m in o.modifiers):
                o.modifiers.new("Armature", "ARMATURE").object = p
        return None
    if type.startswith("BONE"):
        b = K.selection()["bone"]
        if p.type != "ARMATURE" or not b:
            raise Refuse("parent_set(type='BONE'): make the armature active and one of its bones too: arm.data.bones.active = arm.data.bones['Name']")
        for o in kids:
            w = o.matrix_world.copy()
            o.parent = p
            o.parent_type = "BONE"
            o.parent_bone = b
            o.matrix_world = w
        return None
    if type in ("FOLLOW", "PATH_CONST"):
        for o in kids:
            if type == "FOLLOW":
                _set_parent(o, p)
            else:
                o.constraints.new("FOLLOW_PATH").target = p
        return None
    for o in kids:
        _set_parent(o, p)


def _set_parent(o, p):
    w = o.matrix_world.copy()
    o.parent = p
    o.parent_type = "OBJECT"
    o.matrix_parent_inverse = p.matrix_world.inverted_safe()
    if any(abs(a - b) > 1e-6 for r, q in zip(o.matrix_world, w) for a, b in zip(r, q)):
        o.matrix_world = w


def _bind(arm, meshes, method):
    try:
        call("armature.bind", armature=arm._n, objects=meshes, method=method)
        return
    except RuntimeError as e:
        if "armature.bind" not in str(e) and "operator" not in str(e):
            raise
    # by distance to the bones
    bones = [b for b in arm.data.bones if b.use_deform]
    aw = arm.matrix_world
    seg = [(b.name, aw @ b.head_local, aw @ b.tail_local) for b in bones]
    if not seg:
        return
    for n in meshes:
        o = by_name("objects", n)
        w = o.matrix_world
        g = {name: o.vertex_groups.get(name) or o.vertex_groups.new(name=name) for name, _, _ in seg}
        per = {name: [] for name in g}
        for v in o.data.vertices:
            p = w @ v.co
            d = []
            for name, a, b in seg:
                ab = b - a
                t = max(0.0, min(1.0, (p - a).dot(ab) / max(ab.length_squared, 1e-12)))
                d.append((1.0 / max((p - (a + ab * t)).length, 1e-4) ** 4, name))
            d.sort(reverse=True)
            s = sum(x for x, _ in d[:4])
            for x, name in d[:4]:
                if x / s > 0.01:
                    per[name].append((v.index, x / s))
        for name, l in per.items():
            for i, x in l:
                g[name].add([i], x, "REPLACE")


@op("object.parent_no_inverse_set", object_with_active)
def parent_no_inverse_set(keep_transform=False):
    p = active()
    for o in selected_objects():
        if o is not p:
            w = o.matrix_world.copy()
            o.parent = p
            o.matrix_parent_inverse = Matrix()
            if keep_transform:
                o.matrix_world = w
            else:
                o.location = ZERO


@op("object.parent_clear", in_object)
def parent_clear(type="CLEAR"):
    enum("parent_clear", "type", type, ("CLEAR", "CLEAR_KEEP_TRANSFORM", "CLEAR_INVERSE"))
    for o in selected_objects():
        if type == "CLEAR_INVERSE":
            o.matrix_parent_inverse = Matrix()
            continue
        if o.parent is None:
            continue
        w = o.matrix_world.copy() if type != "CLEAR" else None
        p = o.parent
        o.parent = None
        o.matrix_parent_inverse = Matrix()
        if p.type == "ARMATURE" and type == "CLEAR":
            for m in [m for m in o.modifiers if m.type == "ARMATURE" and m.object is p]:
                o.modifiers.remove(m)
        if w is not None:
            o.matrix_world = w


@op("object.track_set", object_with_active)
def track_set(type="DAMPTRACK"):
    enum("track_set", "type", type, ("DAMPTRACK", "TRACKTO", "LOCKTRACK"))
    a = active()
    for o in selected_objects():
        if o is not a:
            c = o.constraints.new({"DAMPTRACK": "DAMPED_TRACK", "TRACKTO": "TRACK_TO", "LOCKTRACK": "LOCKED_TRACK"}[type])
            c.target = a
            if o.type in ("CAMERA", "LIGHT"):
                c.track_axis = "TRACK_NEGATIVE_Z"
                if type != "DAMPTRACK":
                    (setattr(c, "up_axis", "UP_Y") if type == "TRACKTO" else setattr(c, "lock_axis", "LOCK_Y"))


@op("object.track_clear", in_object)
def track_clear(type="CLEAR"):
    for o in selected_objects():
        w = o.matrix_world.copy()
        for c in [c for c in o.constraints if c.type in ("DAMPED_TRACK", "TRACK_TO", "LOCKED_TRACK")]:
            o.constraints.remove(c)
        if type != "CLEAR":
            o.matrix_world = w


# ---------------------------------------------------------------- applying


def _alone(o):
    if o.data is not None and K.users(o.data._k, o.data._n) > 1:
        raise Refuse(f'Cannot apply to a multi user: Object "{o._n}", {type(o.data).__name__} "{o.data._n}", aborting; use bpy.ops.object.make_single_user(object=True, obdata=True) first')


@op("object.transform_apply", in_object)
def transform_apply(location=True, rotation=True, scale=True, properties=True, isolate_users=False):
    s = [o for o in selected_objects() if o.type in ("MESH", "CURVE", "FONT", "ARMATURE", "EMPTY", "CAMERA", "LIGHT")]
    out = False
    for o in s:
        if o.data is None or o.type in ("CAMERA", "LIGHT"):
            continue
        if isolate_users and K.users(o.data._k, o.data._n) > 1:
            o.data = o.data.copy()
        _alone(o)
    for o in s:
        kids = [(c, c.matrix_world.copy()) for c in o.children]
        if o.type in ("CAMERA", "LIGHT", "EMPTY"):
            # they have no points: only the scale can go
            if scale and o.type != "EMPTY":
                o.scale = ONE
            elif o.type == "EMPTY" and scale and len(set(round(x, 6) for x in o.scale)) == 1:
                o.empty_display_size = o.empty_display_size * o.scale[0]
                o.scale = ONE
            else:
                continue
        else:
            l = Matrix.Translation(o.location) if location else Matrix()
            q = o.rotation_quaternion if o.rotation_mode == "QUATERNION" else o.rotation_euler.to_quaternion()
            r = q.to_matrix().to_4x4() if rotation else Matrix()
            m = l @ r @ Matrix.Diagonal((*o.scale, 1.0)) if scale else l @ r
            if rotation and not scale:
                # the scale that stays works before the rotation: only an even one gives the same shape
                k = Matrix.Diagonal((*o.scale, 1.0))
                m = l @ k.inverted_safe() @ r @ k
            if location and not (rotation and scale):
                rest = (Matrix() if rotation else q.to_matrix().to_4x4()) @ (Matrix() if scale else Matrix.Diagonal((*o.scale, 1.0)))
                m = Matrix.Translation(rest.to_3x3().inverted_safe() @ o.location) @ (m if not location else Matrix.Translation(-m.translation) @ m)
            _data_transform(o, m, rotation, scale)
            if location:
                o.location = ZERO
            if rotation:
                if o.rotation_mode == "QUATERNION":
                    o.rotation_quaternion = (1, 0, 0, 0)
                else:
                    o.rotation_euler = ZERO
            if scale:
                o.scale = ONE
        out = True
        for c, w in kids:
            c.matrix_parent_inverse = o.matrix_world.inverted_safe() @ w @ c.matrix_basis.inverted_safe()
    return done(out)


def _data_transform(o, m, rotation=True, scale=True):
    if o.type == "FONT":
        l, q, s = m.decompose()
        if any(abs(x) > 1e-6 for x in l) or q.angle > 1e-6 or max(s) - min(s) > 1e-6:
            raise Refuse(f'Text "{o._n}" can only have an even scale applied; use bpy.ops.object.convert(target=\'MESH\') first')
        o.data.size = o.data.size * s[0]
    else:
        o.data.transform(m)


@op("object.visual_transform_apply", in_object)
def visual_transform_apply():
    for o in selected_objects():
        w = o.evaluated_get(None).matrix_world.copy()
        for c in o.constraints:
            c.mute = True
        o.matrix_world = w
        for c in o.constraints:
            c.mute = False


@op("object.transforms_to_deltas", in_object)
def transforms_to_deltas(mode="ALL", reset_values=True):
    raise unsupported("delta transforms", "Parent the object to an empty and move the empty instead.")


def _clear(attr, value, base=None):
    s = selected_objects()
    for o in s:
        if attr == "rotation" and o.rotation_mode == "QUATERNION":
            o.rotation_quaternion = (1, 0, 0, 0)
        elif attr == "rotation" and o.rotation_mode == "AXIS_ANGLE":
            o.rotation_axis_angle = (0, 0, 1, 0)
        else:
            setattr(o, "rotation_euler" if attr == "rotation" else attr, value)


@op("object.location_clear", in_object)
def location_clear(clear_delta=False):
    _clear("location", ZERO)


@op("object.rotation_clear", in_object)
def rotation_clear(clear_delta=False):
    _clear("rotation", ZERO)


@op("object.scale_clear", in_object)
def scale_clear(clear_delta=False):
    _clear("scale", ONE)


@op("object.origin_clear", in_object)
def origin_clear():
    for o in selected_objects():
        if o.parent is not None:
            m = o.matrix_parent_inverse.copy()
            m.translation = -(m.to_3x3() @ o.location)
            o.matrix_parent_inverse = m


def _points(o):
    return _meshes.temp_mesh(o, False) if o.type != "MESH" else o.data


def volume_center(me, shell=False):
    """Centre of mass of the enclosed space (or of the surface)."""
    vs = [v.co for v in me.vertices]
    c = Vector(ZERO)
    t = 0.0
    if not vs:
        return c
    ref = vs[0]
    for f in me.loop_triangles:
        a, b, d = (vs[i] for i in f.vertices)
        if shell:
            k = (b - a).cross(d - a).length / 2
            c += (a + b + d) / 3 * k
        else:
            k = (a - ref).dot((b - ref).cross(d - ref)) / 6
            c += (a + b + d + ref) / 4 * k
        t += k
    return c / t if abs(t) > 1e-12 else sum(vs, Vector(ZERO)) / len(vs)


@op("object.origin_set", in_object)
def origin_set(type="GEOMETRY_ORIGIN", center="MEDIAN"):
    enum("origin_set", "type", type, ("GEOMETRY_ORIGIN", "ORIGIN_GEOMETRY", "ORIGIN_CURSOR", "ORIGIN_CENTER_OF_MASS", "ORIGIN_CENTER_OF_VOLUME"))
    enum("origin_set", "center", center, ("MEDIAN", "BOUNDS"))
    seen = {}
    out = False
    for o in selected_objects():
        if o.data is None or o.type in ("CAMERA", "LIGHT"):
            continue
        d = o.data
        if d._n in seen:
            c = seen[d._n]
        else:
            if type == "ORIGIN_CURSOR":
                c = o.matrix_world.inverted_safe() @ scene().cursor.location
            elif type == "ORIGIN_CENTER_OF_MASS" and o.type == "MESH":
                c = volume_center(d, True)
            elif type == "ORIGIN_CENTER_OF_VOLUME" and o.type == "MESH":
                c = volume_center(d)
            elif center == "BOUNDS" or o.type == "FONT":
                b = [Vector(x) for x in o.bound_box]
                c = (b[0] + b[6]) / 2
            elif o.type == "MESH":
                n = len(d.vertices)
                if not n:
                    continue
                co = [0.0] * (3 * n)
                d.vertices.foreach_get("co", co)
                c = Vector((sum(co[0::3]) / n, sum(co[1::3]) / n, sum(co[2::3]) / n))
            elif o.type == "ARMATURE":
                p = [x for b in d.bones for x in (b.head_local, b.tail_local)]
                c = sum(p, Vector(ZERO)) / len(p) if p else Vector(ZERO)
            else:
                p = [Vector(x.co[:3]) for s in d.splines for x in (s.bezier_points if s.type == "BEZIER" else s.points)]
                c = sum(p, Vector(ZERO)) / len(p) if p else Vector(ZERO)
            seen[d._n] = c
            if type == "GEOMETRY_ORIGIN" and o.type == "FONT" or o.type == "FONT":
                K.set(d._k, d._n, "offset_x", K.get(d._k, d._n, "offset_x") - c.x)
                K.set(d._k, d._n, "offset_y", K.get(d._k, d._n, "offset_y") - c.y)
            else:
                d.transform(Matrix.Translation(-c))
        out = True
        if type == "GEOMETRY_ORIGIN":
            continue
        for u in [x for x in data.objects if x.data is d] if K.users(d._k, d._n) > 1 else [o]:
            if u is not o and u._n in K.selection()["objects"]:
                continue
            kids = [(k, k.matrix_world.copy()) for k in u.children]
            u.location = u.location + u.matrix_basis.to_3x3() @ c
            for k, w in kids:
                k.matrix_parent_inverse = u.matrix_world.inverted_safe() @ w @ k.matrix_basis.inverted_safe()
    return done(out)


# ---------------------------------------------------------------- shading, joining, converting


@op("object.shade_smooth", in_object)
def shade_smooth(keep_sharp_edges=True):
    return _shade(True, keep_sharp_edges)


@op("object.shade_flat", in_object)
def shade_flat(keep_sharp_edges=True):
    return _shade(False, keep_sharp_edges)


def _shade(smooth, keep=True):
    s = [o for o in selected_objects() if o.type in ("MESH", "CURVE")]
    for o in s:
        if o.type == "CURVE":
            o.data.shade_smooth() if smooth else o.data.shade_flat()
            continue
        (o.data.shade_smooth if smooth else o.data.shade_flat)()
        for m in [m for m in o.modifiers if m.name.startswith("Smooth by Angle")]:
            o.modifiers.remove(m)
    return done(s)


@op("object.shade_smooth_by_angle", in_object)
def shade_smooth_by_angle(angle=0.523599, keep_sharp_edges=True):
    s = [o for o in selected_objects() if o.type == "MESH"]
    for o in s:
        o.data.shade_smooth()
        o.data.set_sharp_from_angle(angle=angle)
    return done(s)


@op("object.shade_auto_smooth", in_object)
def shade_auto_smooth(use_auto_smooth=True, angle=0.523599):
    if use_auto_smooth:
        return shade_smooth_by_angle(angle)
    return shade_smooth()


@op("object.join", object_with_active)
def join():
    a = active()
    s = [o for o in selected_objects() if o.type == a.type]
    if a._n not in [o._n for o in s]:
        raise Refuse("Active object is not selected")
    if a.type == "ARMATURE":
        return _join_armatures(a, [o for o in s if o is not a])
    if a.type == "CURVE":
        inv = a.matrix_world.inverted_safe()
        for o in s:
            if o is not a:
                c = o.data.copy()
                c.transform(inv @ o.matrix_world)
                l = K.get("curves", a.data._n, "splines") + K.get("curves", c._n, "splines")
                K.set("curves", a.data._n, "splines", l)
                data.curves.remove(c)
                _rna.remove_ids("objects", [o._n])
        return None
    if a.type != "MESH":
        raise Refuse("Joining works for meshes, curves and armatures")
    if len(s) < 2:
        return {"CANCELLED"}
    call("object.join", objects=[a._n] + [o._n for o in s if o is not a], into=a._n)
    K.select_set([a._n])
    K.set_active(a._n)


def _join_armatures(a, others):
    inv = a.matrix_world.inverted_safe()
    for o in others:
        d = o.data.copy()
        d.transform(inv @ o.matrix_world)
        names = K.keys("armatures", a.data._n, "bones")
        new = {}
        for n in K.keys("armatures", d._n, "bones"):
            new[n] = unique(n, names)
            names.append(new[n])
        for n, m in new.items():
            b = K.get("armatures", d._n, f"bones{quote(n)}")
            if b.get("parent"):
                b["parent"] = new[b["parent"]]
            K.map_set("armatures", a.data._n, "bones", m, b)
        for x in data.objects:
            for q in x.modifiers:
                if q.type == "ARMATURE" and q.object is o:
                    q.object = a
            if x.parent is o:
                w = x.matrix_world.copy()
                x.parent = a
                x.matrix_world = w
        data.armatures.remove(d)
        _rna.remove_ids("objects", [o._n])


@op("object.convert", in_object)
def convert(target="MESH", keep_original=False, merge_customdata=True, thickness=5, faces=True, offset=0.01):
    enum("convert", "target", target, ("CURVE", "MESH", "POINTCLOUD", "CURVES", "GREASEPENCIL"))
    if target not in ("MESH", "CURVE"):
        raise unsupported(f"convert(target='{target}')", "MESH and CURVE work.")
    out = []
    act = K.active()
    for o in selected_objects():
        if target == "CURVE":
            if o.type == "CURVE":
                continue
            if o.type == "MESH":
                n = _to_curve(o, keep_original)
                if n is not None:
                    out.append(n)
                continue
            raise unsupported("text as editable curves", "Use convert(target='MESH'), or set extrude and bevel_depth on the text itself.")
        if o.type not in ("MESH", "CURVE", "FONT"):
            continue
        if keep_original:
            old = o
            o = _copy([o], False)[0]
            old.select_set(False)
        me = _bake(o)
        if o.type == "MESH":
            K.mesh_assign(o.data._n, me)
            K.mesh_free(me)
            K.set("objects", o._n, "modifiers", [])
        else:
            d = o.data
            n = by_name("meshes", K.mesh_keep(me, d._n))
            mats = [m for m in d.materials]
            K.set_data(o._n, "meshes", n._n)
            if not len(n.materials):
                for m in mats:
                    n.materials.append(m)
            K.set("objects", o._n, "modifiers", [])
            if K.users(d._k, d._n) == 0:
                _rna.remove_ids(d._k, [d._n])
        out.append(o)
    if out:
        K.select_set([o._n for o in out])
        K.set_active(out[-1]._n if act not in [o._n for o in out] else act)
    return done(out)


def _bake(o):
    """The object as it looks, as a temporary mesh. Refuses when that would lose something."""
    return K.mesh_eval(o._n, True)


def _to_curve(o, keep):
    """The loose edges of a mesh as poly splines."""
    import bmesh.ops as B

    bm = bmesh.new()
    bm.from_mesh(o.data)
    rows = B._chains([e for e in bm.edges if not e.link_faces])
    if not rows:
        raise Refuse(f'"{o._n}" has no edges without faces; only those become curves')
    c = data.curves.new(o.data._n, "CURVE")
    c.dimensions = "3D"
    for r, closed in rows:
        s = c.splines.new("POLY")
        s.points.add(len(r) - 1)
        s.points.foreach_set("co", [x for v in r for x in (*v.co, 0.0)])
        s.use_cyclic_u = closed
    if keep:
        n = data.objects.new(o._n, c)
        n.matrix_world = o.matrix_world
        active_collection().objects.link(n)
        return n
    K.set_data(o._n, "curves", c._n)
    return o


# ---------------------------------------------------------------- modifiers and constraints


@op("object.modifier_add", has_active)
def modifier_add(type="SUBSURF", use_selected_objects=False):
    a = active()
    m = a.modifiers.new(_objects.modifier_name(type), type)
    if m is None:
        raise Refuse(f"this object cannot have a {type} modifier")


def _mod(a, name):
    m = a.modifiers.get(name)
    if m is None:
        if name:
            c = _rna.closest(name, list(a.modifiers.keys()))
            print(f"Warning: '{a._n}' has no modifier '{name}'" + (f"; did you mean '{c}'?" if c else f"; it has: {', '.join(a.modifiers.keys()) or 'none'}"))
        return None
    return m


@op("object.modifier_apply", object_with_active)
def modifier_apply(modifier="", report=False, merge_customdata=True, single_user=False, all_keyframes=False, use_selected_objects=False):
    a = active()
    m = _mod(a, modifier)
    if m is None:
        return {"CANCELLED"}
    if single_user and a.data.users > 1:
        a.data = a.data.copy()
    if a.data.users > 1:
        raise Refuse("Modifiers cannot be applied to multi-user data; use bpy.ops.object.modifier_apply(modifier=..., single_user=True)")
    if a.type != "MESH":
        raise Refuse(f"modifiers of a {a.type.lower()} cannot be applied one by one; use bpy.ops.object.convert(target='MESH')")
    if a.data.shape_keys is not None and m.type not in ("ARMATURE", "SIMPLE_DEFORM", "CAST", "SMOOTH", "WAVE", "DISPLACE", "SHRINKWRAP", "LAPLACIANSMOOTH", "WARP", "CURVE", "HOOK", "LATTICE", "SURFACE_DEFORM", "MESH_DEFORM"):
        raise Refuse("Modifier cannot be applied to a mesh with shape keys")
    names = [x.name for x in a.modifiers]
    i = names.index(m.name)
    # only this one, on the mesh as it is
    old = K.get("objects", a._n, "modifiers")
    one = dict(old[i])
    for k in ("show_viewport", "show_render"):
        if k in one:
            one[k] = True
    K.set("objects", a._n, "modifiers", [one])
    keys = K.get("meshes", a.data._n, "shape_keys") if a.data.shape_keys is not None else None
    try:
        t = K.mesh_eval(a._n, True)
    except RuntimeError:
        K.set("objects", a._n, "modifiers", old)
        raise
    K.mesh_assign(a.data._n, t)
    K.mesh_free(t)
    if m.type == "PARTICLE_SYSTEM":
        del old[i]
    else:
        del old[i]
    K.set("objects", a._n, "modifiers", old)


@op("object.modifier_apply_as_shapekey", object_with_active)
def modifier_apply_as_shapekey(keep_modifier=False, modifier="", report=False, use_selected_objects=False):
    a = active()
    m = _mod(a, modifier)
    if m is None:
        return {"CANCELLED"}
    old = K.get("objects", a._n, "modifiers")
    i = [x.name for x in a.modifiers].index(m.name)
    K.set("objects", a._n, "modifiers", [old[i]])
    t = K.mesh_eval(a._n, True)
    K.set("objects", a._n, "modifiers", old)
    co = K.mesh_read(t, "position")
    K.mesh_free(t)
    if len(co) != 3 * len(a.data.vertices):
        raise Refuse("Modifier changes the number of vertices, it cannot become a shape key")
    if a.data.shape_keys is None:
        a.shape_key_add(name="Basis")
    a.shape_key_add(name=modifier, from_mix=False).data.foreach_set("co", co)
    if not keep_modifier:
        a.modifiers.remove(m)


@op("object.modifier_remove", has_active)
def modifier_remove(modifier="", report=False, use_selected_objects=False):
    m = _mod(active(), modifier)
    if m is None:
        return {"CANCELLED"}
    active().modifiers.remove(m)


def _move_mod(modifier, to):
    a = active()
    m = _mod(a, modifier)
    if m is None:
        return {"CANCELLED"}
    i = [x.name for x in a.modifiers].index(m.name)
    j = to(i, len(a.modifiers))
    if not 0 <= j < len(a.modifiers):
        return {"CANCELLED"}
    a.modifiers.move(i, j)


@op("object.modifier_move_up", has_active)
def modifier_move_up(modifier="", report=False):
    return _move_mod(modifier, lambda i, n: i - 1)


@op("object.modifier_move_down", has_active)
def modifier_move_down(modifier="", report=False):
    return _move_mod(modifier, lambda i, n: i + 1)


@op("object.modifier_move_to_index", has_active)
def modifier_move_to_index(modifier="", index=0, use_selected_objects=False):
    return _move_mod(modifier, lambda i, n: min(index, n - 1))


@op("object.modifier_copy", has_active)
def modifier_copy(modifier="", report=False, use_selected_objects=False):
    a = active()
    m = _mod(a, modifier)
    if m is None:
        return {"CANCELLED"}
    l = K.get("objects", a._n, "modifiers")
    i = [x.name for x in a.modifiers].index(m.name)
    c = dict(l[i])
    c["name"] = unique(c["name"], [x["name"] for x in l])
    l.insert(i + 1, c)
    K.set("objects", a._n, "modifiers", l)


@op("object.modifiers_clear", in_object)
def modifiers_clear():
    for o in selected_objects():
        o.modifiers.clear()


@op("object.modifier_set_active", has_active)
def modifier_set_active(modifier="", report=False):
    pass


@op("object.modifiers_copy_to_selected object.modifier_copy_to_selected", object_with_active)
def modifiers_copy_to_selected(modifier="", report=False):
    a = active()
    l = [m for m in K.get("objects", a._n, "modifiers") if not modifier or m["name"] == modifier]
    for o in selected_objects():
        if o is not a and o.type == a.type:
            K.set("objects", o._n, "modifiers", K.get("objects", o._n, "modifiers") + l)


@op("object.multires_subdivide object.multires_base_apply object.multires_reshape object.multires_unsubdivide", has_active)
def multires(modifier="", mode="CATMULL_CLARK"):
    raise unsupported("multiresolution modifier", "Use a SUBSURF modifier and apply it.")


@op("object.gpencil_modifier_add object.shaderfx_add")
def gpencil_modifier_add(type=""):
    raise unsupported("grease pencil", "Outlines come from the TOON render engine.")


@op("object.constraint_add", has_active)
def constraint_add(type=""):
    active().constraints.new(type)


@op("object.constraint_add_with_targets", has_active)
def constraint_add_with_targets(type=""):
    a = active()
    c = a.constraints.new(type)
    t = [o for o in selected_objects() if o is not a]
    if t and hasattr(c, "target"):
        c.target = t[0]


@op("object.constraints_clear", in_object)
def constraints_clear():
    for o in selected_objects():
        o.constraints.clear()


@op("object.constraints_copy", object_with_active)
def constraints_copy():
    a = active()
    for o in selected_objects():
        if o is not a:
            K.set("objects", o._n, "constraints", K.get("objects", o._n, "constraints") + K.get("objects", a._n, "constraints"))


def _con(constraint, owner):
    o = active()
    if o is None:
        raise Refuse("no active object")
    w = o
    if owner == "BONE":
        w = context.active_pose_bone
        if w is None:
            raise Refuse("no active pose bone: arm.data.bones.active = arm.data.bones['Name']")
    c = w.constraints.get(constraint)
    if c is None:
        raise Refuse(f"'{w.name}' has no constraint '{constraint}'; it has: {', '.join(w.constraints.keys()) or 'none'}")
    return w, c


@op("constraint.childof_set_inverse constraint.objectsolver_set_inverse")
def childof_set_inverse(constraint="", owner="OBJECT"):
    w, c = _con(constraint, owner)
    c.set_inverse_pending = True
    t = c.target
    if t is not None:
        m = t.matrix_world
        if c.subtarget and t.type == "ARMATURE":
            m = m @ t.pose.bones[c.subtarget].matrix
        c.inverse_matrix = m.inverted_safe()


@op("constraint.childof_clear_inverse constraint.objectsolver_clear_inverse")
def childof_clear_inverse(constraint="", owner="OBJECT"):
    _con(constraint, owner)[1].inverse_matrix = Matrix()


@op("constraint.delete")
def constraint_delete(constraint="", owner="OBJECT", report=False):
    w, c = _con(constraint, owner)
    w.constraints.remove(c)


@op("constraint.apply")
def constraint_apply(constraint="", owner="OBJECT", report=False):
    w, c = _con(constraint, owner)
    if owner == "BONE":
        m = _datas._eval_bones(w._id)[w.name].copy()
        w.constraints.remove(c)
        w.matrix = m
        return
    m = w.evaluated_get(None).matrix_world.copy()
    w.constraints.remove(c)
    w.matrix_world = m


@op("constraint.followpath_path_animate")
def followpath_path_animate(constraint="", owner="OBJECT", frame_start=1, length=100):
    w, c = _con(constraint, owner)
    if c.type != "FOLLOW_PATH" or c.target is None:
        raise Refuse("the constraint must be a FOLLOW_PATH with a target curve")
    d = c.target.data
    if d.animation_data is None or d.animation_data.action is None:
        d.path_duration = length
        d.eval_time = 0
        d.keyframe_insert("eval_time", frame=frame_start)
        d.eval_time = length
        d.keyframe_insert("eval_time", frame=frame_start + length)
        for f in d.animation_data.action.fcurves:
            for k in f.keyframe_points:
                k.interpolation = "LINEAR"


@op("constraint.move_up constraint.move_down constraint.move_to_index constraint.stretchto_reset constraint.limitdistance_reset constraint.disable_keep_transform")
def constraint_other(constraint="", owner="OBJECT", index=0):
    _con(constraint, owner)


# ---------------------------------------------------------------- material slots, groups, shape keys


@op("object.material_slot_add", has_active)
def material_slot_add():
    a = active()
    if a.type not in ("MESH", "CURVE", "FONT"):
        return {"CANCELLED"}
    m = a.active_material
    a.data.materials.append(m)
    a.active_material_index = len(a.data.materials) - 1


@op("object.material_slot_remove", has_active)
def material_slot_remove():
    a = active()
    if not len(a.data.materials):
        return {"CANCELLED"}
    a.data.materials.pop(index=a.active_material_index)
    a.active_material_index = max(0, min(a.active_material_index, len(a.data.materials) - 1))


@op("object.material_slot_remove_all", has_active)
def material_slot_remove_all():
    for o in selected_objects():
        if hasattr(o.data, "materials"):
            o.data.materials.clear()


@op("object.material_slot_remove_unused", has_active)
def material_slot_remove_unused():
    for o in selected_objects():
        if o.type == "MESH":
            used = {f.material_index for f in o.data.polygons}
            for i in reversed(range(len(o.data.materials))):
                if i not in used:
                    o.data.materials.pop(index=i)


@op("object.material_slot_copy", has_active)
def material_slot_copy():
    a = active()
    for o in selected_objects():
        if o is not a and hasattr(o.data, "materials"):
            o.data.materials.clear()
            for m in a.data.materials:
                o.data.materials.append(m)


def edit_bm(o=None):
    o = o or active()
    if K.mode() != "EDIT" or o is None or o.type != "MESH":
        raise RuntimeError("Error: this needs a mesh in edit mode: bpy.ops.object.mode_set(mode='EDIT')")
    return bmesh._live(o.data)


@op("object.material_slot_assign", has_active)
def material_slot_assign():
    a = active()
    if K.mode() != "EDIT":
        return {"CANCELLED"}
    if a.type == "MESH":
        i = a.active_material_index
        for f in edit_bm().faces:
            if f.select_:
                f.material_index = i
    elif a.type == "CURVE":
        for s in a.data.splines:
            s.material_index = a.active_material_index


@op("object.material_slot_select object.material_slot_deselect", has_active)
def material_slot_select():
    return _slot_select(True)


@op("object.material_slot_deselect", has_active)
def material_slot_deselect():
    return _slot_select(False)


def _slot_select(on):
    a = active()
    bm = edit_bm()
    for f in list(bm.faces):
        if f.material_index == a.active_material_index:
            f.select_set(on)
    bm.select_flush_mode()


@op("object.vertex_group_add", has_active)
def vertex_group_add():
    a = active()
    a.vertex_groups.new(name="Group")


@op("object.vertex_group_remove", has_active)
def vertex_group_remove(all=False, all_unlocked=False):
    a = active()
    for g in list(a.vertex_groups) if all or all_unlocked else [a.vertex_groups.active]:
        if g is not None:
            a.vertex_groups.remove(g)


def _selected_vertices(a):
    if K.mode() == "EDIT":
        bm = edit_bm(a)
        bm._write(a.data._n)
        bm.verts.index_update()
        return [v.index for v in bm.verts if v.select_]
    return [v.index for v in a.data.vertices if v.select]


def _group(a):
    g = a.vertex_groups.active
    if g is None:
        raise Refuse(f"'{a._n}' has no vertex group; add one: ob.vertex_groups.new(name=...)")
    return g


def _reload(a):
    if K.mode() == "EDIT" and a.type == "MESH":
        bmesh._live(a.data)._reload(a.data._n)


@op("object.vertex_group_assign", has_active)
def vertex_group_assign(use_all_groups=False):
    a = active()
    g = _group(a)
    g.add(_selected_vertices(a), scene().tool_settings.vertex_group_weight, "REPLACE")
    _reload(a)


@op("object.vertex_group_assign_new", has_active)
def vertex_group_assign_new():
    a = active()
    i = _selected_vertices(a)
    a.vertex_groups.new(name="Group").add(i, 1.0, "REPLACE")
    _reload(a)


@op("object.vertex_group_remove_from", has_active)
def vertex_group_remove_from(use_all_groups=False, use_all_verts=False):
    a = active()
    i = _selected_vertices(a) if not use_all_verts else list(range(len(a.data.vertices)))
    for g in list(a.vertex_groups) if use_all_groups else [_group(a)]:
        g.remove(i)
    _reload(a)


def _group_select(on):
    a = active()
    g = _group(a)
    w = {i for i, _ in K.weights_in(a.data._n, g.name)}
    bm = edit_bm(a)
    bm.verts.index_update()
    for v in list(bm.verts):
        if v.index in w:
            v.select_set(on)
    bm.select_flush(on)


@op("object.vertex_group_select", has_active)
def vertex_group_select():
    _group_select(True)


@op("object.vertex_group_deselect", has_active)
def vertex_group_deselect():
    _group_select(False)


@op("object.vertex_group_set_active", has_active)
def vertex_group_set_active(group=""):
    a = active()
    a.vertex_groups.active_index = a.vertex_groups[group].index


@op("object.vertex_group_normalize_all object.vertex_group_normalize", has_active)
def vertex_group_normalize_all(group_select_mode="ALL", lock_active=True):
    a = active()
    for v in a.data.vertices:
        g = [(x.group, x.weight) for x in v.groups]
        s = sum(w for _, w in g)
        if s > 0:
            for i, w in g:
                a.vertex_groups[i].add([v.index], w / s, "REPLACE")


@op("object.vertex_group_clean", has_active)
def vertex_group_clean(group_select_mode="ACTIVE", limit=0.0, keep_single=False):
    a = active()
    for g in [_group(a)] if group_select_mode == "ACTIVE" else list(a.vertex_groups):
        bad = [i for i, w in K.weights_in(a.data._n, g.name) if w <= limit]
        if bad:
            g.remove(bad)


@op("object.vertex_group_smooth object.vertex_group_limit_total object.vertex_group_invert object.vertex_group_levels object.vertex_group_quantize object.vertex_group_mirror "
    "object.vertex_group_copy_to_selected object.vertex_group_sort object.vertex_group_move object.vertex_group_lock object.data_transfer", has_active)
def vertex_group_other(**k):
    raise unsupported("operator for that", "Loop over mesh.vertices and set the weights with vertex_group.add([index], weight, 'REPLACE').")


@op("object.shape_key_add", has_active)
def shape_key_add(from_mix=True):
    a = active()
    a.shape_key_add(name="Key" if a.data.shape_keys is not None else "Basis", from_mix=from_mix)
    a.active_shape_key_index = len(a.data.shape_keys.key_blocks) - 1


@op("object.shape_key_remove", has_active)
def shape_key_remove(all=False, apply_mix=False):
    a = active()
    if a.data.shape_keys is None:
        return {"CANCELLED"}
    if all:
        if apply_mix:
            t = K.mesh_eval(a._n, False)
            K.mesh_assign(a.data._n, t)
            K.mesh_free(t)
        a.shape_key_clear()
    else:
        a.shape_key_remove(a.active_shape_key)


@op("object.shape_key_clear", has_active)
def shape_key_clear():
    for k in list(active().data.shape_keys.key_blocks)[1:]:
        k.value = 0.0


# ---------------------------------------------------------------- physics


def add_rigid_body(ob, type="ACTIVE"):
    enum("object_add", "type", type, ("ACTIVE", "PASSIVE"))
    if ob.type != "MESH" and ob.type not in ("CURVE", "FONT"):
        raise Refuse(f"Can't add Rigid Body to non mesh object ('{ob._n}' is {ob.type})")
    K.set("objects", ob._n, "rigid_body", dict(type=type, collision_shape="CONVEX_HULL" if type == "ACTIVE" else "MESH"))


@op("rigidbody.object_add", object_with_active)
def rb_object_add(type="ACTIVE"):
    add_rigid_body(active(), type)


@op("rigidbody.objects_add", in_object)
def rb_objects_add(type="ACTIVE"):
    s = [o for o in selected_objects() if o.type == "MESH"]
    for o in s:
        add_rigid_body(o, type)
    return done(s)


@op("rigidbody.object_remove", object_with_active)
def rb_object_remove():
    K.set("objects", active()._n, "rigid_body", None)


@op("rigidbody.objects_remove", in_object)
def rb_objects_remove():
    for o in selected_objects():
        K.set("objects", o._n, "rigid_body", None)


@op("rigidbody.world_add rigidbody.world_remove rigidbody.world_export")
def rb_world():
    pass


@op("rigidbody.shape_change", in_object)
def rb_shape(type="MESH"):
    for o in selected_objects():
        if o.rigid_body:
            o.rigid_body.collision_shape = type


@op("rigidbody.mass_calculate", in_object)
def rb_mass(material="Air", density=1.0):
    known = {"Air": 1.2929, "Acrylic": 1400, "Asphalt (Crushed)": 721, "Bark": 240, "Beans (Cocoa)": 593, "Beans (Soy)": 721, "Brick (Pressed)": 2400, "Brick (Common)": 2000, "Brick (Soft)": 1600, "Brass": 8216, "Bronze": 8860,
             "Carbon (Solid)": 2146, "Cardboard": 689, "Cast Iron": 7150, "Cement": 1442, "Chalk (Solid)": 2499, "Coffee (Fresh/Roast)": 500, "Concrete": 2320, "Charcoal": 208, "Copper": 8933, "Fluid": 900, "Glass (Broken)": 1940,
             "Glass (Solid)": 2190, "Gold": 19282, "Granite (Broken)": 1650, "Granite (Solid)": 2691, "Gravel": 2780, "Ice (Crushed)": 593, "Ice (Solid)": 919, "Iron": 7874, "Lead": 11342, "Limestone (Broken)": 1554,
             "Limestone (Solid)": 2611, "Marble (Broken)": 1570, "Marble (Solid)": 2563, "Paper": 1201, "Peanuts (Shelled)": 641, "Peanuts (Not Shelled)": 272, "Plaster": 849, "Plastic": 1200, "Polystyrene": 1050, "Rubber": 1522,
             "Silver": 10501, "Steel": 7860, "Stone": 2515, "Stone (Crushed)": 1602, "Timber": 610, "Wood": 700}
    d = density if material in ("Custom", "DEFAULT") else enum("mass_calculate", "material", material, tuple(known)) and known[material]
    for o in selected_objects():
        if o.rigid_body:
            t = _points(o)
            m = t.loop_triangles
            vs = [o.matrix_world.to_3x3() @ v.co for v in t.vertices]
            v = abs(sum(vs[a].dot(vs[b].cross(vs[c])) for a, b, c in (f.vertices for f in m)) / 6)
            o.rigid_body.mass = max(v * d, 0.001)


@op("rigidbody.object_settings_copy", object_with_active)
def rb_copy():
    a = active()
    for o in selected_objects():
        if o is not a and a.rigid_body:
            K.set("objects", o._n, "rigid_body", K.get("objects", a._n, "rigid_body"))


@op("rigidbody.bake_to_keyframes", in_object)
def rb_bake(frame_start=1, frame_end=250, step=1):
    s = [o for o in selected_objects() if o.rigid_body]
    bake(s, frame_start, frame_end, step, {"OBJECT"}, True)
    for o in s:
        K.set("objects", o._n, "rigid_body", None)


@op("rigidbody.constraint_add rigidbody.connect rigidbody.constraint_remove", in_object)
def rb_constraint(**k):
    raise unsupported("rigid body joints", "Parent the parts, or animate the joint and make the parts kinematic.")


@op("object.forcefield_toggle", has_active)
def forcefield_toggle():
    a = active()
    a.field.type = "FORCE" if a.field.type == "NONE" else "NONE"


@op("object.particle_system_add", object_with_active)
def particle_system_add():
    a = active()
    _objects.add_particles(a, "ParticleSystem" if not len(a.particle_systems) else unique("ParticleSystem", [p.name for p in a.particle_systems]))


@op("object.particle_system_remove", has_active)
def particle_system_remove():
    a = active()
    p = [m for m in a.modifiers if m.type == "PARTICLE_SYSTEM"]
    if not p:
        return {"CANCELLED"}
    a.modifiers.remove(p[-1])


@op("ptcache.bake_all ptcache.bake ptcache.bake_from_cache ptcache.free_bake ptcache.free_bake_all ptcache.add ptcache.remove object.simulation_nodes_cache_bake")
def ptcache(bake=True, **k):
    """Genga computes simulations when a frame needs them; there is nothing to bake by hand."""
    return None


def bake(objects, start, end, step, types, visual, clear_constraints=False, clear_parents=False, bones=None):
    """Write what the animation, constraints and physics do into plain keyframes."""
    s = scene()
    now = s.frame_current
    rows = []
    for f in range(int(start), int(end) + 1, max(step, 1)):
        K.frame(f)
        for o in objects:
            m = o.evaluated_get(None).matrix_world.copy() if "OBJECT" in types else None
            b = dict(_datas._eval_bones(o)) if "POSE" in types and o.type == "ARMATURE" else None
            rows.append((f, o, m, {k: v.copy() for k, v in b.items()} if b else None))
    for o in objects:
        if clear_constraints:
            o.constraints.clear() if "OBJECT" in types else [p.constraints.clear() for p in o.pose.bones]
        if clear_parents and o.parent is not None:
            o.parent = None
            o.matrix_parent_inverse = Matrix()
    last = {}
    for f, o, m, b in rows:
        if m is not None:
            p = o.matrix_parent_inverse if o.parent is None else (o.parent.matrix_world @ o.matrix_parent_inverse)
            l, q, sc = ((p.inverted_safe() @ m) if o.parent is not None else m).decompose()
            if o.rotation_mode == "QUATERNION":
                rot, path = q, "rotation_quaternion"
            else:
                rot, path = q.to_euler(o.rotation_mode, last.get(o._n)) if o._n in last else q.to_euler(o.rotation_mode), "rotation_euler"
                last[o._n] = rot
            o.location, o.scale = l, sc
            setattr(o, path, rot)
            for x in ("location", path, "scale"):
                o.keyframe_insert(x, frame=f)
        if b is not None:
            K.frame(f)
            for p in o.pose.bones:
                if bones is not None and p.name not in bones:
                    continue
                rest = p.bone.matrix_local
                if p.parent is not None:
                    q = b[p.parent.name] @ p.parent.bone.matrix_local.inverted() @ rest
                else:
                    q = rest
                p.matrix_basis = q.inverted_safe() @ b[p.name]
                path = {"QUATERNION": "rotation_quaternion", "AXIS_ANGLE": "rotation_axis_angle"}.get(p.rotation_mode, "rotation_euler")
                for x in ("location", path, "scale"):
                    p.keyframe_insert(x, frame=f)
    K.frame(now)


# ---------------------------------------------------------------- transform


FALLOFF = {
    "SMOOTH": lambda f: 3 * f * f - 2 * f * f * f, "SPHERE": lambda f: (2 * f - f * f) ** 0.5, "ROOT": lambda f: f**0.5, "INVERSE_SQUARE": lambda f: f * (2 - f), "SHARP": lambda f: f * f, "LINEAR": lambda f: f,
    "CONSTANT": lambda f: 1.0, "RANDOM": lambda f: f * 0.5,
}


def orientation(orient_type, orient_matrix=None):
    """Columns = the axes in world space."""
    if orient_matrix is not None:
        return Matrix(orient_matrix).transposed()
    t = orient_type or "GLOBAL"
    if t in ("GLOBAL", "CURSOR", "VIEW"):
        return Matrix.Identity(3)
    a = active()
    if t == "PARENT":
        return a.parent.matrix_world.to_3x3().normalized() if a is not None and a.parent else Matrix.Identity(3)
    if t == "NORMAL" and K.mode() == "EDIT" and a.type == "MESH":
        bm = edit_bm(a)
        fs = [f for f in bm.faces if f.select_]
        n = sum((f.normal for f in fs), Vector(ZERO)) if fs else sum((v.normal for v in bm.verts if v.select_), Vector(ZERO))
        if n.length < 1e-9:
            return a.matrix_world.to_3x3().normalized()
        n = (a.matrix_world.to_3x3().inverted_safe().transposed() @ n).normalized()
        # the first edge gives the other two directions
        y = None
        for f in fs[:1]:
            y = a.matrix_world.to_3x3() @ f.calc_tangent_edge()
        if y is None or y.cross(n).length < 1e-6:
            y = Vector((0, 1, 0)) if abs(n.y) < 0.9 else Vector((1, 0, 0))
        x = y.cross(n).normalized()
        y = n.cross(x)
        return Matrix((x, y, n)).transposed()
    if t in ("LOCAL", "NORMAL", "GIMBAL"):
        return a.matrix_world.to_3x3().normalized() if a is not None else Matrix.Identity(3)
    enum("transform", "orient_type", t, ("GLOBAL", "LOCAL", "NORMAL", "GIMBAL", "VIEW", "CURSOR", "PARENT"))


class Points:
    """What a transform moves in edit mode, in world space."""

    def __init__(self, prop, size, falloff, connected=False):
        self.items = []  # (get, set, weight)
        self.sel = []
        a = active()
        for n in editing or [a._n]:
            o = by_name("objects", n)
            w = o.matrix_world
            inv = w.inverted_safe()
            if o.type == "MESH":
                bm = bmesh._live(o.data)
                bm._stale = True
                bm._dirty = True
                sel = [v for v in bm.verts if v.select_ and not v.hide]
                for v in sel:
                    self.sel.append(w @ v._co)
                self._more(((v, w, inv) for v in sel), 1.0)
                if prop:
                    from mathutils.kdtree import KDTree

                    if sel:
                        t = KDTree(len(sel))
                        for i, v in enumerate(sel):
                            t.insert(w @ v._co, i)
                        t.balance()
                        f = FALLOFF[falloff]
                        for v in bm.verts:
                            if not v.select_ and not v.hide:
                                d = t.find(w @ v._co)[2]
                                if d < size:
                                    self._more([(v, w, inv)], f(1 - d / size))
                for f in bm.faces:
                    f._no = None
            elif o.type == "CURVE":
                for s in o.data.splines:
                    for p in s.bezier_points if s.type == "BEZIER" else s.points:
                        if p.select_control_point if s.type == "BEZIER" else p.select:
                            for x in ("co", "handle_left", "handle_right") if s.type == "BEZIER" else ("co",):
                                if x == "co":
                                    self.sel.append(w @ Vector(p.co[:3]))
                                self.items.append((lambda p=p, x=x, w=w: w @ Vector(getattr(p, x)[:3]), lambda c, p=p, x=x, inv=inv: p._set(x, list(inv @ c)), 1.0))
            elif o.type == "ARMATURE":
                for b in o.data.edit_bones:
                    for x in ("head", "tail"):
                        if b.select or getattr(b, "select_" + x):
                            if x == "head" and b.use_connect and b.parent and (b.parent.select or b.parent.select_tail):
                                continue
                            self.sel.append(w @ getattr(b, x))
                            self.items.append((lambda b=b, x=x, w=w: w @ getattr(b, x), lambda c, b=b, x=x, inv=inv: setattr(b, x, inv @ c), 1.0))

    def _more(self, l, k):
        for v, w, inv in l:
            self.items.append((lambda v=v, w=w: w @ v._co, lambda c, v=v, inv=inv: setattr(v, "_co", inv @ c), k))

    def center(self):
        t = scene().tool_settings.transform_pivot_point
        if not self.sel:
            return Vector(ZERO)
        if t == "CURSOR":
            return scene().cursor.location.copy()
        if t == "BOUNDING_BOX_CENTER":
            return Vector([(min(c[i] for c in self.sel) + max(c[i] for c in self.sel)) / 2 for i in range(3)])
        return sum(self.sel, Vector(ZERO)) / len(self.sel)

    def map(self, f):
        for get, put, k in self.items:
            put(f(get(), k))
        return bool(self.items)


def _roots():
    """The selected objects whose parents are not selected too."""
    s = {o._n for o in selected_objects()}
    out = []
    for o in selected_objects():
        p = o.parent
        while p is not None and p._n not in s:
            p = p.parent
        if p is None:
            out.append(o)
    return out


def _center(objects, override=None):
    if override is not None:
        return Vector(override)
    t = scene().tool_settings.transform_pivot_point
    if t == "CURSOR":
        return scene().cursor.location.copy()
    if t == "ACTIVE_ELEMENT" and active() is not None:
        return active().matrix_world.translation.copy()
    c = [o.matrix_world.translation for o in objects]
    if t == "BOUNDING_BOX_CENTER":
        return Vector([(min(x[i] for x in c) + max(x[i] for x in c)) / 2 for i in range(3)])
    return sum(c, Vector(ZERO)) / len(c)


def _to_parent(o):
    """World directions into the space of the object's location."""
    if o.parent is None:
        return Matrix.Identity(3)
    return (o.matrix_world @ o.matrix_basis.inverted_safe()).to_3x3().inverted_safe()


def _pose():
    return [b for b in (context.selected_pose_bones or [])]


def _constrained(v, axis, neutral):
    return [x if a else neutral for x, a in zip(v, axis)] if any(axis) else v


@op("transform.translate")
def translate(value=ZERO, orient_axis_ortho="X", orient_type="GLOBAL", orient_matrix=None, orient_matrix_type="GLOBAL", constraint_axis=AXES, use_proportional_edit=False,
              proportional_edit_falloff="SMOOTH", proportional_size=1.0, use_proportional_connected=False):
    d = orientation(orient_type, orient_matrix) @ Vector(_constrained(value, constraint_axis, 0.0))
    if K.mode() == "EDIT":
        return done(Points(use_proportional_edit, proportional_size, proportional_edit_falloff).map(lambda c, k: c + d * k))
    if K.mode() == "POSE":
        for b in _pose():
            m = b.matrix.copy()
            m.translation = m.translation + b._id.matrix_world.to_3x3().inverted_safe() @ d
            b.matrix = m
        return None
    s = _roots()
    for o in s:
        o.location = o.location + _to_parent(o) @ d
    return done(s)


def _rotation(value, orient_axis, orient_type, orient_matrix, constraint_axis):
    if isinstance(value, (tuple, list)):
        value = value[0]
    if any(constraint_axis) and orient_axis == "Z":
        orient_axis = "XYZ"[list(constraint_axis).index(True)]
    enum("rotate", "orient_axis", orient_axis, ("X", "Y", "Z"))
    axis = orientation(orient_type, orient_matrix).col["XYZ".index(orient_axis)]
    return Quaternion(axis, value)


@op("transform.rotate")
def rotate(value=0.0, orient_axis="Z", orient_type="GLOBAL", orient_matrix=None, orient_matrix_type="GLOBAL", constraint_axis=AXES, use_proportional_edit=False, proportional_edit_falloff="SMOOTH",
           proportional_size=1.0, center_override=None):
    q = _rotation(value, orient_axis, orient_type, orient_matrix, constraint_axis)
    if K.mode() == "EDIT":
        p = Points(use_proportional_edit, proportional_size, proportional_edit_falloff)
        c = Vector(center_override) if center_override else p.center()
        return done(p.map(lambda x, k: c + (q if k == 1.0 else Quaternion(q.axis, q.angle * k)) @ (x - c)))
    if K.mode() == "POSE":
        for b in _pose():
            w = b._id.matrix_world.to_quaternion()
            m = b.matrix.copy()
            t = m.translation.copy()
            m = (w.inverted() @ q @ w).to_matrix().to_4x4() @ m
            m.translation = t
            b.matrix = m
        return None
    s = _roots()
    if not s:
        return {"CANCELLED"}
    one = scene().tool_settings.transform_pivot_point == "INDIVIDUAL_ORIGINS" and center_override is None
    c = _center(s, center_override) if not one else None
    for o in s:
        p = _to_parent(o)
        pq = p.normalized().to_quaternion()
        turn = pq @ q @ pq.inverted()
        if not one:
            w = o.matrix_world.translation
            o.location = o.location + p @ (c + q @ (w - c) - w)
        if o.rotation_mode == "QUATERNION":
            o.rotation_quaternion = turn @ o.rotation_quaternion
        elif o.rotation_mode == "AXIS_ANGLE":
            a = o.rotation_axis_angle
            r = turn @ Quaternion(a[1:], a[0])
            o.rotation_axis_angle = (r.angle, *r.axis)
        else:
            e = o.rotation_euler
            o.rotation_euler = (turn @ e.to_quaternion()).to_euler(e.order, e)


@op("transform.resize")
def resize(value=ONE, mouse_dir_constraint=ZERO, orient_type="GLOBAL", orient_matrix=None, orient_matrix_type="GLOBAL", constraint_axis=AXES, use_proportional_edit=False,
           proportional_edit_falloff="SMOOTH", proportional_size=1.0, center_override=None):
    value = _constrained(value, constraint_axis, 1.0)
    o3 = orientation(orient_type, orient_matrix)

    def scale(k=1.0):
        return o3 @ Matrix.Diagonal(Vector([1 + (x - 1) * k for x in value])) @ o3.transposed()

    m = scale()
    if K.mode() == "EDIT":
        p = Points(use_proportional_edit, proportional_size, proportional_edit_falloff)
        c = Vector(center_override) if center_override else p.center()
        return done(p.map(lambda x, k: c + (m if k == 1.0 else scale(k)) @ (x - c)))
    if K.mode() == "POSE":
        for b in _pose():
            b.scale = [a * x for a, x in zip(b.scale, value)]
        return None
    s = _roots()
    if not s:
        return {"CANCELLED"}
    one = scene().tool_settings.transform_pivot_point == "INDIVIDUAL_ORIGINS" and center_override is None
    c = _center(s, center_override) if not one else None
    for o in s:
        r = o.matrix_world.to_3x3().normalized()
        l = r.inverted_safe() @ m @ r
        f = [(1 if l[i][i] >= 0 else -1) * (m @ r.col[i]).length for i in range(3)]
        if not one:
            w = o.matrix_world.translation
            o.location = o.location + _to_parent(o) @ (c + m @ (w - c) - w)
        o.scale = [a * b for a, b in zip(o.scale, f)]


@op("transform.mirror")
def mirror(orient_type="GLOBAL", orient_matrix=None, orient_matrix_type="GLOBAL", constraint_axis=AXES, center_override=None):
    if not any(constraint_axis):
        return {"CANCELLED"}
    v = tuple(-1.0 if a else 1.0 for a in constraint_axis)
    if K.mode() != "OBJECT":
        r = resize(value=v, orient_type=orient_type, orient_matrix=orient_matrix, center_override=center_override)
        for n in editing:
            o = by_name("objects", n)
            if o.type == "MESH" and v[0] * v[1] * v[2] < 0:
                for f in bmesh._live(o.data).faces:
                    if f.select_:
                        f.normal_flip()
        return r
    s = _roots()
    o3 = orientation(orient_type, orient_matrix)
    m = o3 @ Matrix.Diagonal(Vector(v)) @ o3.transposed()
    c = _center(s, center_override) if s else None
    t = Matrix.Translation(c) @ m.to_4x4() @ Matrix.Translation(-c) if s else None
    for o in s:
        w = t @ o.matrix_world
        k = o.scale.copy()
        i = max(range(3), key=lambda i: abs((o.matrix_world.to_3x3().normalized().col[i]).dot(o3.col[list(constraint_axis).index(True)])))
        # which axis turns over is chosen so that the rest is a rotation again
        p = (o.matrix_world @ o.matrix_basis.inverted_safe()).inverted_safe() @ w
        r = p.to_3x3().normalized()
        if sum(constraint_axis) % 2:
            r = r @ Matrix.Diagonal(Vector([-1.0 if j == i else 1.0 for j in range(3)]))
            k[i] = -k[i]
        sign = [1 if x >= 0 else -1 for x in o.scale]
        r = r @ Matrix.Diagonal(Vector([float(x) for x in sign]))
        o.location = p.translation
        q = r.to_quaternion()
        if o.rotation_mode == "QUATERNION":
            o.rotation_quaternion = q
        else:
            o.rotation_euler = q.to_euler(o.rotation_euler.order, o.rotation_euler)
        o.scale = k


def _only_edit():
    return None if K.mode() == "EDIT" else "it works in edit mode; call bpy.ops.object.mode_set(mode='EDIT') first"


@op("transform.shrink_fatten", _only_edit)
def shrink_fatten(value=0.0, use_even_offset=False, use_proportional_edit=False, proportional_edit_falloff="SMOOTH", proportional_size=1.0):
    for n in editing:
        bm = bmesh._live(by_name("objects", n).data)
        bm._normals()
        sel = [(v, v.normal.copy(), v.calc_shell_factor() if use_even_offset else 1.0) for v in bm.verts if v.select_]
        for v, no, k in sel:
            v._co = v._co + no * (value * k)
        _touch(bm)


def _touch(bm):
    bm._stale = True
    bm._dirty = True
    for f in bm.faces:
        f._no = None


@op("transform.push_pull")
def push_pull(value=0.0):
    if K.mode() == "EDIT":
        p = Points(False, 1.0, "SMOOTH")
        c = p.center()
        return done(p.map(lambda x, k: x + (c - x).normalized() * -value if (c - x).length else x))
    s = _roots()
    c = _center(s) if s else None
    for o in s:
        w = o.matrix_world.translation
        if (w - c).length:
            o.location = o.location + _to_parent(o) @ ((w - c).normalized() * value)
    return done(s)


@op("transform.tosphere")
def tosphere(value=0.0):
    if K.mode() == "EDIT":
        p = Points(False, 1.0, "SMOOTH")
        c = p.center()
        r = sum((x - c).length for x in p.sel) / max(len(p.sel), 1)
        return done(p.map(lambda x, k: c + (x - c).normalized() * ((x - c).length * (1 - value) + r * value) if (x - c).length else x))
    s = _roots()
    if not s:
        return {"CANCELLED"}
    c = _center(s)
    d = [o.matrix_world.translation - c for o in s]
    r = sum(x.length for x in d) / len(d)
    for o, x in zip(s, d):
        if x.length:
            o.location = o.location + _to_parent(o) @ (x.normalized() * (x.length * (1 - value) + r * value) - x)


@op("transform.shear", _only_edit)
def shear(angle=0.0, value=0.0, orient_axis="Z", orient_axis_ortho="X", orient_type="GLOBAL", orient_matrix=None):
    from math import tan

    v = value if not isinstance(value, (tuple, list)) else value[0]
    t = tan(angle) if angle else v
    o3 = orientation(orient_type, orient_matrix)
    a = "XYZ".index(orient_axis_ortho)
    b = 3 - a - "XYZ".index(orient_axis) if orient_axis != orient_axis_ortho else (a + 1) % 3
    p = Points(False, 1.0, "SMOOTH")
    c = p.center()

    def f(x, k):
        l = o3.transposed() @ (x - c)
        l[a] += t * l[b]
        return c + o3 @ l

    return done(p.map(f))


@op("transform.bend", _only_edit)
def bend(**k):
    raise unsupported("transform.bend", "Use a SIMPLE_DEFORM modifier with deform_method='BEND'.")


@op("transform.vertex_random", _only_edit)
def vertex_random(offset=0.0, uniform=0.0, normal=0.0, seed=0, wait_for_input=True):
    import random

    r = random.Random(seed)
    for n in editing:
        bm = bmesh._live(by_name("objects", n).data)
        bm._normals()
        l = [(v, v.normal.copy()) for v in bm.verts if v.select_]
        for v, no in l:
            d = Vector([r.gauss(0, 1) for _ in range(3)]).normalized()
            d = d.lerp(no * r.uniform(-1, 1), normal) if normal else d
            v._co = v._co + d * (offset * (uniform + (1 - uniform) * r.random()))
        _touch(bm)


@op("transform.edge_crease", _only_edit)
def edge_crease(value=0.0, snap=False):
    _edge_value("crease_edge", value)


@op("transform.vert_crease", _only_edit)
def vert_crease(value=0.0):
    note("creases of vertices", "creases of edges work: bpy.ops.transform.edge_crease(value=...)")


@op("transform.edge_bevelweight", _only_edit)
def edge_bevelweight(value=0.0, snap=False):
    _edge_value("bevel_weight_edge", value)


def _edge_value(layer, value):
    for n in editing:
        bm = bmesh._live(by_name("objects", n).data)
        l = bm.edges.layers.float.get(layer) or bm.edges.layers.float.new(layer)
        for e in bm.edges:
            if e.select_:
                e[l] = max(0.0, min(1.0, e[l] + value))
        bm._dirty = True


@op("transform.edge_slide transform.vert_slide", _only_edit)
def edge_slide(value=0.0, single_side=False, use_even=False, flipped=False):
    from ._op_mesh import slide

    slide(bmesh._live(active().data), value, use_even, flipped)


@op("transform.transform")
def transform(mode="TRANSLATION", value=(0.0, 0.0, 0.0, 0.0), orient_axis="Z", orient_type="GLOBAL", orient_matrix=None, constraint_axis=AXES):
    if mode == "TRANSLATION":
        return translate(value=value[:3], orient_type=orient_type, orient_matrix=orient_matrix, constraint_axis=constraint_axis)
    if mode == "ROTATION":
        return rotate(value=value[0], orient_axis=orient_axis, orient_type=orient_type, orient_matrix=orient_matrix)
    if mode == "RESIZE":
        return resize(value=value[:3], orient_type=orient_type, orient_matrix=orient_matrix, constraint_axis=constraint_axis)
    if mode == "BONE_ROLL":
        for b in active().data.edit_bones:
            if b.select:
                b.roll = b.roll + value[0]
        return None
    raise unsupported(f"transform.transform(mode='{mode}')", "TRANSLATION, ROTATION, RESIZE and BONE_ROLL work.")


@op("transform.trackball transform.skin_resize transform.tilt transform.select_orientation transform.create_orientation transform.delete_orientation transform.seq_slide transform.from_gizmo transform.bbone_resize transform.rotate_normal")
def transform_other(**k):
    note("this transform operator")


@op("object.align", with_selected)
def align(bb_quality=True, align_mode="OPT_2", relative_to="OPT_4", align_axis=set()):
    s = selected_objects()
    box = {}
    for o in s:
        c = [o.matrix_world @ Vector(x) for x in o.bound_box]
        box[o._n] = [min(x[i] for x in c) for i in range(3)], [max(x[i] for x in c) for i in range(3)]
    pick = {"OPT_1": lambda b, i: b[0][i], "OPT_2": lambda b, i: (b[0][i] + b[1][i]) / 2, "OPT_3": lambda b, i: b[1][i]}[align_mode]
    for a in align_axis:
        i = "XYZ".index(a)
        if relative_to == "OPT_1":
            to = 0.0
        elif relative_to == "OPT_2":
            to = scene().cursor.location[i]
        elif relative_to == "OPT_4" and active() is not None:
            to = pick(box[active()._n], i) if active()._n in box else active().matrix_world.translation[i]
        else:
            to = pick(([min(b[0][i] for b in box.values())] * 3, [max(b[1][i] for b in box.values())] * 3), i)
        for o in s:
            d = Vector(ZERO)
            d[i] = to - pick(box[o._n], i)
            o.location = o.location + _to_parent(o) @ d


@op("object.paths_calculate object.paths_update object.paths_clear object.laplaciandeform_bind object.meshdeform_bind object.correctivesmooth_bind object.surfacedeform_bind object.simulation_nodes_cache_calculate_to_frame "
    "object.assign_property_defaults object.isolate_type_render object.instance_offset_from_cursor object.instance_offset_from_object object.unlink_data")
def nothing(**k):
    pass


@op("object.quick_fur", with_selected)
def quick_fur(density="MEDIUM", length=0.1, radius=0.001, view_percentage=1.0, apply_hair_guides=True, use_noise=True, use_frizz=True):
    for o in selected_objects():
        if o.type == "MESH":
            p = _objects.add_particles(o, "Fur")
            p.settings.type = "HAIR"
            p.settings.count = {"LOW": 1000, "MEDIUM": 10000, "HIGH": 100000}.get(density, 10000)
            p.settings.hair_length = length


@op("object.delete_fix_to_camera_keys object.fix_to_camera")
def fix_to_camera(**k):
    note("fix_to_camera")
