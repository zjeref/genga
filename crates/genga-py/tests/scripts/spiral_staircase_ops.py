import bpy
import math
bpy.ops.object.select_all(action='DESELECT')
bpy.data.objects['Cube'].select_set(True)
bpy.ops.object.delete()
bpy.ops.mesh.primitive_cube_add(size=1, location=(1, 0, 0), scale=(1, 0.3, 0.1))
step = bpy.context.active_object
bpy.ops.object.empty_add(type='PLAIN_AXES', location=(0, 0, 0))
center = bpy.context.active_object
step.select_set(True)
bpy.context.view_layer.objects.active = step
for i in range(12):
    bpy.ops.object.duplicate_move(OBJECT_OT_duplicate={"linked": False}, TRANSFORM_OT_translate={"value": (0, 0, 0.2)})
    bpy.context.view_layer.objects.active.location = (math.cos((i + 1) * math.pi / 6), math.sin((i + 1) * math.pi / 6), (i + 1) * 0.2)
    bpy.context.view_layer.objects.active.rotation_euler[2] = (i + 1) * math.pi / 6
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.select_by_type(type='MESH')
print(len(bpy.context.selected_objects), bpy.context.selected_objects[0].type)
bpy.ops.object.select_pattern(pattern="Cube.00*", extend=False)
print(len(bpy.context.selected_objects))
