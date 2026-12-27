import bpy
import bmesh
from math import sin, cos

bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()

mesh = bpy.data.meshes.new("Terrain")
obj = bpy.data.objects.new("Terrain", mesh)
bpy.context.collection.objects.link(obj)

bm = bmesh.new()
bmesh.ops.create_grid(bm, x_segments=30, y_segments=30, size=5)
for v in bm.verts:
    v.co.z = 0.5 * sin(v.co.x * 1.3) * cos(v.co.y * 0.9) + 0.1 * sin(5 * v.co.x + 2)
bm.normal_update()
uv = bm.loops.layers.uv.new("UVMap")
for f in bm.faces:
    f.smooth = True
    f.material_index = 1 if f.normal.z < 0.85 else 0
    for l in f.loops:
        l[uv].uv = ((l.vert.co.x + 5) / 10, (l.vert.co.y + 5) / 10)
col = bm.loops.layers.color.new("Height")
for f in bm.faces:
    for l in f.loops:
        h = l.vert.co.z + 0.5
        l[col] = (h, 0.5, 1 - h, 1)
bm.to_mesh(mesh)
bm.free()

grass = bpy.data.materials.new("Grass")
rock = bpy.data.materials.new("Rock")
mesh.materials.append(grass)
mesh.materials.append(rock)
mesh.update()
