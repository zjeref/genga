# needs: curve and text geometry in genga-geo
# differs: \.objects\.(Text|Tube) curves become meshes with genga-geo
import bpy
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()
bpy.ops.object.text_add()
t = bpy.context.object
t.data.body = "Hi"
t.data.extrude = 0.1
bpy.ops.object.convert(target='MESH')
print(bpy.context.object.type)
bpy.ops.curve.primitive_bezier_circle_add(radius=1, location=(3, 0, 0))
c = bpy.context.object
c.name = "Tube"
c.data.bevel_depth = 0.1
bpy.ops.object.convert(target='MESH', keep_original=False)
print(bpy.context.object.type)
