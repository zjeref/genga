import bpy
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()
bpy.ops.mesh.primitive_plane_add(size=5)
p = bpy.context.object
bpy.ops.mesh.primitive_ico_sphere_add(radius=0.1, location=(0, 0, -5))
grain = bpy.context.object
grain.name = "Grain"
bpy.context.view_layer.objects.active = p
p.modifiers.new("Rain", 'PARTICLE_SYSTEM')
ps = p.particle_systems[0]
s = ps.settings
s.count = 500
s.frame_start = 1
s.frame_end = 50
s.lifetime = 60
s.normal_factor = 2.0
s.factor_random = 0.5
s.render_type = 'OBJECT'
s.instance_object = grain
s.particle_size = 0.2
s.size_random = 0.5
s.effector_weights.gravity = 0.5
ps.seed = 3
print(len(p.particle_systems), s.count, p.modifiers[0].type)
