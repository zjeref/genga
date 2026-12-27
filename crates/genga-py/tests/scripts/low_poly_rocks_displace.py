import bpy, random
from mathutils import noise, Vector
random.seed(99)
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()
for i in range(3):
    bpy.ops.mesh.primitive_ico_sphere_add(subdivisions=2, radius=1, location=(i * 3, 0, 0))
    r = bpy.context.object
    r.name = "Rock"
    for v in r.data.vertices:
        v.co *= 1 + random.uniform(-0.15, 0.15)
    r.scale = [random.uniform(0.7, 1.3) for _ in range(3)]
    t = bpy.data.textures.new(f"RockTex{i}", type='CLOUDS')
    t.noise_scale = 0.8
    d = r.modifiers.new("Displace", 'DISPLACE')
    d.texture = t
    d.strength = 0.3
    d.mid_level = 0.5
    bpy.ops.object.shade_flat()
