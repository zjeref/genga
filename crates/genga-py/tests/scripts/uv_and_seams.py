import bpy
import bmesh
import math
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()
bpy.ops.mesh.primitive_cylinder_add(vertices=16, radius=1, depth=2)
cyl = bpy.context.object
bpy.ops.object.editmode_toggle()
bpy.ops.mesh.select_all(action='SELECT')
bpy.ops.uv.cylinder_project(direction='ALIGN_TO_OBJECT', scale_to_bounds=True)
bpy.ops.object.editmode_toggle()
me = cyl.data
for e in me.edges:
    a, b = (me.vertices[i].co for i in e.vertices)
    if abs(a.z - b.z) < 1e-4:
        e.use_seam = True
    if e.index % 4 == 0:
        e.use_edge_sharp = True
uv2 = me.uv_layers.new(name="Second")
for p in me.polygons:
    for li in p.loop_indices:
        c = me.vertices[me.loops[li].vertex_index].co
        uv2.data[li].uv = (math.atan2(c.y, c.x) / (2 * math.pi) + 0.5, c.z / 2 + 0.5)
me.uv_layers.active = uv2
uv2.active_render = True
bpy.ops.mesh.primitive_uv_sphere_add(location=(3, 0, 0), segments=12, ring_count=6)
bpy.ops.object.mode_set(mode='EDIT')
bpy.ops.mesh.select_all(action='SELECT')
bpy.ops.uv.sphere_project(direction='ALIGN_TO_OBJECT')
bpy.ops.object.mode_set(mode='OBJECT')
bpy.ops.object.shade_smooth()
print([l.name for l in me.uv_layers], me.uv_layers.active_index)
