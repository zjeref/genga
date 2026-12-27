import bpy

bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()

size = 64
img = bpy.data.images.new("Checker", width=size, height=size)
pixels = [0.0] * (size * size * 4)
for y in range(size):
    for x in range(size):
        c = 1.0 if (x // 8 + y // 8) % 2 == 0 else 0.1
        i = (y * size + x) * 4
        pixels[i:i + 4] = [c, c * 0.5, 0.2, 1.0]
img.pixels = pixels
img.update()
img.pack()

mat = bpy.data.materials.new("Textured")
mat.use_nodes = True
nt = mat.node_tree
tex = nt.nodes.new("ShaderNodeTexImage")
tex.image = img
tex.interpolation = 'Closest'
mapping = nt.nodes.new("ShaderNodeMapping")
mapping.inputs["Scale"].default_value = (2, 2, 2)
coord = nt.nodes.new("ShaderNodeTexCoord")
nt.links.new(coord.outputs["UV"], mapping.inputs["Vector"])
nt.links.new(mapping.outputs["Vector"], tex.inputs["Vector"])
nt.links.new(tex.outputs["Color"], nt.nodes["Principled BSDF"].inputs["Base Color"])

bpy.ops.mesh.primitive_plane_add(size=4)
plane = bpy.context.object
plane.data.materials.append(mat)
uv = plane.data.uv_layers.active.data
for loop in plane.data.loops:
    u, v = uv[loop.index].uv
    uv[loop.index].uv = (u * 3, v * 3)

bpy.ops.mesh.primitive_cube_add(location=(0, 0, 1.5))
cube = bpy.context.object
cube.active_material = mat
bpy.ops.object.mode_set(mode='EDIT')
bpy.ops.mesh.select_all(action='SELECT')
bpy.ops.uv.cube_project(cube_size=1.0)
bpy.ops.object.mode_set(mode='OBJECT')
print(img.pixels[0], img.size[0], len(img.pixels))
