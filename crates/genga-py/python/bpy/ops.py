"""bpy.ops: Blender's operators by name. The handlers are in the _op_* files; here is the calling
convention: how arguments are checked, when an operator refuses, and what it returns."""

import _genga as K

from . import _meshes, _rna
from ._opnames import OPS
from ._rna import closest, note

HANDLERS = {}  # "object.delete" -> (function, poll)
USER = {}  # "object.my_operator" -> class registered by a script
CONTEXTS = ("INVOKE_DEFAULT", "INVOKE_REGION_WIN", "INVOKE_REGION_CHANNELS", "INVOKE_REGION_PREVIEW", "INVOKE_AREA", "INVOKE_SCREEN", "EXEC_DEFAULT", "EXEC_REGION_WIN", "EXEC_REGION_CHANNELS", "EXEC_REGION_PREVIEW", "EXEC_AREA", "EXEC_SCREEN")

# arguments that steer the mouse and the window, not the result
QUIET = set(
    "release_confirm confirm use_undo mirror snap snap_elements use_snap_project snap_target use_snap_self use_snap_edit use_snap_nonedit use_snap_selectable use_snap_to_same_target snap_face_nearest_steps "
    "snap_point snap_align snap_normal gpencil_strokes cursor_transform texture_space remove_on_cancel use_duplicated_keyframes view2d_edge_pan use_accurate use_automerge_and_split correct_uv "
    "wait_for_input check_existing filter_blender filter_backup filter_image filter_movie filter_python filter_font filter_sound filter_text filter_archive filter_btx filter_alembic filter_usd "
    "filter_obj filter_volume filter_folder filter_blenlib filter_glob filemode display_type sort_method hide_props_region show_multiview use_multiview directory_mode relative_path report "
    "orient_matrix_type use_even_offset_flag center_override allow_navigation is_playback use_viewport cursor_x cursor_y mouse_x mouse_y xmin xmax ymin ymax path session_uid drop_x drop_y "
    "export_nthreads ui_tab will_save_settings import_settings loop_slide use_proportional_connected use_proportional_projected proportional_edit_falloff proportional_size compress "
    "debug use_modifier_stack use_restrict_tag use_uvs merge_customdata keep_open correct_aspect iter_type "
    "export_format_flag view".split()
)
# names that older versions had: None = without effect now
OLD = {
    "mesh.primitive_uv_sphere_add": {"size": "radius"}, "mesh.primitive_ico_sphere_add": {"size": "radius"}, "mesh.normals_make_consistent": {"use_inside": "inside"},
    "object.select_all": {"type": "action"}, "object.light_add": {"energy": None}, "transform.rotate": {"axis": None, "constraint_orientation": "orient_type"},
    "object.modifier_apply": {"apply_as": None}, "export_scene.gltf": {"export_selected": "use_selection", "export_colors": None}, "object.text_add": {"text": None},
    "wm.save_as_mainfile": {"check_existing": None}, "mesh.bevel": {"vertex_only": None, "offset_pct": None}, "object.shade_smooth": {"use_auto_smooth": None, "auto_smooth_angle": None},
}
OLD_ALL = {"view_align": None, "layers": None, "constraint_orientation": "orient_type", "proportional": None, "enter_editmode": "enter_editmode"}


class Refuse(Exception):
    """An operator that cannot work here: the message goes into Blender's error."""


def op(name, poll=None, **fixed):
    """Marks the handler of an operator. Several names are possible: "a.b a.c"."""

    def add(f):
        for n in name.split():
            HANDLERS[n] = (f, poll, fixed)
        return f

    return add


def _types(f):
    """What the arguments of a handler look like, from their defaults."""
    c = f.__code__
    n = c.co_varnames[: c.co_argcount + c.co_kwonlyargcount]
    d = dict(zip(n[c.co_argcount - len(f.__defaults__ or ()) : c.co_argcount], f.__defaults__ or ()))
    d.update(f.__kwdefaults__ or {})
    return n, d, bool(c.co_flags & 8)


BAD = "Converting py args to operator properties:"


