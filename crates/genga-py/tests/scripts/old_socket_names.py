# written for Blender 2.8 - 3.6
import bpy
obj = bpy.context.object
mat = bpy.data.materials.new("Car Paint")
mat.use_nodes = True
b = mat.node_tree.nodes["Principled BSDF"]
for name, v in (("Base Color", (0.6, 0.0, 0.0, 1)), ("Specular", 0.6), ("Clearcoat", 1.0), ("Clearcoat Roughness", 0.05), ("Subsurface", 0.1), ("Transmission", 0.0), ("Sheen", 0.2)):
    try:
        b.inputs[name].default_value = v
    except KeyError:
        new = {"Specular": "Specular IOR Level", "Clearcoat": "Coat Weight", "Clearcoat Roughness": "Coat Roughness", "Subsurface": "Subsurface Weight", "Transmission": "Transmission Weight", "Sheen": "Sheen Weight"}[name]
        b.inputs[new].default_value = v
obj.data.materials.clear()
obj.data.materials.append(mat)
mix = mat.node_tree.nodes.new("ShaderNodeMixRGB")
mix.blend_type = 'ADD'
mix.inputs["Fac"].default_value = 0.3
mix.inputs["Color1"].default_value = (1, 0, 0, 1)
mix.inputs["Color2"].default_value = (0, 1, 0, 1)
