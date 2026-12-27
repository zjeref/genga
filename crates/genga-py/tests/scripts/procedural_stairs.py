import bpy
from math import cos, sin, pi, radians
C = bpy.context
D = bpy.data
for o in C.scene.objects:
    o.select_set(o.type == 'MESH')
bpy.ops.object.delete()
steps = 20
for i in range(steps):
    ang = i * radians(18)
    bpy.ops.mesh.primitive_cube_add()
    s = C.active_object
    s.scale = (0.8, 0.2, 0.05)
    s.location = (1.2 * cos(ang), 1.2 * sin(ang), i * 0.18)
    s.rotation_euler.z = ang
    s.name = 'Step'
bpy.ops.mesh.primitive_cylinder_add(radius=0.2, depth=steps * 0.18, location=(0, 0, steps * 0.09))
pole = C.active_object
pole.name = 'Pole'
for o in D.objects:
    if o.name.startswith('Step'):
        o.select_set(True)
C.view_layer.objects.active = D.objects['Step']
pole.select_set(False)
bpy.ops.object.make_links_data(type='MATERIAL')
bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
print(len([o for o in D.objects if o.name.startswith('Step')]), D.objects['Step.019'].dimensions[:])
