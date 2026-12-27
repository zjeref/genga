import bpy
from mathutils import Vector
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()
sizes = [0.5, 1.0, 1.5, 0.8]
x = 0
prev = None
for i, s in enumerate(sizes):
    bpy.ops.mesh.primitive_cube_add(size=s)
    o = bpy.context.object
    if prev:
        x += prev / 2 + s / 2 + 0.1
    o.location = (x, 0, s / 2)
    prev = s
bpy.context.view_layer.update()
objs = [o for o in bpy.context.scene.objects if o.type == 'MESH']
lo = [min((o.matrix_world @ Vector(c))[i] for o in objs for c in o.bound_box) for i in range(3)]
hi = [max((o.matrix_world @ Vector(c))[i] for o in objs for c in o.bound_box) for i in range(3)]
print([round(v, 3) for v in lo], [round(v, 3) for v in hi])
mid = Vector([(a + b) / 2 for a, b in zip(lo, hi)])
for o in objs:
    o.location -= Vector((mid.x, mid.y, 0))
bpy.ops.object.select_all(action='SELECT')
bpy.context.scene.cursor.location = (0, 0, 0)
bpy.ops.object.origin_set(type='ORIGIN_CURSOR', center='MEDIAN')
bpy.ops.transform.rotate(value=0.5, orient_axis='Z', orient_type='GLOBAL')
bpy.ops.transform.translate(value=(0, 0, 1))
bpy.ops.transform.resize(value=(2, 2, 2))
