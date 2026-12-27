import bpy
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete(use_global=False, confirm=False)
bpy.ops.mesh.primitive_cube_add(size=1, enter_editmode=False, align='WORLD', location=(0, 0, 0), scale=(1, 1, 1))
obj = bpy.context.active_object
bpy.ops.object.modifier_add(type='ARRAY')
bpy.context.object.modifiers["Array"].count = 5
bpy.context.object.modifiers["Array"].relative_offset_displace[0] = 1.5
bpy.ops.object.modifier_add(type='MIRROR')
bpy.context.object.modifiers["Mirror"].use_axis[0] = False
bpy.context.object.modifiers["Mirror"].use_axis[1] = True
mod = obj.modifiers.new(name="Bevel", type='BEVEL')
mod.width = 0.05
mod.segments = 4
mod.limit_method = 'ANGLE'
bpy.ops.mesh.primitive_uv_sphere_add(radius=0.7, location=(0.5, 0.5, 0.5))
cutter = bpy.context.active_object
cutter.display_type = 'WIRE'
cutter.hide_render = True
b = obj.modifiers.new("Boolean", 'BOOLEAN')
b.operation = 'DIFFERENCE'
b.object = cutter
b.solver = 'EXACT'
sub = obj.modifiers.new("Subsurf", 'SUBSURF')
sub.levels = 1
sub.render_levels = 2
sub.subdivision_type = 'SIMPLE'
wire = cutter.modifiers.new("Wire", "WIREFRAME")
wire.thickness = 0.03
deform = cutter.modifiers.new("Twist", "SIMPLE_DEFORM")
deform.deform_method = 'TWIST'
deform.angle = 1.2
deform.deform_axis = 'Z'
print([m.name + ":" + m.type for m in obj.modifiers], len(cutter.modifiers))
