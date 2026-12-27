import bpy
import math

def clear_scene():
    bpy.ops.object.select_all(action='SELECT')
    bpy.ops.object.delete(use_global=False, confirm=False)

def make_material(name, color, metallic=0.0, roughness=0.5):
    mat = bpy.data.materials.get(name) or bpy.data.materials.new(name=name)
    mat.use_nodes = True
    bsdf = mat.node_tree.nodes.get("Principled BSDF")
    if bsdf:
        bsdf.inputs["Base Color"].default_value = (*color, 1.0)
        bsdf.inputs["Metallic"].default_value = metallic
        bsdf.inputs["Roughness"].default_value = roughness
    return mat

clear_scene()
red, blue, grey = make_material("Red", (0.8, 0.05, 0.05)), make_material("Blue", (0.05, 0.1, 0.8)), make_material("Grey", (0.5, 0.5, 0.5), 0.9, 0.3)
parent = bpy.data.objects.new("DNA", None)
bpy.context.collection.objects.link(parent)
sphere = None
for i in range(6):
    a = i * math.radians(36)
    z = i * 0.34
    p1 = (math.cos(a), math.sin(a), z)
    p2 = (-math.cos(a), -math.sin(a), z)
    for p, m in ((p1, red), (p2, blue)):
        if sphere is None:
            bpy.ops.mesh.primitive_uv_sphere_add(segments=16, ring_count=8, radius=0.2, location=p)
            sphere = bpy.context.active_object
            bpy.ops.object.shade_smooth()
            o = sphere
        else:
            o = sphere.copy()
            o.data = sphere.data.copy()
            o.location = p
            bpy.context.collection.objects.link(o)
        o.data.materials.clear()
        o.data.materials.append(m)
        o.parent = parent
    bpy.ops.mesh.primitive_cylinder_add(vertices=8, radius=0.05, depth=2, location=(0, 0, z), rotation=(math.pi / 2, 0, a + math.pi / 2))
    c = bpy.context.active_object
    c.data.materials.append(grey)
    c.parent = parent
parent.rotation_euler[1] = math.radians(15)
bpy.context.view_layer.update()
print(len(parent.children), [round(x, 3) for x in sphere.matrix_world.translation])
