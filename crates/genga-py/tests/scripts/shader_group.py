import bpy
g = bpy.data.node_groups.new("Tinted Metal", 'ShaderNodeTree')
if hasattr(g, "interface"):
    g.interface.new_socket(name="Tint", in_out='INPUT', socket_type='NodeSocketColor')
    r = g.interface.new_socket(name="Rough", in_out='INPUT', socket_type='NodeSocketFloat')
    r.default_value = 0.3
    g.interface.new_socket(name="Shader", in_out='OUTPUT', socket_type='NodeSocketShader')
else:
    g.inputs.new('NodeSocketColor', "Tint")
    g.inputs.new('NodeSocketFloat', "Rough")
    g.outputs.new('NodeSocketShader', "Shader")
gi = g.nodes.new('NodeGroupInput')
go = g.nodes.new('NodeGroupOutput')
gi.location = (-400, 0)
go.location = (300, 0)
gl = g.nodes.new('ShaderNodeBsdfGlossy')
g.links.new(gi.outputs["Tint"], gl.inputs["Color"])
g.links.new(gi.outputs["Rough"], gl.inputs["Roughness"])
g.links.new(gl.outputs[0], go.inputs[0])
m = bpy.data.materials.new("Uses Group")
m.use_nodes = True
nt = m.node_tree
node = nt.nodes.new('ShaderNodeGroup')
node.node_tree = g
node.inputs["Tint"].default_value = (0.9, 0.5, 0.2, 1)
node.inputs["Rough"].default_value = 0.15
nt.links.new(node.outputs["Shader"], nt.nodes["Material Output"].inputs["Surface"])
bpy.context.object.data.materials[0] = m
print(len(g.nodes), [s.name for s in node.inputs], g.users)