def _check(id, k, v, d):
    """The value as the type of the default, or Blender's error."""
    group, name = id.split(".")
    what = f"{BAD} {group.upper()}_OT_{name}.{k}"
    if isinstance(d, bool):
        if isinstance(v, (bool, int)):
            return bool(v)
        raise TypeError(f"{what} expected True/False or 0/1, not {type(v).__name__}")
    if isinstance(d, int):
        if isinstance(v, (int, bool)):
            return int(v)
        if hasattr(v, "__index__"):
            return v.__index__()
        raise TypeError(f"{what} expected an int type, not {type(v).__name__}")
    if isinstance(d, float):
        if isinstance(v, (int, float)):
            return float(v)
        try:
            return float(v) if not isinstance(v, str) else v / 1
        except TypeError:
            raise TypeError(f"{what} expected a float type, not {type(v).__name__}") from None
    if isinstance(d, str):
        if isinstance(v, str):
            return v
        if hasattr(v, "__fspath__") and k in ("filepath", "directory", "filename"):
            return v.__fspath__()
        raise TypeError(f"{what} expected a string{' enum' if d.isupper() else ' type'}, not {type(v).__name__}")
    if isinstance(d, tuple) and d and isinstance(d[0], (float, bool)):
        try:
            l = [float(x) if isinstance(d[0], float) else bool(x) for x in v]
        except TypeError:
            raise TypeError(f"{what} expected a sequence of {len(d)} numbers, not {type(v).__name__}") from None
        if len(l) != len(d):
            raise ValueError(f"{BAD} {k}: sequences of dimension 0 should contain {len(d)} items, not {len(l)}")
        return tuple(l)
    return v


def enum(id, k, v, names):
    if v not in names:
        c = closest(str(v), names)
        raise TypeError(f'{BAD} enum "{v}" not found in {tuple(names)!r}' + (f"; did you mean {c!r}?" if c and c != v else f" for {id}({k}=...)"))
    return v


class _Result(set):
    pass


class Operator:
    """One callable operator, like bpy.ops.object.delete"""

    __slots__ = ("_i",)

    def __init__(self, i):
        self._i = i

    def idname_py(self):
        return self._i

    def idname(self):
        a, b = self._i.split(".")
        return f"{a.upper()}_OT_{b}"

    def poll(self, *a):
        i = self._i
        if i in USER:
            return bool(USER[i].poll(_context())) if hasattr(USER[i], "poll") else True
        h = HANDLERS.get(i)
        return h is not None and (h[1] is None or h[1]() is None)

    def get_rna_type(self):
        return _Rna(self._i)

    @property
    def bl_options(self):
        return {"REGISTER", "UNDO"}

    def __repr__(self):
        a, b = self._i.split(".")
        names = HANDLERS.get(self._i)
        args = ""
        if names:
            n, d, _ = _types(names[0])
            args = ", ".join(f"{x}={d[x]!r}" for x in n if x in d and not x.startswith("_"))
        elif self._i in OPS:
            args = ", ".join(OPS[self._i].split())
        return f"# {b.replace('_', ' ').capitalize()}\nbpy.ops.{self._i}({args})"

    def __call__(self, *args, **k):
        i = self._i
        context = "EXEC_DEFAULT"
        for a in args:
            if isinstance(a, str):
                if a not in CONTEXTS:
                    raise TypeError(f"Calling operator \"bpy.ops.{i}\" error, expected a string enum in {CONTEXTS}, not {a!r}; arguments need their name, like bpy.ops.{i}(name={a!r})")
                context = a
            elif isinstance(a, dict):
                raise ValueError(f"1-2 args execution context is supported: bpy.ops.{i} does not take a context dictionary any more; use `with bpy.context.temp_override(object=ob): bpy.ops.{i}(...)`")
            elif not isinstance(a, (bool, int)):
                raise ValueError(f"1-2 args execution context is supported; the arguments of bpy.ops.{i} need their names")
        if i in USER:
            return _run_user(USER[i], context, k)
        h = HANDLERS.get(i)
        if h is None:
            raise _absent(i)
        f, poll, fixed = h
        why = poll() if poll else None
        if why:
            raise RuntimeError(f"Operator bpy.ops.{i}.poll() failed, context is incorrect: {why}")
        names, d, more = _types(f)
        known = OPS.get(i, "").split()
        old = OLD.get(i, {})
        out = {}
        for n, v in k.items():
            if n in names and n in d:
                out[n] = _check(i, n, v, d[n])
            elif n in old or (n in OLD_ALL and n not in known):
                to = old[n] if n in old else OLD_ALL[n]
                if to in d:
                    out[to] = _check(i, to, v, d[to])
                elif to is None:
                    note(f"bpy.ops.{i}({n}=...)", "this argument no longer exists")
            elif n in known:
                if more:
                    out[n] = v
                elif n not in QUIET and v not in (None, False, "", 0, 0.0):
                    note(f"bpy.ops.{i}({n}=...)")
            else:
                c = closest(n, [x for x in known if x not in QUIET])
                raise TypeError(f'{BAD}: keyword "{n}" unrecognized' + (f"; did you mean {c!r}?" if c else f". bpy.ops.{i} has: {', '.join(x for x in known if x not in QUIET) or 'no arguments'}"))
        out.update(fixed)
        _meshes.flush()
        try:
            r = f(**out)
        except Refuse as e:
            raise RuntimeError(f"Error: {e}") from None
        except RuntimeError as e:
            m = str(e)
            if m.startswith(("Error", "Operator ", "Genga has no")):
                raise
            raise RuntimeError(f"Error: {m}") from None
        K.refresh()
        return {"FINISHED"} if r is None else r


