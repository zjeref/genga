import bpy
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()
black = bpy.data.materials.new("Black"); black.diffuse_color = (0.02, 0.02, 0.02, 1)
white = bpy.data.materials.new("White"); white.diffuse_color = (0.9, 0.9, 0.9, 1)
for m in (black, white):
    m.use_nodes = True
    m.node_tree.nodes["Principled BSDF"].inputs["Base Color"].default_value = m.diffuse_color
bpy.ops.mesh.primitive_grid_add(x_subdivisions=8, y_subdivisions=8, size=8, location=(0, 0, 0))
b = bpy.context.object
b.data.materials.append(black)
b.data.materials.append(white)
for p in b.data.polygons:
    x, y = int(p.center.x + 4), int(p.center.y + 4)
    p.material_index = (x + y) % 2
for side, row in ((white, -3.5), (black, 3.5)):
    for i in range(8):
        bpy.ops.mesh.primitive_cylinder_add(vertices=16, radius=0.3, depth=0.8, location=(i - 3.5, row, 0.4))
        o = bpy.context.object
        o.name = f"{side.name}_{i}"
        o.data.materials.append(side)
rows = {}
for o in bpy.data.objects:
    if o != b:
        rows.setdefault(round(o.location.y, 1), []).append(o.name)
print({k: len(v) for k, v in sorted(rows.items())})
