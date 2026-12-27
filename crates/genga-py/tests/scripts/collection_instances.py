import bpy, random
random.seed(5)
src = bpy.data.collections.new("TreeSource")
bpy.context.scene.collection.children.link(src)
bpy.ops.mesh.primitive_cone_add(radius1=1, depth=2, location=(0, 0, 2))
crown = bpy.context.object
bpy.ops.mesh.primitive_cylinder_add(radius=0.2, depth=1, location=(0, 0, 0.5))
trunk = bpy.context.object
for o in (crown, trunk):
    bpy.context.collection.objects.unlink(o)
    src.objects.link(o)
for i in range(15):
    e = bpy.data.objects.new(f"Tree.{i:03d}", None)
    e.instance_type = 'COLLECTION'
    e.instance_collection = src
    e.location = (random.uniform(-10, 10), random.uniform(-10, 10), 0)
    e.rotation_euler.z = random.random() * 6.28
    s = random.uniform(0.6, 1.4)
    e.scale = (s, s, s)
    e.empty_display_size = 0.5
    bpy.context.scene.collection.objects.link(e)
bpy.context.view_layer.layer_collection.children["TreeSource"].exclude = False
src.hide_render = False
print(src.name, len(src.all_objects), sum(o.is_instancer for o in bpy.data.objects))
