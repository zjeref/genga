import bpy, bmesh
from mathutils import Matrix, Vector
import math

def to_object(bm, name):
    me = bpy.data.meshes.new(name + "Mesh")
    bm.to_mesh(me)
    bm.free()
    ob = bpy.data.objects.new(name, me)
    bpy.context.collection.objects.link(ob)
    return ob

bm = bmesh.new()
bmesh.ops.create_cube(bm, size=2.0)
bm.faces.ensure_lookup_table()
top = max(bm.faces, key=lambda f: f.calc_center_median().z)
r = bmesh.ops.inset_region(bm, faces=[top], thickness=0.3, depth=0.0)
r = bmesh.ops.extrude_discrete_faces(bm, faces=[top])
bmesh.ops.translate(bm, verts=r['faces'][0].verts, vec=Vector((0, 0, 0.8)))
bmesh.ops.scale(bm, verts=r['faces'][0].verts, vec=(0.5, 0.5, 1), space=Matrix.Translation((0, 0, 0)))
a = to_object(bm, "Block")

bm = bmesh.new()
bmesh.ops.create_uvsphere(bm, u_segments=16, v_segments=8, radius=1)
bmesh.ops.bisect_plane(bm, geom=bm.verts[:] + bm.edges[:] + bm.faces[:], plane_co=(0, 0, 0.2), plane_no=(0, 0, 1), clear_outer=True)
edges = [e for e in bm.edges if e.is_boundary]
bmesh.ops.holes_fill(bm, edges=edges)
b = to_object(bm, "Bowl")
b.location.x = 3

bm = bmesh.new()
bmesh.ops.create_cone(bm, cap_ends=True, cap_tris=False, segments=12, radius1=1, radius2=0.5, depth=2)
bmesh.ops.rotate(bm, cent=(0, 0, 0), matrix=Matrix.Rotation(math.radians(90), 3, 'X'), verts=bm.verts)
bmesh.ops.triangulate(bm, faces=[f for f in bm.faces if len(f.verts) > 4])
c = to_object(bm, "Cone")
c.location.x = 6

bm = bmesh.new()
prev = None
profile = [bm.verts.new((0.2 + 0.3 * math.sin(i), 0, i * 0.3)) for i in range(8)]
es = [bm.edges.new((profile[i], profile[i + 1])) for i in range(7)]
bmesh.ops.spin(bm, geom=profile + es, cent=(0, 0, 0), axis=(0, 0, 1), dvec=(0, 0, 0), angle=2 * math.pi, steps=16)
bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=0.0001)
bmesh.ops.recalc_face_normals(bm, faces=bm.faces[:])
d = to_object(bm, "Vase")
d.location.x = 9

bm = bmesh.new()
bmesh.ops.create_icosphere(bm, subdivisions=2, radius=1)
bmesh.ops.subdivide_edges(bm, edges=[e for e in bm.edges if e.verts[0].co.z > 0.8 and e.verts[1].co.z > 0.8], cuts=1, use_grid_fill=True)
bmesh.ops.delete(bm, geom=[v for v in bm.verts if v.co.z < -0.7], context='VERTS')
e = to_object(bm, "Rock")
e.location.x = 12
for o in (a, b, c, d, e):
    print(o.name, len(o.data.vertices), len(o.data.edges), len(o.data.polygons))
