# needs: a render device
import bpy, os, tempfile
s = bpy.context.scene
s.render.engine = 'CYCLES'
s.cycles.samples = 4
s.cycles.use_denoising = False
s.cycles.device = 'CPU'
s.render.resolution_x = 64
s.render.resolution_y = 36
s.render.resolution_percentage = 100
s.render.image_settings.file_format = 'PNG'
s.render.filepath = os.path.join(tempfile.mkdtemp(), "still.png")
bpy.ops.render.render(write_still=True)
print(os.path.exists(s.render.filepath), bpy.data.images["Render Result"].size[:] if "Render Result" in bpy.data.images else None)
s.render.filepath = "//out.png"
