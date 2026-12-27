"""Small geometry helpers with the names and results of Blender's `mathutils.geometry`."""

from math import atan2, inf, pi, sqrt

from . import Matrix, Quaternion, Vector

_EPS = 1e-9


def _v3(*a):
    return [Vector(v).to_3d() for v in a]


def normal(*verts):
    """Normal of a triangle, quad or polygon (three or more vectors, or one list of them)."""
    if len(verts) == 1:
        verts = verts[0]
    v = _v3(*verts)
    if len(v) < 3:
        raise ValueError("geometry.normal(): needs 3 or more vectors")
    n = Vector((0.0, 0.0, 0.0))
    for a, b in zip(v, v[1:] + v[:1]):
        n += a.cross(b)
    return n.normalized()


def area_tri(v1, v2, v3):
    a, b, c = _v3(v1, v2, v3)
    return (b - a).cross(c - a).length * 0.5


def volume_tetrahedron(v1, v2, v3, v4):
    a, b, c, d = _v3(v1, v2, v3, v4)
    return abs((a - d).dot((b - d).cross(c - d))) / 6.0


def distance_point_to_plane(pt, plane_co, plane_no):
    p, c, n = _v3(pt, plane_co, plane_no)
    return (p - c).dot(n.normalized())


def intersect_ray_tri(v1, v2, v3, ray, orig, clip=True):
    a, b, c, d, o = _v3(v1, v2, v3, ray, orig)
    d = d.normalized()
    e1, e2 = b - a, c - a
    p = d.cross(e2)
    det = e1.dot(p)
    if abs(det) < _EPS:
        return None
    t = o - a
    u = t.dot(p) / det
    q = t.cross(e1)
    v = d.dot(q) / det
    if clip and (u < 0.0 or v < 0.0 or u + v > 1.0):
        return None
    return o + d * (e2.dot(q) / det)


def intersect_line_plane(line_a, line_b, plane_co, plane_no, no_flip=False):
    a, b, c, n = _v3(line_a, line_b, plane_co, plane_no)
    u = b - a
    d = n.dot(u)
    if abs(d) < _EPS:
        return None
    return a + u * (-n.dot(a - c) / d)


def intersect_plane_plane(plane_a_co, plane_a_no, plane_b_co, plane_b_no):
    ca, na, cb, nb = _v3(plane_a_co, plane_a_no, plane_b_co, plane_b_no)
    u = na.cross(nb)
    d = u.length_squared
    if d < _EPS:
        return None, None
    return (nb.cross(u) * na.dot(ca) + u.cross(na) * nb.dot(cb)) / d, u.normalized()


def intersect_line_line(v1, v2, v3, v4):
    """The two points where the lines are nearest to each other, or None when parallel."""
    p1, p2, p3, p4 = _v3(v1, v2, v3, v4)
    a, b, w = p2 - p1, p4 - p3, p1 - p3
    aa, bb, ab = a.dot(a), b.dot(b), a.dot(b)
    d = aa * bb - ab * ab
    if aa < _EPS or bb < _EPS or d < _EPS * aa * bb:
        return None
    s = (ab * b.dot(w) - bb * a.dot(w)) / d
    t = (aa * b.dot(w) - ab * a.dot(w)) / d
    return p1 + a * s, p3 + b * t


def intersect_line_line_2d(a1, a2, b1, b2):
    a1, a2, b1, b2 = [Vector(v).to_2d() for v in (a1, a2, b1, b2)]
    r, s = a2 - a1, b2 - b1
    d = r.cross(s)
    if abs(d) < _EPS:
        return None
    t, u = (b1 - a1).cross(s) / d, (b1 - a1).cross(r) / d
    return a1 + r * t if -1e-7 <= t <= 1 + 1e-7 and -1e-7 <= u <= 1 + 1e-7 else None


def intersect_line_sphere(line_a, line_b, sphere_co, sphere_radius, clip=True):
    a, b, c = _v3(line_a, line_b, sphere_co)
    return _sphere(a, b, c, sphere_radius, clip)


def intersect_line_sphere_2d(line_a, line_b, sphere_co, sphere_radius, clip=True):
    a, b, c = [Vector(v).to_2d() for v in (line_a, line_b, sphere_co)]
    return _sphere(a, b, c, sphere_radius, clip)


