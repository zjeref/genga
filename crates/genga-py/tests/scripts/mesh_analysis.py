import bpy, bmesh
from mathutils import Vector
from mathutils.geometry import intersect_line_plane, area_tri, normal, intersect_point_line
bpy.ops.mesh.primitive_ico_sphere_add(subdivisions=3, radius=1.5)
o = bpy.context.object
me = o.data
me.calc_loop_triangles()
area = sum(t.area for t in me.loop_triangles)
bm = bmesh.new(); bm.from_mesh(me)
print(round(area, 4), round(bm.calc_volume(), 4), sum(1 for e in bm.edges if e.is_manifold), max(len(v.link_edges) for v in bm.verts))
print(round(max(e.calc_length() for e in bm.edges), 4), round(min(f.calc_area() for f in bm.faces), 5), round(sum(e.calc_face_angle() for e in bm.edges), 3))
bm.verts.ensure_lookup_table()
v = bm.verts[0]
print(len(v.link_faces), len(v.link_loops), [round(x, 4) for x in v.normal], round(v.calc_shell_factor(), 4))
bm.free()
print([round(x, 4) for x in intersect_line_plane(Vector((0, 0, 5)), Vector((0, 1, -5)), Vector((0, 0, 1)), Vector((0, 0, 1)))], round(area_tri((0, 0, 0), (1, 0, 0), (0, 1, 0)), 4), intersect_point_line(Vector((1, 1, 0)), Vector((0, 0, 0)), Vector((2, 0, 0)))[1])
print([round(x, 3) for x in o.bound_box[6]], o.dimensions[:], len(me.loop_triangles))
