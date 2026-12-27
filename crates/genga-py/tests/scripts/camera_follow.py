# differs: \.world\[ constraints, drivers and NLA strips are evaluated by genga-eval
import bpy
from mathutils import Vector

scene = bpy.context.scene
cube = bpy.data.objects['Cube']
cam = bpy.data.objects['Camera']

bpy.ops.curve.primitive_bezier_circle_add(radius=8, location=(0, 0, 4))
path = bpy.context.object
path.name = "CameraPath"
path.data.path_duration = 100

cam.location = (0, 0, 0)
follow = cam.constraints.new('FOLLOW_PATH')
follow.target = path
follow.use_curve_follow = False
follow.use_fixed_location = True
follow.offset_factor = 0.0
follow.keyframe_insert("offset_factor", frame=1)
follow.offset_factor = 1.0
follow.keyframe_insert("offset_factor", frame=101)

track = cam.constraints.new('TRACK_TO')
track.target = cube
track.track_axis = 'TRACK_NEGATIVE_Z'
track.up_axis = 'UP_Y'

cam.data.lens = 35
cam.data.dof.use_dof = True
cam.data.dof.focus_object = cube
cam.data.dof.aperture_fstop = 2.8
cam.data.clip_end = 500

# marker cameras
cam2_data = bpy.data.cameras.new("Close")
cam2 = bpy.data.objects.new("Close", cam2_data)
scene.collection.objects.link(cam2)
cam2.location = (3, -3, 2)
look = Vector((0, 0, 0)) - cam2.location
cam2.rotation_euler = look.to_track_quat('-Z', 'Y').to_euler()
m1 = scene.timeline_markers.new("wide", frame=1)
m1.camera = cam
m2 = scene.timeline_markers.new("close", frame=50)
m2.camera = cam2