def _sphere(a, b, c, r, clip):
    d = b - a
    k = d.dot(d)
    if k < _EPS:
        return None, None
    h = d.dot(a - c)
    q = h * h - k * ((a - c).dot(a - c) - r * r)
    if q < 0.0:
        return None, None
    t = [(-h + sqrt(q)) / k, (-h - sqrt(q)) / k]
    p = [None if clip and not 0.0 <= x <= 1.0 else a + d * x for x in t]
    return (p[0], None if q == 0.0 else p[1])


def intersect_point_line(pt, line_p1, line_p2):
    """(nearest point on the line, how far along: 0 at p1, 1 at p2)"""
    n = len(pt)
    p, a, b = [Vector(v).resized(max(n, 2)) for v in (pt, line_p1, line_p2)]
    d = b - a
    k = d.length_squared
    t = (p - a).dot(d) / k if k else 0.0
    return a + d * t, t


def closest_point_on_tri(pt, tri_p1, tri_p2, tri_p3):
    p, a, b, c = _v3(pt, tri_p1, tri_p2, tri_p3)
    n = (b - a).cross(c - a)
    if n.length_squared > _EPS**2:
        q = p - n * ((p - a).dot(n) / n.length_squared)
        if all((y - x).cross(q - x).dot(n) >= 0.0 for x, y in ((a, b), (b, c), (c, a))):
            return q
    best = None
    for x, y in ((a, b), (b, c), (c, a)):
        d = y - x
        k = d.length_squared
        q = x + d * (min(1.0, max(0.0, (p - x).dot(d) / k)) if k else 0.0)
        if best is None or (q - p).length_squared < (best - p).length_squared:
            best = q
    return best


def intersect_point_tri(pt, tri_p1, tri_p2, tri_p3):
    p, a, b, c = _v3(pt, tri_p1, tri_p2, tri_p3)
    n = (b - a).cross(c - a)
    if n.length_squared < _EPS**2:
        return None
    q = p - n * ((p - a).dot(n) / n.length_squared)
    return q if all((y - x).cross(q - x).dot(n) >= -1e-9 for x, y in ((a, b), (b, c), (c, a))) else None


def _side(a, b, p):
    return (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])


def intersect_point_tri_2d(pt, tri_p1, tri_p2, tri_p3):
    s = [_side(tri_p1, tri_p2, pt), _side(tri_p2, tri_p3, pt), _side(tri_p3, tri_p1, pt)]
    return 1 if all(x >= 0 for x in s) else -1 if all(x <= 0 for x in s) else 0


def intersect_point_quad_2d(pt, quad_p1, quad_p2, quad_p3, quad_p4):
    q = (quad_p1, quad_p2, quad_p3, quad_p4)
    s = [_side(q[i], q[(i + 1) % 4], pt) for i in range(4)]
    return 1 if all(x >= 0 for x in s) else -1 if all(x <= 0 for x in s) else 0


def intersect_tri_tri_2d(a1, a2, a3, b1, b2, b3):
    A, B = (a1, a2, a3), (b1, b2, b3)
    if any(intersect_point_tri_2d(p, *B) for p in A) or any(intersect_point_tri_2d(p, *A) for p in B):
        return True
    return any(intersect_line_line_2d(A[i], A[(i + 1) % 3], B[k], B[(k + 1) % 3]) is not None for i in range(3) for k in range(3))


def intersect_sphere_sphere_2d(p_a, radius_a, p_b, radius_b):
    a, b = Vector(p_a).to_2d(), Vector(p_b).to_2d()
    d = b - a
    k = d.length
    if k < _EPS or k > radius_a + radius_b or k < abs(radius_a - radius_b):
        return None, None
    x = (radius_a**2 - radius_b**2 + k * k) / (2 * k)
    h = sqrt(max(0.0, radius_a**2 - x * x))
    m, u = a + d * (x / k), d / k
    return m + Vector((u.y, -u.x)) * h, m - Vector((u.y, -u.x)) * h


def interpolate_bezier(knot1, handle1, handle2, knot2, resolution):
    p = [Vector(v) for v in (knot1, handle1, handle2, knot2)]
    if resolution <= 1:
        raise ValueError("geometry.interpolate_bezier(): resolution must be 2 or over")
    out = []
    for i in range(resolution):
        t = i / (resolution - 1)
        s = 1.0 - t
        out.append(p[0] * (s * s * s) + p[1] * (3 * s * s * t) + p[2] * (3 * s * t * t) + p[3] * (t * t * t))
    return out


