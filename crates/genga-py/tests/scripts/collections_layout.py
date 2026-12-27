import bpy

def get_or_create_collection(name, parent=None):
    if name in bpy.data.collections:
        return bpy.data.collections[name]
    col = bpy.data.collections.new(name)
    (parent or bpy.context.scene.collection).children.link(col)
    return col

props = get_or_create_collection("Props")
small = get_or_create_collection("Small", props)
lights = get_or_create_collection("Lights")

cube = bpy.data.objects["Cube"]
for c in cube.users_collection:
    c.objects.unlink(cube)
props.objects.link(cube)

for i in range(4):
    bpy.ops.mesh.primitive_ico_sphere_add(radius=0.3, location=(i, 3, 0))
    o = bpy.context.object
    for c in o.users_collection:
        c.objects.unlink(o)
    small.objects.link(o)

light = bpy.data.objects["Light"]
old = light.users_collection[0]
old.objects.unlink(light)
lights.objects.link(light)
lights.hide_viewport = False
props.color_tag = 'COLOR_03'

empty = bpy.data.objects.new("Instance", None)
empty.instance_type = 'COLLECTION'
empty.instance_collection = small
empty.location = (0, 6, 0)
bpy.context.scene.collection.objects.link(empty)

for lc in bpy.context.view_layer.layer_collection.children:
    if lc.name == "Props":
        bpy.context.view_layer.active_layer_collection = lc
bpy.ops.mesh.primitive_torus_add(location=(5, 5, 0))
print(sorted(o.name for o in props.all_objects))
