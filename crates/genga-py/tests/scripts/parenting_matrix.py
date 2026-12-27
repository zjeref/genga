# differs: Suzanne\.mesh Genga has a monkey of its own
import bpy
from mathutils import Matrix, Vector, Euler, Quaternion
import math

bpy.ops.object.select_all(action='DESELECT')
cube = bpy.data.objects['Cube']
cube.location = (1, 2, 3)
cube.rotation_euler = Euler((0.3, -0.2, 0.9), 'XYZ')
cube.scale = (1, 2, 0.5)
bpy.ops.object.empty_add(location=(4, 0, 1), rotation=(0, 0, 0.7))
parent = bpy.context.object
bpy.context.view_layer.update()
# keep transform parenting by hand
cube.parent = parent
cube.matrix_parent_inverse = parent.matrix_world.inverted()

bpy.ops.mesh.primitive_monkey_add(size=1, location=(-3, 0, 0))
m = bpy.context.object
m.matrix_world = Matrix.LocRotScale(Vector((-3, 1, 2)), Quaternion((0, 0, 1), math.radians(30)), Vector((2, 2, 2)))
m.rotation_mode = 'QUATERNION'
m.rotation_quaternion = Quaternion((1, 0, 0), math.radians(45)) @ m.rotation_quaternion

a = bpy.data.objects.new("A", None)
b = bpy.data.objects.new("B", None)
for o in (a, b):
    bpy.context.collection.objects.link(o)
a.location = (0, 0, 5)
a.rotation_euler.z = math.pi / 3
b.parent = a
b.location = (1, 0, 0)
bpy.context.view_layer.update()
print(b.matrix_world.translation)
bpy.ops.object.select_all(action='DESELECT')
b.select_set(True)
bpy.context.view_layer.objects.active = b
bpy.ops.object.parent_clear(type='CLEAR_KEEP_TRANSFORM')
m.select_set(True)
bpy.context.view_layer.objects.active = m
b.select_set(True)
bpy.ops.object.parent_set(type='OBJECT', keep_transform=True)
print([round(x, 4) for x in b.matrix_world.translation], [round(x, 4) for x in b.location])
