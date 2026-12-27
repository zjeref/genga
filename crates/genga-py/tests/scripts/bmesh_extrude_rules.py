# When the old faces go and which way they look: only faces, faces with edges, a closed shape
import bpy
import bmesh
from bmesh.types import BMEdge, BMFace, BMVert


def grid():
    bm = bmesh.new()
    bmesh.ops.create_grid(bm, x_segments=4, y_segments=4, size=2)
    bm.faces.ensure_lookup_table()
    return bm, [bm.faces[i] for i in (5, 6, 9)]


def show(name, bm, r):
    top = [v for v in r["geom"] if isinstance(v, BMVert)]
    bmesh.ops.translate(bm, verts=top, vec=(0, 0, 1))
    bm.normal_update()
    n = [sum(isinstance(x, t) for x in r["geom"]) for t in (BMVert, BMEdge, BMFace)]
    me = bpy.data.meshes.new(name)
    bm.to_mesh(me)
    bpy.context.collection.objects.link(bpy.data.objects.new(f"{name} {n} {len(bm.faces)} {sum(f.select for f in bm.faces)}", me))
    bm.free()


bm, f = grid()
show("Faces", bm, bmesh.ops.extrude_face_region(bm, geom=f))
bm, f = grid()
show("With edges", bm, bmesh.ops.extrude_face_region(bm, geom=f + list({e for x in f for e in x.edges})))
bm, f = grid()
border = [e for e in {e for x in f for e in x.edges} if sum(x in f for x in e.link_faces) == 1]
show("With border", bm, bmesh.ops.extrude_face_region(bm, geom=f + border))
bm, f = grid()
show("Keep", bm, bmesh.ops.extrude_face_region(bm, geom=f + border[:0], use_keep_orig=True, skip_input_flip=True))
bm, f = grid()
show("Flip", bm, bmesh.ops.extrude_face_region(bm, geom=f, use_normal_flip=True))
bm, f = grid()
show("All", bm, bmesh.ops.extrude_face_region(bm, geom=bm.faces[:] + bm.edges[:]))
bm, f = grid()
r = bmesh.ops.extrude_face_region(bm, geom=f)
bmesh.ops.delete(bm, geom=f, context="FACES")
show("Deleted", bm, r)
bm = bmesh.new()
bmesh.ops.create_cube(bm, size=2)
show("Cube", bm, bmesh.ops.extrude_face_region(bm, geom=bm.faces[:]))
