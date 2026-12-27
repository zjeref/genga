import bpy
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()
mat = bpy.data.materials.new("Glow")
mat.use_nodes = True
nt = mat.node_tree
nt.nodes.clear()
em = nt.nodes.new("ShaderNodeEmission")
em.inputs["Color"].default_value = (0.1, 0.6, 1.0, 1.0)
em.inputs["Strength"].default_value = 8
nt.links.new(em.outputs[0], nt.nodes.new("ShaderNodeOutputMaterial").inputs[0])
for i, t in enumerate("321"):
    fc = bpy.data.curves.new(name="N" + t, type='FONT')
    fc.body = t
    fc.align_x = 'CENTER'
    fc.align_y = 'CENTER'
    fc.extrude = 0.05
    fc.bevel_depth = 0.01
    fc.size = 2
    o = bpy.data.objects.new("N" + t, fc)
    bpy.context.collection.objects.link(o)
    o.data.materials.append(mat)
    o.rotation_euler.x = 1.5708
    start = 1 + i * 24
    for f, s in ((start - 1, 0), (start, 1.4), (start + 6, 1), (start + 23, 1), (start + 24, 0)):
        o.scale = (s, s, s)
        o.keyframe_insert(data_path="scale", frame=f)
    for c in o.animation_data.action.layers[0].strips[0].channelbags[0].fcurves:
        for k in c.keyframe_points:
            k.interpolation = 'CONSTANT' if k.co.x in (start - 1, start + 23) else 'BACK'
            k.easing = 'EASE_OUT'
bpy.context.scene.frame_set(28)
print([round(o.scale.x, 3) for o in bpy.data.objects])
