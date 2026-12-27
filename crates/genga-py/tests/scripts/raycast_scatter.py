import bpy
import random
from mathutils import Vector
from mathutils.bvhtree import BVHTree
random.seed(11)
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()
bpy.ops.mesh.primitive_uv_sphere_add(radius=2, segments=24, ring_count=12)
hill = bpy.context.object
hill.scale.z = 0.5
bpy.context.view_layer.update()
dg = bpy.context.evaluated_depsgraph_get()
bvh = BVHTree.FromObject(hill, dg)
n = 0
for i in range(12):
    x, y = random.uniform(-1.4, 1.4), random.uniform(-1.4, 1.4)
    hit, loc, nor, idx = hill.ray_cast(Vector((x, y, 5)), Vector((0, 0, -1)))
    if hit:
        w = hill.matrix_world @ loc
        bpy.ops.mesh.primitive_cone_add(vertices=5, radius1=0.05, depth=0.3, location=w)
        o = bpy.context.object
        o.rotation_mode = 'QUATERNION'
        o.rotation_quaternion = nor.to_track_quat('Z', 'Y')
        n += 1
ok, loc, nor, idx, ob, mat = bpy.context.scene.ray_cast(dg, (0, 0, 10), (0, 0, -1))
print(n, ok, [round(v, 3) for v in loc], ob.name)
r = bvh.ray_cast((0.3, 0.2, 5), (0, 0, -1))
print([round(v, 3) for v in r[0]], [round(v, 3) for v in bvh.find_nearest((0, 0, 3))[0]])
