# differs: \.objects\.Bracket\.materials Blender leaves an empty material slot after a boolean
# needs: bevel and booleans in genga-geo
# differs: \.objects\.(Bracket|Cube)\.mesh bevel is made by genga-geo
import bpy
import bmesh
bpy.ops.mesh.primitive_cube_add(size=2)
bracket = bpy.context.object
bracket.name = "Bracket"
bm = bmesh.new()
bm.from_mesh(bracket.data)
bmesh.ops.bevel(bm, geom=bm.edges[:], offset=0.1, segments=2, profile=0.5, affect='EDGES')
bm.to_mesh(bracket.data)
bm.free()
bpy.ops.mesh.primitive_cylinder_add(radius=0.4, depth=4)
hole = bpy.context.object
hole.name = "Hole"
b = bracket.modifiers.new("Hole", 'BOOLEAN')
b.operation = 'DIFFERENCE'
b.object = hole
b.solver = 'EXACT'
hole.display_type = 'WIRE'
hole.hide_render = True
bpy.context.view_layer.objects.active = bracket
bpy.ops.object.modifier_apply(modifier="Hole")
