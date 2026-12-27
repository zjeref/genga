import bpy
from mathutils import Vector, Euler
import math

scene = bpy.context.scene
cam = scene.camera
cam.rotation_mode = 'XYZ'
shots = {1: ((7, -7, 5), 50), 40: ((3, -8, 2), 35), 80: ((-6, -5, 4), 70), 120: ((0, -10, 1), 24)}
for frame, (loc, lens) in shots.items():
    scene.frame_set(frame)
    cam.location = loc
    d = Vector((0, 0, 0)) - cam.location
    cam.rotation_euler = d.to_track_quat('-Z', 'Y').to_euler('XYZ', cam.rotation_euler)
    cam.keyframe_insert(data_path="location")
    cam.keyframe_insert(data_path="rotation_euler", index=-1)
    cam.data.lens = lens
    cam.data.keyframe_insert(data_path="lens", frame=frame)
scene.frame_end = 120
scene.frame_set(60)
cam.data.dof.use_dof = True
cam.data.dof.focus_distance = 5
cam.data.dof.keyframe_insert("focus_distance", frame=1)
cam.data.dof.focus_distance = 9
cam.data.dof.keyframe_insert("focus_distance", frame=120)
cam.keyframe_delete(data_path="location", index=2, frame=40)
print([round(x, 3) for x in cam.location], round(cam.data.lens, 3))
scene.frame_set(60)
