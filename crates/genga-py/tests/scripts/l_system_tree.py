import bpy
import math
import random
from mathutils import Matrix, Vector

random.seed(12)
for o in bpy.data.objects:
    bpy.data.objects.remove(o, do_unlink=True)

branches = []
def grow(pos, direction, length, depth):
    end = pos + direction * length
    branches.append((pos.copy(), end.copy(), 0.02 * depth))
    if depth == 0:
        return
    side = direction.orthogonal().normalized()
    for i in range(3):
        rot = Matrix.Rotation(math.radians(120 * i + random.uniform(-20, 20)), 3, direction) @ Matrix.Rotation(math.radians(random.uniform(20, 45)), 3, side)
        grow(end, (rot @ direction).normalized(), length * 0.7, depth - 1)

grow(Vector((0, 0, 0)), Vector((0, 0, 1)), 1.0, 4)
cu = bpy.data.curves.new("Tree", 'CURVE')
cu.dimensions = '3D'
cu.bevel_depth = 1.0
cu.bevel_resolution = 1
for a, b, r in branches:
    sp = cu.splines.new('POLY')
    sp.points.add(1)
    sp.points[0].co = (*a, 1)
    sp.points[1].co = (*b, 1)
    sp.points[0].radius = r + 0.01
    sp.points[1].radius = r * 0.7 + 0.005
ob = bpy.data.objects.new("Tree", cu)
bpy.context.collection.objects.link(ob)
print(len(branches), len(cu.splines))
