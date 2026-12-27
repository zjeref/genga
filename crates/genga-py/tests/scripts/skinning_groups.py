# differs: \.objects\.Tube\.mesh loop cut does nothing in a Blender without a window
import bpy
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()
bpy.ops.mesh.primitive_cylinder_add(vertices=12, radius=0.3, depth=4, location=(0, 0, 2))
body = bpy.context.object
body.name = "Tube"
bpy.ops.object.mode_set(mode='EDIT')
bpy.ops.mesh.loopcut_slide(MESH_OT_loopcut={"number_cuts": 7, "edge_index": 2})
bpy.ops.object.mode_set(mode='OBJECT')
bpy.ops.object.armature_add(location=(0, 0, 0))
rig = bpy.context.object
bpy.ops.object.mode_set(mode='EDIT')
b = rig.data.edit_bones[0]
b.name = "Low"
b.tail = (0, 0, 2)
t = rig.data.edit_bones.new("High")
t.head = (0, 0, 2)
t.tail = (0, 0, 4)
t.parent = b
t.use_connect = True
bpy.ops.object.mode_set(mode='OBJECT')
mod = body.modifiers.new("Armature", 'ARMATURE')
mod.object = rig
low = body.vertex_groups.new(name="Low")
high = body.vertex_groups.new(name="High")
for v in body.data.vertices:
    z = (body.matrix_world @ v.co).z
    w = min(1, max(0, z / 4))
    low.add([v.index], 1 - w, 'REPLACE')
    high.add([v.index], w, 'REPLACE')
body.parent = rig
bpy.context.view_layer.objects.active = rig
bpy.ops.object.mode_set(mode='POSE')
rig.pose.bones["High"].rotation_mode = 'XYZ'
rig.pose.bones["High"].rotation_euler[0] = 0.8
rig.pose.bones["High"].keyframe_insert("rotation_euler", frame=1)
bpy.ops.object.mode_set(mode='OBJECT')
print([g.name for g in body.vertex_groups])
