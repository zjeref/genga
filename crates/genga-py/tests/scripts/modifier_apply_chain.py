# needs: modifiers in genga-geo
# differs: \.objects\.Cube\.mesh modifiers are applied by genga-geo
import bpy
o = bpy.context.object
m = o.modifiers.new("Subdivision", 'SUBSURF')
m.levels = 2
bpy.ops.object.modifier_apply(modifier="Subdivision")
a = o.modifiers.new("Array", 'ARRAY')
a.count = 3
bpy.ops.object.modifier_apply(modifier=a.name)
print(len(o.modifiers), len(o.data.vertices))
d = o.modifiers.new("Decimate", 'DECIMATE')
d.ratio = 0.5
bpy.ops.object.modifier_move_to_index(modifier="Decimate", index=0)
bpy.ops.object.modifier_remove(modifier="Decimate")
