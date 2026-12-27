"""bmesh.ops: the building blocks of mesh editing. Written for clarity: everything works on the
connected structure in `types.py`."""

from functools import wraps
from math import cos, pi, sin, tan

import _genga as K
from mathutils import Matrix, Vector

from .types import BMEdge, BMFace, BMLoop, BMVert, _mix
from .utils import _become, edge_split, face_join, face_split, face_vert_separate, vert_collapse_edge

_all = []


def op(f):
    """Checks the call the way Blender does: the BMesh first, everything else by name."""
    code = f.__code__
    names = code.co_varnames[1 : code.co_argcount + code.co_kwonlyargcount]

    @wraps(f)
    def run(bm, *more, **k):
        if more:
            raise TypeError(f"bmesh.ops.{f.__name__}: only the BMesh goes without a name, like bmesh.ops.{f.__name__}(bm, {names[0] if names else ''}=...)")
        if not hasattr(bm, "verts") or not hasattr(bm, "select_history"):
            raise TypeError(f"bmesh.ops.{f.__name__}: the first argument must be a BMesh, not {type(bm).__name__}")
        for n in k:
            if n not in names:
                import difflib

                m = difflib.get_close_matches(n, names, 1, 0.5)
                raise TypeError(f"bmesh.ops.{f.__name__}: keyword \"{n}\" is invalid for this operator" + (f"; did you mean \"{m[0]}\"?" if m else f" (it has {', '.join(names)})"))
        r = f(bm, **k)
        return r if r is not None else {}

    _all.append(f.__name__)
    return run


def _pick(geom, cls):
    out = []
    for x in geom:
        if isinstance(x, cls):
            if x._bm is None:
                raise ReferenceError(f"BMesh data of type {cls.__name__} has been removed")
            out.append(x)
        elif not isinstance(x, (BMVert, BMEdge, BMFace)):
            raise TypeError(f"expected BMVert, BMEdge or BMFace in geom, not {type(x).__name__}")
    return out


def _geom(*lists):
    return [x for l in lists for x in l]


# ---------------------------------------------------------------- shapes


def _shape(bm, shape, params, matrix, calc_uvs=False):
    n = K.mesh_new_temp()
    try:
        K.mesh_shape(n, shape, params)
        for name in K.layers(n, "uv"):
            if not calc_uvs or not bm.loops.layers.uv:
                K.layer_remove(n, "uv", name)
            elif bm.loops.layers.uv.active.name != name:
                K.layer_rename(n, "uv", name, bm.loops.layers.uv.active.name)
        before = len(bm.verts._s)
        bm._read(n, "position")
    finally:
        K.mesh_free(n)
    new = list(bm.verts._s)[before:]
    if matrix is not None:
        m = matrix if isinstance(matrix, Matrix) else Matrix(matrix)
        for v in new:
            v._co = m @ v._co
            v._no = None
        for f in {f: None for v in new for f in v.link_faces}:
            f._no = None
    for v in new:
        v.select_ = False
        for e in v._e:
            e.select_ = False
            for l in e._l:
                l.face.select_ = False
    return {"verts": new}


@op
def create_vert(bm, co=(0, 0, 0)):
    return {"vert": [bm.verts.new(co)]}


@op
def create_cube(bm, size=0.0, matrix=None, calc_uvs=False):
    return _shape(bm, "cube", dict(size=size), matrix, calc_uvs)


@op
def create_grid(bm, x_segments=0, y_segments=0, size=0.0, matrix=None, calc_uvs=False):
    return _shape(bm, "grid", dict(x_subdivisions=max(x_segments, 1), y_subdivisions=max(y_segments, 1), size=2 * size), matrix, calc_uvs)


@op
def create_circle(bm, cap_ends=False, cap_tris=False, segments=0, radius=0.0, matrix=None, calc_uvs=False):
    return _shape(bm, "circle", dict(vertices=segments, radius=radius, fill_type="NOTHING" if not cap_ends else "TRIFAN" if cap_tris else "NGON"), matrix, calc_uvs)


@op
def create_cone(bm, cap_ends=False, cap_tris=False, segments=0, radius1=0.0, radius2=0.0, depth=0.0, matrix=None, calc_uvs=False, diameter1=None, diameter2=None):
    if diameter1 is not None:
        radius1 = diameter1  # its old name; it always was the radius
    if diameter2 is not None:
        radius2 = diameter2
    p = dict(vertices=segments, radius1=radius1, radius2=radius2, depth=depth, end_fill_type="NOTHING" if not cap_ends else "TRIFAN" if cap_tris else "NGON")
    return _shape(bm, "cone", p, matrix, calc_uvs)


@op
def create_uvsphere(bm, u_segments=0, v_segments=0, radius=0.0, matrix=None, calc_uvs=False, diameter=None):
    return _shape(bm, "uv_sphere", dict(segments=u_segments, ring_count=v_segments, radius=radius if diameter is None else diameter), matrix, calc_uvs)


@op
def create_icosphere(bm, subdivisions=0, radius=0.0, matrix=None, calc_uvs=False, diameter=None):
    return _shape(bm, "ico_sphere", dict(subdivisions=max(subdivisions, 1), radius=radius if diameter is None else diameter), matrix, calc_uvs)


@op
def create_monkey(bm, matrix=None, calc_uvs=False):
    return _shape(bm, "monkey", {}, matrix, calc_uvs)


# ---------------------------------------------------------------- moving


def _space(matrix, space):
    if space is None:
        return matrix
    s = space if isinstance(space, Matrix) else Matrix(space)
    return s.inverted() @ matrix @ s


def _apply(verts, m):
    for v in verts:
        v._co = m @ v._co


@op
def translate(bm, vec=(0, 0, 0), space=None, verts=(), use_shapekey=False):
    d = Vector(vec)
    if space is not None:
        d = (space if isinstance(space, Matrix) else Matrix(space)).to_3x3().inverted() @ d
    for v in verts:
        v._co = v._co + d


@op
def scale(bm, vec=(1, 1, 1), space=None, verts=(), use_shapekey=False):
    m = Matrix.Diagonal(Vector((*vec, 1.0)))
    _apply(verts, _space(m, space))


@op
def rotate(bm, cent=(0, 0, 0), matrix=None, verts=(), space=None, use_shapekey=False):
    m = (matrix if isinstance(matrix, Matrix) else matrix.to_matrix() if hasattr(matrix, "to_matrix") else Matrix(matrix or Matrix())).to_4x4()
    c = Vector(cent)
    _apply(verts, _space(Matrix.Translation(c) @ m @ Matrix.Translation(-c), space))


@op
def transform(bm, matrix=None, space=None, verts=(), use_shapekey=False):
    _apply(verts, _space(matrix if isinstance(matrix, Matrix) else Matrix(matrix), space))


# ---------------------------------------------------------------- copies


def _copy(bm, verts, edges, faces, keep_edge=None):
    """Copy geometry inside the mesh; the copies are not connected to it."""
    vm = {v: None for v in verts}
    for e in edges:
        vm.setdefault(e._v[0])
        vm.setdefault(e._v[1])
    for f in faces:
        for l in f._loops:
            vm.setdefault(l.vert)
    for v in vm:
        vm[v] = bm.verts.new(v._co, v)
    em = {}
    for e in {**dict.fromkeys(edges), **{l.edge: None for f in faces for l in f._loops}}:
        a, b = e._v
        em[e] = bm.edges._make(vm[a], vm[b], e)
    fm = {}
    for f in faces:
        n = fm[f] = bm.faces._make([vm[l.vert] for l in f._loops], f)
        for a, b in zip(n._loops, f._loops):
            a.copy_from(b)
    return vm, em, fm


def _border(faces, em):
    """{edge around the faces: its copy}"""
    s = set(faces)
    return {l.edge: em[l.edge] for f in faces for l in f._loops if sum(r.face in s for r in l.edge._l) == 1}


@op
def duplicate(bm, geom=(), dest=None, use_select_history=False, use_edge_flip_from_face=False):
    v, e, f = _pick(geom, BMVert), _pick(geom, BMEdge), _pick(geom, BMFace)
    vm, em, fm = _copy(bm, v, e, f)
    if dest is not None:
        raise RuntimeError("Genga has no bmesh.ops.duplicate(dest=...): write the part into a mesh and read it with dest.from_mesh(mesh)")
    return {
        "geom_orig": list(geom), "geom": _geom(vm.values(), em.values(), fm.values()), "vert_map": {**vm, **{b: a for a, b in vm.items()}}, "edge_map": {**em, **{b: a for a, b in em.items()}},
        "face_map": {**fm, **{b: a for a, b in fm.items()}}, "boundary_map": _border(f, em), "isovert_map": {},
    }


@op
def split(bm, geom=(), dest=None, use_only_faces=False):
    r = duplicate(bm, geom=geom)
    f = _pick(geom, BMFace)
    delete(bm, geom=f, context="FACES") if f else delete(bm, geom=_pick(geom, BMEdge), context="EDGES")
    return {"geom": r["geom"], "boundary_map": r["boundary_map"], "isovert_map": {}}


@op
def mirror(bm, geom=(), matrix=None, merge_dist=0.0, axis="X", mirror_u=False, mirror_v=False, mirror_udim=False, use_shapekey=False):
    v, e, f = _pick(geom, BMVert), _pick(geom, BMEdge), _pick(geom, BMFace)
    vm, em, fm = _copy(bm, v, e, f)
    i = {"X": 0, "Y": 1, "Z": 2}[axis] if isinstance(axis, str) else axis
    m = matrix if isinstance(matrix, Matrix) else Matrix(matrix) if matrix is not None else Matrix()
    s = m.inverted()
    for n in vm.values():
        p = s @ n._co
        p[i] = -p[i]
        n._co = m @ p
    for n in fm.values():
        n.normal_flip()
        n._no = None
        for l in n._loops:
            for k, x in l._d.items():
                if k.kind == "uv":
                    if mirror_u:
                        x.uv.x = 1.0 - x.uv.x
                    if mirror_v:
                        x.uv.y = 1.0 - x.uv.y
    if merge_dist > 0:
        t = {}
        for a, b in vm.items():
            p = s @ a._co
            if abs(p[i]) <= merge_dist:
                t[b] = a
        _weld(bm, t)
    return {"geom": [x for x in _geom(vm.values(), em.values(), fm.values()) if x._bm is not None]}


# ---------------------------------------------------------------- deleting

CONTEXTS = ("VERTS", "EDGES", "FACES_ONLY", "EDGES_FACES", "FACES", "FACES_KEEP_BOUNDARY", "TAGGED_ONLY")