def _context():
    from ._scene import context

    return context


NO_PLACE = {"view3d", "screen", "workspace", "outliner", "ui", "buttons", "info", "console", "view2d", "file", "text", "wm", "ed", "preferences", "script", "script_editor", "cachefile", "extensions", "clip", "graph", "action", "logic"}
INSTEAD = {
    "sculpt": "Brush strokes: genga.ops.mesh.sculpt(brush=..., points=...). Whole shapes: change vertices with bmesh, or modifiers.",
    "sculpt_curves": "Hair strands: a SCATTER modifier with a strand object, or curves with a bevel (bpy.data.curves).",
    "curves": "Hair strands: a SCATTER modifier with a strand object, or curves with a bevel (bpy.data.curves).",
    "geometry": "Build the geometry with bmesh or modifiers.",
    "grease_pencil": "Draw lines with curves (bpy.data.curves with bevel_depth), and outlines with the TOON render engine.",
    "gpencil": "Draw lines with curves (bpy.data.curves with bevel_depth), and outlines with the TOON render engine.",
    "fluid": "Genga has no fluids; particles with a material that glows or is transparent come close.",
    "mball": "Genga has no metaballs: join spheres with a BOOLEAN modifier (UNION) and smooth them with REMESH or SMOOTH.",
    "lattice": "Genga has no lattices: use SIMPLE_DEFORM, CURVE or HOOK-like deformation with shape keys.",
    "surface": "Genga has no NURBS surfaces: build a grid mesh with a SUBSURF modifier, or a curve with bevel.",
    "clip": "Genga has no motion tracking.",
    "mask": "Genga has no masks.",
    "node": "Work on the node tree itself: tree.nodes.new(type), tree.nodes.remove(node), tree.links.new(output, input).",
    "poselib": "Keep poses as actions: pose_bone.keyframe_insert(...) and nla strips.",
    "asset": "Genga has no asset library: wm.append(filepath=...) takes objects from another .genga file.",
    "paint": "Colours per corner: mesh.color_attributes.new(...).data[i].color; images: image.pixels.",
    "paintcurve": "Colours per corner: mesh.color_attributes.new(...).data[i].color; images: image.pixels.",
    "particle": "Particles are set up with ob.modifiers.new(name, 'PARTICLE_SYSTEM') and ob.particle_systems[0].settings.",
    "dpaint": "Genga has no dynamic paint.",
    "scene": "",
}
# operators that Blender itself does not have any more
GONE = {
    "object.lamp_add": "bpy.ops.object.light_add(type='POINT')",
    "object.gpencil_add": "curves with a bevel (bpy.data.curves.new(name, 'CURVE')); Genga has no Grease Pencil",
    "object.lattice_add": "a SIMPLE_DEFORM or CURVE modifier, or shape keys; Genga has no lattices",
    "wm.collada_export": "bpy.ops.export_scene.gltf(filepath=...)",
    "wm.collada_import": "bpy.ops.import_scene.gltf(filepath=...)",
    "object.group_link": "collection.objects.link(ob)",
    "group.create": "bpy.data.collections.new(name)",
    "mesh.uv_texture_add": "mesh.uv_layers.new(name=...)",
    "mesh.vertex_color_add": "mesh.color_attributes.new(name=..., type='BYTE_COLOR', domain='CORNER')",
    "object.make_dupli_face": "ob.instance_type = 'FACES'",
    "view3d.snap_cursor_to_center": "scene.cursor.location = (0, 0, 0)",
    "render.opengl": "bpy.ops.render.render(write_still=True)",
}
ALTERNATIVE = {
    "mesh.knife_tool": "Cut with bpy.ops.mesh.bisect(plane_co=..., plane_no=...) or bmesh.ops.bisect_plane.",
    "mesh.knife_project": "Cut with a BOOLEAN modifier or bpy.ops.mesh.bisect.",
    "object.bake": "Genga cannot bake shading into images yet; procedural materials render directly without it.",
    "object.quick_smoke": "Genga has no smoke simulation: use a world or object with a Principled Volume, or particles.",
    "object.quick_liquid": "Genga has no fluids.",
    "object.quick_fur": "Use a SCATTER modifier with a blade or strand object.",
    "object.quick_explode": "Split the mesh (bpy.ops.mesh.separate(type='LOOSE')) and give the parts rigid bodies.",
    "object.metaball_add": INSTEAD["mball"],
    "object.lightprobe_add": "Genga's renderer needs no light probes; leave it out.",
    "object.grease_pencil_add": INSTEAD["grease_pencil"],
    "object.gpencil_add": INSTEAD["grease_pencil"],
    "object.volume_add": "Use a mesh with a Principled Volume material.",
    "object.hook_add_newob": "Move the vertices with a vertex group and an armature bone, or with shape keys.",
    "object.hook_add_selob": "Move the vertices with a vertex group and an armature bone, or with shape keys.",
    "object.voxel_remesh": "Use the REMESH modifier: ob.modifiers.new('Remesh', 'REMESH') with voxel_size, then modifier_apply.",
    "object.quadriflow_remesh": "Use the REMESH modifier (mode='VOXEL') and then a SUBSURF modifier.",
    "object.multires_subdivide": "Use a SUBSURF modifier and apply it.",
    "object.particle_system_add": "",
    "scene.new": "Genga keeps one scene per file: save another file with wm.save_as_mainfile(filepath=..., copy=True).",
    "wm.usd_export": "Use bpy.ops.export_scene.gltf(filepath=...glb).",
    "wm.alembic_export": "Use bpy.ops.export_scene.gltf(filepath=...glb), which holds animation.",
    "wm.modal_timer_operator": "",
}


