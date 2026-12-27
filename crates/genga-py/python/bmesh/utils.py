"""bmesh.utils: small changes to single elements"""

from mathutils import Vector

from .types import BMFace, BMVert, _mix


def edge_split(edge, vert, fac):
    """A new vertex on an edge, `fac` of the way from `vert`. Returns (new edge, new vertex)."""
    bm = edge._bm
    if vert not in edge.verts:
        raise ValueError("edge_split(edge, vert, fac): the vertex does not belong to the edge")
    # the new edge is the one at `vert`; the old one keeps the far end
    vert, other, fac = edge.other_vert(vert), vert, 1 - fac
    nv = bm.verts.new(vert._co.lerp(other._co, fac), vert)
    nv.copy_from_vert_interp((vert, other), fac)
    # vert -edge- nv -new- other
    ne = bm.edges._make(other, nv, edge)
    a, b = edge._v
    edge._v = (vert, nv) if a is vert else (nv, vert)
    other._e.remove(edge)
    nv._e.append(edge)
    from .types import BMLoop

    for l in list(edge._l):
        f = l.face
        x = l.link_loop_next
        n = BMLoop()
        n._init(bm)
        n.vert = nv
        n.face = f
        # l goes from l.vert to nv, the new loop from nv on
        first = l.vert is vert
        end = {k: _mix(l[k], x[k], fac if first else 1 - fac) for k in l._d}
        n._d = {k: v for k, v in end.items() if v is not None}
        if first:
            n.edge = ne
            ne._l.append(n)
        else:
            edge._l.remove(l)
            l.edge = ne
            ne._l.append(l)
            n.edge = edge
            edge._l.append(n)
        n.link_loop_prev = l
        n.link_loop_next = x
        l.link_loop_next = n
        x.link_loop_prev = n
        f._loops.insert(f._loops.index(l) + 1, n)
    return ne, nv


def face_split(face, vert_a, vert_b, coords=(), use_exist=True, example=None):
    """Cut a face from one of its vertices to another. Returns (new face, a loop of it)."""
    bm = face._bm
    v = [l.vert for l in face._loops]
    if vert_a not in v or vert_b not in v:
        raise ValueError("face_split(face, a, b): both vertices must belong to the face")
    i, j = v.index(vert_a), v.index(vert_b)
    n = len(v)
    if not coords and (abs(i - j) in (0, 1, n - 1)):
        raise ValueError("face_split(face, a, b): the vertices are next to each other")
    d = {l.vert: l._d for l in face._loops}
    mid = [bm.verts.new(c) for c in coords]
    if i < j:
        first, second = v[i : j + 1], v[j:] + v[: i + 1]
    else:
        first, second = v[i:] + v[: j + 1], v[j : i + 1]
    one = first + mid[::-1]
    two = second + mid
    keep = (face.select_, face.smooth, face.material_index, face._d, face._no)
    bm.faces.remove(face)
    out = []
    for vs in (two, one):
        f = bm.faces._make(vs)
        f.select_, f.smooth, f.material_index = keep[:3]
        f._d = dict(keep[3])
        for l in f._loops:
            if l.vert in d:
                l._d = {k: x.copy() if hasattr(x, "copy") else x for k, x in d[l.vert].items()}
        out.append(f)
    # the old face stays usable: it becomes the first part
    _become(bm, face, out[0])
    new = out[1]
    return new, new._loops[-1]


def _become(bm, face, f):
    """A face that was removed comes back with the corners of `f`, which goes."""
    face._bm = bm
    face._loops = f._loops
    for l in face._loops:
        l.face = face
    face._no = None
    bm.faces._drop(f)
    f._bm = None
    bm.faces._add(face)


def face_flip(faces):
    for f in [faces] if isinstance(faces, BMFace) else faces:
        f.normal_flip()


