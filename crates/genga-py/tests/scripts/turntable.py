# differs: \.world\[ constraints, drivers and NLA strips are evaluated by genga-eval
import bpy
import math
import os
import tempfile

scene = bpy.context.scene
cube = bpy.data.objects.get("Cube")
cube.name = "Product"

target = bpy.data.objects.new("Target", None)
scene.collection.objects.link(target)
target.location = (0, 0, 0)

cam = bpy.data.objects["Camera"]
cam.location = (6, 0, 2.5)
con = cam.constraints.new(type='TRACK_TO')
con.target = target
con.track_axis = 'TRACK_NEGATIVE_Z'
con.up_axis = 'UP_Y'

pivot = bpy.data.objects.new("Pivot", None)
scene.collection.objects.link(pivot)
cam.parent = pivot

scene.frame_start = 1
scene.frame_end = 60
pivot.rotation_euler = (0, 0, 0)
pivot.keyframe_insert(data_path="rotation_euler", frame=1)
pivot.rotation_euler = (0, 0, math.radians(360))
pivot.keyframe_insert(data_path="rotation_euler", frame=61)
for fc in (pivot.animation_data.action.fcurves if hasattr(pivot.animation_data.action, "fcurves") else pivot.animation_data.action.layers[0].strips[0].channelbags[0].fcurves):
    for k in fc.keyframe_points:
        k.interpolation = 'LINEAR'

scene.render.engine = 'CYCLES'
scene.cycles.samples = 32
scene.cycles.use_denoising = True
scene.render.resolution_x = 640
scene.render.resolution_y = 360
scene.render.resolution_percentage = 50
scene.render.image_settings.file_format = 'PNG'
scene.render.filepath = os.path.join(tempfile.gettempdir(), "turntable_")
scene.render.film_transparent = True
scene.frame_set(16)
print(scene.render.frame_path(frame=7))
