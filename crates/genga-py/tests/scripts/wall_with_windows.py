# differs: \.objects\.Wall\.mesh\.normal touching boxes share edges with four faces; which side is outside is not defined
import bpy
import bmesh
from mathutils import Vector

bpy.ops.object.select_all(action="SELECT")
bpy.ops.object.delete()

def add_box(bm, center, size):
    cx, cy, cz = center
    sx, sy, sz = (s / 2 for s in size)
    vs = [bm.verts.new((cx + x * sx, cy + y * sy, cz + z * sz)) for x in (-1, 1) for y in (-1, 1) for z in (-1, 1)]
    for idx in ((0, 1, 3, 2), (4, 6, 7, 5), (0, 4, 5, 1), (2, 3, 7, 6), (0, 2, 6, 4), (1, 5, 7, 3)):
        bm.faces.new([vs[i] for i in idx])

bm = bmesh.new()
for floor in range(3):
    for col in range(5):
        for part in ((0, 0, 0.25, 1.0, 0.2, 0.5), (0, 0, 1.75, 1.0, 0.2, 0.5), (-0.4, 0, 1.0, 0.2, 0.2, 1.0), (0.4, 0, 1.0, 0.2, 0.2, 1.0)):
            x, y, z, sx, sy, sz = part
            add_box(bm, (col + x, y, floor * 2 + z), (sx, sy, sz))
bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-4)
bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
mesh = bpy.data.meshes.new("Wall")
bm.to_mesh(mesh)
bm.free()
wall = bpy.data.objects.new("Wall", mesh)
bpy.context.scene.collection.objects.link(wall)
glass = bpy.data.materials.new("Glass")
glass.use_nodes = True
glass.node_tree.nodes["Principled BSDF"].inputs["Alpha"].default_value = 0.3
for floor in range(3):
    for col in range(5):
        bpy.ops.mesh.primitive_plane_add(size=1, location=(col, 0, floor * 2 + 1), rotation=(1.5708, 0, 0))
        w = bpy.context.active_object
        w.scale = (0.6, 1, 1)
        w.name = f"Window_{floor}_{col}"
        w.data.materials.append(glass)
