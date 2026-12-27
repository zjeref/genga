import bpy
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()
for i, word in enumerate(["Rust", "Python", "3D"]):
    bpy.ops.object.text_add(location=(0, -i * 1.5, 0), rotation=(0, 0, 0))
    t = bpy.context.object
    t.data.body = word
    t.data.extrude = 0.05
    t.data.space_character = 1.1
    t.data.align_x = 'RIGHT' if i == 1 else 'LEFT'
    t.scale = (1.2, 1.2, 1.2)
bpy.ops.object.select_all(action='DESELECT')
bpy.data.objects["Text.002"].select_set(True)
bpy.context.view_layer.objects.active = bpy.data.objects["Text.002"]
bpy.ops.object.duplicate()
d = bpy.context.object
d.data.body += "!"
d.location.x += 3
print([o.data.body for o in sorted(bpy.data.objects, key=lambda o: o.name)])
