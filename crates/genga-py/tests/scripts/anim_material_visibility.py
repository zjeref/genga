import bpy
ob = bpy.context.object
mat = ob.active_material
mat.use_nodes = True
bsdf = mat.node_tree.nodes["Principled BSDF"]
c = bsdf.inputs["Base Color"]
c.default_value = (1, 0, 0, 1)
c.keyframe_insert("default_value", frame=1)
c.default_value = (0, 0, 1, 1)
c.keyframe_insert(data_path="default_value", frame=30)
e = bsdf.inputs["Emission Strength"]
for f, v in ((1, 0.0), (15, 5.0), (30, 0.0)):
    e.default_value = v
    e.keyframe_insert(data_path='default_value', frame=f)
ob.hide_render = False
ob.keyframe_insert("hide_render", frame=1)
ob.hide_render = True
ob.keyframe_insert("hide_render", frame=20)
ob.hide_viewport = True
ob.keyframe_insert("hide_viewport", frame=20)
w = bpy.context.scene.world
bg = w.node_tree.nodes["Background"]
bg.inputs["Strength"].default_value = 0.2
bg.inputs["Strength"].keyframe_insert("default_value", frame=1)
bg.inputs[1].default_value = 1.5
bg.inputs[1].keyframe_insert("default_value", frame=50)
mat.node_tree.keyframe_insert(data_path='nodes["Principled BSDF"].inputs["Roughness"].default_value', frame=1)
ob.hide_viewport = False
bpy.context.scene.frame_set(8)
print([round(x, 3) for x in c.default_value], round(e.default_value, 3))
