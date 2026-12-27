import bpy
bpy.ops.wm.read_homefile(use_empty=True)
scene = bpy.context.scene
if scene.world is None:
    scene.world = bpy.data.worlds.new("World")
scene.world.use_nodes = True
wt = scene.world.node_tree
bg = wt.nodes.get("Background") or wt.nodes.new("ShaderNodeBackground")
sky = wt.nodes.new("ShaderNodeTexSky")
wt.links.new(sky.outputs[0], bg.inputs["Color"])
bg.inputs["Strength"].default_value = 0.3

def new_mat(name):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    return m, m.node_tree.nodes, m.node_tree.links

glass, n, l = new_mat("Glass")
p = n["Principled BSDF"]
p.inputs["Transmission Weight"].default_value = 1.0
p.inputs["IOR"].default_value = 1.45
p.inputs["Roughness"].default_value = 0.0
glass.blend_method = 'BLEND'

marble, n, l = new_mat("Marble")
noise = n.new("ShaderNodeTexNoise")
noise.inputs["Scale"].default_value = 3.0
noise.inputs["Detail"].default_value = 8.0
noise.inputs["Distortion"].default_value = 1.5
wave = n.new("ShaderNodeTexWave")
wave.wave_type = 'BANDS'
wave.bands_direction = 'DIAGONAL'
ramp = n.new("ShaderNodeValToRGB")
ramp.color_ramp.elements[0].position = 0.4
ramp.color_ramp.elements[0].color = (0.05, 0.05, 0.06, 1)
ramp.color_ramp.elements[1].position = 0.6
e = ramp.color_ramp.elements.new(0.5)
e.color = (0.5, 0.45, 0.4, 1)
bump = n.new("ShaderNodeBump")
bump.inputs["Strength"].default_value = 0.2
l.new(noise.outputs["Fac"], wave.inputs["Vector"])
l.new(wave.outputs["Color"], ramp.inputs["Fac"])
l.new(ramp.outputs["Color"], n["Principled BSDF"].inputs["Base Color"])
l.new(noise.outputs["Fac"], bump.inputs["Height"])
l.new(bump.outputs["Normal"], n["Principled BSDF"].inputs["Normal"])

mix_m, n, l = new_mat("Mixed")
mix = n.new("ShaderNodeMixShader")
diff = n.new("ShaderNodeBsdfDiffuse")
gloss = n.new("ShaderNodeBsdfGlossy")
fres = n.new("ShaderNodeFresnel")
diff.inputs[0].default_value = (0.8, 0.1, 0.1, 1)
gloss.inputs["Roughness"].default_value = 0.1
l.new(fres.outputs[0], mix.inputs[0])
l.new(diff.outputs[0], mix.inputs[1])
l.new(gloss.outputs[0], mix.inputs[2])
l.new(mix.outputs[0], n["Material Output"].inputs[0])
n.remove(n["Principled BSDF"])
for i, m in enumerate((glass, marble, mix_m)):
    bpy.ops.mesh.primitive_uv_sphere_add(location=(i * 2.5, 0, 1), segments=16, ring_count=8)
    bpy.context.object.data.materials.append(m)
