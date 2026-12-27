"""Numbers and neighbours of bmesh elements, kept as custom properties."""
import bpy, bmesh
from mathutils import Vector, Matrix
o = bpy.context.object
n = 0
def keep(*vals):
    global n
    for v in vals:
        o[f"v{n:03d}"] = [float(x) for x in v] if isinstance(v, (Vector, tuple)) else v
        n += 1
bm = bmesh.new()
bmesh.ops.create_cone(bm, cap_ends=True, cap_tris=False, segments=6, radius1=1, radius2=0.5, depth=2)
bm.normal_update()
bm.verts.ensure_lookup_table(); bm.edges.ensure_lookup_table(); bm.faces.ensure_lookup_table()
keep(len(bm.verts), len(bm.edges), len(bm.faces), bm.calc_volume(), len(bm.calc_loop_triangles()))
top = max(bm.faces, key=lambda f: f.calc_center_median().z)
side = min(bm.faces, key=lambda f: (round(f.normal.z, 3) != round(max(g.normal.z for g in bm.faces if len(g.verts) == 4), 3), f.calc_center_median().x))
keep(top.calc_area(), top.calc_perimeter(), top.normal, side.calc_area(), side.calc_center_median(), side.calc_center_bounds(), side.calc_center_median_weighted(), side.calc_tangent_edge_pair().length, len(top.edges), len(top.loops))
e = top.edges[0]
keep(e.calc_length(), e.calc_face_angle(), e.calc_face_angle_signed(), len(e.link_faces), len(e.link_loops), e.is_manifold, e.is_boundary, e.is_convex, e.is_contiguous, e.is_wire)
v = e.verts[0]
keep(v.normal.z, len(v.link_edges), len(v.link_faces), v.calc_shell_factor(), v.is_manifold, v.is_boundary, e.other_vert(v) in e.verts)
l = top.loops[0]
keep(l.calc_angle(), l.calc_normal(), l.link_loop_next.vert.co.length, l.link_loop_prev.link_loop_next == l, l.link_loop_radial_next.face == top, l.is_convex, l.edge in top.edges)
u = bm.loops.layers.uv.new("UV")
w = bm.verts.layers.float.new("weight")
for f in bm.faces:
    for x in f.loops:
        x[u].uv = x.vert.co.xy
for x in bm.verts:
    x[w] = x.co.z
r = bmesh.ops.inset_region(bm, faces=[top], thickness=0.1, depth=0.05, use_even_offset=True)
keep(len(r["faces"]), top.calc_area(), top.calc_center_median())
r = bmesh.ops.extrude_discrete_faces(bm, faces=[top])
bmesh.ops.translate(bm, verts=r["faces"][0].verts, vec=(0, 0, 0.5))
bmesh.ops.scale(bm, verts=r["faces"][0].verts, vec=(0.5, 0.5, 1), space=Matrix.Translation((0, 0, -1)))
bmesh.ops.rotate(bm, verts=r["faces"][0].verts, cent=(0, 0, 0), matrix=Matrix.Rotation(0.3, 3, 'Z'))
bm.normal_update()
keep(len(bm.verts), len(bm.faces), bm.calc_volume())
low = min(bm.edges, key=lambda e: tuple(round(x, 3) for x in e.verts[0].co + e.verts[1].co))
start = min(low.verts, key=lambda v: tuple(round(x, 3) for x in v.co))
new, v2 = bmesh.utils.edge_split(low, start, 0.25)
keep(new.calc_length(), v2.co, len(bm.verts))
low = max(bm.faces, key=lambda f: len(f.verts))
ends = [max(low.verts, key=lambda v: v.co.x), min(low.verts, key=lambda v: v.co.x)]
f, l2 = bmesh.utils.face_split(low, *ends)
keep(len(f.verts) + len(low.verts), f.calc_area() + low.calc_area(), len(bm.faces))
bmesh.ops.triangulate(bm, faces=bm.faces[:])
bm.to_mesh(o.data)
bm.free()
keep(len(o.data.polygons), [round(min(p.area for p in o.data.polygons), 4)], o.data.uv_layers.keys())
keep(sum(d.value for d in o.data.attributes["weight"].data))
