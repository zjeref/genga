"""Describes the open scene as JSON, the same way in Blender and in Genga, so that the two can be
compared: `dump()` returns a dictionary of plain values."""

import bpy


def r(v):
    try:
        return [round(float(x), 5) + 0.0 for x in v]
    except TypeError:
        return round(float(v), 5) + 0.0


def plain(v):
    """A custom property."""
    if v is None or isinstance(v, (str, bool, int)):
        return v
    if hasattr(v, "keys"):
        return {k: plain(v[k]) for k in v.keys()}
    if hasattr(v, "__iter__"):
        return [plain(x) for x in v]
    return r(v)


def name(n):
    return n.replace("é", "e")


def mat(m):
    return [r(row) for row in m]


def points(co):
    """All of them when there are few, else what describes the cloud."""
    n = len(co)
    if n <= 120:
        return [r(c) for c in co]
    ax = [[c[i] for c in co] for i in range(3)]
    return {"min": r([min(a) for a in ax]), "max": r([max(a) for a in ax]), "mean": r([sum(a) / n for a in ax]), "square": r([sum(x * x for x in a) / n for a in ax])}


def mesh(me):
    d = {"verts": len(me.vertices), "edges": len(me.edges), "faces": len(me.polygons), "co": points([v.co for v in me.vertices])}
    sides = {}
    for p in me.polygons:
        k = str(len(p.vertices))
        sides[k] = sides.get(k, 0) + 1
    d["sides"] = sides
    d["area"] = round(sum(p.area for p in me.polygons), 3)
    d["normal"] = [round(sum(p.normal[i] * p.area for p in me.polygons), 3) + 0.0 for i in range(3)]
    d["smooth"] = sum(p.use_smooth for p in me.polygons)
    m = {}
    for p in me.polygons:
        m[str(p.material_index)] = m.get(str(p.material_index), 0) + 1
    d["material_index"] = m
    d["seams"] = sum(e.use_seam for e in me.edges)
    d["sharp"] = sum(e.use_edge_sharp for e in me.edges)
    d["uv"] = {}
    for l in me.uv_layers:
        u = [x.uv for x in l.data]
        if u:
            d["uv"][l.name] = [r([min(x[0] for x in u), min(x[1] for x in u)]), r([max(x[0] for x in u), max(x[1] for x in u)])]
    d["colors"] = sorted(a.name for a in me.color_attributes)
    if me.shape_keys:
        d["keys"] = [[k.name, r(k.value), r(k.data[len(k.data) // 2].co)] for k in me.shape_keys.key_blocks]
    return d


def curve(cu):
    out = []
    for s in cu.splines:
        if s.type == "BEZIER":
            p = [[r(p.co), r(p.handle_left), r(p.handle_right), r(p.radius)] for p in s.bezier_points]
        else:
            p = [[r(p.co), r(p.radius)] for p in s.points]
        out.append({"type": s.type, "cyclic": s.use_cyclic_u, "points": p[:60], "count": len(p)})
    return {"splines": out, "bevel": r(cu.bevel_depth), "extrude": r(cu.extrude), "dimensions": cu.dimensions, "resolution": cu.resolution_u}


def value(v):
    if isinstance(v, (bool, int, str)) or v is None:
        return v
    if isinstance(v, float):
        return r(v)
    if hasattr(v, "name"):
        return name(v.name)
    try:
        return r(v)
    except (TypeError, ValueError):
        return str(v)


def nodes(t):
    d = {}
    for n in t.nodes:
        i = {}
        for s in n.inputs:
            if s.enabled and not s.is_linked and hasattr(s, "default_value") and s.type != "SHADER" and s.default_value is not None:
                i[s.name] = value(s.default_value)
        e = {"type": n.bl_idname, "inputs": i}
        if n.type == "VALTORGB":
            e["ramp"] = [[r(x.position), r(x.color)] for x in n.color_ramp.elements]
        for p in ("operation", "blend_type", "data_type", "distribution", "noise_dimensions", "feature", "distance", "interpolation", "gradient_type", "wave_type", "bands_direction"):
            if hasattr(n, p) and not isinstance(getattr(n, p), (list, tuple)):
                e[p] = getattr(n, p)
        d[n.name] = e
    l = sorted([a.from_node.name, a.from_socket.name, a.to_node.name, a.to_socket.name] for a in t.links)
    return {"nodes": d, "links": l}


def animation(i):
    a = getattr(i, "animation_data", None)
    if a is None:
        return None
    d = {}
    if a.action:
        c = []
        bags = [b for l in a.action.layers for s in l.strips for b in s.channelbags]
        curves = [f for b in bags if b.slot_handle == a.action_slot_handle for f in b.fcurves]
        for f in curves:
            k = [[r(p.co), p.interpolation] for p in f.keyframe_points]
            lo, hi = (f.keyframe_points[0].co[0], f.keyframe_points[-1].co[0]) if len(k) else (1, 1)
            c.append([f.data_path, f.array_index, k[:40], len(k), [round(f.evaluate(lo + (hi - lo) * t), 3) for t in (0, 0.13, 0.35, 0.5, 0.77, 1, 1.3)], [m.type for m in f.modifiers]])
        d["curves"] = sorted(c, key=lambda x: (x[0], x[1]))
    if len(a.drivers):
        d["drivers"] = sorted([x.data_path, x.array_index, x.driver.type, x.driver.expression if x.driver.type == "SCRIPTED" else ""] for x in a.drivers)
    if len(a.nla_tracks):
        d["nla"] = [[[s.name, r(s.frame_start), r(s.frame_end), r(s.repeat)] for s in t.strips] for t in a.nla_tracks]
    return d or None


SKIP = {"rna_type", "name", "type", "is_active", "show_expanded", "is_override_data", "persistent_uid", "execution_time", "use_pin_to_last", "bl_rna"}


def settings(m, names):
    d = {"name": m.name, "type": m.type}
    for n in names:
        if hasattr(m, n):
            d[n] = value(getattr(m, n))
    return d


MOD = ("levels", "render_levels", "count", "relative_offset_displace", "use_relative_offset", "use_constant_offset", "constant_offset_displace", "width", "segments", "limit_method", "thickness", "offset", "object", "strength",
       "mid_level", "ratio", "angle", "deform_method", "operation", "factor", "iterations", "screw_offset", "steps", "use_clip", "mirror_object", "voxel_size", "mode", "affect", "target", "height", "speed")
CON = ("target", "subtarget", "track_axis", "up_axis", "influence", "chain_count", "use_offset", "distance", "pole_target", "offset_factor", "use_curve_follow", "use_x", "use_y", "use_z", "min_x", "max_x", "mix_mode")


def dump():
    s = bpy.context.scene
    bpy.context.view_layer.update()
    d = {"objects": {}, "materials": {}, "scene": {}, "collections": {}}
    for o in sorted(s.objects, key=lambda o: o.name):
        e = {"type": o.type, "world": mat(o.matrix_world), "parent": name(o.parent.name) if o.parent else None, "selected": o.select_get()}
        if o.type == "MESH":
            e["mesh"] = mesh(o.data)
        elif o.type == "CURVE":
            e["curve"] = curve(o.data)
        elif o.type == "FONT":
            e["text"] = [o.data.body, r(o.data.size), r(o.data.extrude), r(o.data.bevel_depth), o.data.align_x, o.data.align_y]
        elif o.type == "LIGHT":
            e["light"] = [o.data.type, r(o.data.energy), r(o.data.color)] + ([r(o.data.size)] if o.data.type == "AREA" else [r(o.data.spot_size), r(o.data.spot_blend)] if o.data.type == "SPOT" else [])
        elif o.type == "CAMERA":
            e["camera"] = [o.data.type, r(o.data.lens), r(o.data.clip_end), o.data.dof.use_dof, r(o.data.dof.aperture_fstop), r(o.data.sensor_width), r(o.data.shift_x)]
        elif o.type == "ARMATURE":
            e["bones"] = [[b.name, r(b.head_local), r(b.tail_local), b.parent.name if b.parent else None, b.use_connect] for b in sorted(o.data.bones, key=lambda b: b.name)]
            e["rest"] = [mat(b.matrix_local) for b in sorted(o.data.bones, key=lambda b: b.name)]
            e["pose"] = [[b.name, r(b.location), b.rotation_mode, r(b.rotation_quaternion), r(b.rotation_euler), r(b.scale), [settings(c, CON) for c in b.constraints]] for b in sorted(o.pose.bones, key=lambda b: b.name)]
        if hasattr(o.data, "materials"):
            e["materials"] = [m.name if m else None for m in o.data.materials]
        e["modifiers"] = [settings(m, MOD) for m in o.modifiers]
        e["constraints"] = [settings(c, CON) for c in o.constraints]
        e["groups"] = [g.name for g in o.vertex_groups]
        e["hide"] = [o.hide_viewport, o.hide_render]
        e["props"] = {k: plain(o[k]) for k in o.keys()}
        for k, i in (("animation", o), ("data_animation", o.data), ("key_animation", getattr(o.data, "shape_keys", None))):
            a = animation(i) if i is not None else None
            if a:
                e[k] = a
        if o.rigid_body:
            e["rigid"] = [o.rigid_body.type, r(o.rigid_body.mass), o.rigid_body.collision_shape, r(o.rigid_body.friction), r(o.rigid_body.restitution)]
        d["objects"][name(o.name)] = e
    for m in sorted(bpy.data.materials, key=lambda m: m.name):
        if m.users and m.node_tree and m.use_nodes:
            d["materials"][m.name] = nodes(m.node_tree)
            a = animation(m.node_tree) or animation(m)
            if a:
                d["materials"][m.name]["animation"] = a
    w = s.world
    d["scene"] = {
        "frames": [s.frame_start, s.frame_end, s.frame_current, s.render.fps], "size": [s.render.resolution_x, s.render.resolution_y, s.render.resolution_percentage], "camera": name(s.camera.name) if s.camera else None,
        "engine": s.render.engine, "world": nodes(w.node_tree) if w and w.node_tree else None, "view": [s.view_settings.view_transform, r(s.view_settings.exposure)], "film_transparent": s.render.film_transparent,
        "markers": sorted([m.name, m.frame, m.camera.name if m.camera else None] for m in s.timeline_markers), "active": name(bpy.context.view_layer.objects.active.name) if bpy.context.view_layer.objects.active else None,
        "samples": s.cycles.samples,
    }

    def tree(c):
        return {"objects": sorted(name(o.name) for o in c.objects), "children": {x.name: tree(x) for x in sorted(c.children, key=lambda x: x.name)}}

    d["collections"] = t = tree(s.collection)
    # what Blender starts with; Genga keeps such objects directly in the scene
    first = t["children"].pop("Collection", None)
    if first:
        t["objects"] = sorted(t["objects"] + first["objects"])
        t["children"].update(first["children"])
    return d
