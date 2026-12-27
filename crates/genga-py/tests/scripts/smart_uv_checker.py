# needs: mesh.uv_unwrap
# differs: \.mesh\.uv islands are packed by Genga
import bpy
o = bpy.context.object
bpy.ops.object.editmode_toggle()
bpy.ops.mesh.select_all(action='SELECT')
bpy.ops.uv.smart_project(angle_limit=66, island_margin=0.02)
bpy.ops.object.editmode_toggle()
img = bpy.data.images.new("Checker", width=512, height=512)
img.generated_type = 'UV_GRID'
