import bpy
import random
random.seed(3)
ob = bpy.context.active_object
bpy.ops.object.mode_set(mode='EDIT')
bpy.ops.mesh.subdivide(number_cuts=3)
bpy.ops.object.mode_set(mode='OBJECT')
me = ob.data
col = me.color_attributes.new(name="Paint", type='FLOAT_COLOR', domain='POINT')
for i, v in enumerate(me.vertices):
    t = (v.co.z + 1) / 2
    col.data[i].color = (t, 0.2, 1 - t, 1.0)
legacy = me.vertex_colors.new(name="Legacy") if hasattr(me, "vertex_colors") else None
if legacy:
    for poly in me.polygons:
        c = (random.random(), random.random(), random.random(), 1.0)
        for idx in poly.loop_indices:
            legacy.data[idx].color = c
att = me.attributes.new(name="heat", type='FLOAT', domain='FACE')
att.data.foreach_set("value", [f.center.z for f in me.polygons])
print(sorted(a.name for a in me.attributes if not a.name.startswith('.'))[:6])
vg = ob.vertex_groups.new(name="Top")
vg.add([v.index for v in me.vertices if v.co.z > 0.9], 1.0, 'REPLACE')
vg.add([v.index for v in me.vertices if 0 < v.co.z <= 0.9], 0.5, 'ADD')
d = ob.modifiers.new("Displace", 'DISPLACE')
d.vertex_group = "Top"
d.strength = 0.4
m = bpy.data.materials.new("VC")
m.use_nodes = True
vc = m.node_tree.nodes.new("ShaderNodeVertexColor")
vc.layer_name = "Paint"
m.node_tree.links.new(vc.outputs["Color"], m.node_tree.nodes["Principled BSDF"].inputs["Base Color"])
ob.data.materials[0] = m
top = next(v.index for v in me.vertices if v.co.z > 0.9)
print(round(vg.weight(top), 2), me.color_attributes.active_color.name)
