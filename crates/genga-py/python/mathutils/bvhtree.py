"""BVHTree: rays and nearest points on polygons. The tree itself is native."""

import _genga


class BVHTree:
    def __init__(self, size=0):
        self._id = None

    def __del__(self):
        if getattr(self, "_id", None) is not None:
            try:
                _genga.bvh_free(self._id)
            except Exception:
                pass

    @classmethod
    def FromPolygons(cls, vertices, polygons, *, all_triangles=False, epsilon=0.0):
        t = cls()
        t._id = _genga.bvh_new(vertices, polygons)
        return t

    @classmethod
    def FromObject(cls, object, depsgraph=None, *, deform=True, render=False, cage=False, epsilon=0.0):
        t = cls()
        t._id = _genga.bvh_object(object.name)
        return t

    @classmethod
    def FromBMesh(cls, bmesh, *, epsilon=0.0):
        bmesh.verts.index_update()
        return cls.FromPolygons([v.co for v in bmesh.verts], [[v.index for v in f.verts] for f in bmesh.faces])

    def _out(self, r):
        from . import Vector

        return (None, None, None, None) if r is None else (Vector(r[0]), Vector(r[1]), r[2], r[3])

    def ray_cast(self, origin, direction, distance=1.84467e19):
        return self._out(_genga.bvh_ray(self._id, tuple(origin), tuple(direction), distance))

    def find_nearest(self, origin, distance=1.84467e19):
        return self._out(_genga.bvh_near(self._id, tuple(origin), distance))

    def find_nearest_range(self, origin, distance=1.84467e19):
        return [self._out(r) for r in _genga.bvh_range(self._id, tuple(origin), distance)]

    def overlap(self, other_tree):
        return [tuple(p) for p in _genga.bvh_overlap(self._id, other_tree._id)]