def barycentric_transform(point, tri_a1, tri_a2, tri_a3, tri_b1, tri_b2, tri_b3):
    p, a1, a2, a3, b1, b2, b3 = _v3(point, tri_a1, tri_a2, tri_a3, tri_b1, tri_b2, tri_b3)
    e, f = a2 - a1, a3 - a1
    n = e.cross(f)
    k = n.length_squared
    if k < _EPS**2:
        return b1.copy()
    d = p - a1
    u, v = d.cross(f).dot(n) / k, e.cross(d).dot(n) / k
    nb = (b2 - b1).cross(b3 - b1)
    h = d.dot(n) / sqrt(k)
    up = nb.normalized() * (h * sqrt(nb.length / sqrt(k))) if nb.length_squared else nb
    return b1 + (b2 - b1) * u + (b3 - b1) * v + up


def points_in_planes(planes, epsilon_coplanar=1e-4, epsilon_isect=1e-6):
    out, used = [], set()
    ps = [tuple(p) for p in planes]
    for i in range(len(ps)):
        for j in range(i):
            for k in range(j):
                m = Matrix((ps[i][:3], ps[j][:3], ps[k][:3]))
                if abs(m.determinant()) < epsilon_coplanar:
                    continue
                x = m.inverted() @ Vector((-ps[i][3], -ps[j][3], -ps[k][3]))
                if all(Vector(q[:3]).dot(x) + q[3] <= epsilon_isect for q in ps):
                    out.append(x)
                    used.update((i, j, k))
    return out, sorted(used)


def convex_hull_2d(points):
    """Indices of the hull, counter-clockwise."""
    p = [tuple(q)[:2] for q in points]
    order = sorted(range(len(p)), key=lambda i: p[i])
    if len(order) < 3:
        return order

    def half(ids):
        h = []
        for i in ids:
            while len(h) > 1 and _side(p[h[-2]], p[h[-1]], p[i]) <= 0:
                h.pop()
            h.append(i)
        return h

    lower, upper = half(order), half(order[::-1])
    return lower[:-1] + upper[:-1]


def box_fit_2d(points):
    """The turn (radians) that makes the bounding box smallest."""
    h = [Vector(points[i]).to_2d() for i in convex_hull_2d(points)]
    best = (inf, 0.0)
    for a, b in zip(h, h[1:] + h[:1]):
        t = -atan2(b.y - a.y, b.x - a.x)
        m = Matrix.Rotation(t, 2)
        q = [m @ v for v in h]
        w = max(v.x for v in q) - min(v.x for v in q)
        k = max(v.y for v in q) - min(v.y for v in q)
        best = min(best, (w * k, t))
    return best[1]


def box_pack_2d(boxes):
    """Place [x, y, w, h, ...] boxes without overlap (shelves, highest first); returns the total size."""
    if not boxes:
        return 0.0, 0.0
    side = max(sqrt(sum(b[2] * b[3] for b in boxes)) * 1.05, max(b[2] for b in boxes))
    x = y = shelf = wide = 0.0
    for b in sorted(boxes, key=lambda b: -b[3]):
        if x + b[2] > side + 1e-9:
            x, y, shelf = 0.0, y + shelf, 0.0
        b[0], b[1] = x, y
        x += b[2]
        shelf = max(shelf, b[3])
        wide = max(wide, x)
    return wide, y + shelf


