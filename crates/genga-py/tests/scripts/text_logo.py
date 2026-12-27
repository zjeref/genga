import bpy, math

bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()

bpy.ops.object.text_add(location=(0, 0, 0))
txt = bpy.context.object
txt.name = "Logo"
txt.data.body = "GENGA"
txt.data.extrude = 0.1
txt.data.bevel_depth = 0.02
txt.data.bevel_resolution = 3
txt.data.align_x = 'CENTER'
txt.data.align_y = 'CENTER'
txt.data.size = 2
txt.rotation_euler = (math.radians(90), 0, 0)

mat = bpy.data.materials.new("Gold")
mat.use_nodes = True
bsdf = mat.node_tree.nodes["Principled BSDF"]
bsdf.inputs["Base Color"].default_value = (1.0, 0.766, 0.336, 1.0)
bsdf.inputs["Metallic"].default_value = 1.0
bsdf.inputs["Roughness"].default_value = 0.15
txt.data.materials.append(mat)

curve = bpy.data.curves.new(name="Sub", type='FONT')
curve.body = "made with\npython"
sub = bpy.data.objects.new("Subtitle", curve)
bpy.context.collection.objects.link(sub)
sub.location = (0, -0.5, -1.5)
sub.rotation_euler.x = math.pi / 2
sub.scale = (0.4, 0.4, 0.4)

# world
world = bpy.context.scene.world
world.use_nodes = True
bg = world.node_tree.nodes["Background"]
bg.inputs[0].default_value = (0.02, 0.02, 0.03, 1)
bg.inputs[1].default_value = 0.5

bpy.ops.object.light_add(type='SPOT', radius=0.5, location=(3, -4, 4), rotation=(math.radians(45), 0, math.radians(35)))
spot = bpy.context.object
spot.data.energy = 1000
spot.data.spot_size = math.radians(60)
spot.data.spot_blend = 0.3
spot.data.color = (1, 0.9, 0.8)