def _absent(i):
    group, name = i.split(".")
    if i in OPS:
        more = ALTERNATIVE.get(i) or INSTEAD.get(group, "")
        return RuntimeError(f"Genga has no operator bpy.ops.{i}. {more}".rstrip())
    here = [x for x in OPS if x.startswith(group + ".")] + [x for x in USER if x.startswith(group + ".")]
    c = closest(i, here) or closest(i, OPS)
    return AttributeError(f'Calling operator "bpy.ops.{i}" error, could not be found' + (f"; use {GONE[i]}" if i in GONE else f"; did you mean bpy.ops.{c}?" if c else ""))


class _Module:
    """bpy.ops.object, bpy.ops.mesh, ..."""

    __slots__ = ("_m", "_c")

    def __init__(self, m):
        self._m = m
        self._c = {}

    def __getattr__(self, n):
        if n.startswith("__"):
            raise AttributeError(n)
        c = self._c.get(n)
        if c is None:
            c = self._c[n] = Operator(f"{self._m}.{n}")
        return c

    def __dir__(self):
        return sorted(x.split(".")[1] for x in {**HANDLERS, **USER} if x.startswith(self._m + "."))

    def __repr__(self):
        return f"<module like class 'bpy.ops.{self._m}'>"


_modules = {}


def __getattr__(n):
    if n.startswith("__"):
        raise AttributeError(n)
    m = _modules.get(n)
    if m is None:
        m = _modules[n] = _Module(n)
    return m