def face_join(faces, remove=True):
    """One face out of faces that share edges."""
    faces = list(faces)
    bm = faces[0]._bm
    inside = set(faces)
    start = {}
    data = {}
    for f in faces:
        for l in f._loops:
            data.setdefault(l.vert, l._d)
            if not any(r.face in inside and r is not l for r in l.edge._l):
                if l.vert in start:
                    return None
                start[l.vert] = l.link_loop_next.vert
    if len(start) < 3:
        return None
    v = first = next(iter(start))
    ring = []
    while True:
        ring.append(v)
        v = start.get(v)
        if v is None:
            return None
        if v is first:
            break
    if len(ring) != len(start):
        return None
    edges = {l.edge for f in faces for l in f._loops}
    verts = {l.vert for f in faces for l in f._loops}
    ex = faces[0]
    keep = (ex.select_, ex.smooth, ex.material_index, ex._d)
    for f in faces:
        bm.faces.remove(f)
    n = bm.faces._make(ring)
    n.select_, n.smooth, n.material_index, n._d = keep
    for l in n._loops:
        l._d = data[l.vert]
    for e in edges:
        if not e._l and e._bm:
            bm.edges.remove(e)
    for x in verts:
        if not x._e and x._bm:
            bm.verts.remove(x)
    return n


def face_vert_separate(face, vert):
    """Give a face its own copy of a vertex."""
    bm = face._bm
    if len(vert.link_faces) < 2:
        return None
    n = bm.verts.new(vert._co, vert)
    _swap(face, vert, n)
    return n


def _swap(face, old, new):
    """Rebuild a face with another vertex, keeping its data."""
    bm = face._bm
    vs = [new if l.vert is old else l.vert for l in face._loops]
    d = [l._d for l in face._loops]
    edges = [l.edge for l in face._loops]
    for l in face._loops:
        l.edge._l.remove(l)
    n = len(vs)
    for i, l in enumerate(face._loops):
        a, b = vs[i], vs[(i + 1) % n]
        e = bm.edges.get((a, b)) or bm.edges._make(a, b, edges[i])
        l.vert = a
        l.edge = e
        l._d = d[i]
        e._l.append(l)
    for e in edges:
        if e._bm and not e._l and old in e._v:
            bm.edges.remove(e)


def loop_separate(loop):
    return face_vert_separate(loop.face, loop.vert)


def vert_collapse_edge(vert, edge):
    """Remove a vertex with two edges; one edge stays. Returns it."""
    if len(vert._e) != 2:
        return None
    o = edge.other_vert(vert)
    e2 = next(e for e in vert._e if e is not edge)
    far = e2.other_vert(vert)
    bm = vert._bm
    faces = vert.link_faces
    if any(len(f._loops) <= 3 for f in faces):
        return None
    rings = [(f, [l.vert for l in f._loops if l.vert is not vert], [l._d for l in f._loops if l.vert is not vert]) for f in faces]
    new = bm.edges.get((o, far)) or bm.edges._make(o, far, edge)
    for f, r, d in rings:
        k = (f.select_, f.smooth, f.material_index, f._d)
        bm.faces.remove(f)
        g = bm.faces._make(r)
        g.select_, g.smooth, g.material_index, g._d = k
        for l, x in zip(g._loops, d):
            l._d = x
    bm.verts.remove(vert)
    return new


vert_collapse_faces = lambda vert, edge, fac, join_faces=True: vert_collapse_edge(vert, edge)
vert_dissolve = lambda vert: _dissolve(vert)


def _dissolve(vert):
    from .ops import dissolve_verts

    dissolve_verts(vert._bm, verts=[vert])
    return not vert.is_valid


def vert_splice(vert, target):
    from .ops import weld_verts

    weld_verts(vert._bm, targetmap={vert: target})


def vert_separate(vert, edges):
    """Split a vertex: every group of faces that hangs together without the given edges gets its own."""
    from .ops import _split_at

    return _split_at(vert, set(edges))


def loop_edge_separate(loop):
    pass


def uv_select_check(*a, **k):
    return True
