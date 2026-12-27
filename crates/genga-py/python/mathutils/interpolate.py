"""poly_3d_calc: weights of a point inside a polygon (mean value coordinates)."""

from math import atan2


def poly_3d_calc(veclist, pt):
    from . import Vector

    p = Vector(pt)
    d = [Vector(v) - p for v in veclist]
    n = len(d)
    for i, x in enumerate(d):
        if x.length < 1e-9:
            return [1.0 if k == i else 0.0 for k in range(n)]
    half = []
    for i in range(n):
        a, b = d[i], d[(i + 1) % n]
        t = atan2(a.cross(b).length, a.dot(b)) * 0.5
        s, c = a.cross(b).length, a.dot(b)
        half.append((a.length * b.length - c) / s if s > 1e-12 else (0.0 if t < 1.0 else 1e12))
    w = [(half[i - 1] + half[i]) / d[i].length for i in range(n)]
    total = sum(w) or 1.0
    return [x / total for x in w]
