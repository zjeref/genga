import bpy, os, tempfile
img = bpy.data.images.new("env", 32, 16, float_buffer=True)
img.pixels.foreach_set([0.5, 0.6, 0.9, 1.0] * (32 * 16))
path = os.path.join(tempfile.gettempdir(), "genga_test_env.exr")
img.filepath_raw = path
img.file_format = 'OPEN_EXR'
img.save()
w = bpy.data.worlds["World"]
w.use_nodes = True
t = w.node_tree
t.nodes.clear()
bg = t.nodes.new('ShaderNodeBackground')
env = t.nodes.new('ShaderNodeTexEnvironment')
env.image = bpy.data.images.load(path)
mp = t.nodes.new('ShaderNodeMapping')
tc = t.nodes.new('ShaderNodeTexCoord')
out = t.nodes.new('ShaderNodeOutputWorld')
t.links.new(tc.outputs['Generated'], mp.inputs['Vector'])
t.links.new(mp.outputs['Vector'], env.inputs['Vector'])
t.links.new(env.outputs['Color'], bg.inputs['Color'])
t.links.new(bg.outputs['Background'], out.inputs['Surface'])
mp.inputs['Rotation'].default_value[2] = 1.57
print(env.image.size[:], env.image.name, len(t.links))
