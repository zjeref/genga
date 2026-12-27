"""KDTree: nearest points."""

from heapq import heappush, heapreplace


class KDTree:
    def __init__(self, size):
        self._pts = []
        self._root = None
        self._ready = False

    def insert(self, co, index):
        c = co._v if hasattr(co, "_v") else [float(x) for x in co]
        self._pts.append((c[0], c[1], c[2] if len(c) > 2 else 0.0, index))
        self._ready = False

    def balance(self):
        """Nodes are (point, axis, left, right); leaves are plain lists."""

        def build(p, axis):
            if len(p) <= 8:
                return p
            p.sort(key=lambda q: q[axis])
            m = len(p) // 2
            n = (axis + 1) % 3
            return (p[m], axis, build(p[:m], n), build(p[m + 1 :], n))

        self._root = build(self._pts[:], 0)
        self._ready = True

    def _walk(self, co, visit, reach):
        """Call visit(d2, point) for points that may be nearer than reach() (squared distance)."""
        if not self._ready:
            raise RuntimeError("KDTree: call balance() after the last insert()")
        x, y, z = co

        def go(n):
            if type(n) is list:
                for p in n:
                    visit((p[0] - x) ** 2 + (p[1] - y) ** 2 + (p[2] - z) ** 2, p)
                return
            p, axis, a, b = n
            d = (x, y, z)[axis] - p[axis]
            go(a if d <= 0 else b)
            visit((p[0] - x) ** 2 + (p[1] - y) ** 2 + (p[2] - z) ** 2, p)
            if d * d <= reach():
                go(b if d <= 0 else a)

        go(self._root)

    def find(self, co, filter=None):
        best = [float("inf"), None]

        def visit(d, p):
            if d < best[0] and (filter is None or filter(p[3])):
                best[0], best[1] = d, p

        self._walk(co, visit, lambda: best[0])
        return _hit(*best)

    def find_n(self, co, n):
        h = []

        def visit(d, p):
            if len(h) < n:
                heappush(h, (-d, -p[3], p))
            elif n and -h[0][0] > d:
                heapreplace(h, (-d, -p[3], p))

        self._walk(co, visit, lambda: -h[0][0] if len(h) >= n else float("inf"))
        return [_hit(-d, p) for d, _, p in sorted(h, reverse=True)]

    def find_range(self, co, radius):
        r2 = radius * radius
        out = []
        self._walk(co, lambda d, p: out.append((d, p[3], p)) if d <= r2 else None, lambda: r2)
        out.sort()
        return [_hit(d, p) for d, _, p in out]


def _hit(d, p):
    from . import Vector

    return (None, None, None) if p is None else (Vector(p[:3]), p[3], d**0.5)
