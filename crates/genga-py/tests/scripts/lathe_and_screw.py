import bpy
import math
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()
prof = [(0.0, 0.0), (0.5, 0.0), (0.55, 0.05), (0.1, 0.2), (0.08, 0.8), (0.4, 1.0), (0.5, 1.6)]
me = bpy.data.meshes.new("Glass")
me.from_pydata([(x, 0, z) for x, z in prof], [(i, i + 1) for i in range(len(prof) - 1)], [])
ob = bpy.data.objects.new("Glass", me)
bpy.context.collection.objects.link(ob)
s = ob.modifiers.new("Screw", 'SCREW')
s.steps = 32
s.render_steps = 32
s.use_merge_vertices = True
# manual lathe
n = 24
verts, faces = [], []
for i in range(n):
    a = 2 * math.pi * i / n
    for x, z in prof[1:]:
        verts.append((x * math.cos(a) + 2, x * math.sin(a), z))
m = len(prof) - 1
for i in range(n):
    for j in range(m - 1):
        faces.append((i * m + j, ((i + 1) % n) * m + j, ((i + 1) % n) * m + j + 1, i * m + j + 1))
me2 = bpy.data.meshes.new("Lathe")
me2.from_pydata(verts, [], faces)
me2.update(calc_edges=True)
me2.polygons.foreach_set("use_smooth", [True] * len(me2.polygons))
ob2 = bpy.data.objects.new("Lathe", me2)
bpy.context.collection.objects.link(ob2)
print(len(me.edges), len(me2.edges), len(me2.loops))
