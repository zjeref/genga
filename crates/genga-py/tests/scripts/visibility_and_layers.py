import bpy
sc = bpy.context.scene
vl = bpy.context.view_layer
a = bpy.data.collections.new("A")
b = bpy.data.collections.new("B")
sc.collection.children.link(a)
a.children.link(b)
for i in range(3):
    bpy.ops.mesh.primitive_uv_sphere_add(segments=8, ring_count=6, location=(i, 0, 0))
    o = bpy.context.object
    for c in o.users_collection:
        c.objects.unlink(o)
    (a if i else b).objects.link(o)
vl.layer_collection.children["A"].children["B"].exclude = True
vl.layer_collection.children["A"].hide_viewport = False
b.hide_render = True
bpy.data.objects["Sphere.001"].hide_set(True)
bpy.data.objects["Sphere.002"].hide_viewport = True
bpy.data.objects["Cube"].hide_select = True
bpy.context.view_layer.update()
print(sorted(o.name for o in vl.objects), [o.visible_get() for o in (bpy.data.objects["Cube"], bpy.data.objects["Sphere.001"], bpy.data.objects["Sphere.002"])])
print([c.name for c in sc.collection.children_recursive], [o.name for o in a.all_objects], bpy.data.objects["Sphere"].users_collection[0].name)
