"""bpy_extras.mesh_utils"""

import random

from mathutils.geometry import tessellate_polygon


def ngon_tessellate(from_data, indices, fix_loops=True, debug_print=True):
    v = [from_data.vertices[i].co for i in indices] if hasattr(from_data, "vertices") else [from_data[i] for i in indices]
    return tessellate_polygon([v])


def edge_face_count_dict(mesh):
    d = {tuple(sorted(e.vertices)): 0 for e in mesh.edges}
    for p in mesh.polygons:
        for k in p.edge_keys:
            d[tuple(sorted(k))] += 1
    return d


def edge_face_count(mesh):
    d = edge_face_count_dict(mesh)
    return [d.get(tuple(sorted(e.vertices)), 0) for e in mesh.edges]


def mesh_linked_uv_islands(mesh):
    return mesh_linked_triangles(mesh)


def mesh_linked_triangles(mesh):
    own = list(range(len(mesh.vertices)))

    def root(i):
        while own[i] != i:
            own[i] = own[own[i]]
            i = own[i]
        return i

    for p in mesh.polygons:
        v = list(p.vertices)
        for x in v[1:]:
            own[root(x)] = root(v[0])
    out = {}
    for p in mesh.polygons:
        out.setdefault(root(p.vertices[0]), []).append(p.index)
    return list(out.values())


def triangle_random_points(num_points, loop_triangles):
    out = []
    for t in loop_triangles:
        a, b, c = (t.id_data.vertices[i].co for i in t.vertices) if hasattr(t, "id_data") else t
        for _ in range(num_points):
            u, v = random.random(), random.random()
            if u + v > 1:
                u, v = 1 - u, 1 - v
            out.append(a + (b - a) * u + (c - a) * v)
    return out