@op
def delete(bm, geom=(), context="VERTS"):
    if isinstance(context, int):
        context = {1: "VERTS", 2: "EDGES", 3: "FACES_ONLY", 4: "EDGES_FACES", 5: "FACES", 6: "TAGGED_ONLY"}.get(context, "VERTS")
    if context not in CONTEXTS:
        raise TypeError(f"bmesh.ops.delete: context '{context}' not found in {CONTEXTS}")
    v, e, f = _pick(geom, BMVert), _pick(geom, BMEdge), _pick(geom, BMFace)
    if context == "VERTS":
        for x in v:
            bm.verts.remove(x)
    elif context == "EDGES":
        ends = {x for y in e for x in y._v}
        for x in e:
            bm.edges.remove(x)
        for x in ends:
            if not x._e:
                bm.verts.remove(x)
    elif context == "FACES_ONLY":
        for x in f:
            bm.faces.remove(x)
    elif context == "EDGES_FACES":
        for x in e:
            for g in x.link_faces:
                bm.faces.remove(g)
        for x in f:
            if x._bm:
                bm.faces.remove(x)
        for x in e:
            if not x._l:
                bm.edges.remove(x)
    elif context == "TAGGED_ONLY":
        for x in f:
            bm.faces.remove(x)
        for x in e:
            if x._bm:
                bm.edges.remove(x)
        for x in v:
            if x._bm:
                bm.verts.remove(x)
    else:
        es = {l.edge: None for x in f for l in x._loops}
        vs = {l.vert: None for x in f for l in x._loops}
        edge = {x for x in es if len(x._l) == 1} if context == "FACES_KEEP_BOUNDARY" else ()
        for x in f:
            bm.faces.remove(x)
        for x in es:
            if not x._l and x not in edge:
                bm.edges.remove(x)
        for x in vs:
            if not x._e:
                bm.verts.remove(x)


def _weld(bm, target):
    """Replace vertices by others and clean up what that makes flat or double."""
    def to(v):
        seen = 0
        while v in target and target[v] is not v and seen < 100:
            v = target[v]
            seen += 1
        return v

    m = {v: to(v) for v in target}
    m = {a: b for a, b in m.items() if a is not b}
    if not m:
        return
    faces = {}
    edges = {}
    for v in m:
        for e in v._e:
            edges[e] = None
            for l in e._l:
                faces[l.face] = None
    todo = []
    for f in faces:
        ring = []
        data = []
        for l in f._loops:
            v = m.get(l.vert, l.vert)
            if not ring or ring[-1] is not v:
                ring.append(v)
                data.append(l._d)
        while len(ring) > 1 and ring[0] is ring[-1]:
            ring.pop()
            data.pop()
        todo.append((ring, data, (f.select_, f.smooth, f.material_index, f._d), [l.edge for l in f._loops]))
    wires = [(m.get(e._v[0], e._v[0]), m.get(e._v[1], e._v[1]), e) for e in edges]
    flags = {}
    for f in faces:
        bm.faces.remove(f)
    for a, b, e in wires:
        if a is not b:
            k = bm.edges.get((a, b))
            if k is None or k in edges:
                flags.setdefault(frozenset((a, b)), e)
    for a, b, e in wires:
        if e._bm:
            keep = (e.select_, e.seam, e.smooth, e._d)
            bm.edges.remove(e)
            if a is not b and bm.edges.get((a, b)) is None:
                n = bm.edges._make(a, b)
                n.select_, n.seam, n.smooth, n._d = keep
    for ring, data, keep, _ in todo:
        # a vertex met twice pinches the face into parts
        for r, d in _loops_of(ring, data):
            if len(r) < 3 or bm.faces.get(r) is not None:
                continue
            f = bm.faces._make(r)
            f.select_, f.smooth, f.material_index, f._d = keep
            for l, x in zip(f._loops, d):
                l._d = x
    for a in m:
        if a._bm:
            for e in list(a._e):
                bm.edges.remove(e)
            bm.verts.remove(a)


def _loops_of(ring, data):
    seen = {}
    for i, v in enumerate(ring):
        if v in seen:
            j = seen[v]
            yield from _loops_of(ring[j:i], data[j:i])
            yield from _loops_of(ring[:j] + ring[i:], data[:j] + data[i:])
            return
        seen[v] = i
    yield ring, data


