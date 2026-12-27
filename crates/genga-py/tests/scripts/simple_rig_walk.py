import bpy
from math import radians, sin, pi

bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()

bpy.ops.object.armature_add(enter_editmode=True, location=(0, 0, 0))
arm_obj = bpy.context.object
arm_obj.name = "Rig"
arm = arm_obj.data
arm.name = "RigData"
ebs = arm.edit_bones
root = ebs[0]
root.name = "Hips"
root.head = (0, 0, 1.0)
root.tail = (0, 0, 1.3)
spine = ebs.new("Spine")
spine.head = root.tail
spine.tail = (0, 0, 1.8)
spine.parent = root
spine.use_connect = True
for side, x in (("L", 0.15), ("R", -0.15)):
    thigh = ebs.new(f"Thigh.{side}")
    thigh.head = (x, 0, 1.0)
    thigh.tail = (x, -0.02, 0.5)
    thigh.parent = root
    shin = ebs.new(f"Shin.{side}")
    shin.head = thigh.tail
    shin.tail = (x, 0, 0.05)
    shin.parent = thigh
    shin.use_connect = True
bpy.ops.object.mode_set(mode='POSE')

pbs = arm_obj.pose.bones
for pb in pbs:
    pb.rotation_mode = 'XYZ'
cycle = 24
for f in range(1, cycle + 2, 4):
    phase = 2 * pi * (f - 1) / cycle
    for side, off in (("L", 0), ("R", pi)):
        pb = pbs["Thigh." + side]
        pb.rotation_euler[0] = radians(30) * sin(phase + off)
        pb.keyframe_insert(data_path="rotation_euler", frame=f)
        sh = pbs["Shin." + side]
        sh.rotation_euler.x = -radians(25) * max(0, sin(phase + off + pi / 2))
        sh.keyframe_insert(data_path="rotation_euler", index=0, frame=f)
    pbs["Hips"].location = (0, 0.03 * abs(sin(phase)), 0)
    pbs["Hips"].keyframe_insert(data_path="location", frame=f)
bpy.ops.object.mode_set(mode='OBJECT')
arm_obj.location = (0, 0, 0)
arm_obj.keyframe_insert("location", frame=1)
arm_obj.location.y = -2
arm_obj.keyframe_insert("location", frame=49)
bpy.context.scene.frame_end = 48
bpy.context.scene.frame_set(13)
