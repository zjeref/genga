import bpy
import math
from mathutils import Vector
for o in list(bpy.data.objects):
    bpy.data.objects.remove(o)
arm = bpy.data.armatures.new("Arm")
rig = bpy.data.objects.new("Rig", arm)
bpy.context.collection.objects.link(rig)
bpy.context.view_layer.objects.active = rig
rig.select_set(True)
bpy.ops.object.mode_set(mode='EDIT')
up = arm.edit_bones.new("UpperArm")
up.head = (0, 0, 0)
up.tail = (1, 0.1, 0)
low = arm.edit_bones.new("LowerArm")
low.head = up.tail
low.tail = (2, 0, 0)
low.parent = up
low.use_connect = True
hand = arm.edit_bones.new("HandIK")
hand.head = (2, 0, 0)
hand.tail = (2.3, 0, 0)
hand.use_deform = False
bpy.ops.object.mode_set(mode='OBJECT')
bpy.ops.object.mode_set(mode='POSE')
pb = rig.pose.bones["LowerArm"]
ik = pb.constraints.new('IK')
ik.target = rig
ik.subtarget = "HandIK"
ik.chain_count = 2
h = rig.pose.bones["HandIK"]
h.location = Vector((0, 0, 0))
h.keyframe_insert("location", frame=1)
h.location = Vector((0, -0.5, 0.6))
h.keyframe_insert("location", frame=20)
rig.pose.bones["UpperArm"].lock_ik_y = True
bpy.ops.object.mode_set(mode='OBJECT')
print(len(arm.bones), arm.bones["LowerArm"].parent.name, [round(x, 3) for x in arm.bones["UpperArm"].vector])
print(round(arm.bones["UpperArm"].length, 4), arm.bones["HandIK"].use_deform)
