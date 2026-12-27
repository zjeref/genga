import bpy
import random
random.seed(5)
src = bpy.data.objects["Cube"]
for i in range(6):
    c = src.copy()
    c.location = (random.uniform(-5, 5), random.uniform(-5, 5), 0)
    c.rotation_euler.z = random.random()
    bpy.context.collection.objects.link(c)
d = src.copy()
d.data = src.data.copy()
d.name = "Unique"
bpy.context.collection.objects.link(d)
d.data.transform(__import__("mathutils").Matrix.Scale(0.5, 4))
print(src.data.users, d.data.name, d.data.users)
bpy.ops.object.select_all(action='DESELECT')
src.select_set(True)
bpy.context.view_layer.objects.active = src
bpy.ops.object.duplicate_move_linked(OBJECT_OT_duplicate={"linked": True}, TRANSFORM_OT_translate={"value": (0, 0, 4)})
print(bpy.context.object.name, bpy.context.object.data.name, src.data.users)
bpy.ops.object.duplicate_move(TRANSFORM_OT_translate={"value": (0, 0, 2)})
print(bpy.context.object.name, bpy.context.object.data.name)
bpy.ops.object.make_single_user(object=True, obdata=True)
