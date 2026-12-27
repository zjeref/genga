import bpy
import math
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()
bpy.ops.mesh.primitive_grid_add(x_subdivisions=20, y_subdivisions=12, size=2, location=(0, 0, 3), rotation=(math.radians(90), 0, 0))
flag = bpy.context.object
flag.name = "Flag"
flag.scale.x = 1.5
bpy.ops.object.transform_apply(location=False, rotation=True, scale=True)
pin = flag.vertex_groups.new(name="Pin")
left = min(v.co.x for v in flag.data.vertices)
pin.add([v.index for v in flag.data.vertices if v.co.x < left + 0.01], 1.0, 'ADD')
bpy.ops.object.modifier_add(type='CLOTH')
cloth = flag.modifiers["Cloth"]
cloth.settings.quality = 5
cloth.settings.mass = 0.15
cloth.settings.vertex_group_mass = "Pin"
cloth.settings.tension_stiffness = 15
cloth.collision_settings.use_self_collision = True
cloth.point_cache.frame_end = 100
bpy.ops.object.effector_add(type='WIND', location=(-3, 0, 3), rotation=(0, math.radians(90), 0))
wind = bpy.context.object
wind.field.strength = 300
wind.field.noise = 2
bpy.ops.mesh.primitive_cylinder_add(radius=0.03, depth=4, location=(-1.5, 0, 2))
pole = bpy.context.object
pole.modifiers.new("Collision", 'COLLISION')
print(flag.modifiers[0].type, pin.name, len(flag.data.vertices))
