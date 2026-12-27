import bpy
import math
from mathutils import Vector
bpy.data.objects['Light'].select_set(True)
bpy.data.objects['Cube'].select_set(False)
bpy.ops.object.delete()
def add_light(name, type, loc, energy, size=1.0, color=(1, 1, 1), target=Vector((0, 0, 0))):
    data = bpy.data.lights.new(name=name, type=type)
    data.energy = energy
    data.color = color
    if type == 'AREA':
        data.shape = 'RECTANGLE'
        data.size = size
        data.size_y = size / 2
    obj = bpy.data.objects.new(name=name, object_data=data)
    bpy.context.collection.objects.link(obj)
    obj.location = loc
    direction = target - Vector(loc)
    obj.rotation_euler = direction.to_track_quat('-Z', 'Y').to_euler()
    return obj
key = add_light("Key", 'AREA', (4, -4, 5), 800, 2, (1, 0.95, 0.9))
fill = add_light("Fill", 'AREA', (-5, -3, 3), 200, 4, (0.8, 0.9, 1))
rim = add_light("Rim", 'SPOT', (0, 5, 4), 600)
rim.data.spot_size = math.radians(40)
rim.data.shadow_soft_size = 0.1
sun = add_light("Sun", 'SUN', (0, 0, 10), 2.0)
sun.data.angle = math.radians(1)
p = add_light("P", 'POINT', (1, 1, 1), 50)
p.data.use_shadow = False
key.data.energy = 900
key.data.keyframe_insert("energy", frame=1)
key.data.energy = 0
key.data.keyframe_insert("energy", frame=50)