def _near(verts, dist, keep=()):
    """{vertex: vertex to join it with}"""
    if not verts:
        return {}
    dist = max(float(dist), 0.0)
    r = dist + 1e-12
    # boxes a few times wider than the distance: most points look into one box
    k = 1.0 / max(dist * 8.0, 1e-6)
    boxes = {}
    for v in verts:
        x, y, z = v._co._v
        boxes.setdefault((x * k // 1, y * k // 1, z * k // 1), []).append(v)
    out = {}
    keep = set(keep)
    used = set()
    r2 = r * r
    for v in verts:
        if v in out:
            continue
        x, y, z = v._co._v
        a, b, c = (x - r) * k // 1, (y - r) * k // 1, (z - r) * k // 1
        a1, b1, c1 = (x + r) * k // 1, (y + r) * k // 1, (z + r) * k // 1
        if a == a1 and b == b1 and c == c1:
            near = boxes[a, b, c]
            if len(near) == 1:
                continue
        else:
            near = [w for i in {a, a1} for j in {b, b1} for l in {c, c1} for w in boxes.get((i, j, l), ())]
        for w in near:
            if w is not v and w not in out and w not in used and w not in keep:
                p, q, s = w._co._v
                if (p - x) ** 2 + (q - y) ** 2 + (s - z) ** 2 <= r2:
                    out[w] = v
                    used.add(v)
    return out


@op
def find_doubles(bm, verts=(), keep_verts=(), use_connected=False, dist=0.0):
    return {"targetmap": _near(list(keep_verts) + [v for v in verts if v not in set(keep_verts)], dist, keep_verts)}


@op
def remove_doubles(bm, verts=(), use_connected=False, dist=0.0):
    verts = [v for v in verts if isinstance(v, BMVert)]
    _weld(bm, _near(verts, dist))


@op
def automerge(bm, verts=(), dist=0.0):
    _weld(bm, _near(list(verts), dist))


@op
def weld_verts(bm, targetmap=None, use_centroid=False):
    _weld(bm, dict(targetmap or {}))


@op
def pointmerge(bm, verts=(), merge_co=(0, 0, 0)):
    verts = list(verts)
    if verts:
        verts[0].co = merge_co
        _weld(bm, {v: verts[0] for v in verts[1:]})


@op
def pointmerge_facedata(bm, verts=(), vert_snap=None):
    pass


@op
def average_vert_facedata(bm, verts=()):
    pass


@op
def collapse(bm, edges=(), uvs=False):
    group = _connected(edges)
    for g in group:
        c = sum((v._co for v in g), Vector((0, 0, 0))) / len(g)
        g[0]._co = c
        _weld(bm, {v: g[0] for v in g[1:]})


def _connected(edges):
    """Vertices in groups that the edges connect."""
    near = {}
    for e in edges:
        a, b = e._v
        near.setdefault(a, []).append(b)
        near.setdefault(b, []).append(a)
    seen = set()
    out = []
    for v in near:
        if v in seen:
            continue
        seen.add(v)
        g = [v]
        for x in g:
            for y in near[x]:
                if y not in seen:
                    seen.add(y)
                    g.append(y)
        out.append(g)
    return out


# ---------------------------------------------------------------- extruding


def _side(bm, a, b, na, nb, face_loop, example=None, flip=False):
    """A wall between the edge a-b and its copy na-nb. It turns like the face it belonged to."""
    if face_loop is not None and face_loop.vert is not a:
        a, b, na, nb = b, a, nb, na
    ring = [a, b, nb, na]
    if flip:
        ring.reverse()
    f = bm.faces._make(ring, example)
    if face_loop is not None:
        d = {a: face_loop._d, b: face_loop.link_loop_next._d}
        d[na], d[nb] = d[a], d[b]
        for l in f._loops:
            l._d = {k: x.copy() if hasattr(x, "copy") else x for k, x in d[l.vert].items()}
    f.select_ = False
    f._no = None
    return f


def _extrude(bm, geom, keep=False, flip=False, turn=True):
    """Extrude faces as a region, loose edges to faces and loose vertices to edges.

    Like in Blender the faces themselves only go when `geom` also names an edge that has another face
    beside it, and then only the edges in `geom` go with them. Faces that stay become the bottom."""
    given = set(_pick(geom, BMEdge))
    faces = list(dict.fromkeys(_pick(geom, BMFace)))
    inside = set(faces)
    fe = {l.edge: None for f in faces for l in f._loops}
    edges = [e for e in dict.fromkeys(_pick(geom, BMEdge)) if e not in fe]
    fv = {l.vert for f in faces for l in f._loops}
    ev = {v for e in edges for v in e._v}
    verts = [v for v in dict.fromkeys(_pick(geom, BMVert)) if v not in fv and v not in ev]
    border = {}
    for f in faces:
        for l in f._loops:
            n = sum(r.face in inside for r in l.edge._l)
            if n == 1:
                border[l.edge] = l
    remove = not keep and any(l.face not in inside for e in given for l in e._l)
    all_v = dict.fromkeys([l.vert for f in faces for l in f._loops] + [v for e in edges for v in e._v] + verts)
    bv = {v for e in border for v in e._v}
    vm = {v: bm.verts.new(v._co, v) for v in all_v}
    em = {}
    for e in {**fe, **dict.fromkeys(edges)}:
        em[e] = bm.edges._make(vm[e._v[0]], vm[e._v[1]], e)
    sides = []
    for e, l in border.items():
        a, b = e._v
        sides.append(_side(bm, a, b, vm[a], vm[b], l, l.face, flip))
    for e in edges:
        a, b = e._v
        l = e._l[0] if e._l else None
        # next to a face the new one continues it
        s = _side(bm, a, b, vm[a], vm[b], None, l.face if l else None)
        if l is not None and l.vert is a:
            s.normal_flip()
        if flip:
            s.normal_flip()
        sides.append(s)
    for v in verts:
        bm.edges._make(v, vm[v])
    new = {}
    for f in faces:
        n = new[f] = bm.faces._make([vm[l.vert] for l in f._loops], f)
        for a, b in zip(n._loops, f._loops):
            a.copy_from(b)
    if remove:
        dead_v = [v for v in all_v if v in fv and v not in bv and all(l.face in inside for e in v._e for l in e._l)]
        dead_e = [e for e in fe if e not in border and e in given]
        for f in faces:
            bm.faces.remove(f)
        for e in dead_e:
            if e._bm and not e._l:
                bm.edges.remove(e)
        for v in dead_v:
            if v._bm and not v._e:
                bm.verts.remove(v)
    elif turn:
        for f in faces:
            f.normal_flip()
    for m in (vm, em, new):
        for x in m.values():
            x.select_ = False
    return list(vm.values()), list(em.values()), list(new.values()), sides


@op
def extrude_face_region(bm, geom=(), edges_exclude=(), use_keep_orig=False, use_normal_flip=False, use_normal_from_adjacent=False, use_dissolve_ortho_edges=False, use_select_history=False,
                        skip_input_flip=False):
    v, e, f, s = _extrude(bm, geom, use_keep_orig, use_normal_flip, not skip_input_flip)
    return {"geom": _geom(v, e, f)}


@op
def extrude_edge_only(bm, edges=(), use_normal_flip=False, use_select_history=False):
    v, e, f, s = _extrude(bm, edges, False, use_normal_flip)
    return {"geom": _geom(v, e, s)}


@op
def extrude_vert_indiv(bm, verts=(), use_select_history=False):
    vs, es = [], []
    for v in list(verts):
        n = bm.verts.new(v._co, v)
        es.append(bm.edges._make(v, n))
        v.select_ = False
        vs.append(n)
    return {"edges": es, "verts": vs}


@op
def extrude_discrete_faces(bm, faces=(), use_normal_flip=False, use_select_history=False):
    out = []
    for f in list(faces):
        old = [l.vert for l in f._loops]
        new = [bm.verts.new(v._co, v) for v in old]
        edges = [l.edge for l in f._loops]
        loops = [(dict(l._d), dict(l.link_loop_next._d)) for l in f._loops]
        n = bm.faces._make(new, f)
        for a, b in zip(n._loops, f._loops):
            a.copy_from(b)
            a.edge.seam, a.edge.smooth = b.edge.seam, b.edge.smooth
        ex = (f.smooth, f.material_index, dict(f._d))
        bm.faces.remove(f)
        for i in range(len(old)):
            j = (i + 1) % len(old)
            s = bm.faces._make([old[i], old[j], new[j], new[i]])
            s.smooth, s.material_index, s._d = ex[0], ex[1], dict(ex[2])
            for l, d in zip(s._loops, (loops[i][0], loops[i][1], loops[i][1], loops[i][0])):
                l._d = {k: x.copy() if hasattr(x, "copy") else x for k, x in d.items()}
        out.append(n)
    return {"faces": out}


@op
def spin(bm, geom=(), cent=(0, 0, 0), axis=(0, 0, 1), dvec=(0, 0, 0), angle=0.0, space=None, steps=0, use_merge=False, use_normal_flip=False, use_duplicate=False):
    c = Vector(cent)
    d = Vector(dvec)
    r = Matrix.Rotation(angle / max(steps, 1), 4, Vector(axis))
    m = _space(Matrix.Translation(c) @ r @ Matrix.Translation(-c), space)
    last = list(geom)
    first = [x for x in last if isinstance(x, BMVert)] or list(dict.fromkeys(v for e in _pick(last, BMEdge) for v in e._v))
    for i in range(steps):
        if use_duplicate:
            g = duplicate(bm, geom=last)["geom"]
        else:
            v, e, f, s = _extrude(bm, last, False, use_normal_flip)
            g = _geom(v, e, f)
        for v in g:
            if isinstance(v, BMVert):
                v._co = m @ v._co + d
        last = g
    if use_merge and abs(abs(angle) - 2 * pi) < 1e-4:
        end = [x for x in last if isinstance(x, BMVert)]
        _weld(bm, {b: a for a, b in zip(first, end)})
        last = [x for x in last if x._bm is not None]
    return {"geom_last": last}


@op
def screw(bm, **k):
    pass


# ---------------------------------------------------------------- insetting


def _corner(p, a, b, n, d, even=True):
    """Move p inwards from the edges a-p and p-b of a polygon with normal n, by d from each."""
    e1 = p - a
    e2 = b - p
    e1 = e1.normalized() if e1.length else e2.normalized()
    e2 = e2.normalized() if e2.length else e1
    t1, t2 = n.cross(e1), n.cross(e2)
    t = t1 + t2
    k = t.length
    if k < 1e-6:
        return e2 * 0.0 + t1 * d
    t = t / k
    c = t.dot(t1)
    return t * (d / max(c, 0.05) if even else d)


@op
def inset_individual(bm, faces=(), thickness=0.0, depth=0.0, use_even_offset=False, use_interpolate=False, use_relative_offset=False):
    out = []
    for f in list(faces):
        ls = f._loops
        n = f.normal.copy()
        co = [l.vert._co for l in ls]
        k = len(ls)
        rel = [1.0] * k
        if use_relative_offset:
            rel = [(ls[i].edge.calc_length() + ls[i - 1].edge.calc_length()) / 2 for i in range(k)]
        new = []
        for i in range(k):
            p = co[i] + _corner(co[i], co[i - 1], co[(i + 1) % k], n, thickness * rel[i], use_even_offset) + n * (depth * rel[i])
            v = bm.verts.new(p, ls[i].vert)
            v._co = p
            new.append(v)
        data = [dict(l._d) for l in ls]
        inner = list(data)
        if use_interpolate:
            inner = []
            for i in range(k):
                w = [1.0 / max((c - new[i]._co).length, 1e-9) ** 2 for c in co]
                s = 0.0
                d = {}
                for q in data[i]:
                    v, s = None, 0.0
                    for x, dd in zip(w, data):
                        s += x
                        v = dd[q] if v is None else _mix(v, dd[q], x / s)
                    d[q] = v
                inner.append(d)
        old = [l.vert for l in ls]
        ex = (f.smooth, f.material_index, dict(f._d))
        for l in ls:
            l.edge._l.remove(l)
        # the face itself shrinks, so that it stays the same face
        for i, l in enumerate(ls):
            l.vert = new[i]
            l._d = inner[i]
        for i, l in enumerate(ls):
            a, b = new[i], new[(i + 1) % k]
            l.edge = bm.edges._make(a, b)
            l.edge._l.append(l)
        f._no = None
        for i in range(k):
            j = (i + 1) % k
            s = bm.faces._make([old[i], old[j], new[j], new[i]])
            s.smooth, s.material_index, s._d = ex[0], ex[1], dict(ex[2])
            for l, d in zip(s._loops, (data[i], data[j], inner[j], inner[i])):
                l._d = {q: x.copy() if hasattr(x, "copy") else x for q, x in d.items()}
            out.append(s)
    return {"faces": out}


@op
def inset_region(bm, faces=(), faces_exclude=(), use_boundary=False, use_even_offset=False, use_interpolate=False, use_relative_offset=False, use_edge_rail=False, thickness=0.0, depth=0.0,
                 use_outset=False):
    faces = list(dict.fromkeys(faces))
    inside = set(faces)
    border = {}
    for f in faces:
        for l in f._loops:
            n = sum(r.face in inside for r in l.edge._l)
            if n == 1 and (use_boundary or len(l.edge._l) > 1):
                border[l.edge] = l
    if not border:
        return {"faces": []}
    bv = dict.fromkeys(v for e in border for v in e._v)
    move = {}
    for v in bv:
        d = Vector((0, 0, 0))
        ins = [l for l in v.link_loops if l.face in inside]
        ns = [l.face.normal for l in ins]
        n = sum(ns, Vector((0, 0, 0)))
        n = n.normalized() if n.length > 1e-9 else ns[0].copy()
        # the border edges that arrive at and leave the vertex, seen from the region
        out_l = next((l for l in ins if l.edge in border), None)
        in_l = next((l.link_loop_prev for l in ins if l.link_loop_prev.edge in border), None)
        size = 1.0
        if use_relative_offset:
            es = [l.edge.calc_length() for l in (out_l, in_l) if l is not None]
            size = sum(es) / len(es) if es else 1.0
        if out_l is not None and in_l is not None:
            t1 = in_l.face.normal.cross((v._co - in_l.vert._co).normalized())
            t2 = out_l.face.normal.cross((out_l.link_loop_next.vert._co - v._co).normalized())
            t = t1 + t2
            if t.length < 1e-6:
                d = t1 * thickness
            else:
                t.normalize()
                d = t * (thickness / max(t.dot(t1), 0.05) if use_even_offset else thickness)
        elif out_l is not None or in_l is not None:
            # the end of an open border: along the edge that is no border
            l = out_l or in_l
            other = l.link_loop_prev.vert if l is out_l else l.link_loop_next.link_loop_next.vert
            e = other._co - v._co
            t = l.face.normal.cross((l.link_loop_next.vert._co - l.vert._co).normalized())
            e = e.normalized() if e.length else t
            c = abs(e.dot(t))
            d = e * (thickness / max(c, 0.05) if use_even_offset else thickness)
        move[v] = d * size, n * (depth * size)
    if use_outset:
        # the region stays, the faces around it are pushed back
        move = {v: (-d, -n) for v, (d, n) in move.items()}
    vm = {}
    for v, (d, n) in move.items():
        w = vm[v] = bm.verts.new(v._co, v)
        if use_outset:
            w._co = v._co.copy()
        else:
            w._co = v._co + d + n
    loops = [(e, l, dict(l._d), dict(l.link_loop_next._d), l.vert, l.link_loop_next.vert, l.face) for e, l in border.items()]
    for f in faces:
        if any(l.vert in vm for l in f._loops):
            _reface(bm, f, vm)
    made = []
    for e, l, da, db, a, b, f in loops:
        s = bm.faces._make([a, b, vm[b], vm[a]], f)
        for x, d in zip(s._loops, (da, db, db, da)):
            x._d = {q: y.copy() if hasattr(y, "copy") else y for q, y in d.items()}
        s._no = None
        s.select_ = False
        made.append(s)
    if use_outset:
        for v, (d, n) in move.items():
            v._co = v._co + d
    elif depth:
        for v in {l.vert for f in faces for l in f._loops} - set(vm.values()):
            v._co = v._co + v.normal * depth
    for f in faces:
        f._no = None
    return {"faces": made}


def _reface(bm, f, vm):
    """Put a face onto other vertices; edges move along when only this side used them."""
    ls = f._loops
    old = [l.edge for l in ls]
    vs = [vm.get(l.vert, l.vert) for l in ls]
    for l in ls:
        l.edge._l.remove(l)
    k = len(ls)
    for i, l in enumerate(ls):
        a, b = vs[i], vs[(i + 1) % k]
        l.vert = a
        l.edge = bm.edges.get((a, b)) or bm.edges._make(a, b, old[i])
        l.edge._l.append(l)
    for e in old:
        if e._bm and not e._l:
            bm.edges.remove(e)


# ---------------------------------------------------------------- cutting


def _split_all(bm, edges, cuts, percent=0.5, percents=None):
    """New vertices on edges: {edge as pair of vertices: [vertices from the first to the second]}"""
    out = {}
    for e in list(edges):
        a, b = e._v
        p = (percents or {}).get(e)
        row = []
        v = a
        x = e
        for i in range(cuts):
            t = p if p is not None and cuts == 1 else percent if cuts == 1 else 1.0 / (cuts + 1 - i)
            _, nv = edge_split(x, v, t)
            row.append(nv)
            # the piece from the new vertex to the end is the new edge
            x = next(q for q in nv._e if q.other_vert(nv) is not v)
            v = nv
        out[a, b] = row
        out[b, a] = row[::-1]
    return out


class _Result(dict):
    """What an operator returns, with more for the operators that build on it."""


@op
def subdivide_edges(bm, edges=(), smooth=0.0, smooth_falloff="SMOOTH", fractal=0.0, along_normal=0.0, cuts=0, seed=0, custom_patterns=None, edge_percents=None, quad_corner_type="STRAIGHT_CUT",
                    use_grid_fill=False, use_single_edge=False, use_only_quads=False, use_sphere=False, use_smooth_even=False):
    edges = [e for e in dict.fromkeys(edges) if e._bm]
    faces = {}
    for e in edges:
        for l in e._l:
            faces[l.face] = [(x.vert, x.link_loop_next.vert) for x in l.face._loops]
    old = {v: v.normal.copy() for e in edges for v in e._v} if smooth else {}
    ends = {}
    pts = _split_all(bm, edges, cuts, percents=edge_percents)
    inner = list(dict.fromkeys(v for r in pts.values() for v in r))
    if smooth:
        for (a, b), r in pts.items():
            for i, v in enumerate(r):
                if v not in ends:
                    ends[v] = True
                    t = (i + 1) / (cuts + 1)
                    d = b._co - a._co
                    n0, n1 = old[a], old[b]
                    # bulge like a curve that leaves both ends along the surface
                    k = 4 * t * (1 - t)
                    v._co = v._co + (n0.lerp(n1, t)).normalized() * (k * smooth * d.length * abs(n0.dot(d.normalized()) - n1.dot(d.normalized())) / 8 if d.length else 0)
    grid_faces, others, mids, across = [], [], [], []
    for f, ring in faces.items():
        if f._bm is None:
            continue
        cut = [p in pts for p in ring]
        n = len(ring)
        c = sum(cut)
        if n in (3, 4) and c == n:
            if use_grid_fill:
                r = [pts[p] for p in ring], [p[0] for p in ring]
                r = _grid(bm, f, *r) if n == 4 else _tri_grid(bm, f, *r, cuts)
                _become(bm, f, r[0])
                grid_faces += [f, *r[1:]]
        elif n == 4 and c == 2 and cut[0] == cut[2]:
            i = 0 if cut[0] else 1
            a, b = pts[ring[i]], pts[ring[i + 2]][::-1]
            others += _strip(bm, f, a, b)
            across += [bm.edges.get(x) for x in zip(a, b)]
        elif n in (3, 4) and c in (1, 2, 3) and (c > 1 or use_single_edge):
            # turn it so that the cut edges come first
            i = next(i for i in range(n) if cut[i] and not cut[i - 1])
            ring = ring[i:] + ring[:i]
            p = [x[0] for x in ring]
            a, b, d = (pts.get(x) for x in ring[:3])
            if n == 3 and c == 1:
                others += _pieces(bm, f, [[p[0], a[0], p[2]], *([*x, p[2]] for x in _pairs(a)), [a[-1], p[1], p[2]]])
            elif n == 3:
                r = b[::-1]
                others += _pieces(bm, f, [[p[0], a[0], r[0], p[2]], *([x[0], x[1], y[1], y[0]] for x, y in zip(_pairs(a), _pairs(r))), [a[-1], p[1], b[0]]])
                across += [bm.edges.get(x) for x in zip(a, r)]
            elif c == 1:
                # each half of the points goes to the corner on its side
                left, right = a[: (cuts + 1) // 2], a[cuts // 2 :]
                rest = [p[3], *dict.fromkeys((left[-1], right[0])), p[2]]
                others += _pieces(bm, f, [[p[0], a[0], p[3]], *([*x, p[3]] for x in _pairs(left)), rest, *([*x, p[2]] for x in _pairs(right)), [a[-1], p[1], p[2]]])
            elif c == 2:
                new, m = _quad_corner(bm, f, p, a, b, quad_corner_type)
                others += new
                mids += m
                if quad_corner_type == "STRAIGHT_CUT":
                    across += [bm.edges.get(x) for x in zip(a, b[::-1])]
            else:
                others += _quad_three(bm, f, p, a, b, d)
    if fractal:
        import random

        r = random.Random(seed)
        for v in inner:
            v._co = v._co + Vector([r.uniform(-1, 1) for _ in range(3)]) * (fractal / 10)
    split = {}
    for (a, b), r in pts.items():
        for x in _pairs([a, *r, b]):
            split[bm.edges.get(x)] = None
    old = [f for f in faces if f._bm]
    inside = dict.fromkeys(e for e in across if e is not None)
    first = {}
    for f in grid_faces:
        for l in f._loops:
            if l.edge not in split:
                inside[l.edge] = None
            first[l.vert] = None
    corners = {v for p in pts for v in p}
    mids = list(dict.fromkeys(inner + mids + [v for v in first if v not in corners]))
    new = [f for f in grid_faces if f not in faces]
    r = _Result({"geom_inner": _geom(mids, inside, new), "geom_split": _geom(inner, split), "geom": _geom(mids, {**split, **inside}, dict.fromkeys(old + new))})
    r.faces = list(dict.fromkeys(old + new + others))
    return r


def _pieces(bm, f, rings, mid=()):
    """Replace a face by smaller ones; it stays as the first of them. `mid` holds new vertices inside:
    {vertex: two vertices of the face that it lies between}. Returns the new faces."""
    d = {l.vert: l._d for l in f._loops}
    for v, (a, b) in dict(mid).items():
        d[v] = {k: _mix(d[a][k], d[b][k], 0.5) for k in d[a]}
    keep = (f.select_, f.smooth, f.material_index, f._d)
    bm.faces.remove(f)
    out = []
    for r in rings:
        n = bm.faces._make(r)
        n.select_, n.smooth, n.material_index = keep[:3]
        n._d = dict(keep[3])
        for l in n._loops:
            l._d = {k: x.copy() if hasattr(x, "copy") else x for k, x in d[l.vert].items() if x is not None}
        out.append(n)
    _become(bm, f, out[0])
    return out[1:]


def _pairs(a):
    return list(zip(a, a[1:]))


def _quad_corner(bm, f, p, a, b, how):
    """Two neighbouring edges of a quad are cut: a on p0-p1, b on p1-p2."""
    p0, p1, p2, p3 = p
    r = b[::-1]
    if how == "FAN":
        way = [p0, *a, p1, *b, p2]
        i = way.index(p1)
        return _pieces(bm, f, [[*x, p3] for x in _pairs(way[:i])] + [[a[-1], p1, b[0], p3]] + [[*x, p3] for x in _pairs(way[i + 1 :])]), []
    if how == "INNER_VERT":
        m = [bm.verts.new((x._co + y._co) * 0.5, x) for x, y in zip(a, r)]
        rings = [[p0, a[0], m[0], p3], [p3, m[0], r[0], p2]]
        for (a0, a1), (m0, m1), (r0, r1) in zip(_pairs(a), _pairs(m), _pairs(r)):
            rings += [[a0, a1, m1, m0], [m0, m1, r1, r0]]
        return _pieces(bm, f, [*rings, [a[-1], p1, b[0], m[-1]]], {x: y for x, y in zip(m, zip(a, r))}), m
    rings = [[p0, a[0], r[0], p2], [p0, p2, p3]] if how == "PATH" else [[p0, a[0], r[0], p2, p3]]
    rings += [[a0, a1, r1, r0] for (a0, a1), (r0, r1) in zip(_pairs(a), _pairs(r))]
    return _pieces(bm, f, [*rings, [a[-1], p1, b[0]]]), []


def _quad_three(bm, f, p, a, b, c):
    """Three edges of a quad are cut: a on p0-p1, b on p1-p2, c on p2-p3."""
    p0, p1, p2, p3 = p
    c = c[::-1]
    n = len(a)
    k = (n + 1) // 2
    h = n - k
    rings = [[p0, a[0], c[0], p3]] + [[a0, a1, c1, c0] for (a0, a1), (c0, c1) in zip(_pairs(a[: h + 1]), _pairs(c[: h + 1]))]
    # the corners are cut off from the outside in, what is left lies between them
    x, y = a[h:] + [p1], c[h:] + [p2]
    rings += [[a[h], b[k - 1], c[h]] if n % 2 else [a[h], b[k - 1], b[k], c[h]]]
    for i in range(k):
        s, t = b[: k - i][::-1], b[n - k + i :]
        rings.append([x[i], p1, s[0]] if i == k - 1 else [x[i], x[i + 1], s[1], s[0]])
        rings.append([y[i], t[0], p2] if i == k - 1 else [y[i], t[0], t[1], y[i + 1]])
    return _pieces(bm, f, rings)


def _strip(bm, f, r1, r2):
    """Cut a quad across, from the points of one side to those of the opposite one."""
    out = []
    g = f
    for a, b in zip(r1, r2):
        try:
            n, _ = face_split(g, a, b)
        except ValueError:
            continue
        out.append(n)
        # go on in the part that still has the next points
        i = r1.index(a) + 1
        if i < len(r1) and r1[i] not in [l.vert for l in g._loops]:
            g = n
    return out


def _bilinear(d, s, t):
    """Loop data inside a quad with the corner data d."""
    a = {k: _mix(d[0][k], d[1][k], s) for k in d[0]}
    b = {k: _mix(d[3][k], d[2][k], s) for k in d[0]}
    return {k: v for k, v in ((k, _mix(a[k], b[k], t)) for k in a) if v is not None}


def _rows(bm, f, sides, corners):
    """The points of a grid over a quad: rows[t][s]; sides go around the face."""
    n = len(sides[0]) + 1
    a, b, c, d = corners
    bottom = [a, *sides[0], b]
    right = [b, *sides[1], c]
    top = [d, *sides[2][::-1], c]
    left = [a, *sides[3][::-1], d]
    rows = [bottom]
    m = len(sides[1]) + 1
    for t in range(1, m):
        row = [left[t]]
        v = t / m
        for s in range(1, n):
            u = s / n
            p = (
                bottom[s]._co * (1 - v) + top[s]._co * v + left[t]._co * (1 - u) + right[t]._co * u
                - (a._co * (1 - u) * (1 - v) + b._co * u * (1 - v) + c._co * u * v + d._co * (1 - u) * v)
            )
            row.append(bm.verts.new(p, a))
            row[-1]._co = p
        row.append(right[t])
        rows.append(row)
    rows.append(top)
    return rows


def _grid(bm, f, sides, corners):
    data = {l.vert: l._d for l in f._loops}
    cd = [data[c] for c in corners]
    keep = (f.select_, f.smooth, f.material_index, dict(f._d))
    rows = _rows(bm, f, sides, corners)
    bm.faces.remove(f)
    m, n = len(rows) - 1, len(rows[0]) - 1
    out = []
    for t in range(m):
        for s in range(n):
            q = bm.faces._make([rows[t][s], rows[t][s + 1], rows[t + 1][s + 1], rows[t + 1][s]])
            q.select_, q.smooth, q.material_index = keep[:3]
            q._d = dict(keep[3])
            for l, (x, y) in zip(q._loops, ((s, t), (s + 1, t), (s + 1, t + 1), (s, t + 1))):
                l._d = _bilinear(cd, x / n, y / m)
            out.append(q)
    return out


def _tri_grid(bm, f, sides, corners, cuts):
    data = {l.vert: l._d for l in f._loops}
    cd = [data[c] for c in corners]
    keep = (f.select_, f.smooth, f.material_index, dict(f._d))
    a, b, c = corners
    n = cuts + 1
    left = [a, *sides[2][::-1], c]
    right = [b, *sides[1], c]
    rows = [[a, *sides[0], b]]
    bm.faces.remove(f)
    for t in range(1, n):
        row = [left[t]]
        k = n - t
        for s in range(1, k):
            p = left[t]._co.lerp(right[t]._co, s / k)
            v = bm.verts.new(p, a)
            v._co = p
            row.append(v)
        row.append(right[t])
        rows.append(row)
    rows.append([c])
    pos = {}
    for t, r in enumerate(rows):
        for s, v in enumerate(r):
            pos[v] = (s / n, t / n)

    def tri(*vs):
        q = bm.faces._make(vs)
        q.select_, q.smooth, q.material_index = keep[:3]
        q._d = dict(keep[3])
        for l in q._loops:
            u, w = pos[l.vert]
            d = {}
            for k in cd[0]:
                x = _mix(cd[0][k], cd[1][k], u / (1 - w) if w < 1 else 0.0)
                x = _mix(x, cd[2][k], w) if x is not None else None
                if x is not None:
                    d[k] = x
            l._d = d
        return q

    out = []
    for t in range(n):
        lo, hi = rows[t], rows[t + 1]
        for s in range(len(lo) - 1):
            out.append(tri(lo[s], lo[s + 1], hi[s]))
            if s + 1 < len(hi):
                out.append(tri(lo[s + 1], hi[s + 1], hi[s]))
    return out


@op
def subdivide_edgering(bm, edges=(), interp_mode="LINEAR", smooth=0.0, cuts=0, profile_shape="SMOOTH", profile_shape_factor=0.0):
    return {"faces": subdivide_edges(bm, edges=list(edges), cuts=cuts).faces}


@op
def bisect_edges(bm, edges=(), cuts=0, edge_percents=None):
    p = _split_all(bm, list(edges), cuts, percents=edge_percents)
    v = list(dict.fromkeys(x for r in p.values() for x in r))
    return {"geom_split": _geom(v, dict.fromkeys(e for x in v for e in x._e))}


@op
def bisect_plane(bm, geom=(), dist=0.0, plane_co=(0, 0, 0), plane_no=(0, 0, 1), use_snap_center=False, clear_outer=False, clear_inner=False):
    p = Vector(plane_co)
    n = Vector(plane_no)
    if n.length == 0:
        raise ValueError("bisect_plane: plane_no is zero, it must be the direction the plane faces")
    n.normalize()
    eps = max(dist, 1e-6)
    faces = list(dict.fromkeys(_pick(geom, BMFace)))
    edges = dict.fromkeys(_pick(geom, BMEdge))
    for f in faces:
        for l in f._loops:
            edges[l.edge] = None
    side = {}

    def where(v):
        if v not in side:
            d = (v._co - p).dot(n)
            side[v] = 0.0 if abs(d) <= eps else d
            if side[v] == 0.0 and use_snap_center:
                v._co = v._co - n * d
        return side[v]

    for e in list(edges):
        a, b = e._v
        x, y = where(a), where(b)
        if x * y < 0:
            ne, nv = edge_split(e, a, x / (x - y))
            side[nv] = 0.0
            edges[ne] = None
    new_edges = []
    todo = list(faces)
    done = []
    while todo:
        f = todo.pop()
        vs = [l.vert for l in f._loops]
        on = [v for v in vs if where(v) == 0.0]
        signs = {where(v) > 0 for v in vs if where(v) != 0.0}
        if len(signs) < 2 or len(on) < 2:
            done.append(f)
            continue
        k = len(vs)
        # connect neighbouring points on the cut, seen along it
        d = n.cross(f.normal)
        on.sort(key=lambda v: v._co.dot(d))
        cut = None
        for a, b in zip(on, on[1:]):
            i, j = vs.index(a), vs.index(b)
            if abs(i - j) in (1, k - 1):
                continue
            m = (a._co + b._co) / 2
            lo, hi = min(i, j), max(i, j)
            one = {where(v) > 0 for v in vs[lo + 1 : hi] if where(v) != 0.0}
            two = {where(v) > 0 for v in vs[hi + 1 :] + vs[:lo] if where(v) != 0.0}
            if one and two and one != two or len(on) > 2:
                cut = (a, b)
                break
        if cut is None:
            done.append(f)
            continue
        g, _ = face_split(f, *cut)
        todo += [f, g]
    all_v = dict.fromkeys(v for f in done for v in (l.vert for l in f._loops))
    for e in edges:
        if e._bm:
            all_v.update(dict.fromkeys(e._v))
    all_v.update(dict.fromkeys(v for v in _pick([x for x in geom if not isinstance(x, BMFace) or x._bm], BMVert)))
    if clear_outer or clear_inner:
        gone = [v for v in all_v if (clear_outer and where(v) > 0) or (clear_inner and where(v) < 0)]
        for v in gone:
            bm.verts.remove(v)
    cut_v = [v for v in all_v if v._bm and where(v) == 0.0]
    cs = set(cut_v)
    cut_e = list(dict.fromkeys(e for v in cut_v for e in v._e if e._v[0] in cs and e._v[1] in cs))
    fs = [f for f in dict.fromkeys(done) if f._bm]
    vs = [v for v in all_v if v._bm]
    es = list(dict.fromkeys([l.edge for f in fs for l in f._loops] + [e for e in edges if e._bm]))
    return {"geom_cut": _geom(cut_v, cut_e), "geom": _geom(vs, es, fs)}


@op
def symmetrize(bm, input=(), direction="-X", dist=0.0, use_shapekey=False):
    """`-X`: the part with x < 0 stays and is mirrored to the other side."""
    d = direction.upper()
    d = {"NEGATIVE_X": "-X", "POSITIVE_X": "X", "NEGATIVE_Y": "-Y", "POSITIVE_Y": "Y", "NEGATIVE_Z": "-Z", "POSITIVE_Z": "Z"}.get(d, d)
    i = "XYZ".index(d[-1])
    no = Vector((0, 0, 0))
    no[i] = 1.0
    r = bisect_plane(bm, geom=list(input), dist=max(dist, 1e-5), plane_no=no, use_snap_center=True, clear_outer=d[0] == "-", clear_inner=d[0] != "-")
    r = mirror(bm, geom=r["geom"], merge_dist=max(dist, 1e-5), axis="XYZ"[i])
    return {"geom": r["geom"]}


@op
def connect_verts(bm, verts=(), faces_exclude=(), check_degenerate=False):
    s = set(verts)
    skip = set(faces_exclude)
    out = []
    faces = dict.fromkeys(f for v in s for f in v.link_faces if f not in skip)
    for f in faces:
        vs = [l.vert for l in f._loops]
        k = len(vs)
        i = [j for j, v in enumerate(vs) if v in s]
        if len(i) < 2:
            continue
        g = f
        pairs = [(vs[a], vs[b]) for a, b in zip(i, i[1:] + (i[:1] if len(i) > 2 else [])) if (b - a) % k not in (1, k - 1)]
        for a, b in pairs:
            for h in (g, *[x.link_faces and x for x in ()], *{l.face for e in a._e for l in e._l}):
                ring = [l.vert for l in h._loops]
                if a in ring and b in ring and (ring.index(a) - ring.index(b)) % len(ring) not in (1, len(ring) - 1):
                    face_split(h, a, b)
                    out.append(bm.edges.get((a, b)))
                    break
    return {"edges": [e for e in out if e is not None]}


@op
def connect_vert_pair(bm, verts=(), verts_exclude=(), faces_exclude=()):
    a, b = verts
    for f in a.link_faces:
        if b in f.verts and bm.edges.get((a, b)) is None:
            face_split(f, a, b)
            return {"edges": [bm.edges.get((a, b))]}
    # over several faces: cut along the plane through both points
    d = b._co - a._co
    no = d.cross(a.normal + b.normal)
    if no.length < 1e-9:
        return {"edges": []}
    lo, hi = 0.0, d.length_squared
    faces = [f for f in bm.faces if any(-1e-6 <= (l.vert._co - a._co).dot(d) <= hi + 1e-6 for l in f._loops) and f.normal.dot(a.normal + b.normal) > 0]
    r = bisect_plane(bm, geom=faces, plane_co=a._co, plane_no=no, dist=1e-5)
    return {"edges": [e for e in r["geom_cut"] if isinstance(e, BMEdge) and all(-1e-6 <= (v._co - a._co).dot(d) <= hi + 1e-6 for v in e._v)]}


connect_verts_nonplanar = connect_verts_concave = op(lambda bm, angle_limit=0.0, faces=(): {"edges": [], "faces": []})


@op
def poke(bm, faces=(), offset=0.0, center_mode="MEAN_WEIGHTED", use_relative_offset=False):
    vs, fs = [], []
    for f in list(faces):
        c = f.calc_center_median_weighted() if center_mode == "MEAN_WEIGHTED" else f.calc_center_median() if center_mode == "MEAN" else f.calc_center_bounds()
        o = offset
        if use_relative_offset:
            o *= sum((l.vert._co - c).length for l in f._loops) / len(f._loops)
        p = c + f.normal * o
        ls = [(l.vert, l._d) for l in f._loops]
        keep = (f.select_, f.smooth, f.material_index, dict(f._d))
        mid = None
        for i, (_, d) in enumerate(ls):
            mid = d if mid is None else {k: _mix(mid[k], d[k], 1 / (i + 1)) for k in mid}
        bm.faces.remove(f)
        v = bm.verts.new(p)
        v.select_ = keep[0]
        vs.append(v)
        for i in range(len(ls)):
            a, b = ls[i], ls[(i + 1) % len(ls)]
            t = bm.faces._make([a[0], b[0], v])
            t.select_, t.smooth, t.material_index = keep[:3]
            t._d = dict(keep[3])
            for l, d in zip(t._loops, (a[1], b[1], mid or {})):
                l._d = {k: x.copy() if hasattr(x, "copy") else x for k, x in d.items()}
            fs.append(t)
    return {"verts": vs, "faces": fs}


# ---------------------------------------------------------------- triangles and quads


def _beauty(a, b, c, d):
    """> 0 when the quad a b c d is better cut from b to d than from a to c"""
    def q(x, y, z):
        s = (y - x).length_squared + (z - y).length_squared + (x - z).length_squared
        return (y - x).cross(z - x).length / s if s else 0.0

    return min(q(b, c, d), q(d, a, b)) - min(q(a, b, c), q(c, d, a))


@op
def triangulate(bm, faces=(), quad_method="BEAUTY", ngon_method="BEAUTY"):
    from mathutils.geometry import tessellate_polygon

    new_f = []
    fm = {}
    for f in list(dict.fromkeys(faces)):
        ls = f._loops
        n = len(ls)
        if n == 3:
            continue
        f.normal_update()
        co = [l.vert._co for l in ls]
        if n == 4:
            m = quad_method
            if m == "BEAUTY":
                other = _beauty(*co) > 1e-6
            elif m in ("SHORT_EDGE", "LONG_EDGE"):
                other = ((co[1] - co[3]).length < (co[0] - co[2]).length) == (m == "SHORT_EDGE")
            else:
                other = m == "ALTERNATE"
            tris = [(0, 1, 3), (1, 2, 3)] if other else [(0, 1, 2), (0, 2, 3)]
            # a concave corner must be on the cut
            nn = f.normal
            for i in range(4):
                if (co[i] - co[i - 1]).cross(co[(i + 1) % 4] - co[i]).dot(nn) < 0:
                    tris = [(i, (i + 1) % 4, (i + 2) % 4), (i, (i + 2) % 4, (i + 3) % 4)]
        else:
            tris = tessellate_polygon([co])
        vs = [l.vert for l in ls]
        ds = [l._d for l in ls]
        keep = (f.select_, f.smooth, f.material_index, dict(f._d))
        no = f.normal
        bm.faces.remove(f)
        for t in tris:
            if (co[t[1]] - co[t[0]]).cross(co[t[2]] - co[t[0]]).dot(no) < 0:
                t = (t[0], t[2], t[1])
            if bm.faces.get([vs[i] for i in t]):
                continue
            g = bm.faces._make([vs[i] for i in t])
            g.select_, g.smooth, g.material_index = keep[:3]
            g._d = dict(keep[3])
            for l, i in zip(g._loops, t):
                l._d = {k: x.copy() if hasattr(x, "copy") else x for k, x in ds[i].items()}
                if keep[0]:
                    l.edge.select_ = True
            new_f.append(g)
            fm[g] = f
    es = [e for e in dict.fromkeys(l.edge for f in new_f for l in f._loops) if all(l.face in fm for l in e._l) and len(e._l) == 2 and fm[e._l[0].face] is fm[e._l[1].face]]
    return {"edges": es, "faces": new_f, "face_map": fm, "face_map_double": {}}


@op
def join_triangles(bm, faces=(), cmp_seam=False, cmp_sharp=False, cmp_uvs=False, cmp_vcols=False, cmp_materials=False, angle_face_threshold=pi, angle_shape_threshold=pi, topology_influence=0.0,
                   deselect_joined=False, merge_limit=0, neighbor_debug=0):
    s = {f for f in faces if len(f._loops) == 3}
    order = []
    for e in dict.fromkeys(l.edge for f in s for l in f._loops):
        if len(e._l) != 2 or not all(l.face in s for l in e._l) or cmp_seam and e.seam or cmp_sharp and not e.smooth:
            continue
        a, b = e._l
        if a.vert is b.vert or cmp_materials and a.face.material_index != b.face.material_index:
            continue
        if a.face.normal.angle(b.face.normal, 0.0) > angle_face_threshold:
            continue
        q = [a.vert._co, b.link_loop_prev.vert._co, a.link_loop_next.vert._co, a.link_loop_prev.vert._co]
        # how far the corners are from 90 degrees
        err = max(abs((q[i - 1] - q[i]).angle(q[(i + 1) % 4] - q[i], 0.0) - pi / 2) for i in range(4))
        if err <= angle_shape_threshold and err < pi / 2 - 1e-3:
            order.append((round(err, 5), len(order), e))
    order.sort(key=lambda x: x[:2])
    out = []
    for _, _, e in order:
        if e._bm and len(e._l) == 2 and all(l.face in s for l in e._l):
            fs = e.link_faces
            n = face_join(fs)
            if n is not None:
                s.difference_update(fs)
                out.append(n)
    return {"faces": out}


@op
def beautify_fill(bm, faces=(), edges=(), use_restrict_tag=False, method="AREA"):
    return {"geom": []}


@op
def planar_faces(bm, faces=(), iterations=1, factor=1.0):
    for _ in range(max(iterations, 1)):
        move = {}
        for f in faces:
            c = f.calc_center_median()
            n = f.normal
            for l in f._loops:
                move.setdefault(l.vert, []).append(n * -(l.vert._co - c).dot(n))
        for v, d in move.items():
            v._co = v._co + sum(d, Vector((0, 0, 0))) * (factor / len(d))
        for f in faces:
            f._no = None
    return {"geom": []}


# ---------------------------------------------------------------- dissolving


@op
def dissolve_edges(bm, edges=(), use_verts=False, use_face_split=False, angle_threshold=pi):
    out = {}
    ends = dict.fromkeys(v for e in edges for v in e._v)
    # join all faces that are connected over these edges
    es = {e for e in edges if len(e._l) == 2}
    seen = set()
    for e in list(es):
        if e._bm is None:
            continue
        group = [e._l[0].face]
        s = {group[0]}
        for f in group:
            for l in f._loops:
                if l.edge in es:
                    for r in l.edge._l:
                        if r.face not in s:
                            s.add(r.face)
                            group.append(r.face)
        n = face_join(group)
        if n is not None:
            out[n] = None
        else:
            for x in {l.edge for f in group for l in f._loops} & es:
                if x._bm and len(x._l) == 2 and x._l[0].face is not x._l[1].face:
                    g = face_join(x.link_faces)
                    if g is not None:
                        out[g] = None
    if use_verts:
        for v in ends:
            if v._bm and len(v._e) == 2:
                vert_collapse_edge(v, v._e[0])
    return {"region": [f for f in out if f._bm]}


@op
def dissolve_verts(bm, verts=(), use_face_split=False, use_boundary_tear=False):
    for v in list(verts):
        if v._bm is None:
            continue
        fs = v.link_faces
        if len(v._e) == 2:
            if vert_collapse_edge(v, v._e[0]) is None and v._bm:
                for f in fs:
                    if f._bm:
                        bm.faces.remove(f)
                a, b = (e.other_vert(v) for e in v._e)
                bm.verts.remove(v)
        elif len(fs) > 1:
            n = face_join(fs)
            if v._bm and n is None:
                bm.verts.remove(v)
            elif v._bm and len(v._e) == 2:
                vert_collapse_edge(v, v._e[0])
        elif not v._e:
            bm.verts.remove(v)


@op
def dissolve_faces(bm, faces=(), use_verts=False):
    s = set(faces)
    out = []
    done = set()
    for f in list(faces):
        if f in done or f._bm is None:
            continue
        g = [f]
        done.add(f)
        for x in g:
            for l in x._loops:
                for r in l.edge._l:
                    if r.face in s and r.face not in done:
                        done.add(r.face)
                        g.append(r.face)
        n = face_join(g) if len(g) > 1 else f
        if n is not None:
            out.append(n)
            if use_verts:
                for v in list(n.verts):
                    if v._bm and len(v._e) == 2:
                        vert_collapse_edge(v, v._e[0])
    return {"region": [f for f in out if f._bm]}


@op
def dissolve_limit(bm, angle_limit=0.0, use_dissolve_boundaries=False, verts=(), edges=(), delimit=set()):
    es = []
    for e in edges:
        if len(e._l) == 2 and not ("SEAM" in delimit and e.seam or "SHARP" in delimit and not e.smooth):
            a, b = e._l
            if "MATERIAL" in delimit and a.face.material_index != b.face.material_index:
                continue
            t = a.face.normal.angle(b.face.normal, 0.0)
            if t <= angle_limit:
                es.append((t, len(es), e))
    es.sort(key=lambda x: x[:2])
    for _, _, e in es:
        if e._bm and len(e._l) == 2 and e._l[0].face is not e._l[1].face:
            if e._l[0].face.normal.angle(e._l[1].face.normal, 0.0) <= angle_limit:
                face_join(e.link_faces)
    for v in list(verts):
        if v._bm and len(v._e) == 2 and (use_dissolve_boundaries or not v.is_boundary or True):
            a, b = (e.other_vert(v) for e in v._e)
            if (v._co - a._co).angle(b._co - v._co, 0.0) <= angle_limit:
                vert_collapse_edge(v, v._e[0])
    return {"region": list(bm.faces)}


@op
def dissolve_degenerate(bm, dist=0.0, edges=()):
    t = {}
    for e in edges:
        if e.calc_length() <= dist:
            a, b = e._v
            t[b] = a
    _weld(bm, t)


@op
def unsubdivide(bm, verts=(), iterations=1):
    for _ in range(max(iterations, 1)):
        left = {v for v in verts if v._bm}
        color = {}
        for v in left:
            if v in color:
                continue
            color[v] = 0
            q = [v]
            for x in q:
                for e in x._e:
                    y = e.other_vert(x)
                    if y in left and y not in color:
                        color[y] = 1 - color[x]
                        q.append(y)
        # keep the corners
        pick = [v for v, c in color.items() if c == 1 and len(v._e) in (2, 4)]
        dissolve_verts(bm, verts=pick)


# ---------------------------------------------------------------- filling


def _chains(edges):
    """Edges in rows of vertices: [(vertices, closed)]"""
    near = {}
    for e in edges:
        a, b = e._v
        near.setdefault(a, []).append((b, e))
        near.setdefault(b, []).append((a, e))
    used = set()
    out = []
    ends = [v for v, n in near.items() if len(n) != 2]
    for start in [*ends, *near]:
        for nxt, e in near[start]:
            if e in used:
                continue
            row = [start]
            v = start
            while True:
                used.add(e)
                v = nxt
                if v is start:
                    out.append((row, True))
                    break
                row.append(v)
                go = [(w, x) for w, x in near[v] if x not in used]
                if len(near[v]) != 2 or not go:
                    out.append((row, False))
                    break
                nxt, e = go[0]
    return out


def _orient(bm, ring):
    """Turn a new face so that it fits the faces around it."""
    k = len(ring)
    same = other = 0
    for i in range(k):
        e = bm.edges.get((ring[i], ring[(i + 1) % k]))
        if e is not None:
            for l in e._l:
                if l.vert is ring[i]:
                    same += 1
                else:
                    other += 1
    return ring[::-1] if same > other else ring


def _add_face(bm, ring, mat=0, smooth=False):
    ring = _orient(bm, ring)
    if len(ring) < 3 or bm.faces.get(ring) is not None:
        return None
    e = bm.edges.get((ring[0], ring[1]))
    f = bm.faces._make(ring)
    if e is not None and len(e._l) > 1:
        o = next(l.face for l in e._l if l.face is not f)
        f.smooth, f.material_index = o.smooth, o.material_index
    f.material_index = mat or f.material_index
    f.smooth = smooth or f.smooth
    return f


@op
def edgeloop_fill(bm, edges=(), mat_nr=0, use_smooth=False):
    r = [_add_face(bm, v, mat_nr, use_smooth) for v, closed in _chains(edges) if closed]
    return {"faces": [f for f in r if f]}


@op
def edgenet_fill(bm, edges=(), mat_nr=0, use_smooth=False, sides=0):
    r = [_add_face(bm, v, mat_nr, use_smooth) for v, closed in _chains(edges) if closed]
    return {"faces": [f for f in r if f]}


@op
def edgenet_prepare(bm, edges=()):
    c = [v for v, closed in _chains(edges) if not closed]
    new = []
    if len(c) == 1 and len(c[0]) > 2:
        new.append(bm.edges._make(c[0][-1], c[0][0]))
    elif len(c) == 2:
        a, b = c
        if (a[-1]._co - b[0]._co).length > (a[-1]._co - b[-1]._co).length:
            b = b[::-1]
        new += [bm.edges._make(a[-1], b[0]), bm.edges._make(b[-1], a[0])]
    return {"edges": list(edges) + new}


@op
def holes_fill(bm, edges=(), sides=0):
    r = [_add_face(bm, v) for v, closed in _chains([e for e in edges if len(e._l) < 2]) if closed and (not sides or len(v) <= sides)]
    return {"faces": [f for f in r if f]}


@op
def triangle_fill(bm, use_beauty=False, use_dissolve=False, edges=(), normal=(0, 0, 0)):
    from mathutils.geometry import tessellate_polygon

    rings = [v for v, closed in _chains(edges) if closed]
    if not rings:
        return {"geom": []}
    # outer borders and the holes in them belong together
    flat = [v for r in rings for v in r]
    ref = Vector(normal)
    t = tessellate_polygon([[v._co for v in r] for r in rings])
    out = []
    for a, b, c in t:
        f = _add_face(bm, [flat[a], flat[b], flat[c]])
        if f:
            if ref.length and f.normal.dot(ref) < 0:
                f.normal_flip()
            out.append(f)
    old = set(edges)
    return {"geom": _geom(dict.fromkeys(l.edge for f in out for l in f._loops if l.edge not in old), out)}


@op
def contextual_create(bm, geom=(), mat_nr=0, use_smooth=False):
    v, e = _pick(geom, BMVert), _pick(geom, BMEdge)
    out = {"faces": [], "edges": []}
    if e:
        rings = _chains(e)
        closed = [r for r, c in rings if c]
        opened = [r for r, c in rings if not c]
        if closed:
            out["faces"] = [f for f in (_add_face(bm, r, mat_nr, use_smooth) for r in closed) if f]
            return out
        if len(opened) == 1:
            r = opened[0]
            loose = [x for x in v if x not in r]
            f = _add_face(bm, r + loose, mat_nr, use_smooth)
            out["faces"] = [f] if f else []
            return out
        if len(opened) == 2:
            a, b = opened
            if (a[-1]._co - b[0]._co).length + (a[0]._co - b[-1]._co).length > (a[-1]._co - b[-1]._co).length + (a[0]._co - b[0]._co).length:
                b = b[::-1]
            f = _add_face(bm, a + b, mat_nr, use_smooth)
            out["faces"] = [f] if f else []
            return out
    if len(v) == 2:
        if bm.edges.get(v) is None:
            out["edges"] = [bm.edges._make(*v)]
    elif len(v) > 2:
        # around their centre
        c = sum((x._co for x in v), Vector((0, 0, 0))) / len(v)
        n = Vector((0, 0, 0))
        for a, b in zip(v, v[1:]):
            k = (a._co - c).cross(b._co - c)
            n += k if k.dot(n) >= 0 else -k
        if n.length < 1e-12:
            return out
        n.normalize()
        x = (v[0]._co - c).normalized()
        y = n.cross(x)
        from math import atan2

        v = sorted(v, key=lambda p: atan2((p._co - c).dot(y), (p._co - c).dot(x)))
        f = _add_face(bm, v, mat_nr, use_smooth)
        out["faces"] = [f] if f else []
    return out


@op
def bridge_loops(bm, edges=(), use_pairs=False, use_cyclic=False, use_merge=False, merge_factor=0.5, twist_offset=0):
    rings = _chains(edges)
    if len(rings) < 2:
        raise RuntimeError("bridge_loops: select at least two edge loops")
    cen = [sum((v._co for v in r), Vector((0, 0, 0))) / len(r) for r, _ in rings]
    # neighbours in space follow each other
    order = [0]
    left = set(range(1, len(rings)))
    while left:
        n = min(left, key=lambda i: (cen[i] - cen[order[-1]]).length)
        left.remove(n)
        order.append(n)
    pairs = list(zip(order[::2], order[1::2])) if use_pairs else list(zip(order, order[1:]))
    if use_cyclic and len(order) > 2:
        pairs.append((order[-1], order[0]))
    faces = []
    for i, j in pairs:
        faces += _bridge(bm, rings[i], rings[j], twist_offset, use_merge, merge_factor)
    old = set(edges)
    return {"faces": faces, "edges": list(dict.fromkeys(l.edge for f in faces for l in f._loops if l.edge not in old))}


def _bridge(bm, one, two, twist, merge, factor):
    a, ca = one
    b, cb = two
    if len(a) < len(b):
        a, b, ca, cb = b, a, cb, ca
    na, nb = len(a), len(b)
    if ca and cb:
        # same direction around, then the turn with the shortest links
        def turn(r):
            c = sum((v._co for v in r), Vector((0, 0, 0))) / len(r)
            s = Vector((0, 0, 0))
            for p, q in zip(r, r[1:] + r[:1]):
                s += (p._co - c).cross(q._co - c)
            return s

        if turn(a).dot(turn(b)) < 0:
            b = b[::-1]
        best = min(range(nb), key=lambda k: sum((a[i]._co - b[(i * nb // na + k) % nb]._co).length_squared for i in range(na)))
        best = (best + twist) % nb
        b = b[best:] + b[:best]
    elif (a[0]._co - b[0]._co).length + (a[-1]._co - b[-1]._co).length > (a[0]._co - b[-1]._co).length + (a[-1]._co - b[0]._co).length:
        b = b[::-1]
    if merge and na == nb:
        for p, q in zip(a, b):
            p._co = p._co.lerp(q._co, factor)
        _weld(bm, dict(zip(b, a)))
        return []
    out = []
    ea = na if ca else na - 1
    eb = nb if cb else nb - 1
    i = j = 0
    ring0 = None
    while i < ea or j < eb:
        p, q = a[i % na], b[j % nb]
        pn, qn = a[(i + 1) % na], b[(j + 1) % nb]
        go_a = i < ea and (j >= eb or (i + 1) / ea <= (j + 1) / eb + 1e-9)
        go_b = j < eb and (i >= ea or (j + 1) / eb <= (i + 1) / ea + 1e-9)
        ring = [p, pn, qn, q] if go_a and go_b else [p, pn, q] if go_a else [p, qn, q]
        if ring0 is None:
            ring0 = _orient(bm, ring) is not ring
        f = None
        r = ring[::-1] if ring0 else ring
        if len(set(r)) == len(r) and bm.faces.get(r) is None:
            f = bm.faces._make(r)
            o = next((l.face for l in (bm.edges.get((p, pn)) or bm.edges.get((q, qn)))._l if l.face is not f), None)
            if o:
                f.smooth, f.material_index = o.smooth, o.material_index
            out.append(f)
        i += go_a
        j += go_b
    return out


@op
def grid_fill(bm, edges=(), mat_nr=0, use_smooth=False, use_interp_simple=False):
    rings = _chains(edges)
    if len(rings) != 2 or any(c for _, c in rings) or len(rings[0][0]) != len(rings[1][0]):
        raise RuntimeError("grid_fill: select two edge loops with the same number of edges, both open and opposite to each other")
    a, b = rings[0][0], rings[1][0]
    if (a[0]._co - b[0]._co).length > (a[0]._co - b[-1]._co).length:
        b = b[::-1]
    return {"faces": _bridge(bm, (a, False), (b, False), 0, False, 0.5)}


@op
def convex_hull(bm, input=(), use_existing_faces=False):
    pts = list(dict.fromkeys(_pick(input, BMVert)))
    faces = _hull([v._co for v in pts])
    if not faces:
        return {"geom": [], "geom_interior": [], "geom_unused": [], "geom_holes": []}
    out = []
    used = set()
    for t in faces:
        r = [pts[i] for i in t]
        used.update(r)
        f = bm.faces.get(r)
        out.append(f or bm.faces._make(r))
    es = list(dict.fromkeys(l.edge for f in out for l in f._loops))
    hull = set(out)
    inner = [v for v in pts if v not in used]
    return {"geom": _geom(used, es, out), "geom_interior": inner, "geom_unused": inner, "geom_holes": []}


def _hull(p):
    """Triangles around points, as indices."""
    n = len(p)
    if n < 4:
        return []
    a = min(range(n), key=lambda i: tuple(p[i]))
    b = max(range(n), key=lambda i: (p[i] - p[a]).length_squared)
    d = p[b] - p[a]
    c = max(range(n), key=lambda i: d.cross(p[i] - p[a]).length_squared)
    no = d.cross(p[c] - p[a])
    e = max(range(n), key=lambda i: abs(no.dot(p[i] - p[a])))
    size = d.length
    if size == 0 or no.length < 1e-12 or abs(no.dot(p[e] - p[a])) < 1e-9 * size * no.length:
        return []
    if no.dot(p[e] - p[a]) > 0:
        b, c = c, b
    tris = {}

    def add(i, j, k):
        nn = (p[j] - p[i]).cross(p[k] - p[i])
        tris[(i, j, k)] = (nn, nn.dot(p[i]))

    for t in ((a, b, c), (a, e, b), (b, e, c), (c, e, a)):
        add(*t)
    eps = 1e-7 * size
    for i in range(n):
        if i in (a, b, c, e):
            continue
        see = [t for t, (nn, o) in tris.items() if nn.dot(p[i]) - o > eps * nn.length]
        if not see:
            continue
        rim = {}
        for t in see:
            for x, y in ((t[0], t[1]), (t[1], t[2]), (t[2], t[0])):
                if (y, x) in rim:
                    del rim[(y, x)]
                else:
                    rim[(x, y)] = None
            del tris[t]
        for x, y in rim:
            add(x, y, i)
    return list(tris)


# ---------------------------------------------------------------- normals and shape


@op
def reverse_faces(bm, faces=(), flip_multires=False):
    for f in list(faces):
        f.normal_flip()


@op
def recalc_face_normals(bm, faces=()):
    """All faces of a connected part look the same way: outwards."""
    s = dict.fromkeys(faces)
    seen = set()
    for start in s:
        if start in seen:
            continue
        seen.add(start)
        island = [start]
        flip = {start: False}
        for f in island:
            for l in f._loops:
                r = [x for x in l.edge._l if x is not l and x.face in s]
                if len(l.edge._l) != 2:
                    continue
                for x in r:
                    if x.face not in seen:
                        seen.add(x.face)
                        island.append(x.face)
                        flip[x.face] = flip[f] ^ (x.vert is l.vert)
        c = Vector((0, 0, 0))
        t = 0.0
        cen = {}
        for f in island:
            cen[f] = m = f.calc_center_median_weighted()
            w = f.calc_area()
            c += m * w
            t += w
        c = c / t if t else c
        far = max(island, key=lambda f: (cen[f] - c).length_squared)
        d = (cen[far] - c).dot(far.normal) * (-1 if flip[far] else 1)
        if d < 0:
            flip = {f: not x for f, x in flip.items()}
        for f, x in flip.items():
            if x:
                f.normal_flip()


@op
def smooth_vert(bm, verts=(), factor=0.0, mirror_clip_x=False, mirror_clip_y=False, mirror_clip_z=False, clip_dist=0.0, use_axis_x=False, use_axis_y=False, use_axis_z=False):
    new = {}
    axes = (use_axis_x, use_axis_y, use_axis_z)
    clip = (mirror_clip_x, mirror_clip_y, mirror_clip_z)
    for v in verts:
        if v._e:
            c = sum((e.other_vert(v)._co for e in v._e), Vector((0, 0, 0))) / len(v._e)
            p = v._co.lerp(c, factor)
            new[v] = Vector([(0.0 if clip[i] and abs(v._co[i]) <= clip_dist else p[i]) if axes[i] else v._co[i] for i in range(3)])
    for v, p in new.items():
        v._co = p


@op
def smooth_laplacian_vert(bm, verts=(), lambda_factor=0.0, lambda_border=0.0, use_x=False, use_y=False, use_z=False, preserve_volume=False):
    v = list(verts)
    before = bm.calc_volume(signed=True) if preserve_volume else 0.0
    smooth_vert(bm, verts=v, factor=min(lambda_factor, 1.0) * 0.5, use_axis_x=use_x, use_axis_y=use_y, use_axis_z=use_z)
    if preserve_volume:
        after = bm.calc_volume(signed=True)
        if before * after > 0:
            k = (before / after) ** (1 / 3)
            for x in v:
                x._co = x._co * k


def _vertex_offset(v, d):
    n = v.normal
    return n * (d * v.calc_shell_factor())


@op
def solidify(bm, geom=(), thickness=0.0):
    faces = _pick(geom, BMFace)
    vs = dict.fromkeys(l.vert for f in faces for l in f._loops)
    move = {v: _vertex_offset(v, -thickness) for v in vs}
    border = [l for f in faces for l in f._loops if sum(r.face in set(faces) for r in l.edge._l) == 1]
    vm, em, fm = _copy(bm, vs, (), faces)
    for a, b in vm.items():
        b._co = a._co + move[a]
    for f in fm.values():
        f.normal_flip()
    for l in border:
        bm.faces._make([l.link_loop_next.vert, l.vert, vm[l.vert], vm[l.link_loop_next.vert]], l.face)
    return {"geom": _geom(vm.values(), em.values(), fm.values())}


@op
def wireframe(bm, faces=(), thickness=0.0, offset=0.0, use_replace=False, use_boundary=False, use_even_offset=False, use_crease=False, crease_weight=0.0, use_relative_offset=False, material_offset=0):
    raise RuntimeError("Genga has no bmesh.ops.wireframe. Use the WIREFRAME modifier: ob.modifiers.new(\"Wireframe\", 'WIREFRAME').")


@op
def bevel(bm, geom=(), offset=0.0, offset_type="OFFSET", profile_type="SUPERELLIPSE", segments=0, profile=0.0, affect="VERTICES", clamp_overlap=False, material=-1, loop_slide=False, mark_seam=False,
          mark_sharp=False, harden_normals=False, face_strength_mode="NONE", miter_outer="SHARP", miter_inner="SHARP", spread=0.0, smoothresh=0.0, custom_profile=None, vmesh_method="ADJ",
          vertex_only=None):
    if vertex_only is not None:
        affect = "VERTICES" if vertex_only else "EDGES"
    if affect == "EDGES":
        pick = dict.fromkeys(_pick(geom, BMEdge))
        for f in _pick(geom, BMFace):
            pass
    else:
        pick = dict.fromkeys(_pick(geom, BMVert))
    n = K.mesh_new_temp()
    try:
        bm._write(n)
        faces = K.mesh_bevel(n, affect, [x.index for x in pick], float(offset), max(int(segments), 1), float(profile), bool(clamp_overlap), bool(harden_normals))
        if faces is None:
            raise RuntimeError("bevel: nothing was bevelled; pass edges (affect='EDGES') or vertices (affect='VERTICES') in geom")
        bm._reload(n)
    finally:
        K.mesh_free(n)
    all_f = list(bm.faces._s)
    fs = [all_f[i] for i in faces]
    if material >= 0:
        for f in fs:
            f.material_index = material
    return {"faces": fs, "edges": list(dict.fromkeys(l.edge for f in fs for l in f._loops)), "verts": list(dict.fromkeys(l.vert for f in fs for l in f._loops))}


# ---------------------------------------------------------------- taking apart


def _split_at(v, cut):
    """Give each fan of faces around v that `cut` separates its own vertex."""
    bm = v._bm
    faces = v.link_faces
    seen = set()
    fans = []
    for f in faces:
        if f in seen:
            continue
        seen.add(f)
        fan = [f]
        for x in fan:
            for l in x._loops:
                if v in l.edge._v and l.edge not in cut:
                    for r in l.edge._l:
                        if r.face not in seen:
                            seen.add(r.face)
                            fan.append(r.face)
        fans.append(fan)
    out = [v]
    for fan in fans[1:]:
        n = bm.verts.new(v._co, v)
        for f in fan:
            _reface_one(bm, f, v, n)
        out.append(n)
    return out


def _reface_one(bm, f, a, b):
    _reface(bm, f, {a: b})


@op
def split_edges(bm, edges=(), verts=(), use_verts=False):
    es = [e for e in dict.fromkeys(edges) if e._bm]

    def ends(e):
        return frozenset(tuple(v._co._v) for v in e._v)

    places = {ends(e) for e in es}
    # every face beside a cut edge gets its own edge, then the vertices come apart where they can
    s = set(es)
    vs = dict.fromkeys(v for e in es for v in e._v)
    before = set(bm.edges._s)
    for v in vs:
        ins = [e for e in v._e if e in s]
        if len(ins) < 2 and not any(len(e._l) < 2 for e in v._e):
            continue
        _split_at(v, s | {e for e in v._e if len(e._l) < 2})
    return {"edges": [e for e in es if e._bm] + [e for e in bm.edges._s if e not in before and ends(e) in places]}


@op
def rotate_edges(bm, edges=(), use_ccw=False):
    out = []
    for e in list(edges):
        if len(e._l) != 2:
            continue
        a, b = e._l
        f = a.face
        i = a.link_loop_next.link_loop_next.vert if not use_ccw else a.link_loop_prev.vert
        j = b.link_loop_next.link_loop_next.vert if not use_ccw else b.link_loop_prev.vert
        g = face_join(e.link_faces)
        if g is None:
            continue
        face_split(g, i, j)
        out.append(bm.edges.get((i, j)))
    return {"edges": out}


@op
def offset_edgeloops(bm, edges=(), use_cap_endpoint=False):
    es = list(edges)
    s = set(es)
    faces = dict.fromkeys(l.face for e in es for l in e._l)
    new = []
    pts = {}
    ends = {v for e in es for v in e._v}
    for v in list(ends):
        for e in list(v._e):
            if e not in s and any(l.face in faces for l in e._l):
                _, nv = edge_split(e, v, 0.0)
                pts.setdefault(v, []).append(nv)
    for f in list(faces):
        on = [l.vert for l in f._loops if any(l.vert in p for p in pts.values())]
        if len(on) == 2:
            face_split(f, *on)
            new.append(bm.edges.get(on))
    return {"edges": [e for e in new if e]}


@op
def face_attribute_fill(bm, faces=(), use_normals=False, use_data=False):
    return {"faces_fail": []}


@op
def region_extend(bm, geom=(), use_contract=False, use_faces=False, use_face_step=False):
    g = set(geom)
    vs = {v for x in g for v in ([x] if isinstance(x, BMVert) else x._v if isinstance(x, BMEdge) else x.verts)}
    fs = [f for v in vs for f in v.link_faces if f not in g]
    return {"geom": list(dict.fromkeys(fs))}


@op
def rotate_colors(bm, faces=(), use_ccw=False, color_index=0):
    pass


@op
def rotate_uvs(bm, faces=(), use_ccw=False):
    l = bm.loops.layers.uv.active
    for f in faces:
        d = [x[l] for x in f._loops]
        d = d[1:] + d[:1] if use_ccw else d[-1:] + d[:-1]
        for x, u in zip(f._loops, d):
            x._d[l] = u


@op
def reverse_uvs(bm, faces=()):
    l = bm.loops.layers.uv.active
    for f in faces:
        d = [x[l] for x in f._loops][::-1]
        for x, u in zip(f._loops, d):
            x._d[l] = u


@op
def similar_faces(bm, faces=(), type="MATERIAL", thresh=0.0, compare="EQUAL"):
    ref = list(faces)
    key = {"MATERIAL": lambda f: f.material_index, "AREA": lambda f: f.calc_area(), "SIDES": lambda f: len(f._loops), "PERIMETER": lambda f: f.calc_perimeter(), "SMOOTH": lambda f: f.smooth}[type]
    k = [key(f) for f in ref]
    return {"faces": [f for f in bm.faces if any(abs(key(f) - x) <= thresh + 1e-6 for x in k)]}


@op
def mesh_to_bmesh(bm, mesh=None, object=None, use_shapekey=False):
    bm.from_mesh(mesh if mesh is not None else object.data)


@op
def bmesh_to_mesh(bm, mesh=None, object=None, skip_tessface=False):
    bm.to_mesh(mesh if mesh is not None else object.data)


@op
def object_load_bmesh(bm, scene=None, object=None):
    bm.to_mesh(object.data)


def __getattr__(name):
    import difflib

    if name.startswith("__"):
        raise AttributeError(name)
    m = difflib.get_close_matches(name, _all, 1, 0.6)
    raise AttributeError(f"bmesh.ops has no operator \"{name}\" in Genga" + (f"; did you mean \"{m[0]}\"?" if m else f". There are: {', '.join(_all)}"))


def __dir__():
    return list(_all)
