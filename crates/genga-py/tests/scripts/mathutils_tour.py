"""Values of mathutils, kept as custom properties so that they are compared."""
import bpy
from math import radians, pi
from mathutils import Vector, Matrix, Quaternion, Euler, Color, geometry, kdtree, bvhtree

o = bpy.context.object
n = 0
def keep(*vals):
    global n
    for v in vals:
        if isinstance(v, Matrix):
            v = [x for row in v for x in row]
        elif isinstance(v, (Vector, Quaternion, Euler, Color, tuple)):
            v = [float(x) for x in v]
        o[f"v{n:03d}"] = v
        n += 1

a, b = Vector((1, 2, 3)), Vector((-2, 0.5, 4))
keep(a + b, a - b, a * 2, 2 * a, a / 4, -a, a @ b, a.dot(b), a.cross(b), a.length, a.length_squared, a.normalized(), a.angle(b), a.lerp(b, 0.3), a.slerp(b, 0.3), a.project(b), a.reflect(b.normalized()), a.rotation_difference(b), a.to_track_quat('X', 'Z'), a.to_4d(), a.to_2d(), a.xy, a.zyx, a.orthogonal(), (a - b).magnitude, a.copy().freeze())
e = Euler((0.3, -0.7, 1.9), 'XYZ')
m = e.to_matrix()
keep(m, e.to_quaternion(), m.to_euler('ZYX'), m.to_quaternion(), m.inverted(), m.transposed(), m.determinant(), m.to_4x4(), m @ a, a @ m, m.col[1], m.row[2], m.to_scale())
for order in ('XYZ', 'XZY', 'YXZ', 'YZX', 'ZXY', 'ZYX'):
    keep(Euler((0.4, 1.1, -0.6), order).to_matrix(), m.to_euler(order))
t = Matrix.Translation((4, 5, 6)) @ Matrix.Rotation(radians(40), 4, 'Y') @ Matrix.Scale(2, 4) @ Matrix.Diagonal((1, 2, 3, 1))
loc, rot, sca = t.decompose()
keep(t, loc, rot, sca, t.inverted(), t.to_translation(), t.to_3x3().normalized(), Matrix.LocRotScale(loc, rot, sca), t.lerp(Matrix(), 0.25), Matrix.Rotation(1, 3, (1, 1, 0)), Matrix.Shear('XY', 4, (0.2, 0.3)), Matrix.OrthoProjection('XZ', 4), Matrix.Scale(3, 4, (0, 0, 1)), t.adjugated(), t.is_orthogonal, m.is_orthogonal, t.is_negative)
q, r = Quaternion((0.7, 0.1, 0.5, -0.2)).normalized(), Quaternion((0, 0, 1), radians(60))
keep(q @ r, q.slerp(r, 0.4), q.to_matrix(), q.to_euler(), q.axis, q.angle, q.conjugated(), q.inverted(), q.rotation_difference(r), q.dot(r), q @ a, q.to_axis_angle()[1], r.to_exponential_map(), -q, q.to_swing_twist('Z')[1])
f = Euler((0.1, 0.2, 0.3)); f.rotate_axis('Z', 1.0); g = Euler((0, 0, 7)); g.make_compatible(Euler((0, 0, 0.5)))
keep(f, g)
c = Color((0.2, 0.5, 0.9))
keep(c.hsv, c.h, c.s, c.v, c.from_srgb_to_scene_linear(), c.from_scene_linear_to_srgb(), c * 0.5)
c.hsv = (0.1, 0.8, 0.6)
keep(c)
v = Vector((3, 4, 0)); v.normalize(); v.x += 1; v.yz = (7, 8); v *= 2; v.rotate(r); v.resize_2d()
keep(v)
P = [Vector(p) for p in ((0, 0, 0), (2, 0, 0), (2, 2, 0), (0, 2, 0))]
keep(geometry.intersect_ray_tri(P[0], P[1], P[2], (0, 0, -1), (1, 0.5, 5)), geometry.intersect_line_line(P[0], P[2], (0, 2, 1), (2, 0, 1))[0], geometry.intersect_line_line_2d((0, 0), (2, 2), (0, 2), (2, 0)), geometry.distance_point_to_plane((1, 1, 5), P[0], (0, 0, 1)), geometry.closest_point_on_tri((3, 0.5, 1), *P[:3]), geometry.intersect_point_tri((1, 0.5, 0), *P[:3]), geometry.barycentric_transform((1, 0.5, 0), *P[:3], (0, 0, 0), (1, 0, 0), (1, 1, 0)), geometry.area_tri(*P[:3]), geometry.normal(P), geometry.intersect_point_line((1, 5, 0), P[0], P[1])[1], geometry.intersect_line_sphere((0, 0, -5), (0, 0, 5), (0, 0, 0), 1)[0], geometry.convex_hull_2d([(0, 0), (1, 1), (2, 0), (1, 0.2), (1, 3)]), geometry.interpolate_bezier((0, 0, 0), (0, 1, 0), (1, 1, 0), (1, 0, 0), 5)[2], geometry.box_pack_2d([[0, 0, 1, 1], [0, 0, 2, 1]])[0], len(geometry.tessellate_polygon([P])), geometry.volume_tetrahedron(P[0], P[1], P[2], (0, 0, 3)), geometry.intersect_plane_plane((0, 0, 0), (0, 0, 1), (0, 0, 0), (0, 1, 0))[1])
kd = kdtree.KDTree(30)
for i in range(30):
    kd.insert((i % 5, i // 5, (i * 7) % 3), i)
kd.balance()
keep(kd.find((2.2, 3.1, 0.4))[1], kd.find((2.2, 3.1, 0.4))[2], [x[1] for x in kd.find_n((2.2, 3.1, 0.4), 4)], sorted(x[1] for x in kd.find_range((1, 1, 1), 1.2)))
bvh = bvhtree.BVHTree.FromPolygons(P + [Vector((1, 1, 2))], [(0, 1, 4), (1, 2, 4), (2, 3, 4), (3, 0, 4)])
hit = bvh.ray_cast((1.2, 1, 5), (0, 0, -1))
keep(hit[0], hit[1], hit[2], hit[3], bvh.find_nearest((3, 1, 1))[0], bvh.find_nearest((3, 1, 1))[3])
print(n)
