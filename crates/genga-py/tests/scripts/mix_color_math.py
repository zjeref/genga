import bpy
mat = bpy.data.materials.new("Rust")
mat.use_nodes = True
nt = mat.node_tree
tc = nt.nodes.new('ShaderNodeTexCoord')
vor = nt.nodes.new('ShaderNodeTexVoronoi')
vor.feature = 'F1'
vor.distance = 'EUCLIDEAN'
vor.inputs['Scale'].default_value = 12
mus = nt.nodes.new('ShaderNodeTexNoise')
m1 = nt.nodes.new('ShaderNodeMath')
m1.operation = 'MULTIPLY'
m1.inputs[1].default_value = 0.7
m2 = nt.nodes.new('ShaderNodeMath')
m2.operation = 'GREATER_THAN'
m2.inputs[1].default_value = 0.35
mix = nt.nodes.new('ShaderNodeMix')
mix.data_type = 'RGBA'
mix.blend_type = 'MULTIPLY'
mix.inputs[6].default_value = (0.4, 0.12, 0.03, 1)
mix.inputs[7].default_value = (0.6, 0.6, 0.62, 1)
mr = nt.nodes.new('ShaderNodeMapRange')
mr.inputs['From Min'].default_value = 0.2
mr.inputs['To Max'].default_value = 0.9
hsv = nt.nodes.new('ShaderNodeHueSaturation')
hsv.inputs['Saturation'].default_value = 0.8
sep = nt.nodes.new('ShaderNodeSeparateXYZ')
com = nt.nodes.new('ShaderNodeCombineXYZ')
L = nt.links.new
L(tc.outputs['Object'], sep.inputs[0])
L(sep.outputs['X'], com.inputs['Y'])
L(sep.outputs['Y'], com.inputs['X'])
L(com.outputs[0], vor.inputs['Vector'])
L(tc.outputs['Object'], mus.inputs['Vector'])
L(vor.outputs['Distance'], m1.inputs[0])
L(m1.outputs[0], m2.inputs[0])
L(m2.outputs[0], mix.inputs['Factor'])
L(mix.outputs[2], hsv.inputs['Color'])
bsdf = nt.nodes['Principled BSDF']
L(hsv.outputs[0], bsdf.inputs['Base Color'])
L(mus.outputs[0], mr.inputs[0])
L(mr.outputs[0], bsdf.inputs['Roughness'])
L(m2.outputs[0], bsdf.inputs['Metallic'])
bpy.data.objects['Cube'].data.materials[0] = mat
print(len(nt.nodes), len(nt.links))
