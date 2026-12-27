# needs: armature.bind
# differs: \.objects\.Body\.groups|\.weights weights are made by Genga
import bpy
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()
bpy.ops.mesh.primitive_cylinder_add(vertices=12, radius=0.3, depth=2, location=(0, 0, 1))
body = bpy.context.object
body.name = "Body"
bpy.ops.object.mode_set(mode='EDIT')
bpy.ops.mesh.select_all(action='SELECT')
bpy.ops.mesh.subdivide(number_cuts=4)
bpy.ops.object.mode_set(mode='OBJECT')
bpy.ops.object.armature_add(enter_editmode=True, location=(0, 0, 0))
arm = bpy.context.object
eb = arm.data.edit_bones
eb[0].name = "Lower"
eb["Lower"].tail = (0, 0, 1)
u = eb.new("Upper")
u.head = (0, 0, 1)
u.tail = (0, 0, 2)
u.parent = eb["Lower"]
u.use_connect = True
bpy.ops.object.mode_set(mode='OBJECT')
bpy.ops.object.select_all(action='DESELECT')
body.select_set(True)
arm.select_set(True)
bpy.context.view_layer.objects.active = arm
bpy.ops.object.parent_set(type='ARMATURE_AUTO')
print(sorted(g.name for g in body.vertex_groups), [m.type for m in body.modifiers], body.parent.name)
