import bpy
from math import radians, sin, cos, pi

def clear_scene():
    bpy.ops.object.select_all(action='SELECT')
    bpy.ops.object.delete()
    for block in bpy.data.meshes:
        if block.users == 0:
            bpy.data.meshes.remove(block)

def create_box(name, location, dimensions, material=None, parent=None):
    bpy.ops.mesh.primitive_cube_add(size=1, location=location)
    obj = bpy.context.active_object
    obj.name = name
    obj.dimensions = dimensions
    bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
    if material:
        if obj.data.materials:
            obj.data.materials[0] = material
        else:
            obj.data.materials.append(material)
    if parent:
        obj.parent = parent
    return obj

clear_scene()
wood = bpy.data.materials.new("Wood")
wood.use_nodes = True
wood.node_tree.nodes["Principled BSDF"].inputs[0].default_value = (0.35, 0.18, 0.08, 1.0)
wood.diffuse_color = (0.35, 0.18, 0.08, 1.0)

# Table
top = create_box("TableTop", (0, 0, 0.75), (1.6, 0.9, 0.05), wood)
for i, (x, y) in enumerate([(-0.7, -0.35), (0.7, -0.35), (-0.7, 0.35), (0.7, 0.35)]):
    create_box(f"TableLeg_{i+1}", (x, y, 0.3625), (0.06, 0.06, 0.725), wood)

def chair(name, loc, angle):
    empty = bpy.data.objects.new(name, None)
    bpy.context.collection.objects.link(empty)
    empty.empty_display_size = 0.2
    parts = [
        create_box(name + "_Seat", (0, 0, 0.45), (0.45, 0.45, 0.04), wood, empty),
        create_box(name + "_Back", (0, 0.205, 0.75), (0.45, 0.04, 0.56), wood, empty),
    ]
    for sx in (-1, 1):
        for sy in (-1, 1):
            parts.append(create_box(name + "_Leg", (sx * 0.2, sy * 0.2, 0.215), (0.04, 0.04, 0.43), wood, empty))
    empty.location = loc
    empty.rotation_euler = (0, 0, angle)
    return empty

chair("Chair_A", (0.4, 0.8, 0), 0)
chair("Chair_B", (-0.4, 0.8, 0), 0)
chair("Chair_C", (0.4, -0.8, 0), radians(180))
chair("Chair_D", (-0.4, -0.8, 0), pi)

bevel = top.modifiers.new("Bevel", "BEVEL")
bevel.width = 0.01
bevel.segments = 3
bpy.ops.mesh.primitive_plane_add(size=10)
bpy.context.object.name = "Floor"
