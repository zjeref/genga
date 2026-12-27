# Every way a quad or triangle is cut, side by side
import bpy
import bmesh

names = []


def show(name, bm):
    me = bpy.data.meshes.new(name)
    bm.to_mesh(me)
    bm.free()
    ob = bpy.data.objects.new(name, me)
    ob.location = (len(names) % 8 * 15, len(names) // 8 * 15, 0)
    bpy.context.collection.objects.link(ob)
    names.append(name)


def polygon(points):
    bm = bmesh.new()
    f = bm.faces.new([bm.verts.new(p) for p in points])
    return bm, [l.edge for l in f.loops]


QUAD = (0, 0, 0), (12, 0, 0), (12, 12, 0), (0, 12, 0)
TRI = (0, 0, 0), (12, 0, 0), (0, 12, 0)
for cuts in (1, 2, 3):
    for how in ("STRAIGHT_CUT", "INNER_VERT", "PATH", "FAN"):
        bm, e = polygon(QUAD)
        r = bmesh.ops.subdivide_edges(bm, edges=e[:2], cuts=cuts, quad_corner_type=how)
        show(f"{how} {cuts}", bm)
    for n in (1, 2, 3, 4):
        for grid in (False, True):
            bm, e = polygon(QUAD)
            r = bmesh.ops.subdivide_edges(bm, edges=e[:n], cuts=cuts, use_single_edge=True, use_grid_fill=grid)
            assert all(x.is_valid for x in r["geom"])
            show(f"Quad {n} {cuts} {grid} {len(r['geom'])} {len(r['geom_inner'])} {len(r['geom_split'])}", bm)
            if n < 4:
                bm, e = polygon(TRI)
                r = bmesh.ops.subdivide_edges(bm, edges=e[:n], cuts=cuts, use_single_edge=True, use_grid_fill=grid)
                show(f"Tri {n} {cuts} {grid} {len(r['geom'])} {len(r['geom_inner'])} {len(r['geom_split'])}", bm)
print(len(names))
