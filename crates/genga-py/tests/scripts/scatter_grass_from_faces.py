import bpy, random
from mathutils import Vector
random.seed(2)
bpy.ops.object.select_all(action='SELECT'); bpy.ops.object.delete()
bpy.ops.mesh.primitive_grid_add(x_subdivisions=10, y_subdivisions=10, size=4)
ground = bpy.context.object
ground.name = 'Ground'
import math
for v in ground.data.vertices: v.co.z = 0.2 * math.sin(v.co.x * 2) * math.cos(v.co.y * 2)
ground.data.update()
blade = bpy.data.meshes.new('Blade')
blade.from_pydata([(-.02, 0, 0), (.02, 0, 0), (0, 0, .3)], [], [(0, 1, 2)])
col = bpy.data.collections.new('Grass')
bpy.context.scene.collection.children.link(col)
for poly in ground.data.polygons:
    if poly.normal.z > .9:
        p = ground.matrix_world @ poly.center
        b = bpy.data.objects.new('Blade', blade)
        b.location = p
        b.rotation_euler = (random.uniform(-.2, .2), random.uniform(-.2, .2), random.uniform(0, 6.28))
        b.scale = Vector((1, 1, 1)) * random.uniform(.7, 1.3)
        col.objects.link(b)
print(len(col.objects), blade.users)
