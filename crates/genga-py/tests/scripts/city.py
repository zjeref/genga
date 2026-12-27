import bpy
import random

random.seed(1)

# delete everything
if bpy.context.mode != 'OBJECT':
    bpy.ops.object.mode_set(mode='OBJECT')
for obj in list(bpy.data.objects):
    bpy.data.objects.remove(obj, do_unlink=True)

city = bpy.data.collections.new("City")
bpy.context.scene.collection.children.link(city)

palette = []
for i in range(4):
    m = bpy.data.materials.new(name="Building_%d" % i)
    m.use_nodes = True
    nodes = m.node_tree.nodes
    links = m.node_tree.links
    nodes.clear()
    out = nodes.new('ShaderNodeOutputMaterial')
    out.location = (400, 0)
    bsdf = nodes.new('ShaderNodeBsdfPrincipled')
    bsdf.location = (0, 0)
    g = 0.2 + i * 0.15
    bsdf.inputs['Base Color'].default_value = (g, g, g * 1.1, 1)
    bsdf.inputs['Metallic'].default_value = 0.1
    brick = nodes.new('ShaderNodeTexBrick')
    brick.location = (-300, 0)
    brick.inputs['Scale'].default_value = 8
    brick.inputs['Mortar Size'].default_value = 0.05
    links.new(brick.outputs['Color'], bsdf.inputs['Base Color'])
    links.new(bsdf.outputs['BSDF'], out.inputs['Surface'])
    palette.append(m)

mesh = bpy.data.meshes.new("BuildingMesh")
verts = [(-0.5, -0.5, 0), (0.5, -0.5, 0), (0.5, 0.5, 0), (-0.5, 0.5, 0), (-0.5, -0.5, 1), (0.5, -0.5, 1), (0.5, 0.5, 1), (-0.5, 0.5, 1)]
faces = [(0, 3, 2, 1), (4, 5, 6, 7), (0, 1, 5, 4), (1, 2, 6, 5), (2, 3, 7, 6), (3, 0, 4, 7)]
mesh.from_pydata(verts, [], faces)
mesh.update()

blocks = 6
for x in range(blocks):
    for y in range(blocks):
        if x == 3 or y == 3:
            continue
        me = mesh.copy()
        me.materials.append(random.choice(palette))
        ob = bpy.data.objects.new(f"Building_{x}_{y}", me)
        h = random.uniform(1, 8)
        ob.scale = (0.8, 0.8, h)
        ob.location = (x * 1.5 - 4, y * 1.5 - 4, 0)
        city.objects.link(ob)

road = bpy.data.meshes.new("Road")
road.from_pydata([(-6, -6, 0), (6, -6, 0), (6, 6, 0), (-6, 6, 0)], [], [(0, 1, 2, 3)])
road_ob = bpy.data.objects.new("Road", road)
city.objects.link(road_ob)

sun_data = bpy.data.lights.new(name="Sun", type='SUN')
sun_data.energy = 3.0
sun = bpy.data.objects.new("Sun", sun_data)
sun.rotation_euler = (0.7, 0.2, 0.4)
bpy.context.collection.objects.link(sun)

cam_data = bpy.data.cameras.new("Cam")
cam_data.lens = 28
cam = bpy.data.objects.new("Cam", cam_data)
bpy.context.collection.objects.link(cam)
cam.location = (14, -14, 12)
direction = -cam.location
cam.rotation_euler = direction.to_track_quat('-Z', 'Y').to_euler()
bpy.context.scene.camera = cam