def tessellate_polygon(polylines):
    """Triangles (index triples over all lines in a row) of a polygon with holes."""
    lines = [[Vector(v).to_3d() for v in line] for line in polylines if len(line) > 2]
    if not lines:
        return []
    n = max((normal(line) * 1.0 for line in lines), key=lambda v: v.length)
    q = n.rotation_difference(Vector((0, 0, 1))) if n.length else Quaternion()
    pts, rings, base = [], [], 0
    for line in polylines:
        flat = [q @ Vector(v).to_3d() for v in line]
        pts += [(v.x, v.y) for v in flat]
        if len(line) > 2:
            rings.append(list(range(base, base + len(line))))
        base += len(line)
    area = lambda r: sum(pts[a][0] * pts[b][1] - pts[b][0] * pts[a][1] for a, b in zip(r, r[1:] + r[:1]))
    rings.sort(key=lambda r: -abs(area(r)))
    outer = rings[0] if area(rings[0]) > 0 else rings[0][::-1]
    # holes: join each to the outline with a bridge
    for h in rings[1:]:
        h = h if area(h) < 0 else h[::-1]
        i, k = min(((i, k) for i in range(len(outer)) for k in range(len(h))), key=lambda t: (pts[outer[t[0]]][0] - pts[h[t[1]]][0]) ** 2 + (pts[outer[t[0]]][1] - pts[h[t[1]]][1]) ** 2)
        outer = outer[: i + 1] + h[k:] + h[: k + 1] + outer[i:]
    out, ring = [], outer
    while len(ring) > 3:
        m = len(ring)
        ear = 0
        for i in range(m):
            a, b, c = ring[i - 1], ring[i], ring[(i + 1) % m]
            if _side(pts[a], pts[b], pts[c]) <= 1e-12:
                continue
            tri = (pts[a], pts[b], pts[c])
            if not any(pts[p] not in tri and _side(tri[0], tri[1], pts[p]) >= 0 and _side(tri[1], tri[2], pts[p]) >= 0 and _side(tri[2], tri[0], pts[p]) >= 0 for p in ring):
                ear = i
                break
        out.append((ring[ear - 1], ring[ear], ring[(ear + 1) % m]))
        ring = ring[:ear] + ring[ear + 1 :]
    out.append(tuple(ring))
    return out


def delaunay_2d_cdt(vert_coords, edges, faces, output_type, epsilon, need_ids=True):
    """Delaunay triangulation of points; edges and faces are only used to cut away the outside
    (output_type 1 and 2)."""
    p = [Vector(v).to_2d() for v in vert_coords]
    n = len(p)
    if n < 3:
        return p, [], [], [[i] for i in range(n)], [], []
    lo = Vector((min(v.x for v in p), min(v.y for v in p)))
    hi = Vector((max(v.x for v in p), max(v.y for v in p)))
    r = max((hi - lo).length, 1e-6) * 20
    mid = (lo + hi) * 0.5
    q = [(v.x, v.y) for v in p] + [(mid.x - r, mid.y - r), (mid.x + r, mid.y - r), (mid.x, mid.y + r)]

    def circle(t):
        (ax, ay), (bx, by), (cx, cy) = (q[i] for i in t)
        d = 2 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by)) or 1e-30
        x = ((ax**2 + ay**2) * (by - cy) + (bx**2 + by**2) * (cy - ay) + (cx**2 + cy**2) * (ay - by)) / d
        y = ((ax**2 + ay**2) * (cx - bx) + (bx**2 + by**2) * (ax - cx) + (cx**2 + cy**2) * (bx - ax)) / d
        return x, y, (ax - x) ** 2 + (ay - y) ** 2

    tris = {(n, n + 1, n + 2): circle((n, n + 1, n + 2))}
    for i in range(n):
        x, y = q[i]
        bad = [t for t, (cx, cy, r2) in tris.items() if (x - cx) ** 2 + (y - cy) ** 2 < r2]
        rim = set()
        for t in bad:
            del tris[t]
            for e in ((t[0], t[1]), (t[1], t[2]), (t[2], t[0])):
                if (e[1], e[0]) in rim:
                    rim.remove((e[1], e[0]))
                else:
                    rim.add(e)
        for a, b in rim:
            tris[(a, b, i)] = circle((a, b, i))
    out = [t for t in tris if max(t) < n]
    loops = [list(f) for f in faces]
    if output_type in (1, 2, 3, 4, 5) and loops:
        def inside(x, y):
            hit = False
            for f in loops:
                for a, b in zip(f, f[1:] + f[:1]):
                    (ax, ay), (bx, by) = q[a], q[b]
                    if (ay > y) != (by > y) and x < (bx - ax) * (y - ay) / (by - ay) + ax:
                        hit = not hit
            return hit

        out = [t for t in out if inside(sum(q[i][0] for i in t) / 3, sum(q[i][1] for i in t) / 3)]
    es = sorted({tuple(sorted(e)) for t in out for e in ((t[0], t[1]), (t[1], t[2]), (t[2], t[0]))})
    return p, es, [list(t) for t in out], [[i] for i in range(n)], [[] for _ in es], [[] for _ in out]
