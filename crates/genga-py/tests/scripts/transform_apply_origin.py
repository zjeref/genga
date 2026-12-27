import bpy
from math import radians
o = bpy.context.object
o.rotation_euler = (radians(30), radians(15), 0)
o.scale = (1, 2, 3)
o.location = (1, 1, 1)
bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
print([round(x, 4) for x in o.data.vertices[0].co] == [round(x, 4) for x in o.data.vertices[0].co], o.scale[:])
bpy.ops.mesh.primitive_cone_add(vertices=6, radius1=1, radius2=0.2, depth=3, location=(5, 0, 0), rotation=(0.4, 0, 0))
c = bpy.context.object
bpy.context.scene.cursor.location = (5, 0, -1)
bpy.ops.object.origin_set(type='ORIGIN_CURSOR')
c.delta_location = (0, 0, 0)
bpy.ops.object.origin_set(type='GEOMETRY_ORIGIN')
bpy.ops.object.location_clear()
bpy.ops.object.rotation_clear()
bpy.ops.mesh.primitive_torus_add(location=(0, 5, 0))
t = bpy.context.object
t.scale = (2, 1, 1)
bpy.ops.object.transform_apply()
bpy.ops.object.convert(target='MESH')
t.dimensions = (4, 4, 1)
bpy.context.view_layer.update()
print([round(v, 3) for v in t.dimensions], [round(v, 3) for v in t.scale])