def __dir__():
    return sorted({x.split(".")[0] for x in {**HANDLERS, **USER}})


class _RnaProp:
    def __init__(self, name, default):
        self.identifier = name
        self.name = name.replace("_", " ").title()
        self.default = default


class _Rna:
    """bpy.ops.x.y.get_rna_type(): the names of the arguments."""

    def __init__(self, i):
        self.identifier = Operator(i).idname()
        self.name = i.split(".")[1].replace("_", " ").title()
        self.description = ""
        d = _types(HANDLERS[i][0])[1] if i in HANDLERS else {}
        self.properties = {n: _RnaProp(n, d.get(n)) for n in OPS.get(i, "").split()}


# ---------------------------------------------------------------- operators of the script


def _run_user(cls, context, k):
    from .props import apply

    c = _context()
    if hasattr(cls, "poll") and not cls.poll(c):
        m = getattr(cls, "_poll_message", "")
        cls._poll_message = ""
        raise RuntimeError(f"Operator bpy.ops.{cls.bl_idname}.poll() " + (m or "failed, context is incorrect"))
    o = cls.__new__(cls)
    o._reports = []
    apply(o, cls, k, f"{BAD}: ")
    try:
        cls.__init__(o)
    except TypeError:
        pass
    if context.startswith("INVOKE") and hasattr(o, "invoke"):
        r = o.invoke(c, _Event())
    elif hasattr(o, "execute"):
        r = o.execute(c)
    else:
        raise RuntimeError(f"Error: the operator {cls.bl_idname} has no execute() method")
    if not isinstance(r, (set, frozenset)):
        raise RuntimeError(f"Error: class {cls.__name__}, function execute: incompatible return value: expected a set like {{'FINISHED'}}, not {type(r).__name__}")
    bad = [m for t, m in o._reports if t & {"ERROR", "ERROR_INVALID_INPUT", "ERROR_INVALID_CONTEXT", "ERROR_OUT_OF_MEMORY"}]
    if bad:
        raise RuntimeError("Error: " + "\n".join(bad))
    if "RUNNING_MODAL" in r:
        note(f"the modal operator {cls.bl_idname}", "there are no mouse events in a script: do the work in execute()")
    return set(r)


class _Event:
    type = "NONE"
    value = "PRESS"
    mouse_x = mouse_y = mouse_region_x = mouse_region_y = mouse_prev_x = mouse_prev_y = 0
    shift = ctrl = alt = oskey = False
    unicode = ascii = ""


# ---------------------------------------------------------------- helpers for the handlers


def in_object():
    m = K.mode()
    if m != "OBJECT":
        return f"it works in object mode and this is {_context().mode}; call bpy.ops.object.mode_set(mode='OBJECT') first"


def has_active():
    if not K.active():
        return "no object is active; set bpy.context.view_layer.objects.active = ob first"


def object_with_active():
    return in_object() or has_active()


def with_selected():
    return in_object() or (None if K.selection()["objects"] else "nothing is selected; use ob.select_set(True) first")


def active():
    return _context().active_object


def last_render():
    return _last.get("path")


_last = {}

from . import _op_mesh, _op_object, _op_rest  # noqa: E402
from ._op_object import add_rigid_body  # noqa: E402, F401
from ._op_rest import frame_file  # noqa: E402, F401
