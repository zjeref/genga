import bpy
import math
import bmesh
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()
bpy.ops.mesh.primitive_cylinder_add(vertices=8, radius=1, depth=2, end_fill_type='NGON')
o = bpy.context.active_object
bpy.ops.object.mode_set(mode='EDIT')
bpy.ops.mesh.select_mode(type='FACE')
bpy.ops.mesh.select_all(action='DESELECT')
bm = bmesh.from_edit_mesh(o.data)
for f in bm.faces:
    if f.normal.z > 0.9:
        f.select = True
bmesh.update_edit_mesh(o.data)
bpy.ops.mesh.inset(thickness=0.2)
bpy.ops.transform.translate(value=(0, 0, 0.5))
bpy.ops.mesh.extrude_region_move(TRANSFORM_OT_translate={"value": (0, 0, 1)})
bpy.ops.transform.rotate(value=math.radians(22.5), orient_axis='Z')
bpy.ops.transform.resize(value=(0.5, 0.5, 1))
bpy.ops.mesh.select_all(action='INVERT')
bpy.ops.mesh.faces_shade_smooth()
bpy.ops.mesh.select_all(action='SELECT')
bpy.ops.mesh.remove_doubles(threshold=0.001)
bpy.ops.object.mode_set(mode='OBJECT')
bpy.ops.object.origin_set(type='ORIGIN_GEOMETRY', center='BOUNDS')
print(len(o.data.vertices), len(o.data.polygons), [round(x, 3) for x in o.dimensions], [round(x, 3) for x in o.location])
