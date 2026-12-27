import bpy
from math import radians, sqrt
bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
def box(name, size, loc, color):
    bpy.ops.mesh.primitive_cube_add(size=1, location=loc)
    o = bpy.context.active_object
    o.name = o.data.name = name
    o.dimensions = size
    bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
    m = bpy.data.materials.new(name + "_mat")
    m.use_nodes = True
    m.node_tree.nodes["Principled BSDF"].inputs[0].default_value = color
    o.data.materials.append(m)
    return o
box("Floor", (4, 4, 0.1), (0, 0, -0.05), (0.5, 0.3, 0.2, 1))
box("WallL", (0.1, 4, 3), (-2.05, 0, 1.5), (0.9, 0.85, 0.7, 1))
box("WallB", (4, 0.1, 3), (0, 2.05, 1.5), (0.9, 0.85, 0.7, 1))
bed = box("Bed", (1.6, 2, 0.5), (-1.1, 0.9, 0.25), (0.2, 0.3, 0.6, 1))
b = bed.modifiers.new("Bevel", "BEVEL")
b.width = 0.05
b.segments = 3
b.limit_method = 'ANGLE'
b.angle_limit = radians(30)
cam_data = bpy.data.cameras.new("IsoCam")
cam_data.type = 'ORTHO'
cam_data.ortho_scale = 8
cam = bpy.data.objects.new("IsoCam", cam_data)
cam.location = (10, -10, 10 * sqrt(2) / sqrt(3) * 1.5)
cam.rotation_euler = (radians(54.736), 0, radians(45))
scene.collection.objects.link(cam)
scene.camera = cam
sun = bpy.data.lights.new("Sun", type='SUN')
sun.energy = 3
sun.angle = radians(5)
so = bpy.data.objects.new("Sun", sun)
so.rotation_euler = (radians(50), radians(10), radians(60))
scene.collection.objects.link(so)
if scene.world is None:
    scene.world = bpy.data.worlds.new("World")
scene.world.use_nodes = True
bg = scene.world.node_tree.nodes.get("Background")
if bg:
    bg.inputs[0].default_value = (0.05, 0.05, 0.08, 1)
print([tuple(round(x, 2) for x in o.dimensions) for o in scene.objects if o.type == 'MESH'])
