import bpy
from math import radians

# start clean
bpy.ops.wm.read_factory_settings(use_empty=True)

def material(name, rgb, rough=0.6, emission=None):
    m = bpy.data.materials.get(name) or bpy.data.materials.new(name)
    m.use_nodes = True
    p = m.node_tree.nodes.get('Principled BSDF')
    p.inputs['Base Color'].default_value = (*rgb, 1)
    p.inputs['Roughness'].default_value = rough
    if emission:
        key = 'Emission Color' if 'Emission Color' in p.inputs else 'Emission'
        p.inputs[key].default_value = (*emission, 1)
        p.inputs['Emission Strength'].default_value = 2
    return m

snow = material('Snow', (0.9, 0.92, 1.0), 0.9)
coal = material('Coal', (0.01, 0.01, 0.01))
carrot = material('Carrot', (1.0, 0.3, 0.02), emission=(0.2, 0.05, 0))

z = 0
for i, r in enumerate((1.0, 0.7, 0.45)):
    z += r * 0.85
    bpy.ops.mesh.primitive_uv_sphere_add(radius=r, location=(0, 0, z), segments=24, ring_count=12)
    ob = bpy.context.active_object
    ob.name = ('Body', 'Chest', 'Head')[i]
    ob.data.materials.append(snow)
    for poly in ob.data.polygons:
        poly.use_smooth = True
    z += r * 0.8
head = bpy.data.objects['Head']
bpy.ops.mesh.primitive_cone_add(radius1=0.08, depth=0.5, location=(0, -0.6, head.location.z), rotation=(radians(90), 0, 0))
nose = bpy.context.active_object
nose.name = 'Nose'
nose.data.materials.append(carrot)
for x in (-0.15, 0.15):
    bpy.ops.mesh.primitive_ico_sphere_add(subdivisions=2, radius=0.06, location=(x, -0.4, head.location.z + 0.12))
    eye = bpy.context.active_object
    eye.data.materials.append(coal)
for ob in bpy.context.scene.objects:
    if ob is not head and ob.name not in ('Body', 'Chest'):
        ob.parent = head
        ob.matrix_parent_inverse = head.matrix_world.inverted()
