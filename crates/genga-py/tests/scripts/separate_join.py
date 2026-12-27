import bpy
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()
objs = []
for i in range(3):
    bpy.ops.mesh.primitive_cube_add(size=1, location=(i * 2, 0, 0))
    objs.append(bpy.context.object)
    m = bpy.data.materials.new(f"M{i}")
    objs[-1].data.materials.append(m)
bpy.ops.object.select_all(action='DESELECT')
for o in objs:
    o.select_set(True)
bpy.context.view_layer.objects.active = objs[0]
bpy.ops.object.join()
j = bpy.context.object
j.name = "Joined"
bpy.ops.object.mode_set(mode='EDIT')
bpy.ops.mesh.select_all(action='SELECT')
bpy.ops.mesh.separate(type='LOOSE')
bpy.ops.object.mode_set(mode='OBJECT')
parts = [o for o in bpy.context.selected_objects]
print(len(parts))
for o in parts:
    bpy.context.view_layer.objects.active = o
    bpy.ops.object.origin_set(type='ORIGIN_GEOMETRY', center='BOUNDS')
bpy.ops.object.select_all(action='DESELECT')
bpy.ops.mesh.primitive_uv_sphere_add(segments=8, ring_count=6, location=(0, 4, 0))
s = bpy.context.object
s.data.materials.append(bpy.data.materials["M0"])
s.data.materials.append(bpy.data.materials["M1"])
for p in s.data.polygons:
    p.material_index = 0 if p.center.z > 0 else 1
bpy.ops.object.mode_set(mode='EDIT')
bpy.ops.mesh.separate(type='MATERIAL')
bpy.ops.object.mode_set(mode='OBJECT')
print(sorted(o.name for o in bpy.data.objects))
